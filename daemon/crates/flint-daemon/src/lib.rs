//! Library half of `flint-daemon`: the localhost API server and the helpers the CLI shares
//! with it. The binary (`main.rs`) is a thin CLI on top.

pub mod lifecycle;
pub mod profile;
pub mod server;
pub mod store;
pub mod watcher;

use directories::ProjectDirs;
use flint_core::PeerEnvironment;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// FLint's local storage directory: the `--data-dir` override, else the OS app-data folder:
/// `%LOCALAPPDATA%\FLint\FLint\data` on Windows, `~/Library/Application Support/dev.FLint.FLint`
/// on macOS, `~/.local/share/flint` on Linux.
pub fn resolve_data_dir(override_dir: Option<PathBuf>) -> PathBuf {
    if let Some(dir) = override_dir {
        return dir;
    }
    if let Some(proj) = ProjectDirs::from("dev", "FLint", "FLint") {
        return proj.data_local_dir().to_path_buf();
    }
    PathBuf::from(".flint-data")
}

/// The environment record this machine publishes into each session (`peers/<node_id>/env`).
pub fn local_peer_env(
    node_id: String,
    display_name: &str,
    installed_plugins: Vec<String>,
) -> PeerEnvironment {
    PeerEnvironment {
        node_id,
        display_name: display_name.to_string(),
        fl_version: None,
        installed_plugins,
        updated_at: unix_now(),
    }
}

pub(crate) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
