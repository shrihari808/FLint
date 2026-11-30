//! The localhost HTTP + WebSocket server (`flint-daemon serve`) that `FLint.vst3` talks to.
//!
//! One long-lived [`SyncNode`] serves every request. Short operations answer directly; push,
//! pull, sync and join run as background jobs and report through `GET /jobs/{id}` and the
//! `/events` WebSocket. The contract (paths, bodies, events) is in [`flint_core::api`] and
//! `ARCHITECTURE.md` §5.4.
//!
//! Security: the server binds 127.0.0.1 only, requires the random token from `daemon.json` in
//! the `X-FLint-Token` header, and rejects requests that carry a browser `Origin` header or a
//! `Host` other than this loopback port (DNS-rebinding protection), so web pages can't use it.

use crate::profile::{load_profile, resolve_author, save_profile};
use crate::{local_peer_env, unix_now};
use anyhow::Context;
use axum::{
    extract::{
        rejection::JsonRejection,
        ws::{Message, WebSocket, WebSocketUpgrade},
        FromRequest, Path, Query, Request, State,
    },
    http::{header, HeaderMap, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use flint_core::api::{
    ApiError, BlobPathResponse, CommentRequest, CrateRequest, CreateSessionRequest, DaemonInfo,
    ErrorCode, HealthResponse, JobAccepted, JobInfo, JobKind, JobOutput, JobStatus, JoinResult,
    JoinSessionRequest, JoinSessionResponse, PeerState, ProfileResponse, ProfileUpdate,
    PruneRequest, PullRequest, PushRequest, SessionCreated, SessionState, SessionSummary,
    ShareRequest, ShareResponse, SyncRequest, API_VERSION, DAEMON_INFO_FILE, DEFAULT_PORT,
    TOKEN_HEADER,
};
use flint_core::{Comment, CrateItem, DaemonEvent};
use flint_sync::{
    NetworkMode, NodeOptions, PrefetchScope, PullOptions, PushOptions, SessionEvent,
    ShareOptions, SyncError, SyncNode,
};
use futures_lite::StreamExt;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::collections::{HashMap, HashSet, VecDeque};
use std::future::Future;
use std::net::SocketAddr;
use std::path::{Path as FsPath, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use tokio::sync::{broadcast, watch};
use tokio::task::JoinHandle;

/// Finished jobs kept for `GET /jobs` before the oldest are forgotten.
const MAX_FINISHED_JOBS: usize = 200;
/// Default seconds to wait for peers in pull / sync / join jobs.
const DEFAULT_WAIT_SECS: u64 = 30;

// -----------------------------------------------------------------------------
// Configuration and lifecycle
// -----------------------------------------------------------------------------

/// How to start the server.
#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub data_dir: PathBuf,
    /// `None`: try [`DEFAULT_PORT`], fall back to a free port. `Some(0)`: any free port.
    /// `Some(p)`: exactly `p` (fail if taken).
    pub port: Option<u16>,
    pub network: NetworkMode,
    /// Write `daemon.json` so clients can find the port and token. Tests turn this off.
    pub write_info_file: bool,
    /// Scan installed plugins at startup and publish them to collaborators.
    pub scan_plugins: bool,
    /// Download the newest version's files as soon as a collaborator pushes it.
    pub auto_prefetch: bool,
}

impl ServerConfig {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        Self {
            data_dir: data_dir.into(),
            port: None,
            network: NetworkMode::Internet,
            write_info_file: true,
            scan_plugins: true,
            auto_prefetch: true,
        }
    }
}

/// A started server. Call [`RunningServer::wait`] or [`RunningServer::shutdown`].
pub struct RunningServer {
    pub addr: SocketAddr,
    pub token: String,
    state: Arc<AppState>,
    serve: JoinHandle<std::io::Result<()>>,
}

impl RunningServer {
    /// The daemon's P2P node (tests use it to introduce local-only nodes to each other).
    pub fn node(&self) -> &SyncNode {
        &self.state.node
    }

    /// Ask the server to stop (same as `POST /shutdown`).
    pub fn request_shutdown(&self) {
        let _ = self.state.shutdown.send(true);
    }

    /// Resolves once the server has been asked to stop, by either route.
    pub async fn stopped(&self) {
        let mut rx = self.state.shutdown.subscribe();
        let _ = rx.wait_for(|stop| *stop).await;
    }

    /// Wait until the server stops (after `POST /shutdown`, or [`Self::request_shutdown`]),
    /// then shut down the P2P node and remove `daemon.json`.
    pub async fn wait(self) -> anyhow::Result<()> {
        let served = self.serve.await;
        for task in self.state.tasks.lock().unwrap().drain(..) {
            task.abort();
        }
        self.state.node.shutdown().await?;
        if self.state.wrote_info_file {
            remove_info_file(&self.state.data_dir, &self.token);
        }
        served
            .context("server task panicked")?
            .context("HTTP server failed")?;
        Ok(())
    }

    /// Stop the server and wait for it.
    pub async fn shutdown(self) -> anyhow::Result<()> {
        self.request_shutdown();
        self.wait().await
    }
}

/// Start the P2P node and the HTTP server.
pub async fn start(config: ServerConfig) -> anyhow::Result<RunningServer> {
    std::fs::create_dir_all(&config.data_dir)?;
    if config.write_info_file {
        if let Some(info) = running_daemon(&config.data_dir).await {
            anyhow::bail!(
                "flint-daemon is already running (pid {}, port {}). Stop it first with POST /shutdown.",
                info.pid,
                info.port
            );
        }
    }

    let listener = bind_listener(config.port).await?;
    let addr = listener.local_addr()?;

    let node = SyncNode::start_with_options(
        &config.data_dir,
        NodeOptions {
            network: config.network,
            ..Default::default()
        },
    )
    .await
    .context("failed to start the P2P node")?;

    let installed_plugins = if config.scan_plugins {
        tokio::task::spawn_blocking(flint_vst_scan::scan_installed_plugins)
            .await
            .unwrap_or_default()
    } else {
        Vec::new()
    };

    let token = random_token()?;
    let (events, _) = broadcast::channel(256);
    let (shutdown, _) = watch::channel(false);
    let state = Arc::new(AppState {
        node,
        data_dir: config.data_dir.clone(),
        token: token.clone(),
        port: addr.port(),
        started: Instant::now(),
        installed_plugins,
        auto_prefetch: config.auto_prefetch,
        wrote_info_file: config.write_info_file,
        events,
        shutdown,
        jobs: Mutex::new(Jobs::default()),
        watched: Mutex::new(HashSet::new()),
        presence: Mutex::new(HashMap::new()),
        tasks: Mutex::new(Vec::new()),
    });

    // Reconnect every session joined in an earlier run.
    match state.node.list_sessions().await {
        Ok(sessions) => {
            for s in sessions {
                watch_session(&state, &s.session_id).await;
                let st = state.clone();
                spawn_task(&state, async move {
                    st.publish_env(&s.session_id).await;
                    if let Err(err) = st.node.resume_sync(&s.session_id).await {
                        tracing::warn!("could not resume sync for {}: {err}", s.session_id);
                    }
                });
            }
        }
        Err(err) => tracing::warn!("could not list sessions: {err}"),
    }

    if config.write_info_file {
        let info = DaemonInfo {
            port: addr.port(),
            token: token.clone(),
            pid: std::process::id(),
            api_version: API_VERSION,
            daemon_version: env!("CARGO_PKG_VERSION").to_string(),
            started_at: unix_now(),
        };
        // Holds the API token: readable by this user only (0600 on macOS / Linux).
        flint_sync::write_private_file(
            &config.data_dir.join(DAEMON_INFO_FILE),
            &serde_json::to_vec_pretty(&info)?,
        )
        .context("failed to write daemon.json")?;
    }

    let app = router(state.clone());
    let mut shutdown_rx = state.shutdown.subscribe();
    let serve = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(async move {
                let _ = shutdown_rx.wait_for(|stop| *stop).await;
            })
            .await
    });

    tracing::info!("flint-daemon API listening on http://{addr}");
    Ok(RunningServer {
        addr,
        token,
        state,
        serve,
    })
}

async fn bind_listener(port: Option<u16>) -> anyhow::Result<TcpListener> {
    match port {
        Some(p) => TcpListener::bind(("127.0.0.1", p))
            .await
            .with_context(|| format!("failed to bind 127.0.0.1:{p}")),
        None => match TcpListener::bind(("127.0.0.1", DEFAULT_PORT)).await {
            Ok(l) => Ok(l),
            Err(err) => {
                tracing::info!("port {DEFAULT_PORT} unavailable ({err}); using a free port");
                TcpListener::bind(("127.0.0.1", 0))
                    .await
                    .context("failed to bind a loopback port")
            }
        },
    }
}

/// `daemon.json` of a daemon that is still accepting connections, if any.
async fn running_daemon(data_dir: &FsPath) -> Option<DaemonInfo> {
    let raw = std::fs::read(data_dir.join(DAEMON_INFO_FILE)).ok()?;
    let info: DaemonInfo = serde_json::from_slice(&raw).ok()?;
    let connect = tokio::net::TcpStream::connect(("127.0.0.1", info.port));
    match tokio::time::timeout(Duration::from_millis(500), connect).await {
        Ok(Ok(_)) => Some(info),
        _ => None,
    }
}

fn remove_info_file(data_dir: &FsPath, token: &str) {
    let path = data_dir.join(DAEMON_INFO_FILE);
    // Only remove our own file, never one a newer daemon wrote.
    let ours = std::fs::read(&path)
        .ok()
        .and_then(|raw| serde_json::from_slice::<DaemonInfo>(&raw).ok())
        .is_some_and(|info| info.token == token);
    if ours {
        let _ = std::fs::remove_file(path);
    }
}

fn random_token() -> anyhow::Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| anyhow::anyhow!("no OS randomness: {e}"))?;
    Ok(hex::encode(bytes))
}

// -----------------------------------------------------------------------------
// Shared state
// -----------------------------------------------------------------------------

struct AppState {
    node: SyncNode,
    data_dir: PathBuf,
    token: String,
    port: u16,
    started: Instant,
    installed_plugins: Vec<String>,
    auto_prefetch: bool,
    wrote_info_file: bool,
    events: broadcast::Sender<DaemonEvent>,
    shutdown: watch::Sender<bool>,
    jobs: Mutex<Jobs>,
    /// Sessions with a running event watcher.
    watched: Mutex<HashSet<String>>,
    /// session_id -> endpoint IDs currently connected for that session.
    presence: Mutex<HashMap<String, HashSet<String>>>,
    /// Background tasks aborted at shutdown.
    tasks: Mutex<Vec<JoinHandle<()>>>,
}

impl AppState {
    fn emit(&self, event: DaemonEvent) {
        // No subscribers is fine.
        let _ = self.events.send(event);
    }

    fn author(&self) -> String {
        resolve_author(&self.data_dir, None)
    }

    /// Publish this machine's display name and installed plugins into a session.
    async fn publish_env(&self, session_id: &str) {
        let env = local_peer_env(
            self.node.node_id(),
            &self.author(),
            self.installed_plugins.clone(),
        );
        if let Err(err) = self.node.publish_peer_env(session_id, &env).await {
            tracing::warn!("could not publish environment to {session_id}: {err}");
        }
    }

    async fn display_name_of(&self, session_id: &str, node_id: &str) -> String {
        self.node
            .list_peer_envs(session_id)
            .await
            .ok()
            .and_then(|envs| envs.into_iter().find(|e| e.node_id == node_id))
            .map(|e| e.display_name)
            .unwrap_or_else(|| format!("Peer {}", &node_id[..8.min(node_id.len())]))
    }
}

fn spawn_task(state: &Arc<AppState>, fut: impl Future<Output = ()> + Send + 'static) {
    let handle = tokio::spawn(fut);
    let mut tasks = state.tasks.lock().unwrap();
    tasks.retain(|t| !t.is_finished());
    tasks.push(handle);
}

// -----------------------------------------------------------------------------
// Jobs
// -----------------------------------------------------------------------------

#[derive(Default)]
struct Jobs {
    by_id: HashMap<String, JobInfo>,
    /// Insertion order, used to forget the oldest finished jobs.
    order: VecDeque<String>,
}

fn spawn_job<F>(state: &Arc<AppState>, kind: JobKind, session_id: &str, work: F) -> String
where
    F: Future<Output = Result<JobOutput, ApiErr>> + Send + 'static,
{
    let job_id = ulid::Ulid::new().to_string();
    let job = JobInfo {
        job_id: job_id.clone(),
        kind,
        session_id: session_id.to_string(),
        status: JobStatus::Running,
        started_at: unix_now(),
        finished_at: None,
        output: None,
        error: None,
    };
    {
        let mut jobs = state.jobs.lock().unwrap();
        jobs.by_id.insert(job_id.clone(), job.clone());
        jobs.order.push_back(job_id.clone());
        forget_old_jobs(&mut jobs);
    }
    state.emit(DaemonEvent::JobUpdated { job });

    let st = state.clone();
    let id = job_id.clone();
    spawn_task(state, async move {
        let result = work.await;
        let finished = {
            let mut jobs = st.jobs.lock().unwrap();
            let Some(job) = jobs.by_id.get_mut(&id) else {
                return;
            };
            job.finished_at = Some(unix_now());
            match result {
                Ok(output) => {
                    job.status = JobStatus::Succeeded;
                    job.output = Some(output);
                }
                Err(err) => {
                    job.status = JobStatus::Failed;
                    job.error = Some(err.body);
                }
            }
            job.clone()
        };
        st.emit(DaemonEvent::JobUpdated { job: finished });
    });
    job_id
}

fn forget_old_jobs(jobs: &mut Jobs) {
    let finished = jobs
        .by_id
        .values()
        .filter(|j| j.status != JobStatus::Running)
        .count();
    let mut excess = finished.saturating_sub(MAX_FINISHED_JOBS);
    let mut keep = VecDeque::with_capacity(jobs.order.len());
    for id in jobs.order.drain(..) {
        let running = jobs
            .by_id
            .get(&id)
            .is_some_and(|j| j.status == JobStatus::Running);
        if excess > 0 && !running {
            jobs.by_id.remove(&id);
            excess -= 1;
        } else {
            keep.push_back(id);
        }
    }
    jobs.order = keep;
}

// -----------------------------------------------------------------------------
// Session watchers: P2P changes -> WebSocket events
// -----------------------------------------------------------------------------

/// Start forwarding a session's live changes to WebSocket clients (once per session).
async fn watch_session(state: &Arc<AppState>, session_id: &str) {
    if !state.watched.lock().unwrap().insert(session_id.to_string()) {
        return;
    }
    // Subscribe before returning, so nothing written after this call is missed.
    let mut events = match state.node.session_events(session_id).await {
        Ok(events) => events,
        Err(err) => {
            tracing::warn!("cannot watch session {session_id}: {err}");
            state.watched.lock().unwrap().remove(session_id);
            return;
        }
    };
    let st = state.clone();
    let sid = session_id.to_string();
    spawn_task(state, async move {
        // Remote records whose content is still downloading: content hash -> key.
        let mut pending: HashMap<String, String> = HashMap::new();
        while let Some(event) = events.next().await {
            match event {
                SessionEvent::EntryInserted {
                    key,
                    content_hash,
                    remote,
                    content_ready,
                } => {
                    if content_ready {
                        on_entry(&st, &sid, &key, remote);
                    } else {
                        pending.insert(content_hash, key);
                    }
                }
                SessionEvent::ContentReady { content_hash } => {
                    if let Some(key) = pending.remove(&content_hash) {
                        on_entry(&st, &sid, &key, true);
                    }
                }
                SessionEvent::NeighborUp(node_id) => {
                    st.presence
                        .lock()
                        .unwrap()
                        .entry(sid.clone())
                        .or_default()
                        .insert(node_id.clone());
                    let display_name = st.display_name_of(&sid, &node_id).await;
                    st.emit(DaemonEvent::PeerPresence {
                        session_id: sid.clone(),
                        node_id,
                        display_name,
                        online: true,
                    });
                }
                SessionEvent::NeighborDown(node_id) => {
                    if let Some(set) = st.presence.lock().unwrap().get_mut(&sid) {
                        set.remove(&node_id);
                    }
                    let display_name = st.display_name_of(&sid, &node_id).await;
                    st.emit(DaemonEvent::PeerPresence {
                        session_id: sid.clone(),
                        node_id,
                        display_name,
                        online: false,
                    });
                }
                SessionEvent::SyncFinished => {}
            }
        }
        st.watched.lock().unwrap().remove(&sid);
    });
}

/// Turn a readable session record into an event.
fn on_entry(state: &Arc<AppState>, session_id: &str, key: &str, remote: bool) {
    let sid = session_id.to_string();
    if let Some(rest) = key.strip_prefix("snapshots/") {
        // Key: snapshots/<snapshot_id>_<author_short>
        let snapshot_id = rest.split('_').next().unwrap_or(rest).to_string();
        state.emit(DaemonEvent::SnapshotReceived {
            session_id: sid.clone(),
            snapshot_id,
            remote,
        });
        if remote && state.auto_prefetch {
            // Fetch the new version's files while its author is online, so a later pull is
            // instant and works even after they go offline.
            let st = state.clone();
            spawn_task(state, async move {
                let wait = Duration::from_secs(60);
                if let Err(err) = st.node.prefetch(&sid, PrefetchScope::Latest, wait).await {
                    tracing::info!("auto-prefetch for {sid} incomplete: {err}");
                }
            });
        }
    } else if let Some(rest) = key.strip_prefix("comments/") {
        // Key: comments/<snapshot_id>/<comment_id>
        if let Some(comment_id) = rest.rsplit('/').next() {
            state.emit(DaemonEvent::CommentAdded {
                session_id: sid,
                comment_id: comment_id.to_string(),
            });
        }
    } else if let Some(item_id) = key.strip_prefix("crate/") {
        state.emit(DaemonEvent::CrateItemAdded {
            session_id: sid,
            item_id: item_id.to_string(),
        });
    } else if key == "meta/session" && remote {
        // The session's name just arrived.
        state.emit(DaemonEvent::SessionsChanged);
    }
}

// -----------------------------------------------------------------------------
// Errors and extractors
// -----------------------------------------------------------------------------

/// An error response: HTTP status + [`ApiError`] body.
#[derive(Debug)]
pub struct ApiErr {
    status: StatusCode,
    body: ApiError,
}

impl ApiErr {
    fn new(status: StatusCode, code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            status,
            body: ApiError {
                code,
                message: message.into(),
            },
        }
    }

    fn bad_request(message: impl Into<String>) -> Self {
        Self::new(StatusCode::BAD_REQUEST, ErrorCode::BadRequest, message)
    }

    fn not_found(message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, ErrorCode::NotFound, message)
    }
}

impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        (self.status, Json(self.body)).into_response()
    }
}

impl From<SyncError> for ApiErr {
    fn from(err: SyncError) -> Self {
        let message = err.to_string();
        let (status, code) = match &err {
            SyncError::SessionNotFound(_) | SyncError::InvalidSessionId(..) => {
                (StatusCode::NOT_FOUND, ErrorCode::SessionNotFound)
            }
            SyncError::SnapshotNotFound(_) => (StatusCode::NOT_FOUND, ErrorCode::SnapshotNotFound),
            SyncError::InvalidTicket(_) => (StatusCode::BAD_REQUEST, ErrorCode::InvalidTicket),
            SyncError::InvalidHash(..) => (StatusCode::BAD_REQUEST, ErrorCode::BadRequest),
            SyncError::BlobUnavailable(_) | SyncError::BlobsUnavailable(_) => {
                (StatusCode::SERVICE_UNAVAILABLE, ErrorCode::BlobsUnavailable)
            }
            SyncError::Flp(_) => (StatusCode::UNPROCESSABLE_ENTITY, ErrorCode::ParseError),
            SyncError::Io(io) if io.kind() == std::io::ErrorKind::NotFound => {
                (StatusCode::BAD_REQUEST, ErrorCode::BadRequest)
            }
            _ => (StatusCode::INTERNAL_SERVER_ERROR, ErrorCode::Internal),
        };
        Self::new(status, code, message)
    }
}

impl From<anyhow::Error> for ApiErr {
    fn from(err: anyhow::Error) -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorCode::Internal,
            format!("{err:#}"),
        )
    }
}

type ApiResult<T> = Result<Json<T>, ApiErr>;

/// `Json<T>` whose rejections use the API's error format.
struct ApiJson<T>(T);

impl<S, T> FromRequest<S> for ApiJson<T>
where
    T: DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiErr;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(rejection) => Err(json_rejection(rejection)),
        }
    }
}

fn json_rejection(rejection: JsonRejection) -> ApiErr {
    ApiErr::bad_request(rejection.body_text())
}

/// A JSON body that may be left out entirely, or be `null` (then `T::default()`), for
/// endpoints whose fields are all optional.
struct OptionalJson<T>(T);

impl<S, T> FromRequest<S> for OptionalJson<T>
where
    T: DeserializeOwned + Default,
    S: Send + Sync,
{
    type Rejection = ApiErr;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let bytes = axum::body::Bytes::from_request(req, state)
            .await
            .map_err(|e| ApiErr::bad_request(e.body_text()))?;
        if bytes.iter().all(u8::is_ascii_whitespace) {
            return Ok(Self(T::default()));
        }
        serde_json::from_slice::<Option<T>>(&bytes)
            .map(|v| Self(v.unwrap_or_default()))
            .map_err(|e| ApiErr::bad_request(format!("invalid JSON body: {e}")))
    }
}

// -----------------------------------------------------------------------------
// Router and security middleware
// -----------------------------------------------------------------------------

fn router(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/profile", get(get_profile).put(put_profile))
        .route("/sessions", get(list_sessions).post(create_session))
        .route("/sessions/join", post(join_session))
        .route("/sessions/{id}/state", get(session_state))
        .route("/sessions/{id}/push", post(push))
        .route("/sessions/{id}/pull", post(pull))
        .route("/sessions/{id}/sync", post(sync))
        .route("/sessions/{id}/prune", post(prune))
        .route("/sessions/{id}/share", post(share))
        .route("/sessions/{id}/rotate", post(rotate))
        .route("/sessions/{id}/comments", post(comment))
        .route("/sessions/{id}/crate", post(add_crate))
        .route("/sessions/{id}/blobs/{hash}/path", get(blob_path))
        .route("/jobs", get(list_jobs))
        .route("/jobs/{id}", get(get_job))
        .route("/events", get(events))
        .route("/shutdown", post(shutdown))
        .fallback(|| async { ApiErr::not_found("no such endpoint") })
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state)
}

/// Reject web pages (Origin / foreign Host) and requests without the token.
async fn guard(State(state): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    let headers = req.headers();
    if headers.contains_key(header::ORIGIN) {
        return ApiErr::new(
            StatusCode::FORBIDDEN,
            ErrorCode::Forbidden,
            "requests from web pages are not allowed",
        )
        .into_response();
    }
    if let Some(host) = headers.get(header::HOST).and_then(|h| h.to_str().ok()) {
        if !is_loopback_host(host, state.port) {
            return ApiErr::new(
                StatusCode::FORBIDDEN,
                ErrorCode::Forbidden,
                format!("unexpected Host header '{host}'"),
            )
            .into_response();
        }
    }
    if !has_valid_token(headers, &state.token) {
        return ApiErr::new(
            StatusCode::UNAUTHORIZED,
            ErrorCode::Unauthorized,
            format!("missing or wrong {TOKEN_HEADER} header (the token is in daemon.json)"),
        )
        .into_response();
    }
    next.run(req).await
}

fn is_loopback_host(host: &str, port: u16) -> bool {
    let host = host.to_ascii_lowercase();
    ["127.0.0.1", "localhost", "[::1]"]
        .iter()
        .any(|name| host == format!("{name}:{port}"))
}

fn has_valid_token(headers: &HeaderMap, expected: &str) -> bool {
    let Some(given) = headers.get(TOKEN_HEADER).map(|v| v.as_bytes()) else {
        return false;
    };
    let expected = expected.as_bytes();
    // Constant-time comparison.
    given.len() == expected.len()
        && given
            .iter()
            .zip(expected)
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0
}

// -----------------------------------------------------------------------------
// Handlers: daemon and profile
// -----------------------------------------------------------------------------

async fn health(State(state): State<Arc<AppState>>) -> Json<HealthResponse> {
    Json(HealthResponse {
        daemon_version: env!("CARGO_PKG_VERSION").to_string(),
        api_version: API_VERSION,
        node_id: state.node.node_id(),
        uptime_secs: state.started.elapsed().as_secs(),
    })
}

async fn shutdown(State(state): State<Arc<AppState>>) -> StatusCode {
    let _ = state.shutdown.send(true);
    StatusCode::ACCEPTED
}

async fn get_profile(State(state): State<Arc<AppState>>) -> Json<ProfileResponse> {
    Json(ProfileResponse {
        display_name: state.author(),
        saved: load_profile(&state.data_dir).is_some(),
    })
}

async fn put_profile(
    State(state): State<Arc<AppState>>,
    ApiJson(update): ApiJson<ProfileUpdate>,
) -> ApiResult<ProfileResponse> {
    let name = save_profile(&state.data_dir, &update.display_name)
        .map_err(|e| ApiErr::bad_request(e.to_string()))?;
    // Collaborators see the new name on this machine's environment record.
    let st = state.clone();
    spawn_task(&state, async move {
        if let Ok(sessions) = st.node.list_sessions().await {
            for s in sessions.iter().filter(|s| s.writable) {
                st.publish_env(&s.session_id).await;
            }
        }
    });
    Ok(Json(ProfileResponse {
        display_name: name,
        saved: true,
    }))
}

// -----------------------------------------------------------------------------
// Handlers: sessions
// -----------------------------------------------------------------------------

async fn list_sessions(State(state): State<Arc<AppState>>) -> ApiResult<Vec<SessionSummary>> {
    let mut out = Vec::new();
    for s in state.node.list_sessions().await? {
        let meta = state.node.get_session_meta(&s.session_id).await.ok().flatten();
        out.push(SessionSummary {
            session_id: s.session_id,
            meta,
            writable: s.writable,
        });
    }
    Ok(Json(out))
}

async fn create_session(
    State(state): State<Arc<AppState>>,
    ApiJson(req): ApiJson<CreateSessionRequest>,
) -> ApiResult<SessionCreated> {
    let name = req.name.trim();
    if name.is_empty() {
        return Err(ApiErr::bad_request("session name cannot be empty"));
    }
    let created = state.node.create_session(name, &state.author()).await?;
    state.publish_env(&created.session_id).await;
    watch_session(&state, &created.session_id).await;
    state.emit(DaemonEvent::SessionsChanged);
    Ok(Json(created))
}

async fn join_session(
    State(state): State<Arc<AppState>>,
    ApiJson(req): ApiJson<JoinSessionRequest>,
) -> ApiResult<JoinSessionResponse> {
    let session_id = state.node.join_session(&req.ticket).await?;
    watch_session(&state, &session_id).await;
    state.publish_env(&session_id).await;
    state.emit(DaemonEvent::SessionsChanged);

    let st = state.clone();
    let sid = session_id.clone();
    let job_id = spawn_job(&state, JobKind::Join, &session_id, async move {
        let wait = Duration::from_secs(DEFAULT_WAIT_SECS);
        st.node.wait_for_sync_ready(&sid, wait).await?;
        let prefetch = st.node.prefetch(&sid, PrefetchScope::Latest, wait).await?;
        let snapshots_synced = st.node.list_snapshots(&sid).await?.len();
        st.emit(DaemonEvent::SessionsChanged);
        Ok(JobOutput::Join(JoinResult {
            snapshots_synced,
            prefetch,
        }))
    });
    Ok(Json(JoinSessionResponse { session_id, job_id }))
}

async fn session_state(
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
) -> ApiResult<SessionState> {
    let node = &state.node;
    let meta = node.get_session_meta(&session_id).await?;
    let writable = node
        .list_sessions()
        .await?
        .into_iter()
        .find(|s| s.session_id == session_id)
        .is_some_and(|s| s.writable);
    let snapshots = node.list_snapshots(&session_id).await?;
    let comments = node.list_comments(&session_id, None).await?;
    let crate_items = node.list_crate_items(&session_id).await?;
    let envs = node.list_peer_envs(&session_id).await?;

    let me = node.node_id();
    let online: HashSet<String> = state
        .presence
        .lock()
        .unwrap()
        .get(&session_id)
        .cloned()
        .unwrap_or_default();
    let mut peers: Vec<PeerState> = envs
        .iter()
        .map(|env| PeerState {
            node_id: env.node_id.clone(),
            display_name: env.display_name.clone(),
            fl_version: env.fl_version.clone(),
            installed_plugin_count: env.installed_plugins.len(),
            online: env.node_id == me || online.contains(&env.node_id),
            is_self: env.node_id == me,
            updated_at: env.updated_at,
        })
        .collect();
    if !peers.iter().any(|p| p.is_self) {
        peers.push(PeerState {
            node_id: me.clone(),
            display_name: state.author(),
            fl_version: None,
            installed_plugin_count: state.installed_plugins.len(),
            online: true,
            is_self: true,
            updated_at: unix_now(),
        });
    }

    let compatibility = match snapshots.last() {
        Some(latest) => envs
            .iter()
            .filter(|env| env.node_id != me)
            .map(|env| flint_vst_scan::check_compatibility(&latest.manifest, env))
            .collect(),
        None => Vec::new(),
    };

    Ok(Json(SessionState {
        session: SessionSummary {
            session_id,
            meta,
            writable,
        },
        peers,
        snapshots,
        comments,
        crate_items,
        compatibility,
    }))
}

/// 404 now (instead of a failed job later) when the session is unknown.
async fn ensure_session(state: &AppState, session_id: &str) -> Result<(), ApiErr> {
    state.node.get_session_meta(session_id).await?;
    Ok(())
}

fn require_absolute_file(path: &FsPath, what: &str) -> Result<(), ApiErr> {
    if !path.is_absolute() {
        return Err(ApiErr::bad_request(format!(
            "{what} must be an absolute path: {}",
            path.display()
        )));
    }
    if !path.is_file() {
        return Err(ApiErr::bad_request(format!(
            "{what} not found: {}",
            path.display()
        )));
    }
    Ok(())
}

async fn push(
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
    ApiJson(req): ApiJson<PushRequest>,
) -> ApiResult<JobAccepted> {
    ensure_session(&state, &session_id).await?;
    require_absolute_file(&req.flp_path, "flp_path")?;
    if let Some(preview) = &req.preview_audio_path {
        require_absolute_file(preview, "preview_audio_path")?;
    }
    let st = state.clone();
    let sid = session_id.clone();
    let job_id = spawn_job(&state, JobKind::Push, &session_id, async move {
        let options = PushOptions {
            note: req.note,
            author_display_name: st.author(),
            parent: req.parent,
            preview_audio_path: req.preview_audio_path,
            preview_peaks: req.preview_peaks,
        };
        let result = st.node.push_project(&sid, &req.flp_path, options).await?;
        Ok(JobOutput::Push(result))
    });
    Ok(Json(JobAccepted { job_id }))
}

async fn pull(
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
    ApiJson(req): ApiJson<PullRequest>,
) -> ApiResult<JobAccepted> {
    ensure_session(&state, &session_id).await?;
    let out_dir = match req.out_dir {
        Some(dir) if !dir.is_absolute() => {
            return Err(ApiErr::bad_request(format!(
                "out_dir must be an absolute path: {}",
                dir.display()
            )))
        }
        Some(dir) => dir,
        None => default_pull_dir(&state, &session_id).await,
    };
    let st = state.clone();
    let sid = session_id.clone();
    let job_id = spawn_job(&state, JobKind::Pull, &session_id, async move {
        let options = PullOptions {
            snapshot_id: req.snapshot_id,
            wait: Duration::from_secs(req.wait_secs.unwrap_or(DEFAULT_WAIT_SECS)),
            rewrite_sample_paths: req.rewrite_sample_paths,
        };
        let result = st.node.pull_snapshot(&sid, &out_dir, options).await?;
        Ok(JobOutput::Pull(result))
    });
    Ok(Json(JobAccepted { job_id }))
}

/// `Documents/FLint/<session name>` (or the data dir when there is no Documents folder).
async fn default_pull_dir(state: &AppState, session_id: &str) -> PathBuf {
    let base = directories::UserDirs::new()
        .and_then(|u| u.document_dir().map(|d| d.join("FLint")))
        .unwrap_or_else(|| state.data_dir.join("pulls"));
    let name = state
        .node
        .get_session_meta(session_id)
        .await
        .ok()
        .flatten()
        .map(|m| sanitize_folder_name(&m.name))
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| session_id[..12.min(session_id.len())].to_string());
    base.join(name)
}

fn sanitize_folder_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .collect();
    cleaned.trim().trim_matches('.').to_string()
}

async fn sync(
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
    OptionalJson(req): OptionalJson<SyncRequest>,
) -> ApiResult<JobAccepted> {
    ensure_session(&state, &session_id).await?;
    let st = state.clone();
    let sid = session_id.clone();
    let job_id = spawn_job(&state, JobKind::Sync, &session_id, async move {
        let wait = Duration::from_secs(req.wait_secs.unwrap_or(DEFAULT_WAIT_SECS));
        st.node.resume_sync(&sid).await?;
        let scope = if req.all {
            PrefetchScope::All
        } else {
            PrefetchScope::Latest
        };
        let report = st.node.prefetch(&sid, scope, wait).await?;
        Ok(JobOutput::Sync(report))
    });
    Ok(Json(JobAccepted { job_id }))
}

async fn prune(
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
    ApiJson(req): ApiJson<PruneRequest>,
) -> ApiResult<flint_core::api::PruneReport> {
    let report = state.node.prune(&session_id, req.keep, req.dry_run).await?;
    Ok(Json(report))
}

async fn share(
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
    OptionalJson(req): OptionalJson<ShareRequest>,
) -> ApiResult<ShareResponse> {
    let ticket = state
        .node
        .share_session(
            &session_id,
            ShareOptions {
                read_only: req.read_only,
                hide_addresses: req.hide_ip,
            },
        )
        .await?;
    Ok(Json(ShareResponse { ticket }))
}

async fn rotate(
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
) -> ApiResult<flint_core::api::RotateResult> {
    let rotated = state
        .node
        .rotate_session(&session_id, &state.author())
        .await?;
    state.publish_env(&rotated.created.session_id).await;
    watch_session(&state, &rotated.created.session_id).await;
    state.emit(DaemonEvent::SessionsChanged);
    Ok(Json(rotated))
}

async fn comment(
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
    ApiJson(req): ApiJson<CommentRequest>,
) -> ApiResult<Comment> {
    if req.text.trim().is_empty() {
        return Err(ApiErr::bad_request("comment text cannot be empty"));
    }
    let snapshots = state.node.list_snapshots(&session_id).await?;
    if !snapshots.iter().any(|s| s.id == req.snapshot_id) {
        return Err(SyncError::SnapshotNotFound(req.snapshot_id).into());
    }
    let existing = match &req.id {
        Some(id) => state
            .node
            .list_comments(&session_id, Some(&req.snapshot_id))
            .await?
            .into_iter()
            .find(|c| &c.id == id),
        None => None,
    };
    if req.id.is_some() && existing.is_none() {
        return Err(ApiErr::not_found(format!(
            "comment {} not found on snapshot {}",
            req.id.unwrap_or_default(),
            req.snapshot_id
        )));
    }
    let comment = Comment {
        id: req.id.unwrap_or_else(|| ulid::Ulid::new().to_string()),
        snapshot_id: req.snapshot_id,
        // Editing keeps the original author and time.
        author: existing
            .as_ref()
            .map(|c| c.author.clone())
            .unwrap_or_else(|| state.author()),
        bar: req.bar,
        beat: req.beat,
        time_sec: req.time_sec,
        text: req.text,
        resolved: req.resolved,
        created_at: existing.map(|c| c.created_at).unwrap_or_else(unix_now),
    };
    state.node.upsert_comment(&session_id, &comment).await?;
    Ok(Json(comment))
}

async fn add_crate(
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
    ApiJson(req): ApiJson<CrateRequest>,
) -> ApiResult<CrateItem> {
    require_absolute_file(&req.file_path, "file_path")?;
    let name = req
        .name
        .filter(|n| !n.trim().is_empty())
        .or_else(|| {
            req.file_path
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
        })
        .unwrap_or_else(|| "item".to_string());
    let item = CrateItem {
        id: String::new(),
        author: state.author(),
        kind: req.kind,
        name,
        bpm: req.bpm,
        start_bar: req.start_bar,
        length_bars: req.length_bars,
        source_track: req.source_track,
        blob: String::new(),
        peaks: req.peaks,
        created_at: 0,
    };
    let item = state
        .node
        .add_crate_item(&session_id, &req.file_path, item)
        .await?;
    Ok(Json(item))
}

#[derive(Debug, Deserialize)]
struct BlobQuery {
    /// File name to give the local copy (FL Studio names dropped clips after it).
    name: Option<String>,
    /// Seconds to wait for the file to download. Default 30.
    wait_secs: Option<u64>,
}

async fn blob_path(
    State(state): State<Arc<AppState>>,
    Path((session_id, hash)): Path<(String, String)>,
    Query(query): Query<BlobQuery>,
) -> ApiResult<BlobPathResponse> {
    let name = query.name.unwrap_or_else(|| "blob.bin".to_string());
    let wait = Duration::from_secs(query.wait_secs.unwrap_or(DEFAULT_WAIT_SECS));
    let cache_dir = state.data_dir.join("cache");
    let path = state
        .node
        .materialize_blob(&session_id, &hash, &cache_dir, &name, wait)
        .await?;
    Ok(Json(BlobPathResponse { path }))
}

// -----------------------------------------------------------------------------
// Handlers: jobs and events
// -----------------------------------------------------------------------------

async fn list_jobs(State(state): State<Arc<AppState>>) -> Json<Vec<JobInfo>> {
    let jobs = state.jobs.lock().unwrap();
    Json(
        jobs.order
            .iter()
            .filter_map(|id| jobs.by_id.get(id).cloned())
            .collect(),
    )
}

async fn get_job(
    State(state): State<Arc<AppState>>,
    Path(job_id): Path<String>,
) -> ApiResult<JobInfo> {
    state
        .jobs
        .lock()
        .unwrap()
        .by_id
        .get(&job_id)
        .cloned()
        .map(Json)
        .ok_or_else(|| ApiErr::not_found(format!("job {job_id} not found")))
}

async fn events(State(state): State<Arc<AppState>>, ws: WebSocketUpgrade) -> Response {
    ws.on_upgrade(move |socket| forward_events(socket, state))
}

async fn forward_events(mut socket: WebSocket, state: Arc<AppState>) {
    let mut rx = state.events.subscribe();
    let mut shutdown = state.shutdown.subscribe();
    loop {
        let event = tokio::select! {
            event = rx.recv() => match event {
                Ok(event) => event,
                Err(broadcast::error::RecvError::Lagged(count)) => {
                    DaemonEvent::EventsDropped { count }
                }
                Err(broadcast::error::RecvError::Closed) => break,
            },
            incoming = socket.recv() => match incoming {
                // Clients don't send anything meaningful; just notice when they leave.
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(_)) => continue,
            },
            // Drop the watch guard inside this block: holding it across the send below would
            // make the future non-Send.
            _ = async { let _ = shutdown.wait_for(|stop| *stop).await; } => {
                let _ = socket.send(Message::Close(None)).await;
                break;
            }
        };
        let Ok(text) = serde_json::to_string(&event) else {
            continue;
        };
        if socket.send(Message::Text(text.into())).await.is_err() {
            break;
        }
    }
}
