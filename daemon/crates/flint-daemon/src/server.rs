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

use crate::lifecycle::{Autostart, InstanceLock};
use crate::profile::{load_profile, resolve_author, save_profile};
use crate::store::{valid_binding_id, BindingStore, StoredSettings};
use crate::watcher::ProjectWatcher;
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
    routing::{get, post, put},
    Json, Router,
};
use flint_core::api::{
    ApiError, Binding, BindingRequest, BlobPathResponse, CommentRequest, CrateRequest,
    CreateSessionRequest, DaemonInfo, DaemonSettings, ErrorCode, HealthResponse, JobAccepted,
    JobInfo, JobKind, JobOutput, JobStatus, JoinResult, JoinSessionRequest, JoinSessionResponse,
    PeerState, ProfileResponse, ProfileUpdate, ProjectStatus, PruneRequest, PullRequest,
    PushRequest, ReloadStateAction, ReloadStateRequest, RestoreRequest, SessionCreated,
    SessionState, SessionSummary, SettingsUpdate, ShareRequest, ShareResponse, SyncRequest,
    API_VERSION, DAEMON_INFO_FILE, DEFAULT_PORT, FEATURE_WORKING_COPY_PULL, TOKEN_HEADER,
};
use flint_core::{short, Comment, CrateItem, DaemonEvent};
use flint_sync::{
    NetworkMode, NodeOptions, PrefetchScope, PullOptions, PullResult, PushOptions, ReloadCheck,
    SessionEvent, ShareOptions, SyncError, SyncNode, TransferProgress, WorkingCopyTarget,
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
/// Longest wait a client may ask for. Larger values would overflow the deadline arithmetic.
const MAX_WAIT_SECS: u64 = 3600;

/// The wait a request asked for (or the default), clamped to [`MAX_WAIT_SECS`].
fn wait_from(requested: Option<u64>) -> Duration {
    Duration::from_secs(requested.unwrap_or(DEFAULT_WAIT_SECS).min(MAX_WAIT_SECS))
}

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
    /// Folder the log files are written to (reported by `GET /settings`).
    pub log_dir: PathBuf,
    /// How "start at login" is managed. `None`: not supported here.
    pub autostart: Option<Autostart>,
    /// Quiet time after the last change to a bound `.flp` before it is read (FL Studio
    /// writes a project in several steps).
    pub watch_debounce: Duration,
    /// How often connected peers are checked; a peer missing 3 checks in a row is offline.
    pub heartbeat_interval: Duration,
    /// How often bound projects whose folder could not be watched (a missing drive, a folder
    /// renamed back) are tried again.
    pub watch_retry: Duration,
    /// How often every session syncs with its collaborators again and fetches records whose
    /// content never arrived (see `SyncNode::repair_session`).
    pub session_repair: Duration,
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
            log_dir: PathBuf::new(),
            autostart: Autostart::for_current_user(),
            watch_debounce: Duration::from_millis(500),
            heartbeat_interval: Duration::from_secs(10),
            watch_retry: Duration::from_secs(30),
            session_repair: Duration::from_secs(120),
        }
        .with_default_log_dir()
    }

    fn with_default_log_dir(mut self) -> Self {
        self.log_dir = self.data_dir.join("logs");
        self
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
    // One process per data folder; released by the OS even if this process crashes.
    let lock = InstanceLock::acquire(&config.data_dir)?;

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

    let (watcher, saves) = match ProjectWatcher::new() {
        Ok((w, rx)) => (Some(w), Some(rx)),
        Err(err) => {
            tracing::warn!("file watching unavailable, saves won't be detected: {err}");
            (None, None)
        }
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
        bindings: BindingStore::load(&config.data_dir),
        settings: Mutex::new(StoredSettings::load(&config.data_dir)),
        watcher,
        last_saved: Mutex::new(HashMap::new()),
        unwatched: Mutex::new(HashSet::new()),
        copies_reported: Mutex::new(HashSet::new()),
        syncing: Mutex::new(HashMap::new()),
        heartbeat_misses: Mutex::new(HashMap::new()),
        prefetching: Mutex::new(HashMap::new()),
        autostart: config.autostart.clone(),
        log_dir: config.log_dir.clone(),
        _lock: lock,
    });

    // Watch every bound project; report saves after a quiet period.
    for binding in state.bindings.list() {
        start_watching(&state, &binding);
    }
    if let Some(saves) = saves {
        let st = state.clone();
        let delay = config.watch_debounce;
        spawn_task(
            &state,
            async move { debounce_saves(st, saves, delay).await },
        );
        let st = state.clone();
        let every = config.watch_retry;
        spawn_task(&state, async move { retry_unwatched(st, every).await });
    }
    // Presence heartbeat and download progress.
    {
        let st = state.clone();
        let every = config.heartbeat_interval;
        spawn_task(&state, async move { heartbeat(st, every).await });
        let st = state.clone();
        let every = config.session_repair;
        spawn_task(&state, async move { repair_sessions(st, every).await });
        let st = state.clone();
        let transfers = state.node.subscribe_transfers();
        spawn_task(
            &state,
            async move { forward_transfers(st, transfers).await },
        );
    }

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
    bindings: BindingStore,
    settings: Mutex<StoredSettings>,
    /// `None` if the OS file watcher couldn't start.
    watcher: Option<ProjectWatcher>,
    /// binding_id -> (size, modified time) of the `.flp` when last reported, to skip
    /// notifications that don't change the file.
    last_saved: Mutex<HashMap<String, (u64, Option<std::time::SystemTime>)>>,
    /// Bindings whose folder could not be watched; tried again every `watch_retry`.
    unwatched: Mutex<HashSet<String>>,
    /// "binding_id|copy path" already reported as a copy (reported once per copy).
    copies_reported: Mutex<HashSet<String>>,
    /// session_id -> peers this daemon is downloading from right now.
    syncing: Mutex<HashMap<String, HashSet<String>>>,
    /// (session_id, node_id) -> consecutive heartbeat checks the peer was not connected.
    heartbeat_misses: Mutex<HashMap<(String, String), u32>>,
    /// session_id -> an auto-prefetch is running; `true` if another was asked for meanwhile.
    prefetching: Mutex<HashMap<String, bool>>,
    autostart: Option<Autostart>,
    log_dir: PathBuf,
    /// Held for the life of the server: one daemon per data folder.
    _lock: InstanceLock,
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

    fn is_syncing_from(&self, session_id: &str, node_id: &str) -> bool {
        self.syncing
            .lock()
            .unwrap()
            .get(session_id)
            .is_some_and(|set| set.contains(node_id))
    }

    async fn emit_presence(&self, session_id: &str, node_id: &str, online: bool) {
        let display_name = self.display_name_of(session_id, node_id).await;
        self.emit(DaemonEvent::PeerPresence {
            session_id: session_id.to_string(),
            node_id: node_id.to_string(),
            display_name,
            online,
            syncing: self.is_syncing_from(session_id, node_id),
        });
    }

    async fn display_name_of(&self, session_id: &str, node_id: &str) -> String {
        self.node
            .list_peer_envs(session_id)
            .await
            .ok()
            .and_then(|envs| envs.into_iter().find(|e| e.node_id == node_id))
            .map(|e| e.display_name)
            .unwrap_or_else(|| format!("Peer {}", short(node_id, 8)))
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

/// Pull and push of the same session never run twice at once: a second request (a double
/// click, two FLint windows) gets the running job's id instead of writing the same files again.
fn dedupes(kind: JobKind) -> bool {
    matches!(kind, JobKind::Pull | JobKind::Push)
}

fn spawn_job<F>(state: &Arc<AppState>, kind: JobKind, session_id: &str, work: F) -> String
where
    F: Future<Output = Result<JobOutput, ApiErr>> + Send + 'static,
{
    try_spawn_job(state, kind, session_id, &[], work).expect("no conflicting kinds given")
}

/// [`spawn_job`], refused with 409 `job_busy` while a job of a `conflicts` kind is running
/// for the same session (a push must not read the project while a pull replaces it).
fn try_spawn_job<F>(
    state: &Arc<AppState>,
    kind: JobKind,
    session_id: &str,
    conflicts: &[JobKind],
    work: F,
) -> Result<String, ApiErr>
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
        if dedupes(kind) {
            if let Some(running) = jobs.by_id.values().find(|j| {
                j.kind == kind && j.session_id == session_id && j.status == JobStatus::Running
            }) {
                return Ok(running.job_id.clone());
            }
        }
        if let Some(busy) = jobs.by_id.values().find(|j| {
            conflicts.contains(&j.kind)
                && j.session_id == session_id
                && j.status == JobStatus::Running
        }) {
            return Err(ApiErr::new(
                StatusCode::CONFLICT,
                ErrorCode::JobBusy,
                format!(
                    "a {} is running for this session; try again when it has finished",
                    format!("{:?}", busy.kind).to_lowercase()
                ),
            ));
        }
        jobs.by_id.insert(job_id.clone(), job.clone());
        jobs.order.push_back(job_id.clone());
        forget_old_jobs(&mut jobs);
    }
    state.emit(DaemonEvent::JobUpdated { job: Box::new(job) });

    let st = state.clone();
    let id = job_id.clone();
    spawn_task(state, async move {
        // Run the work in its own task so a panic fails the job instead of leaving it
        // "running" forever (which would also block every later pull or push of the session).
        let result = match tokio::spawn(work).await {
            Ok(result) => result,
            Err(err) => {
                tracing::error!("{kind:?} job {id} crashed: {err}");
                Err(ApiErr::new(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    ErrorCode::Internal,
                    "the job crashed unexpectedly; see the FLint log for details",
                ))
            }
        };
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
        st.emit(DaemonEvent::JobUpdated {
            job: Box::new(finished),
        });
    });
    Ok(job_id)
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
                    st.heartbeat_misses
                        .lock()
                        .unwrap()
                        .remove(&(sid.clone(), node_id.clone()));
                    st.emit_presence(&sid, &node_id, true).await;
                }
                SessionEvent::NeighborDown(node_id) => {
                    let was_online = st
                        .presence
                        .lock()
                        .unwrap()
                        .get_mut(&sid)
                        .is_some_and(|set| set.remove(&node_id));
                    if was_online {
                        st.emit_presence(&sid, &node_id, false).await;
                    }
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
            schedule_prefetch(state, &sid);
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
    } else if let Some(node_id) = key
        .strip_prefix("peers/")
        .and_then(|rest| rest.strip_suffix("/env"))
    {
        // A collaborator's profile (display name, installed plugins) arrived or changed. Their
        // connection is usually reported before this record syncs, so without this event the
        // plugin would not show them (or their new name) until it was reopened.
        // The key is written by the remote peer: only accept a plain node id.
        if node_id.is_empty() || !node_id.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return;
        }
        let online = node_id == state.node.node_id()
            || state
                .presence
                .lock()
                .unwrap()
                .get(&sid)
                .is_some_and(|set| set.contains(node_id));
        let st = state.clone();
        let node_id = node_id.to_string();
        spawn_task(state, async move {
            st.emit_presence(&sid, &node_id, online).await;
        });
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
            SyncError::Flp(_) | SyncError::InvalidSnapshot(_) => {
                (StatusCode::UNPROCESSABLE_ENTITY, ErrorCode::ParseError)
            }
            SyncError::Io(io) if io.kind() == std::io::ErrorKind::NotFound => {
                (StatusCode::BAD_REQUEST, ErrorCode::BadRequest)
            }
            SyncError::BadRequest(_) => (StatusCode::BAD_REQUEST, ErrorCode::BadRequest),
            SyncError::NotFound(_) => (StatusCode::NOT_FOUND, ErrorCode::NotFound),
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
        .route("/bindings", get(list_bindings))
        .route(
            "/bindings/{binding_id}",
            put(put_binding).get(get_binding).delete(delete_binding),
        )
        .route("/bindings/{binding_id}/backups", get(list_binding_backups))
        .route("/bindings/{binding_id}/restore", post(restore_binding))
        .route(
            "/bindings/{binding_id}/reload-state",
            post(set_reload_state),
        )
        .route("/settings", get(get_settings).put(put_settings))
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
        features: vec![FEATURE_WORKING_COPY_PULL.to_string()],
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
        let meta = state
            .node
            .get_session_meta(&s.session_id)
            .await
            .ok()
            .flatten();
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
            syncing: state.is_syncing_from(&session_id, &env.node_id),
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
            syncing: false,
            is_self: true,
            updated_at: unix_now(),
        });
    }

    // This computer first (testing log #10: a plugin you do not have was never shown), from
    // what it has installed now; then every collaborator.
    let compatibility = match snapshots.last() {
        Some(latest) => {
            let mine = crate::local_peer_env(
                me.clone(),
                &state.author(),
                state.installed_plugins.clone(),
            );
            let mut own = flint_vst_scan::check_compatibility(&latest.manifest, &mine);
            own.peer_display_name = format!("{} (You)", own.peer_display_name);
            std::iter::once(own)
                .chain(
                    envs.iter()
                        .filter(|env| env.node_id != me)
                        .map(|env| flint_vst_scan::check_compatibility(&latest.manifest, env)),
                )
                .collect()
        }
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
    let job_id = try_spawn_job(
        &state,
        JobKind::Push,
        &session_id,
        &[JobKind::Pull],
        async move {
            let options = PushOptions {
                note: req.note,
                author_display_name: st.author(),
                parent: req.parent,
                preview_audio_path: req.preview_audio_path,
                preview_peaks: req.preview_peaks,
            };
            let result = st.node.push_project(&sid, &req.flp_path, options).await?;
            // The folder's base is now this version: bound plugins see "nothing to push".
            report_project_status_for_file(&st, &req.flp_path).await;
            schedule_prune(&st, &sid);
            Ok(JobOutput::Push(result))
        },
    )?;
    Ok(Json(JobAccepted { job_id }))
}

async fn pull(
    State(state): State<Arc<AppState>>,
    Path(session_id): Path<String>,
    ApiJson(req): ApiJson<PullRequest>,
) -> ApiResult<JobAccepted> {
    ensure_session(&state, &session_id).await?;
    if let Some(binding_id) = req.binding_id.clone() {
        return pull_working_copy(state, session_id, binding_id, req).await;
    }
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
            wait: wait_from(req.wait_secs),
            rewrite_sample_paths: req.rewrite_sample_paths,
        };
        let result = st.node.pull_snapshot(&sid, &out_dir, options).await?;
        Ok(JobOutput::Pull(result))
    });
    Ok(Json(JobAccepted { job_id }))
}

/// `POST /sessions/{id}/pull` with `binding_id`: pull into the bound project (see
/// [`SyncNode::pull_into_working_copy`]).
async fn pull_working_copy(
    state: Arc<AppState>,
    session_id: String,
    binding_id: String,
    req: PullRequest,
) -> ApiResult<JobAccepted> {
    check_binding_id(&binding_id)?;
    let target = match state.bindings.get(&binding_id) {
        Some(b) if b.session_id != session_id => {
            return Err(ApiErr::bad_request(format!(
                "binding {binding_id} belongs to another session"
            )))
        }
        Some(b) => WorkingCopyTarget::File(b.flp_path),
        None => match req.out_dir {
            Some(dir) if dir.is_absolute() => WorkingCopyTarget::NewIn(dir),
            Some(dir) => {
                return Err(ApiErr::bad_request(format!(
                    "out_dir must be an absolute path: {}",
                    dir.display()
                )))
            }
            None => {
                return Err(ApiErr::bad_request(
                    "out_dir is required to pull into a project that is not bound yet",
                ))
            }
        },
    };
    let st = state.clone();
    let sid = session_id.clone();
    let job_id = try_spawn_job(
        &state,
        JobKind::Pull,
        &session_id,
        &[JobKind::Push],
        async move {
            let options = PullOptions {
                snapshot_id: req.snapshot_id,
                wait: wait_from(req.wait_secs),
                rewrite_sample_paths: req.rewrite_sample_paths,
            };
            let result = st
                .node
                .pull_into_working_copy(&sid, target, options)
                .await?;
            after_working_copy_pull(&st, &sid, &binding_id, &result).await;
            Ok(JobOutput::Pull(result))
        },
    )?;
    Ok(Json(JobAccepted { job_id }))
}

/// After FLint replaced a project file: point the bindings at it (the requesting one, and every
/// FLint instance saved in the pulled file, so the project reconnects by itself when FL Studio
/// reopens it), and make sure the watcher does not report FLint's own write as a save.
async fn after_working_copy_pull(
    state: &AppState,
    session_id: &str,
    binding_id: &str,
    result: &PullResult,
) {
    let now = unix_now();
    let mut ids = vec![binding_id.to_string()];
    ids.extend(result.flint_instances.iter().map(|f| f.binding_id.clone()));
    for id in ids {
        let existing = state.bindings.get(&id);
        if let Some(b) = &existing {
            let elsewhere = b.session_id != session_id || b.flp_path != result.flp_path;
            if elsewhere && id != binding_id {
                // Already used by another project on this computer: never take it over.
                continue;
            }
        }
        let binding = Binding {
            binding_id: id.clone(),
            session_id: session_id.to_string(),
            flp_path: result.flp_path.clone(),
            created_at: existing.map(|b| b.created_at).unwrap_or(now),
            updated_at: now,
        };
        if let Err(err) = state.bindings.upsert(binding) {
            tracing::warn!("could not save binding {id}: {err}");
        }
    }
    after_project_file_replaced(state, &result.flp_path).await;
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
        .unwrap_or_else(|| short(session_id, 12).to_string());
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
        let wait = wait_from(req.wait_secs);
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
    let wait = wait_from(query.wait_secs);
    let cache_dir = state.data_dir.join("cache");
    let path = state
        .node
        .materialize_blob(&session_id, &hash, &cache_dir, &name, wait)
        .await?;
    Ok(Json(BlobPathResponse { path }))
}

// -----------------------------------------------------------------------------
// Handlers: project bindings
// -----------------------------------------------------------------------------

async fn list_bindings(State(state): State<Arc<AppState>>) -> Json<Vec<Binding>> {
    Json(state.bindings.list())
}

fn check_binding_id(binding_id: &str) -> Result<(), ApiErr> {
    if valid_binding_id(binding_id) {
        Ok(())
    } else {
        Err(ApiErr::bad_request(
            "binding_id must be 8-64 characters of A-Z a-z 0-9 - _ (e.g. a UUID)",
        ))
    }
}

async fn put_binding(
    State(state): State<Arc<AppState>>,
    Path(binding_id): Path<String>,
    ApiJson(req): ApiJson<BindingRequest>,
) -> ApiResult<ProjectStatus> {
    check_binding_id(&binding_id)?;
    ensure_session(&state, &req.session_id).await?;
    require_absolute_file(&req.flp_path, "flp_path")?;
    let is_flp = req
        .flp_path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("flp"));
    if !is_flp {
        return Err(ApiErr::bad_request(
            "flp_path must be an FL Studio .flp file",
        ));
    }
    let now = unix_now();
    let created_at = state
        .bindings
        .get(&binding_id)
        .map(|b| b.created_at)
        .unwrap_or(now);
    let binding = Binding {
        binding_id: binding_id.clone(),
        session_id: req.session_id,
        flp_path: req.flp_path,
        created_at,
        updated_at: now,
    };
    state
        .bindings
        .upsert(binding.clone())
        .map_err(|e| ApiErr::from(anyhow::Error::new(e).context("failed to save bindings.json")))?;
    start_watching(&state, &binding);
    if req.project_opened {
        // FL Studio loaded the file from disk: whatever FLint wrote into it is now open.
        if let Some(dir) = binding.flp_path.parent() {
            if let Err(err) = flint_sync::set_pending_reload(dir, &binding.session_id, None) {
                tracing::warn!("could not update {}: {err}", dir.display());
            }
        }
    }
    Ok(Json(project_status(&state, binding).await))
}

fn binding_or_404(state: &AppState, binding_id: &str) -> Result<Binding, ApiErr> {
    state
        .bindings
        .get(binding_id)
        .ok_or_else(|| ApiErr::not_found(format!("binding {binding_id} is not on this computer")))
}

async fn list_binding_backups(
    State(state): State<Arc<AppState>>,
    Path(binding_id): Path<String>,
) -> ApiResult<Vec<flint_core::api::BackupInfo>> {
    let binding = binding_or_404(&state, &binding_id)?;
    let (Some(dir), Some(name)) = (binding.flp_path.parent(), binding.flp_path.file_name()) else {
        return Ok(Json(Vec::new()));
    };
    Ok(Json(flint_sync::list_backups(dir, &name.to_string_lossy())))
}

async fn restore_binding(
    State(state): State<Arc<AppState>>,
    Path(binding_id): Path<String>,
    ApiJson(req): ApiJson<RestoreRequest>,
) -> ApiResult<ProjectStatus> {
    let binding = binding_or_404(&state, &binding_id)?;
    let replacing_now = state.jobs.lock().unwrap().by_id.values().any(|j| {
        matches!(j.kind, JobKind::Pull | JobKind::Push)
            && j.session_id == binding.session_id
            && j.status == JobStatus::Running
    });
    if replacing_now {
        return Err(ApiErr::new(
            StatusCode::CONFLICT,
            ErrorCode::JobBusy,
            "a pull or push is running for this session; try again when it has finished",
        ));
    }
    flint_sync::restore_backup(&binding.flp_path, &binding.session_id, &req.backup_id)?;
    after_project_file_replaced(&state, &binding.flp_path).await;
    Ok(Json(project_status(&state, binding).await))
}

async fn set_reload_state(
    State(state): State<Arc<AppState>>,
    Path(binding_id): Path<String>,
    ApiJson(req): ApiJson<ReloadStateRequest>,
) -> ApiResult<ProjectStatus> {
    let binding = binding_or_404(&state, &binding_id)?;
    match req.action {
        ReloadStateAction::KeepLocal => {
            flint_sync::keep_local_after_reload(&binding.flp_path, &binding.session_id)?
        }
        ReloadStateAction::Dismiss => {
            if let Some(dir) = binding.flp_path.parent() {
                flint_sync::set_pending_reload(dir, &binding.session_id, None)?;
            }
        }
    }
    report_project_status_for_file(&state, &binding.flp_path).await;
    Ok(Json(project_status(&state, binding).await))
}

/// FLint just wrote `flp_path`: re-record its size and time for every binding of the file (so
/// the watcher does not report FLint's own write as a save) and send everyone the new status.
async fn after_project_file_replaced(state: &AppState, flp_path: &FsPath) {
    for b in state.bindings.list() {
        if b.flp_path == flp_path {
            start_watching(state, &b);
        }
    }
    report_project_status_for_file(state, flp_path).await;
}

async fn get_binding(
    State(state): State<Arc<AppState>>,
    Path(binding_id): Path<String>,
) -> ApiResult<ProjectStatus> {
    let binding = state.bindings.get(&binding_id).ok_or_else(|| {
        ApiErr::not_found(format!(
            "binding {binding_id} is not on this computer (the project may come from a \
             collaborator: join the session, then PUT /bindings/{binding_id})"
        ))
    })?;
    Ok(Json(project_status(&state, binding).await))
}

async fn delete_binding(
    State(state): State<Arc<AppState>>,
    Path(binding_id): Path<String>,
) -> Result<StatusCode, ApiErr> {
    let removed = state
        .bindings
        .remove(&binding_id)
        .map_err(|e| ApiErr::from(anyhow::Error::new(e).context("failed to save bindings.json")))?;
    if removed.is_none() {
        return Err(ApiErr::not_found(format!("binding {binding_id} not found")));
    }
    if let Some(w) = &state.watcher {
        w.unwatch(&binding_id);
    }
    state.last_saved.lock().unwrap().remove(&binding_id);
    state.unwatched.lock().unwrap().remove(&binding_id);
    Ok(StatusCode::NO_CONTENT)
}

/// Watch a binding's `.flp` and remember its current size/time (so only real saves count).
/// Returns false when the folder could not be watched (it is then tried again later).
fn start_watching(state: &AppState, binding: &Binding) -> bool {
    let mut watching = true;
    if let Some(w) = &state.watcher {
        let mut unwatched = state.unwatched.lock().unwrap();
        match w.watch(&binding.binding_id, &binding.flp_path) {
            Ok(()) => {
                unwatched.remove(&binding.binding_id);
            }
            Err(err) => {
                if unwatched.insert(binding.binding_id.clone()) {
                    tracing::warn!(
                        "cannot watch {} for binding {} (will retry): {err}",
                        binding.flp_path.display(),
                        binding.binding_id
                    );
                }
                watching = false;
            }
        }
    }
    // The binding moved: copies of the old file may be reported again.
    let prefix = format!("{}|", binding.binding_id);
    state
        .copies_reported
        .lock()
        .unwrap()
        .retain(|k| !k.starts_with(&prefix));
    state
        .last_saved
        .lock()
        .unwrap()
        .insert(binding.binding_id.clone(), file_stamp(&binding.flp_path));
    watching
}

/// Try again to watch bound projects whose folder was missing, and report their status once
/// they can be watched (the plugin then sees "unpushed changes" again).
async fn retry_unwatched(state: Arc<AppState>, every: Duration) {
    let mut tick = tokio::time::interval(every);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        let ids: Vec<String> = state.unwatched.lock().unwrap().iter().cloned().collect();
        for id in ids {
            let Some(binding) = state.bindings.get(&id) else {
                state.unwatched.lock().unwrap().remove(&id);
                continue;
            };
            if start_watching(&state, &binding) {
                tracing::info!("watching {} again", binding.flp_path.display());
                report_project_status(&state, binding).await;
            }
        }
    }
}

fn file_stamp(path: &FsPath) -> (u64, Option<std::time::SystemTime>) {
    match std::fs::metadata(path) {
        Ok(m) => (m.len(), m.modified().ok()),
        Err(_) => (0, None),
    }
}

/// A binding plus what a push from it would record right now.
async fn project_status(state: &AppState, binding: Binding) -> ProjectStatus {
    let mut status = ProjectStatus {
        flp_exists: binding.flp_path.is_file(),
        binding,
        base_snapshot_id: None,
        latest_snapshot_id: None,
        behind_latest: false,
        unpushed_changes: None,
        error: None,
        reload_required: None,
        flint_saved: None,
        latest_author: None,
    };
    if let Some(dir) = status.binding.flp_path.parent() {
        status.reload_required = flint_sync::read_workspace_record(dir, &status.binding.session_id)
            .and_then(|r| r.pending_reload);
    }
    if !status.flp_exists {
        status.error = Some("the .flp is no longer at this path".to_string());
        return status;
    }
    match state
        .node
        .preview_push(&status.binding.session_id, &status.binding.flp_path)
        .await
    {
        Ok(preview) => {
            status.base_snapshot_id = preview.parent_id;
            status.latest_snapshot_id = preview.latest_snapshot_id;
            status.behind_latest = preview.behind_latest;
            status.unpushed_changes = Some(preview.diff_summary);
            status.flint_saved = preview.flint_saved;
            status.latest_author = preview.latest_author;
        }
        Err(err) => status.error = Some(err.to_string()),
    }
    status
}

/// Send `flp_modified_on_disk` for a binding with its current unpushed changes.
async fn report_project_status(state: &AppState, binding: Binding) {
    emit_project_status(state, project_status(state, binding).await);
}

fn emit_project_status(state: &AppState, status: ProjectStatus) {
    let Some(changes) = status.unpushed_changes else {
        if let Some(err) = status.error {
            tracing::info!("{}: {err}", status.binding.flp_path.display());
        }
        return;
    };
    state.emit(DaemonEvent::FlpModifiedOnDisk {
        session_id: status.binding.session_id,
        flp_path: status.binding.flp_path.to_string_lossy().to_string(),
        diff_summary: changes,
        binding_id: status.binding.binding_id,
    });
}

/// After a push from `flp_path`, refresh every binding of that file.
async fn report_project_status_for_file(state: &AppState, flp_path: &FsPath) {
    let ids = match &state.watcher {
        Some(w) => w.bindings_for(flp_path),
        None => state
            .bindings
            .list()
            .into_iter()
            .filter(|b| b.flp_path == flp_path)
            .map(|b| b.binding_id)
            .collect(),
    };
    for id in ids {
        if let Some(binding) = state.bindings.get(&id) {
            report_project_status(state, binding).await;
        }
    }
}

/// Collect file-change notifications and handle each bound `.flp` once it has been quiet for
/// `delay`.
async fn debounce_saves(
    state: Arc<AppState>,
    mut changes: tokio::sync::mpsc::UnboundedReceiver<PathBuf>,
    delay: Duration,
) {
    let mut due: HashMap<String, tokio::time::Instant> = HashMap::new();
    loop {
        let next = due.values().min().copied();
        tokio::select! {
            changed = changes.recv() => {
                let Some(path) = changed else { break };
                if let Some(w) = &state.watcher {
                    let ids = w.bindings_for(&path);
                    let is_flp = path
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("flp"));
                    if ids.is_empty() && is_flp {
                        // Another project file in a watched folder: maybe a Save As copy.
                        let key = format!("{COPY_KEY}{}", path.to_string_lossy());
                        due.insert(key, tokio::time::Instant::now() + delay);
                    }
                    for id in ids {
                        due.insert(id, tokio::time::Instant::now() + delay);
                    }
                }
            }
            _ = async {
                match next {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending::<()>().await,
                }
            } => {
                let now = tokio::time::Instant::now();
                let ready: Vec<String> =
                    due.iter().filter(|(_, at)| **at <= now).map(|(id, _)| id.clone()).collect();
                for id in ready {
                    due.remove(&id);
                    // In its own task: a panic while handling one save fails that save only.
                    // Before, it ended this loop and no save was detected again until the
                    // daemon restarted, without a word in the log.
                    let st = state.clone();
                    let key = id.clone();
                    let handled = tokio::spawn(async move {
                        match key.strip_prefix(COPY_KEY) {
                            Some(path) => check_for_copy(&st, FsPath::new(path)),
                            None => on_flp_saved(&st, &key).await,
                        }
                    })
                    .await;
                    if let Err(err) = handled {
                        tracing::error!("handling a save of {id} failed: {err}");
                    }
                }
            }
        }
    }
    tracing::warn!("the file watcher stopped: saves will not be detected until FLint restarts");
}

/// Prefix of debounce keys for unbound `.flp` files (binding ids never contain ':').
const COPY_KEY: &str = "copy:";

/// An unbound `.flp` was saved in a watched folder. If it has the FLint of a bound project in
/// it and is newer than that project's file, it is a Save As copy (or a duplicate): tell the
/// plugin, once per copy.
fn check_for_copy(state: &AppState, path: &FsPath) {
    if state
        .watcher
        .as_ref()
        .is_some_and(|w| !w.bindings_for(path).is_empty())
    {
        return; // bound in the meantime (e.g. a first checkout)
    }
    report_flint_linked_elsewhere(state, path);
}

/// `path` was saved. Every FLint saved in it whose binding points at another file, and that
/// file is older, means the user works in `path` while FLint follows the other file (a Save As
/// copy, or two copies of a project: one pulled by FLint, one in the user's own folder). Push
/// would upload the other file and its saves would not show as unpushed changes: tell the
/// plugin, once per pair, so it can offer to switch to `path`.
fn report_flint_linked_elsewhere(state: &AppState, path: &FsPath) {
    let Ok(bytes) = std::fs::read(path) else {
        return;
    };
    let Ok(instances) = flint_flp::flint_instances(&bytes) else {
        return;
    };
    let copy_time = file_stamp(path).1;
    for instance in instances {
        let Some(binding) = state.bindings.get(&instance.binding_id) else {
            continue;
        };
        if crate::watcher::same_file(&binding.flp_path, path) {
            continue; // FLint follows this very file
        }
        let bound_time = file_stamp(&binding.flp_path).1;
        let newer = match (copy_time, bound_time) {
            (Some(copy), Some(bound)) => copy >= bound,
            (Some(_), None) => true,
            _ => false,
        };
        if !newer {
            continue;
        }
        let key = format!("{}|{}", binding.binding_id, path.to_string_lossy());
        if !state.copies_reported.lock().unwrap().insert(key) {
            continue;
        }
        state.emit(DaemonEvent::ProjectCopyDetected {
            session_id: binding.session_id.clone(),
            binding_id: binding.binding_id.clone(),
            bound_flp: binding.flp_path.to_string_lossy().to_string(),
            copy_flp: user_facing_copy_path(&binding.flp_path, path)
                .to_string_lossy()
                .to_string(),
        });
    }
}

/// The watcher reports resolved paths (`\\?\C:\...` on Windows). A copy in the bound
/// project's own folder is spelled like the bound path instead, so the plugin can show it and
/// bind it as it is.
fn user_facing_copy_path(bound_flp: &FsPath, copy: &FsPath) -> PathBuf {
    let same_folder = match (bound_flp.parent(), copy.parent()) {
        (Some(a), Some(b)) => match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        },
        _ => false,
    };
    match (same_folder, bound_flp.parent(), copy.file_name()) {
        (true, Some(dir), Some(name)) => dir.join(name),
        _ => copy.to_path_buf(),
    }
}

async fn on_flp_saved(state: &AppState, binding_id: &str) {
    let Some(binding) = state.bindings.get(binding_id) else {
        return;
    };
    let stamp = file_stamp(&binding.flp_path);
    if stamp.1.is_none() {
        return; // deleted or mid-rename; a later event follows
    }
    let unchanged = state.last_saved.lock().unwrap().get(binding_id) == Some(&stamp);
    if unchanged {
        return;
    }
    state
        .last_saved
        .lock()
        .unwrap()
        .insert(binding_id.to_string(), stamp);
    let check = state
        .node
        .check_pending_reload(&binding.session_id, &binding.flp_path)
        .await;
    let status = project_status(state, binding).await;
    // A pull or restore may have replaced the file while this ran; then its own (newer)
    // report stands, and this one would show changes against the old base.
    let still_current = file_stamp(&status.binding.flp_path) == stamp
        && state.last_saved.lock().unwrap().get(binding_id) == Some(&stamp);
    if !still_current {
        tracing::info!(
            "{} changed again while it was being read; the next check reports it",
            status.binding.flp_path.display()
        );
        return;
    }
    let overwritten = match check {
        Ok(ReloadCheck::Overwritten {
            pending,
            restored_backup_id,
        }) => Some((pending, restored_backup_id)),
        Ok(_) => None,
        Err(err) => {
            tracing::info!("{}: {err}", status.binding.flp_path.display());
            None
        }
    };
    let (session_id, flp_path) = (
        status.binding.session_id.clone(),
        status.binding.flp_path.to_string_lossy().to_string(),
    );
    // One line per save, so a log shows whether FLint saw it and what it found.
    // (A status error is logged by emit_project_status.)
    match &status.unpushed_changes {
        Some(changes) => tracing::info!(
            "saved: {flp_path} (binding {binding_id}): {} unpushed change(s){}",
            changes.len(),
            if overwritten.is_some() {
                ", old project saved over a pull"
            } else {
                ""
            }
        ),
        None => tracing::info!("saved: {flp_path} (binding {binding_id})"),
    }
    let saved_path = status.binding.flp_path.clone();
    emit_project_status(state, status);
    // A real save (FLint's own writes stop at the stamp check above): is the FLint open in it
    // following another copy of the project?
    report_flint_linked_elsewhere(state, &saved_path);
    if let Some((pending, restore_backup_id)) = overwritten {
        state.emit(DaemonEvent::PullOverwritten {
            session_id,
            binding_id: binding_id.to_string(),
            snapshot_id: pending.snapshot_id,
            restore_backup_id,
            flp_path,
        });
    }
}

// -----------------------------------------------------------------------------
// Handlers: settings
// -----------------------------------------------------------------------------

fn current_settings(state: &AppState) -> DaemonSettings {
    DaemonSettings {
        auto_prune_keep: state.settings.lock().unwrap().auto_prune_keep,
        auto_start: state.autostart.as_ref().is_some_and(Autostart::is_enabled),
        auto_start_supported: state.autostart.is_some(),
        log_dir: state.log_dir.clone(),
    }
}

async fn get_settings(State(state): State<Arc<AppState>>) -> Json<DaemonSettings> {
    Json(current_settings(&state))
}

async fn put_settings(
    State(state): State<Arc<AppState>>,
    ApiJson(update): ApiJson<SettingsUpdate>,
) -> ApiResult<DaemonSettings> {
    if let Some(enable) = update.auto_start {
        let Some(autostart) = &state.autostart else {
            return Err(ApiErr::bad_request(
                "starting at login can't be managed on this system",
            ));
        };
        let result = if enable {
            autostart.enable()
        } else {
            autostart.disable()
        };
        result.map_err(|e| {
            ApiErr::from(anyhow::Error::new(e).context("failed to change start-at-login"))
        })?;
    }
    if let Some(keep) = update.auto_prune_keep {
        let mut settings = state.settings.lock().unwrap();
        settings.auto_prune_keep = keep;
        settings.save(&state.data_dir).map_err(|e| {
            ApiErr::from(anyhow::Error::new(e).context("failed to save settings.json"))
        })?;
    }
    Ok(Json(current_settings(&state)))
}

/// Keep only the newest N snapshots' files of a session on this machine (setting
/// `auto_prune_keep`; 0 = off). History is never deleted.
/// Prefetch the newest version's files, one run per session at a time. Joining a session
/// delivers every historical snapshot at once; without this, each one started its own 60 s
/// prefetch (and prune). Requests that arrive during a run are folded into one more run.
fn schedule_prefetch(state: &Arc<AppState>, session_id: &str) {
    {
        let mut running = state.prefetching.lock().unwrap();
        if let Some(again) = running.get_mut(session_id) {
            *again = true;
            return;
        }
        running.insert(session_id.to_string(), false);
    }
    let st = state.clone();
    let sid = session_id.to_string();
    spawn_task(state, async move {
        loop {
            let wait = Duration::from_secs(60);
            if let Err(err) = st.node.prefetch(&sid, PrefetchScope::Latest, wait).await {
                tracing::info!("auto-prefetch for {sid} incomplete: {err}");
            }
            schedule_prune(&st, &sid);
            let mut running = st.prefetching.lock().unwrap();
            if running.get(&sid).copied().unwrap_or(false) {
                running.insert(sid.clone(), false);
            } else {
                running.remove(&sid);
                break;
            }
        }
    });
}

fn schedule_prune(state: &Arc<AppState>, session_id: &str) {
    let keep = state.settings.lock().unwrap().auto_prune_keep;
    if keep == 0 {
        return;
    }
    let st = state.clone();
    let sid = session_id.to_string();
    spawn_task(state, async move {
        match st.node.prune(&sid, keep, false).await {
            Ok(r) if r.released_blobs > 0 => tracing::info!(
                "auto-prune {sid}: released {} file(s) of {} older snapshot(s)",
                r.released_blobs,
                r.pruned_snapshots
            ),
            Ok(_) => {}
            Err(err) => tracing::warn!("auto-prune {sid} failed: {err}"),
        }
    });
}

// -----------------------------------------------------------------------------
// Presence heartbeat and download progress
// -----------------------------------------------------------------------------

/// Checks of an online peer that may fail in a row before it's shown offline.
const HEARTBEAT_MISSES: u32 = 3;

/// Every `every`, check that each peer shown online still has a live connection. A peer that
/// crashed or lost its network never sends "goodbye"; after [`HEARTBEAT_MISSES`] failed checks
/// it is shown offline.
async fn heartbeat(state: Arc<AppState>, every: Duration) {
    let mut ticker = tokio::time::interval(every);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticker.tick().await;
        mark_connected_collaborators_online(&state).await;
        let online: Vec<(String, String)> = state
            .presence
            .lock()
            .unwrap()
            .iter()
            .flat_map(|(sid, peers)| peers.iter().map(move |p| (sid.clone(), p.clone())))
            .collect();
        for (sid, node_id) in online {
            let key = (sid.clone(), node_id.clone());
            if state.node.is_peer_connected(&node_id).await {
                state.heartbeat_misses.lock().unwrap().remove(&key);
                continue;
            }
            let misses = {
                let mut map = state.heartbeat_misses.lock().unwrap();
                let m = map.entry(key.clone()).or_insert(0);
                *m += 1;
                *m
            };
            if misses >= HEARTBEAT_MISSES {
                state.heartbeat_misses.lock().unwrap().remove(&key);
                let removed = state
                    .presence
                    .lock()
                    .unwrap()
                    .get_mut(&sid)
                    .is_some_and(|set| set.remove(&node_id));
                if removed {
                    tracing::info!("{node_id} stopped responding in {sid}; shown offline");
                    state.emit_presence(&sid, &node_id, false).await;
                }
            }
        }
    }
}

/// Presence came only from "neighbor up" events, which iroh sends once: a node that joined a
/// session after its collaborator was already connected never saw them online (testing log
/// #6). Every heartbeat, a known collaborator this node is connected to counts as online.
async fn mark_connected_collaborators_online(state: &Arc<AppState>) {
    let sessions: Vec<String> = state.watched.lock().unwrap().iter().cloned().collect();
    for sid in sessions {
        for node_id in state.node.collaborators(&sid).await {
            let known = state
                .presence
                .lock()
                .unwrap()
                .get(&sid)
                .is_some_and(|set| set.contains(&node_id));
            if known || !state.node.is_peer_connected(&node_id).await {
                continue;
            }
            let added = state
                .presence
                .lock()
                .unwrap()
                .entry(sid.clone())
                .or_default()
                .insert(node_id.clone());
            if added {
                tracing::info!("{node_id} is connected in {sid}; shown online");
                state.emit_presence(&sid, &node_id, true).await;
            }
        }
    }
}

/// Every `every`, sync each session with its collaborators again and fetch records whose
/// content never arrived (testing log #5: one version stayed missing on one computer while
/// later ones arrived). Also covers a start without network: the first sync failed then.
async fn repair_sessions(state: Arc<AppState>, every: Duration) {
    let mut ticker = tokio::time::interval_at(tokio::time::Instant::now() + every, every);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticker.tick().await;
        let sessions: Vec<String> = state.watched.lock().unwrap().iter().cloned().collect();
        for sid in sessions {
            match state
                .node
                .repair_session(&sid, Duration::from_secs(20))
                .await
            {
                Ok(0) => {}
                Ok(n) => {
                    tracing::info!("{sid}: fetched {n} record(s) that had not arrived");
                    // Their events were never sent: have the plugin re-read the session.
                    state.emit(DaemonEvent::SessionsChanged);
                }
                Err(err) => tracing::info!("{sid}: could not sync again: {err}"),
            }
        }
    }
}

/// Turn the node's download progress into `sync_progress` events and the per-peer
/// `syncing` flag.
async fn forward_transfers(
    state: Arc<AppState>,
    mut transfers: broadcast::Receiver<TransferProgress>,
) {
    loop {
        let progress = match transfers.recv().await {
            Ok(p) => p,
            Err(broadcast::error::RecvError::Lagged(_)) => continue,
            Err(broadcast::error::RecvError::Closed) => break,
        };
        state.emit(DaemonEvent::SyncProgress {
            session_id: progress.session_id.clone(),
            peer_node_id: progress.provider.clone(),
            files: progress.files,
            bytes_done: progress.bytes_done,
            finished: progress.finished,
        });
        // Which peer (if any) we're downloading from now, and what changed.
        let now: HashSet<String> = match (&progress.provider, progress.finished) {
            (Some(p), false) => HashSet::from([p.clone()]),
            _ => HashSet::new(),
        };
        let before = {
            let mut map = state.syncing.lock().unwrap();
            let before = map.get(&progress.session_id).cloned().unwrap_or_default();
            if now.is_empty() {
                map.remove(&progress.session_id);
            } else {
                map.insert(progress.session_id.clone(), now.clone());
            }
            before
        };
        for node_id in before.symmetric_difference(&now) {
            let online = state
                .presence
                .lock()
                .unwrap()
                .get(&progress.session_id)
                .is_some_and(|set| set.contains(node_id));
            state
                .emit_presence(&progress.session_id, node_id, online)
                .await;
        }
    }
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
