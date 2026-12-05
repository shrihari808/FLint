//! Localhost API contract between `flint-daemon` and its clients (`FLint.vst3`, scripts, tests).
//!
//! Every request and response body of the daemon's HTTP API, and every WebSocket event, is a
//! type in this module or in the crate root ([`crate::DaemonEvent`], [`crate::Snapshot`], ...).
//! `ARCHITECTURE.md` §5.4 documents the same contract for the C++ side; keep the two in step.
//!
//! Compatibility rules:
//! - [`API_VERSION`] changes only when an existing endpoint, field or event changes meaning or
//!   is removed. Clients must refuse to talk to a daemon with a different `api_version`.
//! - Adding an endpoint, an optional request field, a response field or an event variant does
//!   not change the version. Clients must ignore fields and event types they don't know.

use crate::{Comment, CompatibilityReport, CrateItem, CrateItemKind, FlintInstance, Snapshot};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Version of this contract. See the module docs for when it changes.
pub const API_VERSION: u32 = 1;

/// Port the daemon tries first. If it is taken, the daemon binds a free port instead; clients
/// must read the real port from [`DaemonInfo`] (`daemon.json`), never assume this one.
pub const DEFAULT_PORT: u16 = 47821;

/// Header carrying the token from [`DaemonInfo::token`]. Required on every request, including
/// the WebSocket upgrade.
pub const TOKEN_HEADER: &str = "x-flint-token";

/// File name of the discovery file written to the daemon's data directory.
pub const DAEMON_INFO_FILE: &str = "daemon.json";

// -----------------------------------------------------------------------------
// Discovery
// -----------------------------------------------------------------------------

/// Contents of `daemon.json`, written when the server starts and removed on clean shutdown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonInfo {
    pub port: u16,
    /// Random secret for the [`TOKEN_HEADER`] header. Only the local user can read this file.
    pub token: String,
    pub pid: u32,
    pub api_version: u32,
    pub daemon_version: String,
    pub started_at: u64,
}

/// `GET /health`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthResponse {
    pub daemon_version: String,
    pub api_version: u32,
    pub node_id: String,
    pub uptime_secs: u64,
    /// Optional features this daemon supports (additive; see [`FEATURE_WORKING_COPY_PULL`]).
    #[serde(default)]
    pub features: Vec<String>,
}

/// `POST /sessions/{id}/pull` accepts `binding_id` (pull into the bound project, with backups),
/// and the `/bindings/{id}/backups`, `/restore` and `/reload-state` routes exist.
pub const FEATURE_WORKING_COPY_PULL: &str = "working_copy_pull";

// -----------------------------------------------------------------------------
// Errors
// -----------------------------------------------------------------------------

/// Machine-readable error code. Clients switch on this; `message` is for humans.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Missing or wrong token (HTTP 401).
    Unauthorized,
    /// The request came from a web page (`Origin` header) or a foreign `Host` (HTTP 403).
    Forbidden,
    /// Malformed body or invalid argument (HTTP 400).
    BadRequest,
    /// Unknown route, job or blob (HTTP 404).
    NotFound,
    /// The session is not known on this machine (HTTP 404).
    SessionNotFound,
    /// The snapshot has not synced to this machine (HTTP 404).
    SnapshotNotFound,
    /// The ticket string could not be parsed (HTTP 400).
    InvalidTicket,
    /// Files could not be downloaded because no online peer has them (HTTP 503).
    BlobsUnavailable,
    /// A project file could not be parsed (HTTP 422).
    ParseError,
    /// Another job that must not run at the same time is running for this session, e.g. a
    /// push while a pull replaces the project file (HTTP 409).
    JobBusy,
    /// Anything else (HTTP 500).
    Internal,
}

/// Body of every non-2xx response, and of a failed job's `error`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    pub code: ErrorCode,
    pub message: String,
}

// -----------------------------------------------------------------------------
// Profile
// -----------------------------------------------------------------------------

/// `GET /profile`, and the response to `PUT /profile`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileResponse {
    /// Name used for pushes and comments (saved name, else OS user name, else "Producer").
    pub display_name: String,
    /// False when no name has been saved and `display_name` is a fallback.
    pub saved: bool,
}

/// `PUT /profile`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileUpdate {
    pub display_name: String,
}

// -----------------------------------------------------------------------------
// Sessions
// -----------------------------------------------------------------------------

/// `meta/session` record of a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionMeta {
    pub name: String,
    pub created_by: String,
    pub created_at: u64,
}

/// `POST /sessions` response (also part of [`RotateResult`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionCreated {
    pub session_id: String,
    /// Write ticket. Gives the holder permanent write access: share only with collaborators.
    pub invite_ticket: String,
    pub meta: SessionMeta,
}

/// One entry of `GET /sessions`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSummary {
    pub session_id: String,
    /// `None` until the session's metadata has synced from a peer.
    pub meta: Option<SessionMeta>,
    /// False for sessions joined with a read-only ticket.
    pub writable: bool,
}

/// `POST /sessions`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateSessionRequest {
    pub name: String,
}

/// `POST /sessions/join`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinSessionRequest {
    pub ticket: String,
}

/// `POST /sessions/join` response. The session is usable at once; `job_id` tracks the
/// initial sync (metadata plus the newest version's files).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinSessionResponse {
    pub session_id: String,
    pub job_id: String,
}

/// One collaborator in [`SessionState::peers`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerState {
    pub node_id: String,
    pub display_name: String,
    pub fl_version: Option<String>,
    pub installed_plugin_count: usize,
    /// Connected to this daemon right now. Always true for `is_self`.
    pub online: bool,
    /// This daemon is downloading files from the peer right now.
    #[serde(default)]
    pub syncing: bool,
    pub is_self: bool,
    /// When the peer last published its environment (unix seconds).
    pub updated_at: u64,
}

/// `GET /sessions/{id}/state`: everything the plugin needs to draw a session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionState {
    pub session: SessionSummary,
    pub peers: Vec<PeerState>,
    /// Oldest first. Parallel branches are visible through `parent_ids`.
    pub snapshots: Vec<Snapshot>,
    pub comments: Vec<Comment>,
    pub crate_items: Vec<CrateItem>,
    /// The newest snapshot checked against every other collaborator's environment.
    /// Empty when there are no snapshots or no other collaborators.
    pub compatibility: Vec<CompatibilityReport>,
}

/// `POST /sessions/{id}/share`
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareRequest {
    /// Read-only ticket (sync and download only). Use for seeders.
    #[serde(default)]
    pub read_only: bool,
    /// Leave this machine's IP addresses out of the ticket.
    #[serde(default)]
    pub hide_ip: bool,
}

/// `POST /sessions/{id}/share` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareResponse {
    pub ticket: String,
}

/// `POST /sessions/{id}/rotate` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RotateResult {
    pub old_session_id: String,
    pub created: SessionCreated,
    pub copied_entries: usize,
}

// -----------------------------------------------------------------------------
// Push / pull / sync / prune
// -----------------------------------------------------------------------------

/// `POST /sessions/{id}/push` (runs as a job).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PushRequest {
    /// Absolute path of the `.flp` (or zipped loop `.zip`) to push.
    pub flp_path: PathBuf,
    #[serde(default)]
    pub note: String,
    /// Snapshot this version is based on. Defaults to the folder's `.flint` record, then the
    /// newest snapshot.
    #[serde(default)]
    pub parent: Option<String>,
    /// Optional audio preview captured by the plugin.
    #[serde(default)]
    pub preview_audio_path: Option<PathBuf>,
    #[serde(default)]
    pub preview_peaks: Vec<f32>,
}

/// Where a pushed snapshot's parent came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParentSource {
    /// An explicit parent was given.
    Explicit,
    /// Read from `.flint/<session_id>.json` in the project folder (written by pull / last push).
    Workspace,
    /// No workspace record; fell back to the newest snapshot in the session.
    Latest,
    /// First snapshot in the session.
    None,
}

/// Result of a push job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PushResult {
    pub snapshot: Snapshot,
    pub new_blobs: usize,
    pub reused_blobs: usize,
    pub total_bytes_ingested: u64,
    /// Samples referenced by the project that were not found on disk (not uploaded).
    pub missing_samples: Vec<String>,
    pub parent_source: ParentSource,
    /// True when someone else pushed after your parent: this push starts a parallel branch.
    pub diverged_from_latest: bool,
    /// Newest snapshot in the session at push time (before this push).
    pub latest_snapshot_id: Option<String>,
}

/// `POST /sessions/{id}/pull` (runs as a job).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequest {
    /// Snapshot to pull. Defaults to the newest.
    #[serde(default)]
    pub snapshot_id: Option<String>,
    /// Folder the version is written into (as `<out_dir>/<snapshot_id>[-N]/`). Defaults to
    /// `Documents/FLint/<session name>` (the first 12 characters of the session ID if the
    /// session has no name yet).
    #[serde(default)]
    pub out_dir: Option<PathBuf>,
    /// How long to keep trying to download missing files. Default 30, at most 3600.
    #[serde(default)]
    pub wait_secs: Option<u64>,
    /// Rewrite sample paths inside the pulled `.flp`. Default true.
    #[serde(default = "default_true")]
    pub rewrite_sample_paths: bool,
    /// Pull into this binding's project instead of a new folder (a working-copy pull): the
    /// bound `.flp` is backed up to `.flint/backups/` and replaced in place, and the folder's
    /// base becomes the pulled version. When the binding does not exist yet (a collaborator
    /// who just joined), the project is written into `out_dir` (required then) and the binding
    /// is created for it.
    #[serde(default)]
    pub binding_id: Option<String>,
}

impl Default for PullRequest {
    fn default() -> Self {
        Self {
            snapshot_id: None,
            out_dir: None,
            wait_secs: None,
            rewrite_sample_paths: true,
            binding_id: None,
        }
    }
}

fn default_true() -> bool {
    true
}

/// Result of a pull job.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PullResult {
    pub snapshot: Snapshot,
    pub output_dir: PathBuf,
    pub flp_path: PathBuf,
    pub files_written: usize,
    /// Files that had to be downloaded from peers during this pull.
    pub downloaded_blobs: usize,
    /// How many sample paths inside the `.flp` were rewritten to point at the pulled files.
    pub rewritten_sample_paths: usize,
    /// Untouched copy of the `.flp` as pushed (only when paths were rewritten).
    pub original_flp_path: Option<PathBuf>,
    /// True when the version replaced the bound project in place (a working-copy pull).
    #[serde(default)]
    pub in_place: bool,
    /// Backup of the `.flp` that was replaced (working-copy pull; `None` on a first checkout).
    #[serde(default)]
    pub backup_id: Option<String>,
    /// Samples already on this computer with the same content, used where they are instead
    /// of being copied again.
    #[serde(default)]
    pub reused_local_samples: usize,
    /// FLint instances saved in the pulled `.flp`. Empty: the version was saved without FLint,
    /// so the project will not reconnect by itself after it is reopened.
    #[serde(default)]
    pub flint_instances: Vec<FlintInstance>,
}

/// `POST /sessions/{id}/sync` (runs as a job).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRequest {
    /// Download the files of every snapshot, not just the newest.
    #[serde(default)]
    pub all: bool,
    /// Default 30.
    #[serde(default)]
    pub wait_secs: Option<u64>,
}

/// Result of a sync job (and part of a join job).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrefetchReport {
    pub requested: usize,
    pub already_local: usize,
    pub downloaded: usize,
    /// Hashes no reachable peer could provide before the deadline.
    pub unavailable: Vec<String>,
}

/// `POST /sessions/{id}/prune`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PruneRequest {
    /// Number of newest snapshots whose files are kept.
    pub keep: usize,
    #[serde(default)]
    pub dry_run: bool,
}

/// `POST /sessions/{id}/prune` response.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PruneReport {
    pub kept_snapshots: usize,
    pub pruned_snapshots: usize,
    /// FLint tags released; their files are deleted on the next garbage-collection run.
    pub released_blobs: usize,
    /// Files still pinned by legacy `blobs/<hash>` doc entries from sessions created before
    /// v0.2.1. These cannot be freed by prune (rotate the session to start clean).
    pub legacy_pinned_blobs: usize,
    pub dry_run: bool,
}

/// Contents of `.flint/<session_id>.json`: which snapshot a working folder is based on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceRecord {
    pub session_id: String,
    pub base_snapshot_id: String,
    pub updated_at: u64,
    /// Set when FLint replaced the project file (pull or restore) and FL Studio still has to
    /// reopen it. Cleared when the project is reopened or a save shows the new version.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pending_reload: Option<PendingReload>,
}

/// The project file was replaced on disk while FL Studio may still have the old version open.
/// Until it is reopened, saving in FL Studio would write the old project back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingReload {
    /// Snapshot now on disk (`None` after restoring a backup whose base is unknown).
    pub snapshot_id: Option<String>,
    /// Backup of the file that was replaced (`None` on a first checkout).
    pub backup_id: Option<String>,
    pub reason: BackupReason,
    /// When the file was replaced (unix milliseconds).
    pub since_ms: u64,
    /// Backup of the project FL Studio still has open, when the file was replaced more than
    /// once without a reload in between (pull, then pull again): `backup_id` then holds an
    /// earlier pulled version, not what a save in FL Studio would write back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_backup_id: Option<String>,
}

impl PendingReload {
    /// Backup of the project FL Studio has open (what saving there would write back).
    pub fn open_backup(&self) -> Option<&str> {
        self.open_backup_id.as_deref().or(self.backup_id.as_deref())
    }
}

/// What replaced a project file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupReason {
    Pull,
    Restore,
}

/// One backup in a project's `.flint/backups/` folder (`GET /bindings/{id}/backups`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupInfo {
    /// Unix milliseconds when it was made; the files are `<id>.flp` and `<id>.json`.
    pub backup_id: String,
    /// File name of the project that was backed up.
    pub flp_name: String,
    /// Snapshot the backed-up file was based on, if known.
    pub base_snapshot_id: Option<String>,
    /// Why the file was replaced.
    pub reason: BackupReason,
    /// The snapshot (pull) or backup (restore) that replaced it.
    pub replaced_by: Option<String>,
    pub size: u64,
}

// -----------------------------------------------------------------------------
// Comments, crate, blobs
// -----------------------------------------------------------------------------

/// `POST /sessions/{id}/comments`: add a comment, or update one when `id` is given.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CommentRequest {
    /// Existing comment to update (e.g. to resolve it). Omit to add a new comment.
    #[serde(default)]
    pub id: Option<String>,
    pub snapshot_id: String,
    #[serde(default)]
    pub bar: u32,
    #[serde(default)]
    pub beat: f32,
    #[serde(default)]
    pub time_sec: f64,
    pub text: String,
    #[serde(default)]
    pub resolved: bool,
}

/// `POST /sessions/{id}/crate`: share a local file into the session's crate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrateRequest {
    pub file_path: PathBuf,
    pub kind: CrateItemKind,
    /// Display name. Defaults to the file name.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub bpm: Option<f64>,
    #[serde(default)]
    pub start_bar: Option<u32>,
    #[serde(default)]
    pub length_bars: Option<u32>,
    #[serde(default)]
    pub source_track: Option<String>,
    #[serde(default)]
    pub peaks: Vec<f32>,
}

/// `GET /sessions/{id}/blobs/{hash}/path` response: a local file the plugin can play or
/// drag into FL Studio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlobPathResponse {
    pub path: PathBuf,
}

// -----------------------------------------------------------------------------
// Project bindings (plugin instance <-> session + project file on this machine)
// -----------------------------------------------------------------------------

/// A plugin instance's link to a session and a project file **on this machine**.
///
/// The plugin generates a random `binding_id` once and saves it in its state (inside the
/// `.flp`). The session ID is never saved in the `.flp`, because it is a read key (see
/// ARCHITECTURE §7). When the same `.flp` is opened on another computer, that daemon has no
/// binding with this ID (`404 not_found`), so the plugin asks the user to join the session and
/// then creates the binding there with the same ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    pub binding_id: String,
    pub session_id: String,
    /// Absolute path of the bound `.flp`. The daemon watches it for saves.
    pub flp_path: PathBuf,
    pub created_at: u64,
    pub updated_at: u64,
}

/// `PUT /bindings/{binding_id}`: create or move a binding.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BindingRequest {
    pub session_id: String,
    /// Absolute path of the project's `.flp`.
    pub flp_path: PathBuf,
    /// Sent by the plugin when FL Studio has just loaded the project: a pending reload (the
    /// file was replaced by a pull or restore) is then done.
    #[serde(default)]
    pub project_opened: bool,
}

/// `POST /bindings/{binding_id}/restore`: put a backup back as the project file. The current
/// file is backed up first, so a restore can itself be undone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreRequest {
    pub backup_id: String,
}

/// `POST /bindings/{binding_id}/reload-state`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReloadStateRequest {
    pub action: ReloadStateAction,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReloadStateAction {
    /// FL Studio saved the old project over a pulled version and the user keeps it: the
    /// folder goes back to the base it had before the pull.
    KeepLocal,
    /// Forget the pending reload without changing anything else.
    Dismiss,
}

/// `GET /bindings/{binding_id}` and the response to `PUT`: the binding plus what a push from
/// it would record right now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectStatus {
    pub binding: Binding,
    /// False when the `.flp` was moved or deleted.
    pub flp_exists: bool,
    /// Snapshot a push would be based on (the folder's `.flint` record, else the newest).
    pub base_snapshot_id: Option<String>,
    /// Newest snapshot in the session.
    pub latest_snapshot_id: Option<String>,
    /// Someone pushed after `base_snapshot_id`: a push now starts a parallel branch.
    pub behind_latest: bool,
    /// Musical changes in the saved `.flp` since `base_snapshot_id` ("unpushed changes").
    /// Empty: nothing to push. `None`: could not be computed (see `error`).
    pub unpushed_changes: Option<Vec<String>>,
    /// Why `unpushed_changes` is missing (e.g. the `.flp` could not be parsed).
    pub error: Option<String>,
    /// FLint replaced the file (pull or restore) and FL Studio has not reopened it yet.
    #[serde(default)]
    pub reload_required: Option<PendingReload>,
    /// Whether FLint is saved in the `.flp` (pushing a project without it gives
    /// collaborators a file that does not reconnect). `None` when it could not be read.
    #[serde(default)]
    pub flint_saved: Option<bool>,
    /// Display name of whoever pushed `latest_snapshot_id`.
    #[serde(default)]
    pub latest_author: Option<String>,
}

// -----------------------------------------------------------------------------
// Settings
// -----------------------------------------------------------------------------

/// `GET /settings` and the response to `PUT /settings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonSettings {
    /// After each push and each new version from a collaborator, keep the files of only the
    /// newest N snapshots of that session on this machine (history is never deleted, and
    /// older versions re-download on pull). `0` turns automatic pruning off. Default 20.
    pub auto_prune_keep: usize,
    /// Start the daemon when this user logs in (Windows: per-user Run entry; macOS: per-user
    /// LaunchAgent). Reflects the actual OS state.
    pub auto_start: bool,
    /// False when auto-start can't be managed on this OS / install.
    pub auto_start_supported: bool,
    /// Folder holding the daemon's log files.
    pub log_dir: PathBuf,
}

/// `PUT /settings`: change any subset of the settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SettingsUpdate {
    #[serde(default)]
    pub auto_prune_keep: Option<usize>,
    #[serde(default)]
    pub auto_start: Option<bool>,
}

// -----------------------------------------------------------------------------
// Jobs
// -----------------------------------------------------------------------------

/// Long operations (push, pull, sync, join) return [`JobAccepted`] at once and report their
/// outcome through `GET /jobs/{id}` and the `job_updated` WebSocket event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobAccepted {
    pub job_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobKind {
    Push,
    Pull,
    Sync,
    Join,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobStatus {
    Running,
    Succeeded,
    Failed,
}

/// Result of a join job.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinResult {
    pub snapshots_synced: usize,
    /// Files of the newest version downloaded while the inviter was online.
    pub prefetch: PrefetchReport,
}

/// Output of a finished job, keyed by kind: `{"push": {...}}`, `{"pull": {...}}`, ...
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobOutput {
    Push(PushResult),
    Pull(PullResult),
    Sync(PrefetchReport),
    Join(JoinResult),
}

/// `GET /jobs/{id}`, one entry of `GET /jobs`, and the payload of `job_updated`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JobInfo {
    pub job_id: String,
    pub kind: JobKind,
    pub session_id: String,
    pub status: JobStatus,
    pub started_at: u64,
    pub finished_at: Option<u64>,
    /// Set when `status` is `succeeded`.
    pub output: Option<JobOutput>,
    /// Set when `status` is `failed`.
    pub error: Option<ApiError>,
}
