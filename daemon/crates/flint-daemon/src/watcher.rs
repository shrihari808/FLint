//! Watches bound `.flp` files for saves (FL Studio's Ctrl+S).
//!
//! Each bound project's folder is watched non-recursively, so FL Studio's autosaves in its
//! `Backup` subfolder are ignored. Change notifications go to a channel; the server debounces
//! them (FL writes a project in several steps) before reading the file.

use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tokio::sync::mpsc;

pub struct ProjectWatcher {
    watcher: Mutex<RecommendedWatcher>,
    state: Mutex<WatchState>,
}

#[derive(Default)]
struct WatchState {
    /// Normalized `.flp` path -> bindings that point at it.
    by_file: HashMap<String, HashSet<String>>,
    /// binding_id -> (normalized `.flp` path, watched folder).
    by_binding: HashMap<String, (String, PathBuf)>,
    /// Watched folder -> how many bound files are in it.
    dirs: HashMap<PathBuf, usize>,
}

impl ProjectWatcher {
    /// Start the OS file watcher. Every changed path is sent on the returned channel.
    pub fn new() -> notify::Result<(Self, mpsc::UnboundedReceiver<PathBuf>)> {
        let (tx, rx) = mpsc::unbounded_channel();
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let event = match res {
                Ok(event) => event,
                Err(err) => {
                    tracing::warn!("file watcher error: {err}");
                    return;
                }
            };
            if event.need_rescan() {
                // The OS dropped or merged events (macOS then reports the folder, not the
                // file): `bindings_for` maps a watched folder to every project in it.
                tracing::info!("file watcher asked for a rescan: {:?}", event.paths);
            }
            if matches!(event.kind, EventKind::Access(_)) {
                return;
            }
            for path in event.paths {
                let _ = tx.send(path);
            }
        })?;
        Ok((
            Self {
                watcher: Mutex::new(watcher),
                state: Mutex::new(WatchState::default()),
            },
            rx,
        ))
    }

    /// Watch `flp_path` for `binding_id` (replacing what that binding watched before).
    pub fn watch(&self, binding_id: &str, flp_path: &Path) -> notify::Result<()> {
        self.unwatch(binding_id);
        let Some(dir) = canonical_dir(flp_path) else {
            return Err(notify::Error::path_not_found().add_path(flp_path.to_path_buf()));
        };
        let Some(key) = normalize(flp_path) else {
            return Err(notify::Error::path_not_found().add_path(flp_path.to_path_buf()));
        };
        let mut state = self.state.lock().unwrap();
        let count = state.dirs.entry(dir.clone()).or_insert(0);
        if *count == 0 {
            self.watcher
                .lock()
                .unwrap()
                .watch(&dir, RecursiveMode::NonRecursive)?;
        }
        *count += 1;
        state
            .by_file
            .entry(key.clone())
            .or_default()
            .insert(binding_id.to_string());
        state.by_binding.insert(binding_id.to_string(), (key, dir));
        Ok(())
    }

    /// Stop watching for `binding_id` (no-op if it wasn't watched).
    pub fn unwatch(&self, binding_id: &str) {
        let mut state = self.state.lock().unwrap();
        let Some((key, dir)) = state.by_binding.remove(binding_id) else {
            return;
        };
        if let Some(set) = state.by_file.get_mut(&key) {
            set.remove(binding_id);
            if set.is_empty() {
                state.by_file.remove(&key);
            }
        }
        let gone = match state.dirs.get_mut(&dir) {
            Some(count) => {
                *count = count.saturating_sub(1);
                *count == 0
            }
            None => false,
        };
        if gone {
            state.dirs.remove(&dir);
            let _ = self.watcher.lock().unwrap().unwatch(&dir);
        }
    }

    /// Bindings whose `.flp` is `changed_path`, or every binding in it when `changed_path` is
    /// a watched folder (the OS reports the folder when it merged or dropped file events).
    pub fn bindings_for(&self, changed_path: &Path) -> Vec<String> {
        // Resolve the paths before taking the lock (both touch the file system).
        let key = normalize(changed_path);
        let as_dir = std::fs::canonicalize(changed_path).ok();
        let state = self.state.lock().unwrap();
        if let Some(set) = key.and_then(|key| state.by_file.get(&key)) {
            return set.iter().cloned().collect();
        }
        let Some(dir) = as_dir.filter(|d| state.dirs.contains_key(d)) else {
            return Vec::new();
        };
        state
            .by_binding
            .iter()
            .filter(|(_, (_, watched))| *watched == dir)
            .map(|(id, _)| id.clone())
            .collect()
    }
}

/// Whether two paths name the same file, however they are spelled. A path whose folder does
/// not exist only matches itself.
pub fn same_file(a: &Path, b: &Path) -> bool {
    match (normalize(a), normalize(b)) {
        (Some(a), Some(b)) => a == b,
        _ => a == b,
    }
}

/// The folder holding `file`, resolved (symlinks, `..`): `/var/...` and `/private/var/...` on
/// macOS, or `C:\x\..\y` and `C:\y`, must compare equal.
fn canonical_dir(file: &Path) -> Option<PathBuf> {
    let parent = file.parent().filter(|p| !p.as_os_str().is_empty())?;
    std::fs::canonicalize(parent).ok()
}

/// Comparable form of a file path: canonical folder + file name, lower-cased on the
/// case-insensitive file systems of Windows and macOS. `None` if the folder doesn't exist.
fn normalize(file: &Path) -> Option<String> {
    let name = file.file_name()?;
    let full = canonical_dir(file)?
        .join(name)
        .to_string_lossy()
        .to_string();
    Some(if cfg!(any(windows, target_os = "macos")) {
        full.to_lowercase()
    } else {
        full
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[tokio::test]
    async fn saving_a_bound_file_is_reported_and_unwatch_stops_it() {
        let dir = std::env::temp_dir().join(format!("flint_watch_{}", ulid::Ulid::new()));
        std::fs::create_dir_all(dir.join("Backup")).unwrap();
        let flp = dir.join("Track.flp");
        std::fs::write(&flp, b"v1").unwrap();

        let (watcher, mut rx) = ProjectWatcher::new().unwrap();
        watcher.watch("binding-one", &flp).unwrap();
        watcher.watch("binding-two", &flp).unwrap();

        // Paths are matched however they are spelled.
        let mut ids = watcher.bindings_for(&dir.join(".").join("Track.flp"));
        ids.sort();
        assert_eq!(ids, vec!["binding-one", "binding-two"]);
        if cfg!(any(windows, target_os = "macos")) {
            assert_eq!(watcher.bindings_for(&dir.join("TRACK.FLP")).len(), 2);
        }
        assert!(watcher.bindings_for(&dir.join("Other.flp")).is_empty());
        // macOS reports the folder when it merged events: every project in it may have changed.
        assert_eq!(watcher.bindings_for(&dir).len(), 2);
        assert!(watcher.bindings_for(&dir.join("Backup")).is_empty());

        std::fs::write(&flp, b"v2").unwrap();
        let reported = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let path = rx.recv().await.expect("watcher alive");
                if !watcher.bindings_for(&path).is_empty() {
                    break;
                }
            }
        })
        .await;
        assert!(reported.is_ok(), "save was not reported");

        watcher.unwatch("binding-one");
        watcher.unwatch("binding-two");
        assert!(watcher.bindings_for(&flp).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
