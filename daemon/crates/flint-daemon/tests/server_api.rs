//! End-to-end tests of the localhost API: real HTTP + WebSocket clients against in-process
//! daemons in `NetworkMode::LocalOnly` (loopback, no relays), so they run offline.
//!
//! This is the M3 exit check: create -> join -> push -> pull -> comment driven only through
//! HTTP and the event stream, with no CLI.

use flint_core::api::{
    DaemonInfo, JobInfo, JobOutput, JobStatus, API_VERSION, DAEMON_INFO_FILE, TOKEN_HEADER,
};
use flint_daemon::server::{self, RunningServer, ServerConfig};
use flint_sync::NetworkMode;
use futures_lite::StreamExt;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio_tungstenite::tungstenite::{client::IntoClientRequest, Message};

type Ws =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

fn temp_base(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("flint_server_{name}_{}", ulid::Ulid::new()))
}

async fn start(data_dir: &Path, write_info_file: bool) -> RunningServer {
    // reqwest (via Iroh) has rustls without a crypto provider; pick one before any client.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut config = ServerConfig::new(data_dir);
    config.port = Some(0);
    config.network = NetworkMode::LocalOnly;
    config.write_info_file = write_info_file;
    config.scan_plugins = false;
    server::start(config).await.expect("start server")
}

/// Minimal HTTP client for one daemon.
struct Client {
    http: reqwest::Client,
    base: String,
    token: String,
}

impl Client {
    fn new(server: &RunningServer) -> Self {
        Self {
            http: reqwest::Client::new(),
            base: format!("http://{}", server.addr),
            token: server.token.clone(),
        }
    }

    async fn get(&self, path: &str) -> (u16, Value) {
        let resp = self
            .http
            .get(format!("{}{path}", self.base))
            .header(TOKEN_HEADER, &self.token)
            .send()
            .await
            .expect("GET");
        (
            resp.status().as_u16(),
            resp.json().await.unwrap_or(Value::Null),
        )
    }

    async fn send(&self, method: reqwest::Method, path: &str, body: Value) -> (u16, Value) {
        let resp = self
            .http
            .request(method, format!("{}{path}", self.base))
            .header(TOKEN_HEADER, &self.token)
            .json(&body)
            .send()
            .await
            .expect("request");
        (
            resp.status().as_u16(),
            resp.json().await.unwrap_or(Value::Null),
        )
    }

    async fn post(&self, path: &str, body: Value) -> (u16, Value) {
        self.send(reqwest::Method::POST, path, body).await
    }

    /// Poll a job until it finishes.
    async fn wait_job(&self, job_id: &str, secs: u64) -> JobInfo {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
        loop {
            let (status, body) = self.get(&format!("/jobs/{job_id}")).await;
            assert_eq!(status, 200, "job lookup failed: {body}");
            let job: JobInfo = serde_json::from_value(body).expect("job json");
            if job.status != JobStatus::Running {
                return job;
            }
            assert!(
                tokio::time::Instant::now() < deadline,
                "job {job_id} still running after {secs}s"
            );
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }

    async fn events(&self) -> Ws {
        let url = format!("{}/events", self.base.replacen("http", "ws", 1));
        let mut req = url.into_client_request().unwrap();
        req.headers_mut()
            .insert(TOKEN_HEADER, self.token.parse().unwrap());
        let (ws, _) = tokio_tungstenite::connect_async(req)
            .await
            .expect("websocket connect");
        ws
    }
}

/// Read events until one satisfies `pred`, or panic after `secs`.
async fn wait_event(ws: &mut Ws, secs: u64, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    let mut seen = Vec::new();
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(remaining, ws.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                let event: Value = serde_json::from_str(&text).expect("event json");
                if pred(&event) {
                    return event;
                }
                seen.push(event["type"].as_str().unwrap_or("?").to_string());
            }
            Ok(Some(Ok(_))) => {}
            other => {
                panic!("no '{what}' event (stream ended or timed out: {other:?}); saw {seen:?}")
            }
        }
    }
}

/// A tiny valid `.flp` with one sampler channel per sample path.
fn build_test_flp(bpm_milli: u32, samples: &[&str]) -> Vec<u8> {
    fn push_varint(out: &mut Vec<u8>, mut len: usize) {
        loop {
            let mut b = (len & 0x7F) as u8;
            len >>= 7;
            if len > 0 {
                b |= 0x80;
            }
            out.push(b);
            if len == 0 {
                break;
            }
        }
    }
    fn push_utf16(out: &mut Vec<u8>, id: u8, s: &str) {
        let mut raw = Vec::new();
        for u in s.encode_utf16() {
            raw.extend_from_slice(&u.to_le_bytes());
        }
        raw.extend_from_slice(&0u16.to_le_bytes());
        out.push(id);
        push_varint(out, raw.len());
        out.extend_from_slice(&raw);
    }

    let mut dt = Vec::new();
    dt.push(199);
    let ver = b"24.2.2.4597\0";
    push_varint(&mut dt, ver.len());
    dt.extend_from_slice(ver);
    dt.push(156);
    dt.extend_from_slice(&bpm_milli.to_le_bytes());
    dt.extend_from_slice(&[17, 4, 18, 4]);
    for (i, sample) in samples.iter().enumerate() {
        dt.push(64);
        dt.extend_from_slice(&(i as u16).to_le_bytes());
        push_utf16(&mut dt, 203, &format!("Ch{i}"));
        push_utf16(&mut dt, 196, sample);
    }

    let mut out = Vec::new();
    out.extend_from_slice(b"FLhd");
    out.extend_from_slice(&6u32.to_le_bytes());
    out.extend_from_slice(&0i16.to_le_bytes());
    out.extend_from_slice(&(samples.len() as u16).to_le_bytes());
    out.extend_from_slice(&96u16.to_le_bytes());
    out.extend_from_slice(b"FLdt");
    out.extend_from_slice(&(dt.len() as u32).to_le_bytes());
    out.extend_from_slice(&dt);
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn security_discovery_and_basic_endpoints() {
    let base = temp_base("basic");
    let server = start(&base, true).await;
    let client = Client::new(&server);
    let url = |p: &str| format!("http://{}{p}", server.addr);
    let raw = reqwest::Client::new();

    // daemon.json tells clients where the daemon is.
    let info: DaemonInfo =
        serde_json::from_slice(&std::fs::read(base.join(DAEMON_INFO_FILE)).unwrap()).unwrap();
    assert_eq!(info.port, server.addr.port());
    assert_eq!(info.token, server.token);
    assert_eq!(info.api_version, API_VERSION);
    assert_eq!(info.pid, std::process::id());
    // The token and the node's secret key are private to this user on macOS / Linux.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: PathBuf| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(base.join(DAEMON_INFO_FILE)), 0o600);
        assert_eq!(mode(base.join("secret.key")), 0o600);
        assert_eq!(mode(base.clone()), 0o700);
    }

    // A second daemon on the same data dir refuses to start.
    let mut second = ServerConfig::new(&base);
    second.port = Some(0);
    second.network = NetworkMode::LocalOnly;
    second.scan_plugins = false;
    let err = server::start(second)
        .await
        .err()
        .expect("second daemon must fail");
    assert!(err.to_string().contains("already running"), "{err}");

    // No token / wrong token.
    let resp = raw.get(url("/health")).send().await.unwrap();
    assert_eq!(resp.status().as_u16(), 401);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body["code"], "unauthorized");
    let resp = raw
        .get(url("/health"))
        .header(TOKEN_HEADER, "wrong")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 401);

    // Web pages are rejected even with the token.
    let resp = raw
        .get(url("/health"))
        .header(TOKEN_HEADER, &server.token)
        .header("origin", "https://evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 403);
    let resp = raw
        .get(url("/health"))
        .header(TOKEN_HEADER, &server.token)
        .header("host", "evil.example")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 403);

    let (status, health) = client.get("/health").await;
    assert_eq!(status, 200);
    assert_eq!(health["api_version"], API_VERSION);
    assert_eq!(health["node_id"], server.node().node_id());

    let (status, body) = client.get("/no/such/thing").await;
    assert_eq!((status, body["code"].as_str()), (404, Some("not_found")));

    // Profile.
    let (status, body) = client
        .send(
            reqwest::Method::PUT,
            "/profile",
            json!({"display_name": "  Alice "}),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let (_, profile) = client.get("/profile").await;
    assert_eq!(profile, json!({"display_name": "Alice", "saved": true}));
    let (status, body) = client
        .send(
            reqwest::Method::PUT,
            "/profile",
            json!({"display_name": ""}),
        )
        .await;
    assert_eq!((status, body["code"].as_str()), (400, Some("bad_request")));
    let (status, body) = client.post("/sessions", json!({"wrong": 1})).await;
    assert_eq!((status, body["code"].as_str()), (400, Some("bad_request")));

    // Sessions.
    let (status, created) = client
        .post("/sessions", json!({"name": "Night Drive"}))
        .await;
    assert_eq!(status, 200, "{created}");
    let sid = created["session_id"].as_str().unwrap().to_string();
    assert!(created["invite_ticket"].as_str().unwrap().len() > 20);
    let (_, sessions) = client.get("/sessions").await;
    let listed = sessions
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["session_id"] == sid.as_str())
        .expect("new session listed");
    assert_eq!(listed["meta"]["name"], "Night Drive");
    assert_eq!(listed["writable"], true);

    let (status, state) = client.get(&format!("/sessions/{sid}/state")).await;
    assert_eq!(status, 200, "{state}");
    assert_eq!(state["snapshots"], json!([]));
    let me = &state["peers"][0];
    assert_eq!(
        (me["is_self"].as_bool(), me["display_name"].as_str()),
        (Some(true), Some("Alice"))
    );

    // Errors are specific.
    let (status, body) = client
        .post(
            "/sessions/notasession/push",
            json!({"flp_path": "C:/x.flp"}),
        )
        .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (404, Some("session_not_found"))
    );
    let (status, body) = client
        .post(
            &format!("/sessions/{sid}/push"),
            json!({"flp_path": "relative.flp"}),
        )
        .await;
    assert_eq!((status, body["code"].as_str()), (400, Some("bad_request")));
    // Pulling from an empty session: the job fails with a specific code.
    let (status, body) = client
        .post(&format!("/sessions/{sid}/pull"), json!({"wait_secs": 2}))
        .await;
    assert_eq!(status, 200, "{body}");
    // A second pull of the same session while the first runs (a double click) gets the same
    // job instead of writing a second copy.
    let (status, again) = client
        .post(&format!("/sessions/{sid}/pull"), json!({"wait_secs": 2}))
        .await;
    assert_eq!(status, 200, "{again}");
    assert_eq!(again["job_id"], body["job_id"], "duplicate pull started");
    let job = client.wait_job(body["job_id"].as_str().unwrap(), 10).await;
    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(
        job.error.as_ref().map(|e| e.code),
        Some(flint_core::api::ErrorCode::SnapshotNotFound)
    );
    let (status, body) = client.get("/jobs/nope").await;
    assert_eq!((status, body["code"].as_str()), (404, Some("not_found")));

    // Share with no body, a null body, and with options.
    let resp = raw
        .post(url(&format!("/sessions/{sid}/share")))
        .header(TOKEN_HEADER, &server.token)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 200);
    let (status, body) = client
        .post(&format!("/sessions/{sid}/share"), Value::Null)
        .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = client
        .post(
            &format!("/sessions/{sid}/share"),
            json!({"read_only": "yes"}),
        )
        .await;
    assert_eq!((status, body["code"].as_str()), (400, Some("bad_request")));
    let (status, body) = client
        .post(
            &format!("/sessions/{sid}/share"),
            json!({"read_only": true}),
        )
        .await;
    assert_eq!(status, 200, "{body}");

    // Rotate: the new session replaces the old one in the list.
    let (status, rotated) = client
        .post(&format!("/sessions/{sid}/rotate"), Value::Null)
        .await;
    assert_eq!(status, 200, "{rotated}");
    assert_eq!(rotated["old_session_id"], sid.as_str());
    let new_sid = rotated["created"]["session_id"]
        .as_str()
        .unwrap()
        .to_string();
    let (_, sessions) = client.get("/sessions").await;
    let ids: Vec<&str> = sessions
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s["session_id"].as_str())
        .collect();
    assert!(ids.contains(&new_sid.as_str()), "{ids:?}");
    assert!(
        !ids.contains(&sid.as_str()),
        "rotated-away session still listed: {ids:?}"
    );

    let (status, jobs) = client.get("/jobs").await;
    assert_eq!(status, 200);
    assert_eq!(jobs.as_array().unwrap().len(), 1);

    // Shutdown over HTTP removes daemon.json.
    let (status, _) = client.post("/shutdown", Value::Null).await;
    assert_eq!(status, 202);
    tokio::time::timeout(Duration::from_secs(20), server.wait())
        .await
        .expect("server stops")
        .expect("clean shutdown");
    assert!(!base.join(DAEMON_INFO_FILE).exists());
    let _ = std::fs::remove_dir_all(&base);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_daemons_push_pull_comment_over_http() {
    let base = temp_base("e2e");
    let project = base.join("project_a");
    std::fs::create_dir_all(project.join("Samples")).unwrap();
    std::fs::write(
        project.join("Samples").join("Kick.wav"),
        b"RIFF_FAKE_KICK_0123456789",
    )
    .unwrap();
    let flp = project.join("track.flp");
    std::fs::write(&flp, build_test_flp(124_000, &[r"Samples\Kick.wav"])).unwrap();

    let a = start(&base.join("daemon_a"), false).await;
    let b = start(&base.join("daemon_b"), false).await;
    // Local-only mode has no address lookup: introduce the nodes to each other.
    a.node().add_peer_addr(b.node().endpoint_addr());
    b.node().add_peer_addr(a.node().endpoint_addr());
    let ca = Client::new(&a);
    let cb = Client::new(&b);
    ca.send(
        reqwest::Method::PUT,
        "/profile",
        json!({"display_name": "Alice"}),
    )
    .await;
    cb.send(
        reqwest::Method::PUT,
        "/profile",
        json!({"display_name": "Bob"}),
    )
    .await;
    let mut events_a = ca.events().await;
    let mut events_b = cb.events().await;

    // A creates, B joins.
    let (_, created) = ca.post("/sessions", json!({"name": "Collab"})).await;
    let sid = created["session_id"].as_str().unwrap().to_string();
    let ticket = created["invite_ticket"].as_str().unwrap().to_string();
    wait_event(&mut events_a, 5, "sessions_changed", |e| {
        e["type"] == "sessions_changed"
    })
    .await;

    let (status, joined) = cb.post("/sessions/join", json!({"ticket": ticket})).await;
    assert_eq!(status, 200, "{joined}");
    assert_eq!(joined["session_id"], sid.as_str());
    let join_job = cb.wait_job(joined["job_id"].as_str().unwrap(), 60).await;
    assert_eq!(
        join_job.status,
        JobStatus::Succeeded,
        "{:?}",
        join_job.error
    );
    let (status, body) = cb
        .post("/sessions/join", json!({"ticket": "garbage"}))
        .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (400, Some("invalid_ticket"))
    );

    // A pushes through the API.
    let (status, accepted) = ca
        .post(
            &format!("/sessions/{sid}/push"),
            json!({"flp_path": flp, "note": "first idea"}),
        )
        .await;
    assert_eq!(status, 200, "{accepted}");
    let job_id = accepted["job_id"].as_str().unwrap().to_string();
    let job = ca.wait_job(&job_id, 30).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let Some(JobOutput::Push(pushed)) = job.output else {
        panic!("push output missing")
    };
    let snapshot_id = pushed.snapshot.id.clone();
    assert_eq!(pushed.snapshot.author, "Alice");
    assert_eq!(pushed.snapshot.note, "first idea");
    // The job's progress is on the event stream too.
    wait_event(&mut events_a, 5, "job_updated (push finished)", |e| {
        e["type"] == "job_updated"
            && e["job"]["job_id"] == job_id.as_str()
            && e["job"]["status"] == "succeeded"
    })
    .await;

    // B hears about it without polling.
    let received = wait_event(&mut events_b, 30, "snapshot_received", |e| {
        e["type"] == "snapshot_received" && e["snapshot_id"] == snapshot_id.as_str()
    })
    .await;
    assert_eq!(received["remote"], true);
    assert_eq!(received["session_id"], sid.as_str());
    // B starts downloading the new version's files at once and reports progress.
    let progress = wait_event(&mut events_b, 30, "sync_progress (finished)", |e| {
        e["type"] == "sync_progress" && e["session_id"] == sid.as_str() && e["finished"] == true
    })
    .await;
    assert!(progress["files"].as_u64().unwrap() >= 1, "{progress}");

    // B's view of the session.
    let (status, state) = cb.get(&format!("/sessions/{sid}/state")).await;
    assert_eq!(status, 200, "{state}");
    assert_eq!(state["session"]["meta"]["name"], "Collab");
    assert_eq!(state["snapshots"][0]["id"], snapshot_id.as_str());
    let names: Vec<&str> = state["peers"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|p| p["display_name"].as_str())
        .collect();
    assert!(
        names.contains(&"Alice") && names.contains(&"Bob"),
        "{names:?}"
    );

    // B pulls the version into a new folder.
    let out_dir = base.join("pulls_b");
    let (status, accepted) = cb
        .post(
            &format!("/sessions/{sid}/pull"),
            json!({"out_dir": out_dir}),
        )
        .await;
    assert_eq!(status, 200, "{accepted}");
    let job = cb.wait_job(accepted["job_id"].as_str().unwrap(), 60).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let Some(JobOutput::Pull(pulled)) = job.output else {
        panic!("pull output missing")
    };
    assert_eq!(pulled.snapshot.id, snapshot_id);
    assert!(pulled.flp_path.is_file());
    assert!(pulled.output_dir.join("Samples").join("Kick.wav").is_file());
    let (status, body) = cb
        .post(
            &format!("/sessions/{sid}/pull"),
            json!({"out_dir": "relative"}),
        )
        .await;
    assert_eq!((status, body["code"].as_str()), (400, Some("bad_request")));

    // B comments; A is told.
    let (status, comment) = cb
        .post(
            &format!("/sessions/{sid}/comments"),
            json!({"snapshot_id": snapshot_id, "bar": 33, "beat": 1.0, "text": "Snare late"}),
        )
        .await;
    assert_eq!(status, 200, "{comment}");
    assert_eq!(comment["author"], "Bob");
    let comment_id = comment["id"].as_str().unwrap().to_string();
    wait_event(&mut events_a, 30, "comment_added", |e| {
        e["type"] == "comment_added" && e["comment_id"] == comment_id.as_str()
    })
    .await;
    // Resolving keeps the author.
    let (status, resolved) = cb
        .post(
            &format!("/sessions/{sid}/comments"),
            json!({"id": comment_id, "snapshot_id": snapshot_id, "bar": 33, "text": "Snare late", "resolved": true}),
        )
        .await;
    assert_eq!(status, 200, "{resolved}");
    assert_eq!(
        (resolved["resolved"].as_bool(), resolved["author"].as_str()),
        (Some(true), Some("Bob"))
    );
    let (status, body) = cb
        .post(
            &format!("/sessions/{sid}/comments"),
            json!({"snapshot_id": "01NOTASNAPSHOT", "text": "x"}),
        )
        .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (404, Some("snapshot_not_found"))
    );

    // Crate item and blob path.
    let stem = base.join("stem.wav");
    std::fs::write(&stem, b"RIFF_FAKE_STEM").unwrap();
    let (status, item) = ca
        .post(
            &format!("/sessions/{sid}/crate"),
            json!({"file_path": stem, "kind": "stem", "bpm": 124.0}),
        )
        .await;
    assert_eq!(status, 200, "{item}");
    assert_eq!(item["name"], "stem.wav");
    let blob = item["blob"].as_str().unwrap().to_string();
    wait_event(&mut events_b, 30, "crate_item_added", |e| {
        e["type"] == "crate_item_added"
    })
    .await;
    let (status, body) = cb
        .get(&format!("/sessions/{sid}/blobs/{blob}/path?name=stem.wav"))
        .await;
    assert_eq!(status, 200, "{body}");
    let local = PathBuf::from(body["path"].as_str().unwrap());
    assert_eq!(std::fs::read(&local).unwrap(), b"RIFF_FAKE_STEM");

    // Sync and prune report sensibly.
    let (status, accepted) = cb
        .post(&format!("/sessions/{sid}/sync"), json!({"all": true}))
        .await;
    assert_eq!(status, 200, "{accepted}");
    let job = cb.wait_job(accepted["job_id"].as_str().unwrap(), 60).await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let (status, report) = cb
        .post(
            &format!("/sessions/{sid}/prune"),
            json!({"keep": 5, "dry_run": true}),
        )
        .await;
    assert_eq!(status, 200, "{report}");
    assert_eq!(report["dry_run"], true);

    a.shutdown().await.expect("shutdown a");
    b.shutdown().await.expect("shutdown b");
    let _ = std::fs::remove_dir_all(&base);
}

/// Beta.1 bug #7: a collaborator who joins (or renames themselves) must show up live, by name,
/// without the plugin having to re-fetch the session.
#[tokio::test(flavor = "multi_thread")]
async fn joining_peer_and_rename_reach_the_other_daemon_live() {
    let base = temp_base("presence");
    let a = start(&base.join("daemon_a"), false).await;
    let b = start(&base.join("daemon_b"), false).await;
    a.node().add_peer_addr(b.node().endpoint_addr());
    b.node().add_peer_addr(a.node().endpoint_addr());
    let ca = Client::new(&a);
    let cb = Client::new(&b);
    ca.send(
        reqwest::Method::PUT,
        "/profile",
        json!({"display_name": "Alice"}),
    )
    .await;
    cb.send(
        reqwest::Method::PUT,
        "/profile",
        json!({"display_name": "Bob"}),
    )
    .await;
    let mut events_a = ca.events().await;

    let (_, created) = ca.post("/sessions", json!({"name": "Live"})).await;
    let sid = created["session_id"].as_str().unwrap().to_string();
    let ticket = created["invite_ticket"].as_str().unwrap().to_string();

    let (status, joined) = cb.post("/sessions/join", json!({"ticket": ticket})).await;
    assert_eq!(status, 200, "{joined}");
    let join_job = cb.wait_job(joined["job_id"].as_str().unwrap(), 60).await;
    assert_eq!(
        join_job.status,
        JobStatus::Succeeded,
        "{:?}",
        join_job.error
    );

    // A hears about Bob by name (his profile record arriving), not just as "Peer xxxxxxxx".
    let bob = wait_event(&mut events_a, 30, "peer_presence for Bob", |e| {
        e["type"] == "peer_presence"
            && e["session_id"] == sid.as_str()
            && e["display_name"] == "Bob"
    })
    .await;
    let bob_node = bob["node_id"].as_str().unwrap().to_string();

    // Bob renames himself: A is told live.
    let (status, _) = cb
        .send(
            reqwest::Method::PUT,
            "/profile",
            json!({"display_name": "Bob2"}),
        )
        .await;
    assert_eq!(status, 200);
    let renamed = wait_event(&mut events_a, 30, "peer_presence for Bob2", |e| {
        e["type"] == "peer_presence"
            && e["node_id"] == bob_node.as_str()
            && e["display_name"] == "Bob2"
    })
    .await;
    assert_eq!(renamed["session_id"], sid.as_str());

    a.shutdown().await.expect("shutdown a");
    b.shutdown().await.expect("shutdown b");
    let _ = std::fs::remove_dir_all(&base);
}

#[tokio::test(flavor = "multi_thread")]
async fn bindings_watch_saves_and_settings_work() {
    let base = temp_base("bindings");
    let project = base.join("My Project");
    std::fs::create_dir_all(project.join("Samples")).unwrap();
    std::fs::write(project.join("Samples").join("Kick.wav"), b"RIFF_KICK").unwrap();
    let flp = project.join("track.flp");
    std::fs::write(&flp, build_test_flp(124_000, &[r"Samples\Kick.wav"])).unwrap();

    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut config = ServerConfig::new(base.join("daemon"));
    config.port = Some(0);
    config.network = NetworkMode::LocalOnly;
    config.write_info_file = false;
    config.scan_plugins = false;
    config.watch_debounce = Duration::from_millis(200);
    // File-based start-at-login entry in a temp folder: works on every OS and never touches
    // the real login items.
    let autostart_file = base.join("autostart").join("flint-daemon.desktop");
    config.autostart = Some(flint_daemon::lifecycle::Autostart {
        target: flint_daemon::lifecycle::AutostartTarget::XdgDesktop {
            file: autostart_file.clone(),
        },
        command: vec!["/x/flint-daemon".into(), "serve".into()],
    });
    let server = server::start(config).await.expect("start server");
    let client = Client::new(&server);
    let mut events = client.events().await;

    let (_, created) = client.post("/sessions", json!({"name": "Bound"})).await;
    let sid = created["session_id"].as_str().unwrap().to_string();
    let id = "4f1c9a2e-7b3d-4e5f-9a1b-2c3d4e5f6a7b";
    let path = format!("/bindings/{id}");

    // Validation.
    let (status, _) = client
        .send(
            reqwest::Method::PUT,
            "/bindings/bad id!",
            json!({"session_id": sid, "flp_path": flp}),
        )
        .await;
    assert_eq!(status, 400);
    let (status, _) = client
        .send(
            reqwest::Method::PUT,
            &path,
            json!({"session_id": sid, "flp_path": "track.flp"}),
        )
        .await;
    assert_eq!(status, 400);
    let wav = project.join("Samples").join("Kick.wav");
    let (status, _) = client
        .send(
            reqwest::Method::PUT,
            &path,
            json!({"session_id": sid, "flp_path": wav}),
        )
        .await;
    assert_eq!(status, 400);
    let (status, body) = client
        .send(
            reqwest::Method::PUT,
            &path,
            json!({"session_id": "nope", "flp_path": flp}),
        )
        .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (404, Some("session_not_found"))
    );
    let (status, body) = client.get(&path).await;
    assert_eq!((status, body["code"].as_str()), (404, Some("not_found")));

    // Bind: nothing pushed yet, so everything is unpushed.
    let (status, bound) = client
        .send(
            reqwest::Method::PUT,
            &path,
            json!({"session_id": sid, "flp_path": flp}),
        )
        .await;
    assert_eq!(status, 200, "{bound}");
    assert_eq!(bound["binding"]["binding_id"], id);
    assert_eq!(bound["flp_exists"], true);
    assert_eq!(bound["base_snapshot_id"], Value::Null);
    assert!(bound["unpushed_changes"][0]
        .as_str()
        .unwrap()
        .starts_with("Initial push"));
    let (_, list) = client.get("/bindings").await;
    assert_eq!(list.as_array().unwrap().len(), 1);

    // Push: the bound project then has nothing to push.
    let (_, accepted) = client
        .post(
            &format!("/sessions/{sid}/push"),
            json!({"flp_path": flp, "note": "v1"}),
        )
        .await;
    let job = client
        .wait_job(accepted["job_id"].as_str().unwrap(), 30)
        .await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let Some(JobOutput::Push(pushed)) = job.output else {
        panic!("no push output")
    };
    let clean = wait_event(&mut events, 10, "flp_modified_on_disk after push", |e| {
        e["type"] == "flp_modified_on_disk" && e["binding_id"] == id
    })
    .await;
    assert_eq!(clean["diff_summary"], json!([]));
    let (_, status_now) = client.get(&path).await;
    assert_eq!(status_now["base_snapshot_id"], pushed.snapshot.id.as_str());
    assert_eq!(status_now["unpushed_changes"], json!([]));

    // "Ctrl+S" in FL Studio with a new tempo: the plugin hears about it without polling.
    std::fs::write(&flp, build_test_flp(128_000, &[r"Samples\Kick.wav"])).unwrap();
    let saved = wait_event(&mut events, 15, "flp_modified_on_disk after save", |e| {
        e["type"] == "flp_modified_on_disk" && e["binding_id"] == id
    })
    .await;
    assert_eq!(saved["session_id"], sid.as_str());
    let lines: Vec<&str> = saved["diff_summary"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        lines.iter().any(|l| l.contains("BPM: 124 → 128")),
        "{lines:?}"
    );

    // Unbind.
    let resp = reqwest::Client::new()
        .delete(format!("http://{}{path}", server.addr))
        .header(TOKEN_HEADER, &server.token)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status().as_u16(), 204);
    let (status, _) = client.get(&path).await;
    assert_eq!(status, 404);

    // Settings.
    let (status, settings) = client.get("/settings").await;
    assert_eq!(status, 200);
    assert_eq!(settings["auto_prune_keep"], 20);
    assert_eq!(settings["auto_start"], false);
    assert_eq!(settings["auto_start_supported"], true);
    let (status, settings) = client
        .send(
            reqwest::Method::PUT,
            "/settings",
            json!({"auto_prune_keep": 3, "auto_start": true}),
        )
        .await;
    assert_eq!(status, 200, "{settings}");
    assert_eq!(
        (
            settings["auto_prune_keep"].as_u64(),
            settings["auto_start"].as_bool()
        ),
        (Some(3), Some(true))
    );
    assert!(autostart_file.is_file());
    let (_, settings) = client
        .send(
            reqwest::Method::PUT,
            "/settings",
            json!({"auto_start": false}),
        )
        .await;
    assert_eq!(
        (
            settings["auto_prune_keep"].as_u64(),
            settings["auto_start"].as_bool()
        ),
        (Some(3), Some(false))
    );
    assert!(!autostart_file.exists());

    server.shutdown().await.expect("shutdown");
    // Bindings and settings survive a restart.
    let saved_settings: Value =
        serde_json::from_slice(&std::fs::read(base.join("daemon").join("settings.json")).unwrap())
            .unwrap();
    assert_eq!(saved_settings["auto_prune_keep"], 3);
    let _ = std::fs::remove_dir_all(&base);
}

/// Add a saved FLint instance (its `<FLintState>` plugin data, as JUCE writes it) to a test `.flp`.
fn with_flint_state(mut flp: Vec<u8>, binding_id: &str) -> Vec<u8> {
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\n<FLintState version=\"1\" bindingId=\"{binding_id}\" role=\"master\"/>"
    );
    let mut payload = b"VC2!".to_vec();
    payload.extend_from_slice(&((xml.len() + 1) as u32).to_le_bytes());
    payload.extend_from_slice(xml.as_bytes());
    payload.push(0);
    let mut event = vec![213u8];
    let mut len = payload.len();
    loop {
        let mut b = (len & 0x7F) as u8;
        len >>= 7;
        if len > 0 {
            b |= 0x80;
        }
        event.push(b);
        if len == 0 {
            break;
        }
    }
    event.extend_from_slice(&payload);
    // Header is FLhd + 4 + 6 bytes, then FLdt + u32 length + events.
    let data_len = u32::from_le_bytes(flp[18..22].try_into().unwrap()) as usize;
    flp.extend_from_slice(&event);
    flp[18..22].copy_from_slice(&((data_len + event.len()) as u32).to_le_bytes());
    flp
}

/// Fail if an event matching `pred` arrives within `millis`.
async fn expect_no_event(ws: &mut Ws, millis: u64, what: &str, pred: impl Fn(&Value) -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(millis);
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        match tokio::time::timeout(remaining, ws.next()).await {
            Ok(Some(Ok(Message::Text(text)))) => {
                let event: Value = serde_json::from_str(&text).expect("event json");
                assert!(!pred(&event), "unexpected {what}: {event}");
            }
            Ok(Some(Ok(_))) => {}
            _ => return,
        }
    }
}

async fn push_and_wait(client: &Client, sid: &str, flp: &Path, note: &str) -> String {
    let (status, accepted) = client
        .post(
            &format!("/sessions/{sid}/push"),
            json!({"flp_path": flp, "note": note}),
        )
        .await;
    assert_eq!(status, 200, "{accepted}");
    let job = client
        .wait_job(accepted["job_id"].as_str().unwrap(), 30)
        .await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let Some(JobOutput::Push(pushed)) = job.output else {
        panic!("no push output")
    };
    pushed.snapshot.id
}

async fn pull_working_copy(client: &Client, sid: &str, body: Value) -> flint_core::api::PullResult {
    let (status, accepted) = client.post(&format!("/sessions/{sid}/pull"), body).await;
    assert_eq!(status, 200, "{accepted}");
    let job = client
        .wait_job(accepted["job_id"].as_str().unwrap(), 30)
        .await;
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let Some(JobOutput::Pull(pulled)) = job.output else {
        panic!("no pull output")
    };
    pulled
}

#[tokio::test(flavor = "multi_thread")]
async fn working_copy_pull_replaces_the_project_in_place() {
    let base = temp_base("working_copy");
    let project = base.join("Song");
    let samples = project.join("Samples");
    std::fs::create_dir_all(&samples).unwrap();
    std::fs::write(samples.join("Kick.wav"), b"RIFF_KICK").unwrap();
    std::fs::write(samples.join("Snare.wav"), b"RIFF_SNARE").unwrap();
    let flp = project.join("song.flp");
    let kick = r"Samples\Kick.wav";
    let snare = r"Samples\Snare.wav";

    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut config = ServerConfig::new(base.join("daemon"));
    config.port = Some(0);
    config.network = NetworkMode::LocalOnly;
    config.write_info_file = false;
    config.scan_plugins = false;
    config.watch_debounce = Duration::from_millis(200);
    let server = server::start(config).await.expect("start server");
    let client = Client::new(&server);
    let mut events = client.events().await;

    let (_, health) = client.get("/health").await;
    assert!(health["features"]
        .as_array()
        .unwrap()
        .contains(&json!("working_copy_pull")));

    let (_, created) = client.post("/sessions", json!({"name": "Song"})).await;
    let sid = created["session_id"].as_str().unwrap().to_string();
    let mine = "a1b2c3d4e5f6a7b8a1b2c3d4e5f6a7b8";
    let theirs = "f0e1d2c3b4a5f6e7f0e1d2c3b4a5f6e7";

    // v1 from this project, then v2 (new tempo, a snare, and a collaborator's FLint saved in it).
    std::fs::write(&flp, build_test_flp(124_000, &[kick])).unwrap();
    let (status, _) = client
        .send(
            reqwest::Method::PUT,
            &format!("/bindings/{mine}"),
            json!({"session_id": sid, "flp_path": flp}),
        )
        .await;
    assert_eq!(status, 200);
    let v1 = push_and_wait(&client, &sid, &flp, "v1").await;
    std::fs::write(
        &flp,
        with_flint_state(build_test_flp(128_000, &[kick, snare]), theirs),
    )
    .unwrap();
    let v2 = push_and_wait(&client, &sid, &flp, "v2").await;

    // Unpushed work on disk, and a locally edited kick that must never be overwritten.
    let unpushed = build_test_flp(130_000, &[kick]);
    std::fs::write(&flp, &unpushed).unwrap();
    std::fs::write(samples.join("Kick.wav"), b"RIFF_KICK_EDITED").unwrap();
    wait_event(&mut events, 15, "the unpushed save", |e| {
        e["type"] == "flp_modified_on_disk"
            && e["binding_id"] == mine
            && e["diff_summary"].to_string().contains("130")
    })
    .await;

    // Go back to v1 in place.
    let pulled = pull_working_copy(
        &client,
        &sid,
        json!({"snapshot_id": v1, "binding_id": mine}),
    )
    .await;
    assert!(pulled.in_place);
    assert_eq!(pulled.flp_path, flp);
    assert!(pulled.flint_instances.is_empty(), "v1 has no FLint saved");
    // The project's own name and folder: no new folders next to it.
    let entries: Vec<String> = std::fs::read_dir(&project)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    let mut sorted = entries.clone();
    sorted.sort();
    assert_eq!(sorted, vec![".flint", "Samples", "song.flp"], "{entries:?}");
    // The edited kick is untouched; the pushed one sits next to it and the project points there.
    assert_eq!(
        std::fs::read(samples.join("Kick.wav")).unwrap(),
        b"RIFF_KICK_EDITED"
    );
    assert_eq!(pulled.rewritten_sample_paths, 1);
    let manifest = flint_flp::parse_flp_path(&flp).unwrap();
    assert!((manifest.bpm - 124.0).abs() < 0.001);
    let kick_path = PathBuf::from(manifest.channels[0].sample_path.clone().unwrap());
    assert_eq!(std::fs::read(&kick_path).unwrap(), b"RIFF_KICK");
    assert!(kick_path.starts_with(&samples));
    // The unpushed file was backed up first, and the folder now builds on v1.
    let backup_id = pulled.backup_id.clone().expect("backup made");
    let backup = project
        .join(".flint")
        .join("backups")
        .join(format!("{backup_id}.flp"));
    assert_eq!(std::fs::read(&backup).unwrap(), unpushed);
    let record: Value = serde_json::from_slice(
        &std::fs::read(project.join(".flint").join(format!("{sid}.json"))).unwrap(),
    )
    .unwrap();
    assert_eq!(record["base_snapshot_id"], v1.as_str());
    assert_eq!(record["pending_reload"]["snapshot_id"], v1.as_str());
    assert_eq!(record["pending_reload"]["backup_id"], backup_id.as_str());

    // FLint's own write is not reported as a save: only "nothing to push" for the new base.
    let clean = wait_event(&mut events, 10, "status after pull", |e| {
        e["type"] == "flp_modified_on_disk"
            && e["binding_id"] == mine
            && e["diff_summary"] == json!([])
    })
    .await;
    assert_eq!(clean["session_id"], sid.as_str());
    expect_no_event(&mut events, 1500, "save event for FLint's own write", |e| {
        e["type"] == "flp_modified_on_disk" && e["diff_summary"] != json!([])
    })
    .await;
    let (_, status_now) = client.get(&format!("/bindings/{mine}")).await;
    assert_eq!(status_now["base_snapshot_id"], v1.as_str());
    assert_eq!(status_now["unpushed_changes"], json!([]), "{status_now}");

    // Forward to v2: both samples are already here with the same content, nothing is copied.
    let pulled = pull_working_copy(&client, &sid, json!({"binding_id": mine})).await;
    assert_eq!(pulled.snapshot.id, v2);
    assert_eq!(pulled.reused_local_samples, 2);
    assert_eq!(pulled.files_written, 1, "only the project file");
    // The collaborator's FLint now opens this project on this computer.
    assert_eq!(pulled.flint_instances.len(), 1);
    let (status, theirs_status) = client.get(&format!("/bindings/{theirs}")).await;
    assert_eq!(status, 200, "{theirs_status}");
    assert_eq!(theirs_status["binding"]["flp_path"], json!(flp));
    let (_, bindings) = client.get("/bindings").await;
    assert_eq!(bindings.as_array().unwrap().len(), 2, "mine and theirs");
    let backup_count = std::fs::read_dir(project.join(".flint").join("backups"))
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.path().extension().is_some_and(|x| x == "flp"))
        .count();
    assert_eq!(backup_count, 2);

    // A collaborator who just joined: the first pull writes the project into their folder.
    let joiner = "0011223344556677";
    let joined_dir = base.join("Joined");
    let first = pull_working_copy(
        &client,
        &sid,
        json!({"binding_id": joiner, "out_dir": joined_dir}),
    )
    .await;
    assert_eq!(first.flp_path, joined_dir.join("song.flp"));
    assert_eq!(first.backup_id, None);
    let (status, bound) = client.get(&format!("/bindings/{joiner}")).await;
    assert_eq!(status, 200, "{bound}");
    assert_eq!(bound["unpushed_changes"], json!([]), "{bound}");
    // Without out_dir an unbound project cannot be pulled into.
    let (status, body) = client
        .post(
            &format!("/sessions/{sid}/pull"),
            json!({"binding_id": "9999999999999999"}),
        )
        .await;
    assert_eq!((status, body["code"].as_str()), (400, Some("bad_request")));

    // A push must wait while a pull may be replacing the project file.
    let (status, slow) = client
        .post(
            &format!("/sessions/{sid}/pull"),
            json!({"binding_id": mine, "snapshot_id": "01J00000000000000000000000", "wait_secs": 4}),
        )
        .await;
    assert_eq!(status, 200, "{slow}");
    let (status, body) = client
        .post(
            &format!("/sessions/{sid}/push"),
            json!({"flp_path": flp, "note": "too early"}),
        )
        .await;
    assert_eq!(
        (status, body["code"].as_str()),
        (409, Some("job_busy")),
        "{body}"
    );
    let job = client.wait_job(slow["job_id"].as_str().unwrap(), 30).await;
    assert_eq!(job.status, JobStatus::Failed);

    server.shutdown().await.expect("shutdown");
    let _ = std::fs::remove_dir_all(&base);
}

/// Poll `GET /bindings/{id}` until `pred` holds.
async fn wait_status(
    client: &Client,
    id: &str,
    secs: u64,
    what: &str,
    pred: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(secs);
    loop {
        let (_, status) = client.get(&format!("/bindings/{id}")).await;
        if pred(&status) {
            return status;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "binding status never showed {what}: {status}"
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn reload_state_undone_pulls_and_restore() {
    let base = temp_base("reload_state");
    let project = base.join("Song");
    std::fs::create_dir_all(project.join("Samples")).unwrap();
    std::fs::write(project.join("Samples").join("Kick.wav"), b"RIFF_KICK").unwrap();
    let flp = project.join("song.flp");
    let kick = r"Samples\Kick.wav";

    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut config = ServerConfig::new(base.join("daemon"));
    config.port = Some(0);
    config.network = NetworkMode::LocalOnly;
    config.write_info_file = false;
    config.scan_plugins = false;
    config.watch_debounce = Duration::from_millis(200);
    let server = server::start(config).await.expect("start server");
    let client = Client::new(&server);
    let mut events = client.events().await;

    let (_, created) = client.post("/sessions", json!({"name": "Song"})).await;
    let sid = created["session_id"].as_str().unwrap().to_string();
    let mine = "c0ffee00c0ffee00c0ffee00c0ffee00";
    let bind = |opened: bool| json!({"session_id": sid, "flp_path": flp, "project_opened": opened});

    std::fs::write(&flp, build_test_flp(124_000, &[kick])).unwrap();
    let (status, bound) = client
        .send(
            reqwest::Method::PUT,
            &format!("/bindings/{mine}"),
            bind(false),
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(bound["flint_saved"], false, "{bound}");
    assert_eq!(bound["reload_required"], Value::Null);
    let v1 = push_and_wait(&client, &sid, &flp, "v1").await;
    std::fs::write(
        &flp,
        with_flint_state(build_test_flp(128_000, &[kick]), mine),
    )
    .unwrap();
    let v2 = push_and_wait(&client, &sid, &flp, "v2").await;
    let now = wait_status(&client, mine, 10, "v2 as base", |s| {
        s["base_snapshot_id"] == v2.as_str()
    })
    .await;
    assert_eq!(now["flint_saved"], true, "{now}");
    assert!(now["latest_author"].is_string(), "{now}");

    // Unpushed work, then pull v1 into the project.
    let mine_unpushed = build_test_flp(130_000, &[kick]);
    std::fs::write(&flp, &mine_unpushed).unwrap();
    wait_event(&mut events, 15, "the unpushed save", |e| {
        e["type"] == "flp_modified_on_disk" && e["diff_summary"].to_string().contains("130")
    })
    .await;
    pull_working_copy(
        &client,
        &sid,
        json!({"snapshot_id": v1, "binding_id": mine}),
    )
    .await;
    let (_, after) = client.get(&format!("/bindings/{mine}")).await;
    assert_eq!(
        after["reload_required"]["snapshot_id"],
        v1.as_str(),
        "{after}"
    );
    assert_eq!(after["reload_required"]["reason"], "pull");

    // FL Studio was not reopened and saves its old project over the pulled one.
    std::fs::write(&flp, &mine_unpushed).unwrap();
    let undone = wait_event(&mut events, 15, "pull_overwritten", |e| {
        e["type"] == "pull_overwritten"
    })
    .await;
    assert_eq!(undone["binding_id"], mine);
    assert_eq!(undone["snapshot_id"], v1.as_str());
    assert_eq!(undone["restore_backup_id"], Value::Null);
    let (_, still) = client.get(&format!("/bindings/{mine}")).await;
    assert!(
        still["reload_required"].is_object(),
        "still waiting: {still}"
    );

    // "Keep mine": back to the base the project had before the pull.
    let (status, kept) = client
        .post(
            &format!("/bindings/{mine}/reload-state"),
            json!({"action": "keep_local"}),
        )
        .await;
    assert_eq!(status, 200, "{kept}");
    assert_eq!(kept["reload_required"], Value::Null);
    assert_eq!(kept["base_snapshot_id"], v2.as_str());
    assert!(
        kept["unpushed_changes"].to_string().contains("128 → 130"),
        "{kept}"
    );

    // Pull v1 again; this time FL Studio reopens it and the next save has v1's music.
    pull_working_copy(
        &client,
        &sid,
        json!({"snapshot_id": v1, "binding_id": mine}),
    )
    .await;
    std::fs::write(&flp, build_test_flp(124_000, &[kick])).unwrap();
    wait_status(&client, mine, 15, "the reload cleared by a save", |s| {
        s["reload_required"].is_null()
    })
    .await;

    // Pull v2; FLint inside the reopened project reports the load.
    pull_working_copy(&client, &sid, json!({"binding_id": mine})).await;
    let (_, pending) = client.get(&format!("/bindings/{mine}")).await;
    assert!(pending["reload_required"].is_object());
    let (status, opened) = client
        .send(
            reqwest::Method::PUT,
            &format!("/bindings/{mine}"),
            bind(true),
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(opened["reload_required"], Value::Null, "{opened}");

    // Backups, newest first; restore the oldest one (the unpushed 130 BPM file).
    let (status, backups) = client.get(&format!("/bindings/{mine}/backups")).await;
    assert_eq!(status, 200, "{backups}");
    let list = backups.as_array().unwrap().clone();
    assert_eq!(list.len(), 3, "{backups}");
    let ids: Vec<u64> = list
        .iter()
        .map(|b| b["backup_id"].as_str().unwrap().parse().unwrap())
        .collect();
    assert!(ids.windows(2).all(|w| w[0] > w[1]), "newest first: {ids:?}");
    let oldest = list.last().unwrap();
    assert_eq!(oldest["reason"], "pull");
    assert_eq!(oldest["base_snapshot_id"], v2.as_str());
    let oldest_id = oldest["backup_id"].as_str().unwrap().to_string();
    let (status, restored) = client
        .post(
            &format!("/bindings/{mine}/restore"),
            json!({"backup_id": oldest_id}),
        )
        .await;
    assert_eq!(status, 200, "{restored}");
    assert_eq!(std::fs::read(&flp).unwrap(), mine_unpushed);
    assert_eq!(restored["base_snapshot_id"], v2.as_str());
    assert_eq!(restored["reload_required"]["reason"], "restore");
    let (_, backups) = client.get(&format!("/bindings/{mine}/backups")).await;
    assert_eq!(
        backups.as_array().unwrap().len(),
        4,
        "the replaced file was backed up first"
    );

    // Saving the pre-restore project back is caught too, and names the backup to restore again.
    std::fs::write(
        &flp,
        with_flint_state(build_test_flp(128_000, &[kick]), mine),
    )
    .unwrap();
    let undone = wait_event(&mut events, 15, "pull_overwritten after restore", |e| {
        e["type"] == "pull_overwritten"
    })
    .await;
    assert_eq!(undone["restore_backup_id"], oldest_id.as_str());

    // Bad backup ids.
    let (status, _) = client
        .post(
            &format!("/bindings/{mine}/restore"),
            json!({"backup_id": "123"}),
        )
        .await;
    assert_eq!(status, 404);
    let (status, _) = client
        .post(
            &format!("/bindings/{mine}/restore"),
            json!({"backup_id": "../x"}),
        )
        .await;
    assert_eq!(status, 400);
    let (status, _) = client.get("/bindings/0000000000000000/backups").await;
    assert_eq!(status, 404);

    server.shutdown().await.expect("shutdown");
    let _ = std::fs::remove_dir_all(&base);
}

/// beta.4 #8: after a pull of a version with FLint in it, the old project edited and saved
/// (matching neither version) is still reported as saved over the pull; an edit after FLint
/// reported the reopen is not.
#[tokio::test(flavor = "multi_thread")]
async fn edited_old_project_saved_over_a_pull_is_reported() {
    let base = temp_base("edited_over_pull");
    let project = base.join("Song");
    std::fs::create_dir_all(&project).unwrap();
    let flp = project.join("song.flp");
    let mine = "facefacefacefacefacefacefaceface";

    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut config = ServerConfig::new(base.join("daemon"));
    config.port = Some(0);
    config.network = NetworkMode::LocalOnly;
    config.write_info_file = false;
    config.scan_plugins = false;
    config.watch_debounce = Duration::from_millis(200);
    let server = server::start(config).await.expect("start server");
    let client = Client::new(&server);
    let mut events = client.events().await;

    let (_, created) = client.post("/sessions", json!({"name": "Song"})).await;
    let sid = created["session_id"].as_str().unwrap().to_string();
    let bind = |opened: bool| json!({"session_id": sid, "flp_path": flp, "project_opened": opened});
    let song = |bpm_milli: u32| with_flint_state(build_test_flp(bpm_milli, &[]), mine);

    std::fs::write(&flp, song(124_000)).unwrap();
    let (status, _) = client
        .send(
            reqwest::Method::PUT,
            &format!("/bindings/{mine}"),
            bind(false),
        )
        .await;
    assert_eq!(status, 200);
    let v1 = push_and_wait(&client, &sid, &flp, "v1").await;
    std::fs::write(&flp, song(128_000)).unwrap();
    push_and_wait(&client, &sid, &flp, "v2").await;

    // Pull v1; FL Studio still has v2 open, the user edits it and saves.
    pull_working_copy(
        &client,
        &sid,
        json!({"snapshot_id": v1, "binding_id": mine}),
    )
    .await;
    std::fs::write(&flp, song(132_000)).unwrap();
    let undone = wait_event(&mut events, 15, "pull_overwritten", |e| {
        e["type"] == "pull_overwritten"
    })
    .await;
    assert_eq!(undone["binding_id"], mine);
    assert_eq!(undone["snapshot_id"], v1.as_str());

    // "Keep mine", then pull v1 again; this time FLint reports the reopen.
    let (status, kept) = client
        .post(
            &format!("/bindings/{mine}/reload-state"),
            json!({"action": "keep_local"}),
        )
        .await;
    assert_eq!(status, 200, "{kept}");
    pull_working_copy(
        &client,
        &sid,
        json!({"snapshot_id": v1, "binding_id": mine}),
    )
    .await;
    let (_, opened) = client
        .send(
            reqwest::Method::PUT,
            &format!("/bindings/{mine}"),
            bind(true),
        )
        .await;
    assert_eq!(opened["reload_required"], Value::Null, "{opened}");

    // Edited after the reopen: an ordinary save, not an overwrite.
    std::fs::write(&flp, song(136_000)).unwrap();
    wait_event(&mut events, 15, "the save after the reopen", |e| {
        e["type"] == "flp_modified_on_disk" && e["diff_summary"].to_string().contains("136")
    })
    .await;
    // An overwrite would be sent right after the save's status.
    let late = tokio::time::timeout(
        Duration::from_secs(2),
        wait_event(&mut events, 10, "pull_overwritten", |e| {
            e["type"] == "pull_overwritten"
        }),
    )
    .await;
    assert!(late.is_err(), "reported as an overwrite: {late:?}");

    server.shutdown().await.expect("shutdown");
    let _ = std::fs::remove_dir_all(&base);
}

#[tokio::test(flavor = "multi_thread")]
async fn watcher_retries_missing_folders_and_reports_save_as_copies() {
    let base = temp_base("watch_retry");
    let project = base.join("Song");
    std::fs::create_dir_all(&project).unwrap();
    let flp = project.join("song.flp");
    let mine = "beefbeefbeefbeefbeefbeefbeefbeef";
    std::fs::write(&flp, with_flint_state(build_test_flp(124_000, &[]), mine)).unwrap();

    let _ = rustls::crypto::ring::default_provider().install_default();
    let config = || {
        let mut config = ServerConfig::new(base.join("daemon"));
        config.port = Some(0);
        config.network = NetworkMode::LocalOnly;
        config.write_info_file = false;
        config.scan_plugins = false;
        config.watch_debounce = Duration::from_millis(200);
        config.watch_retry = Duration::from_millis(300);
        config
    };
    let server = server::start(config()).await.expect("start server");
    let client = Client::new(&server);
    let mut events = client.events().await;
    let (_, created) = client.post("/sessions", json!({"name": "Song"})).await;
    let sid = created["session_id"].as_str().unwrap().to_string();
    let (status, _) = client
        .send(
            reqwest::Method::PUT,
            &format!("/bindings/{mine}"),
            json!({"session_id": sid, "flp_path": flp}),
        )
        .await;
    assert_eq!(status, 200);
    push_and_wait(&client, &sid, &flp, "v1").await;

    // Save As into the same folder: FLint (with this binding) is saved in the copy.
    let copy = project.join("song v2.flp");
    std::fs::write(&copy, with_flint_state(build_test_flp(126_000, &[]), mine)).unwrap();
    let found = wait_event(&mut events, 15, "project_copy_detected", |e| {
        e["type"] == "project_copy_detected"
    })
    .await;
    assert_eq!(found["binding_id"], mine);
    assert_eq!(found["session_id"], sid.as_str());
    assert_eq!(found["copy_flp"], json!(copy));
    assert_eq!(found["bound_flp"], json!(flp));
    // Reported once per copy, and never for an unrelated project.
    std::fs::write(&copy, with_flint_state(build_test_flp(127_000, &[]), mine)).unwrap();
    std::fs::write(project.join("other.flp"), build_test_flp(90_000, &[])).unwrap();
    expect_no_event(&mut events, 1500, "a second copy report", |e| {
        e["type"] == "project_copy_detected"
    })
    .await;

    // The project folder disappears while the daemon is stopped (a drive not plugged in)...
    server.shutdown().await.expect("shutdown");
    let moved = base.join("Song (away)");
    std::fs::rename(&project, &moved).unwrap();
    let server = server::start(config()).await.expect("restart server");
    let client = Client::new(&server);
    let mut events = client.events().await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    // ...and comes back: it is watched again without restarting or rebinding.
    std::fs::rename(&moved, &project).unwrap();
    wait_event(&mut events, 15, "status once watched again", |e| {
        e["type"] == "flp_modified_on_disk" && e["binding_id"] == mine
    })
    .await;
    std::fs::write(&flp, with_flint_state(build_test_flp(140_000, &[]), mine)).unwrap();
    let saved = wait_event(&mut events, 15, "a save after the folder came back", |e| {
        e["type"] == "flp_modified_on_disk"
            && e["binding_id"] == mine
            && e["diff_summary"].to_string().contains("140")
    })
    .await;
    assert_eq!(saved["session_id"], sid.as_str());

    server.shutdown().await.expect("shutdown");
    let _ = std::fs::remove_dir_all(&base);
}

/// Testing log #8: two pulls without reloading in between, then FL Studio saves the project it
/// still has open (from before the first pull). That is still "saved over a pull", and "Keep
/// mine" goes back to the base from before the first pull.
#[tokio::test(flavor = "multi_thread")]
async fn saving_over_two_pulls_without_reload_is_caught() {
    let base = temp_base("two_pulls");
    let project = base.join("Song");
    std::fs::create_dir_all(project.join("Samples")).unwrap();
    std::fs::write(project.join("Samples").join("Kick.wav"), b"RIFF_KICK").unwrap();
    let flp = project.join("song.flp");
    let kick = r"Samples\Kick.wav";

    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut config = ServerConfig::new(base.join("daemon"));
    config.port = Some(0);
    config.network = NetworkMode::LocalOnly;
    config.write_info_file = false;
    config.scan_plugins = false;
    config.watch_debounce = Duration::from_millis(200);
    let server = server::start(config).await.expect("start server");
    let client = Client::new(&server);
    let mut events = client.events().await;

    let (_, created) = client.post("/sessions", json!({"name": "Song"})).await;
    let sid = created["session_id"].as_str().unwrap().to_string();
    let mine = "d00dfeedd00dfeedd00dfeedd00dfeed";
    std::fs::write(&flp, build_test_flp(120_000, &[kick])).unwrap();
    let (status, _) = client
        .send(
            reqwest::Method::PUT,
            &format!("/bindings/{mine}"),
            json!({"session_id": sid, "flp_path": flp}),
        )
        .await;
    assert_eq!(status, 200);
    let v1 = push_and_wait(&client, &sid, &flp, "v1").await;
    std::fs::write(&flp, build_test_flp(124_000, &[kick])).unwrap();
    let v2 = push_and_wait(&client, &sid, &flp, "v2").await;
    std::fs::write(&flp, build_test_flp(128_000, &[kick])).unwrap();
    let v3 = push_and_wait(&client, &sid, &flp, "v3").await;
    wait_status(&client, mine, 10, "v3 as base", |s| {
        s["base_snapshot_id"] == v3.as_str()
    })
    .await;

    // What FL Studio has open: unpushed work on v3.
    let open_in_fl = build_test_flp(130_000, &[kick]);
    std::fs::write(&flp, &open_in_fl).unwrap();
    wait_event(&mut events, 15, "the unpushed save", |e| {
        e["type"] == "flp_modified_on_disk" && e["diff_summary"].to_string().contains("130")
    })
    .await;

    // Pull v1, do not reload, pull v2: the second backup holds v1, not what FL Studio has open.
    let first = pull_working_copy(
        &client,
        &sid,
        json!({"snapshot_id": v1, "binding_id": mine}),
    )
    .await;
    pull_working_copy(
        &client,
        &sid,
        json!({"snapshot_id": v2, "binding_id": mine}),
    )
    .await;
    let (_, pending) = client.get(&format!("/bindings/{mine}")).await;
    assert_eq!(
        pending["reload_required"]["snapshot_id"],
        v2.as_str(),
        "{pending}"
    );
    assert_eq!(
        pending["reload_required"]["open_backup_id"],
        first.backup_id.as_deref().unwrap(),
        "{pending}"
    );

    std::fs::write(&flp, &open_in_fl).unwrap();
    let undone = wait_event(&mut events, 15, "pull_overwritten", |e| {
        e["type"] == "pull_overwritten"
    })
    .await;
    assert_eq!(undone["binding_id"], mine);
    assert_eq!(undone["snapshot_id"], v2.as_str());

    let (status, kept) = client
        .post(
            &format!("/bindings/{mine}/reload-state"),
            json!({"action": "keep_local"}),
        )
        .await;
    assert_eq!(status, 200, "{kept}");
    assert_eq!(kept["reload_required"], Value::Null);
    assert_eq!(kept["base_snapshot_id"], v3.as_str(), "{kept}");

    server.shutdown().await.expect("shutdown");
    let _ = std::fs::remove_dir_all(&base);
}

/// Testing log #4 (macOS): two copies of one project, one pulled by FLint and one in the
/// user's own folder, both bound. The FLint open in FL Studio follows the pulled copy while
/// the user saves the other one: saves of it say so, once, and saves of the followed copy
/// itself never do.
#[tokio::test(flavor = "multi_thread")]
async fn saving_another_copy_of_the_project_is_reported() {
    let base = temp_base("two_copies");
    let pulled_dir = base.join("FLint").join("techno some");
    let own_dir = base.join("Projects").join("flint_test");
    std::fs::create_dir_all(&pulled_dir).unwrap();
    std::fs::create_dir_all(&own_dir).unwrap();
    let pulled = pulled_dir.join("first melodic techno.flp");
    let own = own_dir.join("first melodic techno.flp");
    let open_flint = "abcdabcdabcdabcdabcdabcdabcdabcd";
    let other_flint = "12341234123412341234123412341234";
    std::fs::write(
        &pulled,
        with_flint_state(build_test_flp(124_000, &[]), open_flint),
    )
    .unwrap();
    std::fs::write(
        &own,
        with_flint_state(build_test_flp(124_000, &[]), other_flint),
    )
    .unwrap();

    let _ = rustls::crypto::ring::default_provider().install_default();
    let mut config = ServerConfig::new(base.join("daemon"));
    config.port = Some(0);
    config.network = NetworkMode::LocalOnly;
    config.write_info_file = false;
    config.scan_plugins = false;
    config.watch_debounce = Duration::from_millis(200);
    let server = server::start(config).await.expect("start server");
    let client = Client::new(&server);
    let mut events = client.events().await;
    let (_, created) = client
        .post("/sessions", json!({"name": "techno some"}))
        .await;
    let sid = created["session_id"].as_str().unwrap().to_string();
    for (id, flp) in [(open_flint, &pulled), (other_flint, &own)] {
        let (status, _) = client
            .send(
                reqwest::Method::PUT,
                &format!("/bindings/{id}"),
                json!({"session_id": sid, "flp_path": flp}),
            )
            .await;
        assert_eq!(status, 200);
    }
    push_and_wait(&client, &sid, &pulled, "v1").await;

    // Saving the followed copy is an ordinary save.
    std::fs::write(
        &pulled,
        with_flint_state(build_test_flp(126_000, &[]), open_flint),
    )
    .unwrap();
    wait_event(&mut events, 15, "the ordinary save", |e| {
        e["type"] == "flp_modified_on_disk" && e["diff_summary"].to_string().contains("126")
    })
    .await;
    expect_no_event(
        &mut events,
        1000,
        "a copy report for the followed file",
        |e| e["type"] == "project_copy_detected",
    )
    .await;

    // FL Studio has the user's own copy open, with the FLint that follows the pulled copy.
    tokio::time::sleep(Duration::from_millis(50)).await;
    std::fs::write(
        &own,
        with_flint_state(build_test_flp(130_000, &[]), open_flint),
    )
    .unwrap();
    let found = wait_event(&mut events, 15, "project_copy_detected", |e| {
        e["type"] == "project_copy_detected"
    })
    .await;
    assert_eq!(found["binding_id"], open_flint);
    assert_eq!(found["session_id"], sid.as_str());
    assert_eq!(found["bound_flp"], json!(pulled));
    assert_eq!(found["copy_flp"], json!(own));

    // Once per copy.
    std::fs::write(
        &own,
        with_flint_state(build_test_flp(132_000, &[]), open_flint),
    )
    .unwrap();
    expect_no_event(&mut events, 1500, "a second copy report", |e| {
        e["type"] == "project_copy_detected"
    })
    .await;

    server.shutdown().await.expect("shutdown");
    let _ = std::fs::remove_dir_all(&base);
}
