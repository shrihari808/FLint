//! Backups of a project's `.flp`, kept in `<project folder>/.flint/backups/` before FLint
//! replaces the file (a working-copy pull or a restore). Each backup is `<id>.flp` plus a
//! `<id>.json` description, where the id is the time it was made in unix milliseconds.

use crate::{SyncError, WORKSPACE_DIR};
use flint_core::api::{BackupInfo, BackupReason};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Backups kept per project file; older ones are deleted when a new one is made.
pub const BACKUPS_KEPT: usize = 20;

const BACKUPS_DIR: &str = "backups";

pub(crate) fn backups_dir(project_dir: &Path) -> PathBuf {
    project_dir.join(WORKSPACE_DIR).join(BACKUPS_DIR)
}

fn is_backup_id(id: &str) -> bool {
    (1..=20).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_digit())
}

pub(crate) fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Copy `flp_path` into the backups folder and delete the oldest backups of that file beyond
/// [`BACKUPS_KEPT`].
pub(crate) fn create_backup(
    project_dir: &Path,
    flp_path: &Path,
    base_snapshot_id: Option<&str>,
    reason: BackupReason,
    replaced_by: Option<&str>,
) -> Result<BackupInfo, SyncError> {
    let dir = backups_dir(project_dir);
    std::fs::create_dir_all(&dir)?;
    let mut ms = unix_ms();
    while dir.join(format!("{ms}.flp")).exists() || dir.join(format!("{ms}.json")).exists() {
        ms += 1;
    }
    let backup_id = ms.to_string();
    let flp_name = file_name(flp_path);
    let size = std::fs::copy(flp_path, dir.join(format!("{backup_id}.flp")))?;
    let info = BackupInfo {
        backup_id: backup_id.clone(),
        flp_name: flp_name.clone(),
        base_snapshot_id: base_snapshot_id.map(str::to_string),
        reason,
        replaced_by: replaced_by.map(str::to_string),
        size,
    };
    std::fs::write(
        dir.join(format!("{backup_id}.json")),
        serde_json::to_vec_pretty(&info)?,
    )?;
    for old in list_backups(project_dir, &flp_name)
        .into_iter()
        .skip(BACKUPS_KEPT)
    {
        let _ = std::fs::remove_file(dir.join(format!("{}.flp", old.backup_id)));
        let _ = std::fs::remove_file(dir.join(format!("{}.json", old.backup_id)));
    }
    Ok(info)
}

/// Backups of the project file named `flp_name`, newest first.
pub fn list_backups(project_dir: &Path, flp_name: &str) -> Vec<BackupInfo> {
    let dir = backups_dir(project_dir);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut found: Vec<BackupInfo> = entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let path = e.path();
            let id = path.file_stem()?.to_str()?.to_string();
            if path.extension()? != "json" || !is_backup_id(&id) {
                return None;
            }
            let info: BackupInfo = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
            let usable = info.backup_id == id
                && info.flp_name.eq_ignore_ascii_case(flp_name)
                && dir.join(format!("{id}.flp")).is_file();
            usable.then_some(info)
        })
        .collect();
    found.sort_by_key(|b| std::cmp::Reverse(b.backup_id.parse::<u64>().unwrap_or(0)));
    found
}

/// One backup of `flp_name` and the path of its copy of the file.
#[allow(dead_code)] // used by restore, added next
pub(crate) fn find_backup(
    project_dir: &Path,
    flp_name: &str,
    backup_id: &str,
) -> Result<(BackupInfo, PathBuf), SyncError> {
    if !is_backup_id(backup_id) {
        return Err(SyncError::BadRequest(format!(
            "invalid backup id '{backup_id}'"
        )));
    }
    let info = list_backups(project_dir, flp_name)
        .into_iter()
        .find(|b| b.backup_id == backup_id)
        .ok_or_else(|| {
            SyncError::NotFound(format!("backup {backup_id} of {flp_name} not found"))
        })?;
    let path = backups_dir(project_dir).join(format!("{backup_id}.flp"));
    Ok((info, path))
}

/// Replace `dest` with `bytes` in one step: write a temporary file in the project's `.flint`
/// folder (same drive), then rename it over `dest`. On failure `dest` is left as it was.
pub(crate) fn replace_file(dest: &Path, bytes: &[u8]) -> Result<(), SyncError> {
    let project_dir = dest
        .parent()
        .ok_or_else(|| SyncError::BadRequest(format!("{} has no folder", dest.display())))?;
    let staging_dir = project_dir.join(WORKSPACE_DIR);
    std::fs::create_dir_all(&staging_dir)?;
    let staging = staging_dir.join(format!("{}.{}.tmp", file_name(dest), unix_ms()));
    std::fs::write(&staging, bytes)?;
    if let Err(err) = std::fs::rename(&staging, dest) {
        let _ = std::fs::remove_file(&staging);
        return Err(SyncError::Io(std::io::Error::new(
            err.kind(),
            format!(
                "could not replace {}: {err}. The file was not changed",
                dest.display()
            ),
        )));
    }
    Ok(())
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_project(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("flint-backups-{name}-{}", unix_ms()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn keeps_the_newest_backups_of_each_file() {
        let dir = temp_project("keep");
        let song = dir.join("song.flp");
        let other = dir.join("other.flp");
        std::fs::write(&other, b"other").unwrap();
        create_backup(&dir, &other, None, BackupReason::Pull, None).unwrap();
        for i in 0..(BACKUPS_KEPT + 3) {
            std::fs::write(&song, format!("version {i}")).unwrap();
            create_backup(&dir, &song, Some("base"), BackupReason::Pull, Some("snap")).unwrap();
        }
        let kept = list_backups(&dir, "song.flp");
        assert_eq!(kept.len(), BACKUPS_KEPT);
        // Newest first, and the oldest three are gone.
        let newest = std::fs::read(backups_dir(&dir).join(format!("{}.flp", kept[0].backup_id)));
        assert_eq!(
            newest.unwrap(),
            format!("version {}", BACKUPS_KEPT + 2).as_bytes()
        );
        let oldest = std::fs::read(
            backups_dir(&dir).join(format!("{}.flp", kept[BACKUPS_KEPT - 1].backup_id)),
        );
        assert_eq!(oldest.unwrap(), b"version 3");
        // Another file's backups are not touched.
        assert_eq!(list_backups(&dir, "other.flp").len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn find_backup_rejects_ids_that_are_not_backup_ids() {
        let dir = temp_project("ids");
        for bad in ["", "../x", "12a", "1.flp", "123456789012345678901"] {
            assert!(matches!(
                find_backup(&dir, "song.flp", bad),
                Err(SyncError::BadRequest(_))
            ));
        }
        assert!(matches!(
            find_backup(&dir, "song.flp", "123"),
            Err(SyncError::NotFound(_))
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn replace_file_swaps_contents_and_leaves_no_temp_file() {
        let dir = temp_project("replace");
        let song = dir.join("song.flp");
        std::fs::write(&song, b"old").unwrap();
        replace_file(&song, b"new").unwrap();
        assert_eq!(std::fs::read(&song).unwrap(), b"new");
        let leftovers: Vec<_> = std::fs::read_dir(dir.join(WORKSPACE_DIR))
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().is_some_and(|x| x == "tmp"))
            .collect();
        assert!(leftovers.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
