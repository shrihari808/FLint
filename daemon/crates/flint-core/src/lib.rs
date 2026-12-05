//! Shared domain types for FLint (manifests, musical diffs, snapshots, comments, and crate items),
//! plus the daemon's localhost API contract in [`api`].

pub mod api;

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// The first `n` characters of `s`, for short ids in names and messages. Never splits a
/// multi-byte character, so it is safe on ids that came from a collaborator or an API caller.
pub fn short(s: &str, n: usize) -> &str {
    match s.char_indices().nth(n) {
        Some((idx, _)) => &s[..idx],
        None => s,
    }
}

#[cfg(test)]
mod short_tests {
    use super::short;

    #[test]
    fn never_splits_a_character() {
        assert_eq!(short("abcdefghij", 8), "abcdefgh");
        assert_eq!(short("abc", 8), "abc");
        assert_eq!(short("", 8), "");
        assert_eq!(short("\u{3000}\u{3000}abc", 2), "\u{3000}\u{3000}");
    }
}

/// Normalized summary extracted from an FL Studio `.flp` project file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProjectManifest {
    pub fl_version: String,
    pub title: String,
    pub data_path: Option<String>,
    pub bpm: f64,
    pub time_sig_num: u8,
    pub time_sig_den: u8,
    pub ppq: u16,
    pub channels: Vec<ChannelInfo>,
    pub mixer_inserts: Vec<MixerInsertInfo>,
    pub patterns: Vec<PatternInfo>,
    pub samples: Vec<String>,
    /// Playlist arrangements (clip placement). Missing in manifests written before v0.2.1.
    #[serde(default)]
    pub arrangements: Vec<ArrangementInfo>,
    /// FLint plugin instances saved in the project. `None` in manifests written before
    /// 0.3.0-beta.3, which never looked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flint_instances: Option<Vec<FlintInstance>>,
}

impl ProjectManifest {
    /// Whether FLint is saved in this project; `None` when the manifest predates the check.
    pub fn flint_saved(&self) -> Option<bool> {
        self.flint_instances.as_ref().map(|v| !v.is_empty())
    }
}

/// A FLint plugin instance found in a saved project, read from its plugin state
/// (`<FLintState bindingId=".." role=".."/>`, written by the plugin's `getStateInformation`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FlintInstance {
    pub binding_id: String,
    pub role: String,
}

/// The rule every binding id follows (the daemon's `/bindings/{id}` and the plugin's ids):
/// 8 to 64 characters of `A-Z a-z 0-9 _ -`.
pub fn is_valid_binding_id(id: &str) -> bool {
    (8..=64).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

impl Default for ProjectManifest {
    fn default() -> Self {
        Self {
            fl_version: String::new(),
            title: String::new(),
            data_path: None,
            bpm: 130.0,
            time_sig_num: 4,
            time_sig_den: 4,
            ppq: 96,
            channels: Vec::new(),
            mixer_inserts: Vec::new(),
            patterns: Vec::new(),
            samples: Vec::new(),
            arrangements: Vec::new(),
            flint_instances: None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelInfo {
    pub index: u16,
    pub name: String,
    /// Native plugin or "Fruity Wrapper" (if hosting a third-party VST).
    pub plugin_name: Option<String>,
    /// Resolved third-party VST2/VST3 name when hosted inside Fruity Wrapper.
    pub wrapped_plugin_name: Option<String>,
    pub sample_path: Option<String>,
    /// Short BLAKE3 hash of the channel's saved plugin state (detects "settings changed").
    #[serde(default)]
    pub plugin_state_hash: Option<String>,
    /// Short hash of an automation clip's points (`None` for other channels, or pushed by an
    /// older daemon).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automation_hash: Option<String>,
}

impl ChannelInfo {
    /// Returns the effective plugin name (preferring the unwrapped VST name when present).
    pub fn effective_plugin_name(&self) -> Option<&str> {
        self.wrapped_plugin_name
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| self.plugin_name.as_deref().filter(|s| !s.is_empty()))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MixerInsertInfo {
    pub index: u16,
    pub name: String,
    pub fx_plugins: Vec<String>,
    /// Short BLAKE3 hash of each FX slot's saved state, parallel to `fx_plugins`
    /// (empty string when the slot had no state chunk).
    #[serde(default)]
    pub fx_state_hashes: Vec<String>,
    /// Fader level as FL Studio stores it (`None`: not read, e.g. pushed by an older daemon).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<i32>,
    /// Pan as FL Studio stores it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pan: Option<i32>,
    /// Short hash of the insert's other mixer settings (EQ, effect slot on/off and mix, stereo
    /// separation; not routing).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mixer_params_hash: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatternInfo {
    pub index: u16,
    pub name: String,
    pub note_count: usize,
    pub notes_hash: String,
}

/// One playlist arrangement. FL Studio 12.9+ projects can contain several.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArrangementInfo {
    pub index: u16,
    pub name: String,
    /// Size in bytes of the raw playlist-items chunk (a rough proxy for clip count).
    pub playlist_bytes: usize,
    /// Short BLAKE3 hash of the playlist-items chunk ("" when the arrangement is empty).
    pub playlist_hash: String,
}

/// Semantic musical diff between two `ProjectManifest` versions.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MusicalDiff {
    pub summary_lines: Vec<String>,
    pub bpm_changed: Option<(f64, f64)>,
    pub time_sig_changed: Option<((u8, u8), (u8, u8))>,
    pub fl_version_changed: Option<(String, String)>,
    pub added_channels: Vec<String>,
    pub removed_channels: Vec<String>,
    pub added_plugins: Vec<String>,
    pub removed_plugins: Vec<String>,
    pub added_patterns: Vec<String>,
    pub removed_patterns: Vec<String>,
    pub modified_patterns: Vec<String>,
    pub added_samples: Vec<String>,
    pub removed_samples: Vec<String>,
    /// Plugins whose saved state changed (knob tweaks, preset changes).
    #[serde(default)]
    pub changed_plugin_settings: Vec<String>,
    /// Arrangements whose playlist (clip placement) changed.
    #[serde(default)]
    pub edited_arrangements: Vec<String>,
}

impl MusicalDiff {
    pub fn is_empty(&self) -> bool {
        self.summary_lines.is_empty()
    }
}

/// Environment advertised by each collaborator in the P2P session.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeerEnvironment {
    pub node_id: String,
    pub display_name: String,
    pub fl_version: Option<String>,
    pub installed_plugins: Vec<String>,
    pub updated_at: u64,
    /// The shared-document author that writes this record (hex), and `node_sig`: that author
    /// id signed with the node's key. Together they prove the record under `peers/<node_id>`
    /// was written by that node, so nobody can take another collaborator's name. Missing in
    /// records written before 0.3.0-beta.3.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_sig: Option<String>,
}

/// Result of checking a project's plugins against a collaborator's environment.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompatibilityReport {
    pub peer_display_name: String,
    pub missing_plugins: Vec<MissingPluginWarning>,
    pub fl_version_mismatch: Option<String>,
}

impl CompatibilityReport {
    pub fn is_compatible(&self) -> bool {
        self.missing_plugins.is_empty() && self.fl_version_mismatch.is_none()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MissingPluginWarning {
    pub plugin_name: String,
    pub location: String,
}

/// A versioned project snapshot stored in `iroh-docs` referencing BLAKE3 blobs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub id: String,
    pub parent_ids: Vec<String>,
    pub author: String,
    pub created_at: u64,
    pub note: String,
    pub flp_blob: String,
    pub flp_filename: String,
    pub manifest: ProjectManifest,
    pub diff_summary: Vec<String>,
    /// Map of project-relative sample path -> BLAKE3 hash in `iroh-blobs`.
    pub assets: BTreeMap<String, String>,
    pub preview_audio_blob: Option<String>,
    pub preview_peaks: Vec<f32>,
    /// Iroh endpoint ID of the machine that pushed this snapshot (first place to fetch blobs from).
    #[serde(default)]
    pub author_node_id: String,
    /// Sample paths referenced by the `.flp` that could not be found on the pusher's disk,
    /// so they are NOT included in `assets`.
    #[serde(default)]
    pub missing_samples: Vec<String>,
    /// Map of the raw sample path as written inside the `.flp` -> key in `assets`.
    /// Used on pull to rewrite the `.flp` so FL Studio finds the pulled samples.
    #[serde(default)]
    pub sample_paths: BTreeMap<String, String>,
}

impl Snapshot {
    /// Every blob hash this snapshot needs on disk to be fully materialized.
    pub fn referenced_blobs(&self) -> Vec<String> {
        let mut out = vec![self.flp_blob.clone()];
        out.extend(self.assets.values().cloned());
        if let Some(p) = &self.preview_audio_blob {
            out.push(p.clone());
        }
        out.sort();
        out.dedup();
        out
    }
}

/// A bar/beat-locked mix comment pinned to a snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Comment {
    pub id: String,
    pub snapshot_id: String,
    pub author: String,
    pub bar: u32,
    pub beat: f32,
    pub time_sec: f64,
    pub text: String,
    pub resolved: bool,
    pub created_at: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CrateItemKind {
    Stem,
    Midi,
    Preset,
}

/// A stem, MIDI clip, or preset shared in the live drag-and-drop crate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrateItem {
    pub id: String,
    pub author: String,
    pub kind: CrateItemKind,
    pub name: String,
    pub bpm: Option<f64>,
    pub start_bar: Option<u32>,
    pub length_bars: Option<u32>,
    pub source_track: Option<String>,
    pub blob: String,
    pub peaks: Vec<f32>,
    pub created_at: u64,
}

/// Real-time events pushed from `flint-daemon` to `FLint.vst3` over the `/events` WebSocket,
/// one JSON text message each, tagged by `type` (e.g. `{"type":"snapshot_received", ...}`).
///
/// Clients must ignore unknown `type`s: new events can be added without an API version bump.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DaemonEvent {
    /// A collaborator connected to or disconnected from this daemon for a session.
    PeerPresence {
        session_id: String,
        node_id: String,
        display_name: String,
        online: bool,
        /// This daemon is downloading files from the peer.
        #[serde(default)]
        syncing: bool,
    },
    /// A snapshot record is now readable on this machine (pushed here or synced from a peer).
    /// Its files may still be downloading; refresh `GET /sessions/{id}/state`.
    SnapshotReceived {
        session_id: String,
        snapshot_id: String,
        /// True when it came from another machine.
        #[serde(default)]
        remote: bool,
    },
    /// Files are downloading for a session (pull, sync, auto-prefetch, blob path). Sent when
    /// the source peer changes and at most every 250 ms otherwise; `finished: true` once the
    /// download ends. The total size isn't known in advance, so show bytes and file count.
    SyncProgress {
        session_id: String,
        /// Peer being downloaded from, if one is connected.
        peer_node_id: Option<String>,
        /// Files in this download.
        files: usize,
        bytes_done: u64,
        finished: bool,
    },
    /// A comment was added or updated (e.g. resolved).
    CommentAdded {
        session_id: String,
        comment_id: String,
    },
    CrateItemAdded {
        session_id: String,
        item_id: String,
    },
    /// A bound `.flp` was saved. `diff_summary` = unpushed changes against the folder's base
    /// version (empty: nothing to push). `GET /bindings/{binding_id}` has the full status.
    FlpModifiedOnDisk {
        session_id: String,
        flp_path: String,
        diff_summary: Vec<String>,
        #[serde(default)]
        binding_id: String,
    },
    /// FL Studio saved the old project over a version FLint had just written (a pull or a
    /// restore), because the project was not reopened first. The plugin offers to put the
    /// version back (pull it again) or keep what was saved.
    PullOverwritten {
        session_id: String,
        binding_id: String,
        /// Version FLint had written (after a pull: pull it again to put it back).
        snapshot_id: Option<String>,
        /// After a restore: the backup to restore again to put it back.
        #[serde(default)]
        restore_backup_id: Option<String>,
        flp_path: String,
    },
    /// A `.flp` in a watched folder was saved with a FLint in it whose binding points at another,
    /// older file: a Save As copy next to the project, or another copy of the project elsewhere
    /// (one FLint pulled, one in the user's own folder). Push still uploads the bound file and
    /// saves of the copy are not unpushed changes, so the plugin offers to switch to the copy.
    ProjectCopyDetected {
        session_id: String,
        binding_id: String,
        bound_flp: String,
        copy_flp: String,
    },
    /// A job started or finished. Carries the full job, including its output or error.
    JobUpdated {
        // Boxed: a job carries its full output, much larger than the other events.
        job: Box<api::JobInfo>,
    },
    /// A session was created, joined or rotated on this machine: refresh `GET /sessions`.
    SessionsChanged,
    /// This client fell behind and `count` events were dropped: refresh all state.
    EventsDropped {
        count: u64,
    },
}
