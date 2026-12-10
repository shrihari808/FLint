use crate::backups::{self, unix_ms};
use crate::{SyncError, SyncNode};
use anyhow::Context;
use flint_core::{short, Comment, CrateItem, PeerEnvironment, ProjectManifest, Snapshot};
use futures_lite::StreamExt;
use iroh::{EndpointAddr, EndpointId};
use iroh_blobs::Hash;
use iroh_docs::{
    api::{
        protocol::{AddrInfoOptions, ShareMode},
        Doc,
    },
    engine::LiveEvent,
    store::{DownloadPolicy, Query},
    Capability, CapabilityKind, ContentStatus, DocTicket, NamespaceId,
};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use ulid::Ulid;

const KEY_SESSION_META: &[u8] = b"meta/session";
const KEY_ROTATED_FROM: &[u8] = b"meta/rotated_from";
const PREFIX_PEERS: &[u8] = b"peers/";
const PREFIX_SNAPSHOTS: &[u8] = b"snapshots/";
const PREFIX_COMMENTS: &[u8] = b"comments/";
const PREFIX_CRATE: &[u8] = b"crate/";
/// Sessions created before v0.2.1 registered every file under `blobs/<hash>` in the shared doc.
/// New code no longer writes these (see `ingest_file`), but still reads them for reporting.
const PREFIX_LEGACY_BLOBS: &[u8] = b"blobs/";

/// Largest record content `repair_session` fetches: FLint's records are small JSON documents.
const MAX_RECORD_BYTES: u64 = 1024 * 1024;

/// Name of the hidden folder FLint keeps inside project / pulled folders.
pub const WORKSPACE_DIR: &str = ".flint";

// Result types are part of the daemon's API contract, so they live in `flint-core`.
use flint_core::api::{BackupInfo, BackupReason, PendingReload};
pub use flint_core::api::{
    ParentSource, PrefetchReport, PruneReport, PullResult, PushResult, RotateResult,
    SessionCreated, SessionMeta, WorkspaceRecord,
};

/// Where a working-copy pull writes (see [`SyncNode::pull_into_working_copy`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkingCopyTarget {
    /// Replace this project file (backed up first). Written fresh if it no longer exists.
    File(PathBuf),
    /// First checkout: write the project into this folder under its own file name.
    NewIn(PathBuf),
}

/// How an invite ticket is generated.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShareOptions {
    /// Read-only ticket: the holder can sync and download, but never write. Use for seeders.
    pub read_only: bool,
    /// Leave this machine's IP addresses out of the ticket (relay URL + endpoint ID only).
    /// Connections still work, they just start via the relay before hole-punching.
    pub hide_addresses: bool,
}

#[derive(Debug, Clone, Default)]
pub struct PushOptions {
    pub note: String,
    pub author_display_name: String,
    /// Explicit parent snapshot ID. Overrides the workspace record.
    pub parent: Option<String>,
    pub preview_audio_path: Option<PathBuf>,
    pub preview_peaks: Vec<f32>,
}

#[derive(Debug, Clone)]
pub struct PullOptions {
    /// Snapshot to pull (`None` = newest).
    pub snapshot_id: Option<String>,
    /// How long to keep trying to download missing files from peers.
    pub wait: Duration,
    /// Rewrite sample paths inside the pulled `.flp` so FL Studio finds the pulled samples.
    pub rewrite_sample_paths: bool,
}

impl Default for PullOptions {
    fn default() -> Self {
        Self {
            snapshot_id: None,
            wait: Duration::from_secs(30),
            rewrite_sample_paths: true,
        }
    }
}

/// Which snapshots `prefetch` downloads files for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrefetchScope {
    Latest,
    All,
}

/// Result of [`SyncNode::preview_push`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushPreview {
    /// Snapshot a push from this folder would be based on (`None`: it would be the first).
    pub parent_id: Option<String>,
    pub parent_source: ParentSource,
    /// Newest snapshot in the session.
    pub latest_snapshot_id: Option<String>,
    /// Someone pushed after the parent: a push now would start a parallel branch.
    pub behind_latest: bool,
    /// Musical changes against the parent. Empty: nothing to push.
    pub diff_summary: Vec<String>,
    /// Whether FLint is saved in the project file.
    pub flint_saved: Option<bool>,
    /// Display name of whoever pushed the newest snapshot.
    pub latest_author: Option<String>,
}

/// Result of [`SyncNode::check_pending_reload`] after a save of a working copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReloadCheck {
    /// No pull or restore is waiting for FL Studio to reopen the project.
    NothingPending,
    /// Still waiting: the save is neither the new version nor the replaced one.
    StillPending,
    /// The save contains the new version: the project was reopened. The pending state is cleared.
    Reloaded,
    /// The save is the project that was replaced: FL Studio wrote the old version back.
    /// `restored_backup_id` names the backup to restore again when a restore was overwritten.
    Overwritten {
        pending: PendingReload,
        restored_backup_id: Option<String>,
    },
}

/// Progress of one file download, published on [`SyncNode::subscribe_transfers`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferProgress {
    pub session_id: String,
    /// Peer currently being downloaded from (endpoint ID), if any.
    pub provider: Option<String>,
    /// Number of files in this download.
    pub files: usize,
    /// Bytes received so far in this download.
    pub bytes_done: u64,
    /// The download ended (complete, failed or timed out).
    pub finished: bool,
}

/// A session this machine has joined or created (see [`SyncNode::list_sessions`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalSession {
    pub session_id: String,
    pub writable: bool,
}

/// A change in a session, simplified from iroh-docs' live events (see [`SyncNode::session_events`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionEvent {
    /// An entry was written, here (`remote: false`) or by a peer. `content_ready` is false when
    /// its record is still downloading; a later [`SessionEvent::ContentReady`] with the same
    /// `content_hash` follows once it arrives.
    EntryInserted {
        key: String,
        content_hash: String,
        remote: bool,
        content_ready: bool,
    },
    ContentReady {
        content_hash: String,
    },
    /// A peer connected for this session (endpoint ID).
    NeighborUp(String),
    /// A peer disconnected (endpoint ID).
    NeighborDown(String),
    /// A sync run with a peer finished.
    SyncFinished,
}

impl SyncNode {
    /// Create a new multi-writer FLint collaboration session and return its shareable invite ticket.
    pub async fn create_session(
        &self,
        name: &str,
        author_display_name: &str,
    ) -> Result<SessionCreated, SyncError> {
        let doc = self
            .docs
            .create()
            .await
            .context("failed to create iroh-docs namespace")?;
        doc.set_download_policy(DownloadPolicy::default())
            .await
            .context("failed to set download policy")?;

        let author = self
            .docs
            .author_default()
            .await
            .context("failed to get default doc author")?;

        let meta = SessionMeta {
            name: name.to_string(),
            created_by: author_display_name.to_string(),
            created_at: unix_now(),
        };
        let meta_bytes = serde_json::to_vec(&meta)?;
        doc.set_bytes(author, KEY_SESSION_META.to_vec(), meta_bytes)
            .await
            .context("failed to write session metadata")?;

        let ticket = doc
            .share(ShareMode::Write, self.default_addr_options(false))
            .await
            .context("failed to generate invite ticket")?;

        Ok(SessionCreated {
            session_id: doc.id().to_string(),
            invite_ticket: ticket.to_string(),
            meta,
        })
    }

    /// Generate a fresh invite ticket for an existing session.
    pub async fn share_session(
        &self,
        session_id: &str,
        options: ShareOptions,
    ) -> Result<String, SyncError> {
        let doc = self.open_session_doc(session_id).await?;
        let mode = if options.read_only {
            ShareMode::Read
        } else {
            ShareMode::Write
        };
        let ticket = doc
            .share(mode, self.default_addr_options(options.hide_addresses))
            .await
            .context("failed to share session")?;
        Ok(ticket.to_string())
    }

    /// Join a session from a collaborator's invite ticket and begin syncing.
    pub async fn join_session(&self, ticket_str: &str) -> Result<String, SyncError> {
        let ticket = parse_ticket(ticket_str)?;
        self.import_ticket(ticket).await
    }

    /// Join a session but only ever with read access, even if given a write ticket.
    /// Used by seeders so a compromised seeder machine cannot rewrite session history.
    pub async fn join_session_read_only(
        &self,
        ticket_str: &str,
    ) -> Result<(String, String), SyncError> {
        let ticket = parse_ticket(ticket_str)?;
        let read_only = DocTicket {
            capability: Capability::Read(ticket.capability.id()),
            nodes: ticket.nodes,
        };
        let read_only_str = read_only.to_string();
        let sid = self.import_ticket(read_only).await?;
        Ok((sid, read_only_str))
    }

    async fn import_ticket(&self, ticket: DocTicket) -> Result<String, SyncError> {
        // Remember the inviter's addresses so blob downloads can dial them by endpoint ID.
        for addr in &ticket.nodes {
            self.add_peer_addr(addr.clone());
        }
        let doc = self
            .docs
            .import(ticket)
            .await
            .context("failed to import session ticket")?;
        doc.set_download_policy(DownloadPolicy::default())
            .await
            .context("failed to set download policy")?;
        Ok(doc.id().to_string())
    }

    /// Read the session metadata (`meta/session`) if synced.
    pub async fn get_session_meta(
        &self,
        session_id: &str,
    ) -> Result<Option<SessionMeta>, SyncError> {
        let doc = self.open_session_doc(session_id).await?;
        let Some(entry) = doc
            .get_one(Query::key_exact(KEY_SESSION_META))
            .await
            .context("failed to query session metadata")?
        else {
            return Ok(None);
        };
        let bytes = self
            .blobs
            .blobs()
            .get_bytes(entry.content_hash())
            .await
            .context("failed to read session metadata blob")?;
        let meta: SessionMeta = serde_json::from_slice(&bytes)?;
        Ok(Some(meta))
    }

    /// Publish this machine's FL Studio version & installed VST list into the session.
    pub async fn publish_peer_env(
        &self,
        session_id: &str,
        env: &PeerEnvironment,
    ) -> Result<(), SyncError> {
        let doc = self.open_session_doc(session_id).await?;
        let author = self.docs.author_default().await?;
        let key = format!("peers/{}/env", self.node_id());
        let author_hex = to_hex(author.as_bytes());
        let signature = self
            .endpoint
            .secret_key()
            .sign(&env_signing_message(&author_hex));
        let mut env = env.clone();
        env.author_id = Some(author_hex);
        env.node_sig = Some(to_hex(&signature.to_bytes()));
        let bytes = serde_json::to_vec(&env)?;
        doc.set_bytes(author, key.into_bytes(), bytes)
            .await
            .context("failed to publish peer environment")?;
        Ok(())
    }

    /// List advertised environments of all collaborators in a session.
    ///
    /// A record counts only if it is under its own node's key and, when signed, was written
    /// by the author the node signed. Unsigned records (from daemons before 0.3.0-beta.3) are
    /// still listed, with the node's short id after the name, but a signed record for the
    /// same node always wins.
    pub async fn list_peer_envs(
        &self,
        session_id: &str,
    ) -> Result<Vec<PeerEnvironment>, SyncError> {
        let doc = self.open_session_doc(session_id).await?;
        let entries = doc.get_many(Query::key_prefix(PREFIX_PEERS)).await?;
        tokio::pin!(entries);
        let mut by_key: BTreeMap<Vec<u8>, (EnvTrust, PeerEnvironment)> = BTreeMap::new();
        while let Some(Ok(entry)) = entries.next().await {
            let Ok(bytes) = self.blobs.blobs().get_bytes(entry.content_hash()).await else {
                continue;
            };
            let Ok(env) = serde_json::from_slice::<PeerEnvironment>(&bytes) else {
                continue;
            };
            let trust = check_peer_env(entry.key(), &env, entry.author().as_bytes());
            if trust == EnvTrust::Invalid {
                continue;
            }
            let better = match by_key.get(entry.key()) {
                None => true,
                Some((t, old)) => (trust, env.updated_at) > (*t, old.updated_at),
            };
            if better {
                by_key.insert(entry.key().to_vec(), (trust, env));
            }
        }
        Ok(by_key
            .into_values()
            .map(|(trust, mut env)| {
                if trust == EnvTrust::Unsigned {
                    env.display_name = format!("{} ({})", env.display_name, short(&env.node_id, 8));
                }
                env
            })
            .collect())
    }

    /// Push a new deduplicated project snapshot (`.flp` folder or `.zip` loop package).
    pub async fn push_project(
        &self,
        session_id: &str,
        flp_or_zip_path: impl AsRef<Path>,
        options: PushOptions,
    ) -> Result<PushResult, SyncError> {
        let input_path = flp_or_zip_path.as_ref();
        let doc = self.open_session_doc(session_id).await?;
        let author = self.docs.author_default().await?;
        let project_dir = input_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));

        // 1. Parse .flp (or zipped loop) into normalized ProjectManifest
        let manifest = flint_flp::parse_flp_path(input_path)?;

        // 2. Decide the parent snapshot. Using "newest in the session" was wrong whenever the
        //    pusher started from an older version: the diff then showed other people's work as
        //    reverted and the branch was hidden. The parent is the version this folder was
        //    pulled from (or last pushed), unless told otherwise.
        let existing_snapshots = self.list_snapshots(session_id).await?;
        let latest_id = existing_snapshots.last().map(|s| s.id.clone());
        let (parent_id, parent_source) = choose_parent(
            &existing_snapshots,
            options.parent.clone(),
            &project_dir,
            session_id,
        )?;
        let diff_summary =
            diff_against_parent(&existing_snapshots, parent_id.as_deref(), &manifest);
        let diverged_from_latest = matches!(
            (&parent_id, &latest_id),
            (Some(p), Some(l)) if p != l
        );

        // 3. Ingest .flp + referenced audio assets into iroh-blobs (deduplicated by BLAKE3)
        let mut stats = IngestStats::default();
        let ingested = self
            .ingest_project_files(session_id, input_path, &manifest, &mut stats)
            .await?;

        // 4. Optional preview audio clip captured by VST3
        let preview_audio_blob = match &options.preview_audio_path {
            Some(preview_path) => {
                let hash = self
                    .ingest_file(session_id, preview_path, &mut stats)
                    .await?;
                Some(hash.to_string())
            }
            None => None,
        };

        // 5. Write immutable snapshot record under snapshots/<ulid>_<author_short>
        let snap_id = Ulid::new().to_string();
        let snapshot = Snapshot {
            id: snap_id.clone(),
            parent_ids: parent_id.into_iter().collect(),
            author: options.author_display_name.clone(),
            created_at: unix_now(),
            note: options.note.clone(),
            flp_blob: ingested.flp_hash.to_string(),
            flp_filename: ingested.flp_filename,
            manifest,
            diff_summary,
            assets: ingested.assets,
            preview_audio_blob,
            preview_peaks: options.preview_peaks.clone(),
            author_node_id: self.node_id(),
            missing_samples: ingested.missing_samples.clone(),
            sample_paths: ingested.sample_paths,
        };

        let author_short = &self.node_id()[..8.min(self.node_id().len())];
        let snap_key = format!("snapshots/{snap_id}_{author_short}");
        let snap_bytes = serde_json::to_vec(&snapshot)?;
        doc.set_bytes(author, snap_key.into_bytes(), snap_bytes)
            .await
            .context("failed to write snapshot entry to iroh-docs")?;

        // 6. This folder is now based on the snapshot we just pushed.
        write_workspace_record(&project_dir, session_id, &snapshot.id, None)?;

        Ok(PushResult {
            snapshot,
            new_blobs: stats.new_blobs,
            reused_blobs: stats.reused_blobs,
            total_bytes_ingested: stats.total_bytes_ingested,
            missing_samples: ingested.missing_samples,
            parent_source,
            diverged_from_latest,
            latest_snapshot_id: latest_id,
        })
    }

    /// What pushing `flp_path` right now would record, without pushing anything: the parent
    /// it would be based on and the musical diff against it ("unpushed changes"). An empty
    /// `diff_summary` with a parent means nothing has changed musically since that version.
    pub async fn preview_push(
        &self,
        session_id: &str,
        flp_path: &Path,
    ) -> Result<PushPreview, SyncError> {
        let manifest = flint_flp::parse_flp_path(flp_path)?;
        let project_dir = flp_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let existing = self.list_snapshots(session_id).await?;
        let latest_snapshot_id = existing.last().map(|s| s.id.clone());
        let (parent_id, parent_source) = choose_parent(&existing, None, &project_dir, session_id)?;
        let diff_summary = diff_against_parent(&existing, parent_id.as_deref(), &manifest);
        Ok(PushPreview {
            behind_latest: matches!((&parent_id, &latest_snapshot_id), (Some(p), Some(l)) if p != l),
            parent_id,
            parent_source,
            latest_snapshot_id,
            diff_summary,
            flint_saved: manifest.flint_saved(),
            latest_author: existing.last().map(|s| s.author.clone()),
        })
    }

    /// After a save of a working copy with a pending reload: did FL Studio reopen the new
    /// version (then the pending state is cleared), or save the old project over it?
    /// `binding_id` is the binding the saved file belongs to.
    pub async fn check_pending_reload(
        &self,
        session_id: &str,
        binding_id: &str,
        flp_path: &Path,
    ) -> Result<ReloadCheck, SyncError> {
        let (project_dir, flp_name) = split_project_path(flp_path)?;
        let Some(pending) =
            read_workspace_record(&project_dir, session_id).and_then(|r| r.pending_reload)
        else {
            return Ok(ReloadCheck::NothingPending);
        };
        // Only a save made after the file was replaced says anything. The watcher can report
        // FLint's own write before the server has marked it as its own, and that file has the
        // new version's music: it must not count as "reopened in FL Studio".
        if !modified_after(flp_path, pending.since_ms) {
            return Ok(ReloadCheck::StillPending);
        }
        let saved = flint_flp::parse_flp_path(flp_path)?;
        // The backup that was restored is named by the safety backup of the replaced file.
        let restored_backup_id = match pending.reason {
            BackupReason::Restore => pending
                .backup_id
                .as_deref()
                .and_then(|id| backups::find_backup(&project_dir, &flp_name, id).ok())
                .and_then(|(info, _)| info.replaced_by),
            BackupReason::Pull => None,
        };
        // What FL Studio has open: saving it unchanged writes this back.
        let open = pending
            .open_backup()
            .and_then(|id| backups::find_backup(&project_dir, &flp_name, id).ok());
        let new_version = match pending.reason {
            BackupReason::Pull => match pending.snapshot_id.as_deref() {
                Some(id) => self
                    .list_snapshots(session_id)
                    .await?
                    .into_iter()
                    .find(|s| s.id == id)
                    .map(|s| s.manifest),
                None => None,
            },
            BackupReason::Restore => restored_backup_id
                .as_deref()
                .and_then(|id| backups::find_backup(&project_dir, &flp_name, id).ok())
                .and_then(|(_, path)| flint_flp::parse_flp_path(path).ok()),
        };
        let Some(new_version) = new_version else {
            return Ok(ReloadCheck::StillPending);
        };
        if same_music(&new_version, &saved) {
            set_pending_reload(&project_dir, session_id, None)?;
            return Ok(ReloadCheck::Reloaded);
        }
        // When the new version has this binding's FLint in it, FL Studio reopening it is
        // reported by that FLint (`project_opened`), which clears the pending state. So a
        // save while it is still pending comes from the project opened before, even if it
        // was edited after the pull (testing log beta.4 #8: then it matched neither version
        // and nothing was reported).
        let reopen_is_reported = new_version
            .flint_instances
            .as_ref()
            .is_some_and(|v| v.iter().any(|f| f.binding_id == binding_id));
        if reopen_is_reported {
            return Ok(ReloadCheck::Overwritten {
                pending,
                restored_backup_id,
            });
        }
        // Without FLint in it, only a save of the old project unchanged is certain.
        if let Some((_, open_path)) = open {
            let old = flint_flp::parse_flp_path(open_path)?;
            if same_music(&old, &saved) && !same_music(&old, &new_version) {
                return Ok(ReloadCheck::Overwritten {
                    pending,
                    restored_backup_id,
                });
            }
        }
        Ok(ReloadCheck::StillPending)
    }

    /// True while this node has a connection in active use to `node_id` (directly or via a
    /// relay). Used as a presence heartbeat: a peer that crashed stops being connected.
    pub async fn is_peer_connected(&self, node_id: &str) -> bool {
        let Ok(id) = EndpointId::from_str(node_id) else {
            return false;
        };
        match self.endpoint.remote_info(id).await {
            Some(info) => info
                .addrs()
                .any(|a| matches!(a.usage(), iroh::endpoint::TransportAddrUsage::Active)),
            None => false,
        }
    }

    /// Download progress of every file fetch this node makes (pull, sync, prefetch, blob path).
    pub fn subscribe_transfers(&self) -> tokio::sync::broadcast::Receiver<TransferProgress> {
        self.transfers.subscribe()
    }

    /// List all snapshots in chronological order (including concurrent multi-writer branches).
    pub async fn list_snapshots(&self, session_id: &str) -> Result<Vec<Snapshot>, SyncError> {
        let doc = self.open_session_doc(session_id).await?;
        let entries = doc.get_many(Query::key_prefix(PREFIX_SNAPSHOTS)).await?;
        tokio::pin!(entries);
        let mut by_key: BTreeMap<String, Snapshot> = BTreeMap::new();
        while let Some(Ok(entry)) = entries.next().await {
            if let Ok(bytes) = self.blobs.blobs().get_bytes(entry.content_hash()).await {
                if let Ok(snap) = serde_json::from_slice::<Snapshot>(&bytes) {
                    let key_str = String::from_utf8_lossy(entry.key()).to_string();
                    by_key.insert(key_str, snap);
                }
            }
        }
        Ok(by_key.into_values().collect())
    }

    /// Materialize a snapshot into a new folder `target_dir/<snapshot_id>/`.
    ///
    /// Missing files are downloaded from collaborators (retrying until `options.wait` runs out),
    /// sample paths inside the `.flp` are rewritten to the pulled copies, and a workspace record
    /// is written so the next push from that folder knows its parent.
    pub async fn pull_snapshot(
        &self,
        session_id: &str,
        target_dir: impl AsRef<Path>,
        options: PullOptions,
    ) -> Result<PullResult, SyncError> {
        let deadline = tokio::time::Instant::now() + options.wait;
        let snapshot = self
            .wait_for_snapshot(session_id, options.snapshot_id.as_deref(), deadline)
            .await?;

        // Make sure every file is on disk before writing anything.
        let downloaded_blobs = self
            .fetch_blobs(
                session_id,
                &snapshot.referenced_blobs(),
                Some(&snapshot.author_node_id),
                deadline,
            )
            .await?;

        // The snapshot record comes from a collaborator, so its id and file name must never be
        // able to point outside `target_dir`.
        let snapshot_dir = snapshot_dir_name(&snapshot.id)?;

        // Never write into an existing folder: it may be a previous pull you have been editing.
        let out_dir = unique_dir(&target_dir.as_ref().join(snapshot_dir));
        std::fs::create_dir_all(&out_dir)?;

        let mut files_written = 0usize;
        let mut dest_by_asset_key: BTreeMap<String, PathBuf> = BTreeMap::new();
        for (rel_path, hash_str) in &snapshot.assets {
            let hash = parse_hash(hash_str)?;
            let dest = sanitize_relative_join(&out_dir, rel_path);
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            self.export_blob_to_path(hash, &dest).await?;
            dest_by_asset_key.insert(rel_path.clone(), absolute(&dest)?);
            files_written += 1;
        }

        let flp_hash = parse_hash(&snapshot.flp_blob)?;
        let flp_path = out_dir.join(flp_file_name(&snapshot.flp_filename));
        self.export_blob_to_path(flp_hash, &flp_path).await?;
        files_written += 1;

        let mut rewritten_sample_paths = 0usize;
        let mut original_flp_path = None;
        if options.rewrite_sample_paths && !snapshot.assets.is_empty() {
            let original = std::fs::read(&flp_path)?;
            let resolver = SamplePathResolver::new(&snapshot, &dest_by_asset_key);
            let (rewritten, count) =
                flint_flp::rewrite_sample_paths(&original, |raw| resolver.resolve(raw))?;
            if count > 0 {
                let backup = out_dir.join(WORKSPACE_DIR).join("original.flp");
                std::fs::create_dir_all(backup.parent().expect("has parent"))?;
                std::fs::write(&backup, &original)?;
                std::fs::write(&flp_path, &rewritten)?;
                original_flp_path = Some(backup);
                rewritten_sample_paths = count;
            }
        }

        write_workspace_record(&out_dir, session_id, &snapshot.id, None)?;
        let flint_instances =
            flint_flp::flint_instances(&std::fs::read(&flp_path)?).unwrap_or_default();

        Ok(PullResult {
            snapshot,
            output_dir: out_dir,
            flp_path,
            files_written,
            downloaded_blobs,
            rewritten_sample_paths,
            original_flp_path,
            in_place: false,
            backup_id: None,
            reused_local_samples: 0,
            flint_instances,
        })
    }

    /// Pull a snapshot into a working copy: the project folder you work in.
    ///
    /// Unlike [`Self::pull_snapshot`], no new folder is made. The project file is backed up to
    /// `.flint/backups/` and replaced in one step (its file name is kept), samples this computer
    /// already has with the same content are used where they are, other files are written into
    /// the project folder without ever overwriting a different file, and the folder's record is
    /// set to the pulled version with a pending reload (FL Studio still has the old one open).
    pub async fn pull_into_working_copy(
        &self,
        session_id: &str,
        target: WorkingCopyTarget,
        options: PullOptions,
    ) -> Result<PullResult, SyncError> {
        let deadline = tokio::time::Instant::now() + options.wait;
        let snapshot = self
            .wait_for_snapshot(session_id, options.snapshot_id.as_deref(), deadline)
            .await?;
        // Make sure every file is on disk before changing anything.
        let downloaded_blobs = self
            .fetch_blobs(
                session_id,
                &snapshot.referenced_blobs(),
                Some(&snapshot.author_node_id),
                deadline,
            )
            .await?;
        snapshot_dir_name(&snapshot.id)?; // the id comes from a collaborator: must be a ULID

        let (flp_path, replacing) = match target {
            WorkingCopyTarget::File(path) => {
                let path = absolute(&path)?;
                let replacing = path.is_file();
                (path, replacing)
            }
            WorkingCopyTarget::NewIn(dir) => {
                std::fs::create_dir_all(&dir)?;
                let dir = absolute(&dir)?;
                (
                    unique_file(&dir.join(flp_file_name(&snapshot.flp_filename))),
                    false,
                )
            }
        };
        let project_dir = match flp_path.parent() {
            Some(dir) if dir.is_dir() => dir.to_path_buf(),
            _ => {
                return Err(SyncError::BadRequest(format!(
                    "the project folder for {} does not exist",
                    flp_path.display()
                )))
            }
        };

        let record = read_workspace_record(&project_dir, session_id);
        // Pulled again before FL Studio reopened the last pull: what FL Studio has open is
        // still the project from before that pull, not the file being replaced now.
        let still_open = still_open_backup(record.as_ref());
        let backup = if replacing {
            let base = record.map(|r| r.base_snapshot_id);
            Some(backups::create_backup(
                &project_dir,
                &flp_path,
                base.as_deref(),
                BackupReason::Pull,
                Some(&snapshot.id),
            )?)
        } else {
            None
        };

        let mut files_written = 0usize;
        let mut reused_local_samples = 0usize;
        let mut dest_by_asset_key: BTreeMap<String, PathBuf> = BTreeMap::new();
        // Samples at the same path on this computer (your own samples, a shared library):
        // keep the path stored in the project, so nothing is copied or rewritten.
        for (raw, key) in &snapshot.sample_paths {
            if dest_by_asset_key.contains_key(key) {
                continue;
            }
            let (Some(hash_str), Some(local)) =
                (snapshot.assets.get(key), local_sample(&project_dir, raw))
            else {
                continue;
            };
            if file_hash(&local).is_some_and(|h| Some(h) == parse_hash(hash_str).ok()) {
                dest_by_asset_key.insert(key.clone(), PathBuf::from(raw));
                reused_local_samples += 1;
            }
        }
        // Everything else goes into the project folder, never over a different file.
        for (rel_path, hash_str) in &snapshot.assets {
            if dest_by_asset_key.contains_key(rel_path) {
                continue;
            }
            let hash = parse_hash(hash_str)?;
            let mut dest = sanitize_relative_join(&project_dir, rel_path);
            if dest.exists() {
                if file_hash(&dest) == Some(hash) {
                    dest_by_asset_key.insert(rel_path.clone(), absolute(&dest)?);
                    reused_local_samples += 1;
                    continue;
                }
                let alt = sanitize_relative_join(
                    &project_dir,
                    &format!("Samples/{}/{}", short(hash_str, 8), basename(rel_path)),
                );
                if file_hash(&alt) == Some(hash) {
                    dest_by_asset_key.insert(rel_path.clone(), absolute(&alt)?);
                    reused_local_samples += 1;
                    continue;
                }
                dest = unique_file(&alt);
            }
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent)?;
            }
            self.export_blob_to_path(hash, &dest).await?;
            dest_by_asset_key.insert(rel_path.clone(), absolute(&dest)?);
            files_written += 1;
        }

        // The project file: build it next to the project, then swap it in.
        let staging = project_dir
            .join(WORKSPACE_DIR)
            .join(format!("pull-{}.flp.tmp", snapshot.id));
        std::fs::create_dir_all(project_dir.join(WORKSPACE_DIR))?;
        self.export_blob_to_path(parse_hash(&snapshot.flp_blob)?, &staging)
            .await?;
        let mut bytes = std::fs::read(&staging)?;
        let _ = std::fs::remove_file(&staging);
        let mut rewritten_sample_paths = 0usize;
        if options.rewrite_sample_paths && !snapshot.assets.is_empty() {
            let resolver = SamplePathResolver::new(&snapshot, &dest_by_asset_key);
            let (rewritten, count) =
                flint_flp::rewrite_sample_paths(&bytes, |raw| resolver.resolve(raw))?;
            if count > 0 {
                bytes = rewritten;
                rewritten_sample_paths = count;
            }
        }
        // Keep this computer's FLint window (position, detached, minimized) rather than the
        // pusher's (testing log #9), from the project FL Studio has open: the file being
        // replaced, or the one before an earlier pull that was not reloaded yet.
        if replacing {
            let open_path = still_open
                .as_deref()
                .zip(flp_path.file_name())
                .and_then(|(id, name)| {
                    backups::find_backup(&project_dir, &name.to_string_lossy(), id).ok()
                })
                .map(|(_, path)| path)
                .unwrap_or_else(|| flp_path.clone());
            // Logged either way: beta.4 #5 could not tell from the log whether this ran.
            match std::fs::read(&open_path)
                .map_err(|e| e.to_string())
                .and_then(|local| {
                    flint_flp::keep_flint_window_state(&bytes, &local).map_err(|e| e.to_string())
                }) {
                Ok((kept, n)) => {
                    tracing::info!(
                        "pull {}: kept this computer's window for {n} FLint(s) from {}",
                        snapshot.id,
                        open_path.display()
                    );
                    if n > 0 {
                        bytes = kept;
                    }
                }
                Err(err) => tracing::warn!(
                    "pull {}: FLint's window kept as pushed, could not read {}: {err}",
                    snapshot.id,
                    open_path.display()
                ),
            }
        }
        let flint_instances = flint_flp::flint_instances(&bytes).unwrap_or_default();
        backups::replace_file(&flp_path, &bytes)?;
        files_written += 1;

        let pending = PendingReload {
            snapshot_id: Some(snapshot.id.clone()),
            backup_id: backup.as_ref().map(|b| b.backup_id.clone()),
            reason: BackupReason::Pull,
            since_ms: unix_ms(),
            open_backup_id: still_open,
        };
        write_workspace_record(&project_dir, session_id, &snapshot.id, Some(pending))?;

        Ok(PullResult {
            snapshot,
            output_dir: project_dir,
            flp_path,
            files_written,
            downloaded_blobs,
            rewritten_sample_paths,
            original_flp_path: None,
            in_place: true,
            backup_id: backup.map(|b| b.backup_id),
            reused_local_samples,
            flint_instances,
        })
    }

    /// Download (and pin) the files of the newest or of every snapshot plus all crate items,
    /// so they are available later even if their author goes offline. Seeders use `All`.
    pub async fn prefetch(
        &self,
        session_id: &str,
        scope: PrefetchScope,
        wait: Duration,
    ) -> Result<PrefetchReport, SyncError> {
        let snapshots = self.list_snapshots(session_id).await?;
        let chosen: Vec<&Snapshot> = match scope {
            PrefetchScope::Latest => snapshots.last().into_iter().collect(),
            PrefetchScope::All => snapshots.iter().collect(),
        };
        let mut wanted: BTreeSet<String> = BTreeSet::new();
        for s in &chosen {
            wanted.extend(s.referenced_blobs());
        }
        for item in self.list_crate_items(session_id).await? {
            wanted.insert(item.blob);
        }

        let mut report = PrefetchReport {
            requested: wanted.len(),
            ..Default::default()
        };
        let mut missing = Vec::new();
        for h in &wanted {
            let hash = parse_hash(h)?;
            self.tag_blob(session_id, hash).await?;
            if self.blobs.blobs().has(hash).await.unwrap_or(false) {
                report.already_local += 1;
            } else {
                missing.push(h.clone());
            }
        }
        if missing.is_empty() {
            return Ok(report);
        }
        let deadline = tokio::time::Instant::now() + wait;
        match self.fetch_blobs(session_id, &missing, None, deadline).await {
            Ok(n) => report.downloaded = n,
            Err(SyncError::BlobsUnavailable(list)) => {
                report.downloaded = missing.len() - list.len();
                report.unavailable = list;
            }
            Err(e) => return Err(e),
        }
        Ok(report)
    }

    /// Release locally stored files that only older snapshots need.
    ///
    /// Keeps the newest `keep_latest` snapshots' files plus every crate item. Snapshot records
    /// (history, notes, diffs) are never deleted and other collaborators are not affected: this
    /// only frees space on this machine. Pulling a pruned snapshot later re-downloads its files
    /// from any peer that still has them. Files are deleted on the next garbage-collection run.
    pub async fn prune(
        &self,
        session_id: &str,
        keep_latest: usize,
        dry_run: bool,
    ) -> Result<PruneReport, SyncError> {
        let keep_latest = keep_latest.max(1);
        let doc = self.open_session_doc(session_id).await?;
        let snapshots = self.list_snapshots(session_id).await?;
        let split = snapshots.len().saturating_sub(keep_latest);
        let (old, kept) = snapshots.split_at(split);

        let mut keep: HashSet<String> = HashSet::new();
        for s in kept {
            keep.extend(s.referenced_blobs());
        }
        for item in self.list_crate_items(session_id).await? {
            keep.insert(item.blob);
        }

        let prefix = session_tag_prefix(session_id);
        let tags = self
            .blobs
            .tags()
            .list_prefix(prefix.as_bytes())
            .await
            .context("failed to list blob tags")?;
        tokio::pin!(tags);
        let mut to_release = Vec::new();
        while let Some(item) = tags.next().await {
            let info = item.context("failed to read blob tag")?;
            if !keep.contains(&info.hash.to_string()) {
                to_release.push(info.name);
            }
        }

        if !dry_run {
            for name in &to_release {
                self.blobs
                    .tags()
                    .delete(name)
                    .await
                    .context("failed to delete blob tag")?;
            }
        }

        let legacy = doc.get_many(Query::key_prefix(PREFIX_LEGACY_BLOBS)).await?;
        tokio::pin!(legacy);
        let mut legacy_pinned = HashSet::new();
        while let Some(Ok(entry)) = legacy.next().await {
            let h = entry.content_hash().to_string();
            if !keep.contains(&h) {
                legacy_pinned.insert(h);
            }
        }

        Ok(PruneReport {
            kept_snapshots: kept.len(),
            pruned_snapshots: old.len(),
            released_blobs: to_release.len(),
            legacy_pinned_blobs: legacy_pinned.len(),
            dry_run,
        })
    }

    /// Start a fresh session containing this session's history, and stop syncing the old one.
    ///
    /// iroh-docs has no way to revoke a ticket, so this is how you remove a collaborator:
    /// rotate, then send the new ticket only to the people who should keep access. Everyone
    /// left in the old session can still read what was there before the rotation.
    pub async fn rotate_session(
        &self,
        old_session_id: &str,
        author_display_name: &str,
    ) -> Result<RotateResult, SyncError> {
        let old_doc = self.open_session_doc(old_session_id).await?;
        let old_meta = self.get_session_meta(old_session_id).await?;
        let name = old_meta
            .as_ref()
            .map(|m| m.name.clone())
            .unwrap_or_else(|| "FLint session".to_string());

        let created = self.create_session(&name, author_display_name).await?;
        let new_doc = self.open_session_doc(&created.session_id).await?;
        let author = self.docs.author_default().await?;

        let entries = old_doc.get_many(Query::all()).await?;
        tokio::pin!(entries);
        let mut latest_by_key: BTreeMap<Vec<u8>, (u64, Hash)> = BTreeMap::new();
        while let Some(Ok(entry)) = entries.next().await {
            let key = entry.key().to_vec();
            if key.starts_with(PREFIX_LEGACY_BLOBS)
                || key.starts_with(PREFIX_PEERS)
                || key.as_slice() == KEY_SESSION_META
            {
                continue;
            }
            let ts = entry.timestamp();
            let hash = entry.content_hash();
            match latest_by_key.get(&key) {
                Some((existing_ts, _)) if *existing_ts >= ts => {}
                _ => {
                    latest_by_key.insert(key, (ts, hash));
                }
            }
        }

        let mut copied = 0usize;
        for (key, (_, hash)) in latest_by_key {
            let Ok(bytes) = self.blobs.blobs().get_bytes(hash).await else {
                continue;
            };
            new_doc
                .set_bytes(author, key, bytes)
                .await
                .context("failed to copy entry into rotated session")?;
            copied += 1;
        }
        new_doc
            .set_bytes(
                author,
                KEY_ROTATED_FROM.to_vec(),
                old_session_id.as_bytes().to_vec(),
            )
            .await
            .context("failed to record rotation")?;

        // Keep every file we hold pinned under the new session too.
        for snap in self.list_snapshots(&created.session_id).await? {
            for h in snap.referenced_blobs() {
                if let Ok(hash) = parse_hash(&h) {
                    if self.blobs.blobs().has(hash).await.unwrap_or(false) {
                        self.tag_blob(&created.session_id, hash).await?;
                    }
                }
            }
        }

        old_doc
            .leave()
            .await
            .context("failed to leave old session")?;

        Ok(RotateResult {
            old_session_id: old_session_id.to_string(),
            created,
            copied_entries: copied,
        })
    }

    /// Add or update a bar/beat-locked comment on a snapshot.
    pub async fn upsert_comment(
        &self,
        session_id: &str,
        comment: &Comment,
    ) -> Result<(), SyncError> {
        let doc = self.open_session_doc(session_id).await?;
        let author = self.docs.author_default().await?;
        let key = format!("comments/{}/{}", comment.snapshot_id, comment.id);
        let bytes = serde_json::to_vec(comment)?;
        doc.set_bytes(author, key.into_bytes(), bytes)
            .await
            .context("failed to write comment")?;
        Ok(())
    }

    /// List comments for a session (optionally filtered to one snapshot).
    pub async fn list_comments(
        &self,
        session_id: &str,
        snapshot_id: Option<&str>,
    ) -> Result<Vec<Comment>, SyncError> {
        let doc = self.open_session_doc(session_id).await?;
        let prefix = match snapshot_id {
            Some(sid) => format!("comments/{sid}/").into_bytes(),
            None => PREFIX_COMMENTS.to_vec(),
        };
        let entries = doc.get_many(Query::key_prefix(prefix)).await?;
        tokio::pin!(entries);
        let mut by_key: BTreeMap<String, Comment> = BTreeMap::new();
        while let Some(Ok(entry)) = entries.next().await {
            if let Ok(bytes) = self.blobs.blobs().get_bytes(entry.content_hash()).await {
                if let Ok(comment) = serde_json::from_slice::<Comment>(&bytes) {
                    by_key.insert(String::from_utf8_lossy(entry.key()).to_string(), comment);
                }
            }
        }
        Ok(by_key.into_values().collect())
    }

    /// Share a stem, MIDI clip, or preset into the session's live crate.
    pub async fn add_crate_item(
        &self,
        session_id: &str,
        file_path: impl AsRef<Path>,
        mut item: CrateItem,
    ) -> Result<CrateItem, SyncError> {
        let doc = self.open_session_doc(session_id).await?;
        let author = self.docs.author_default().await?;
        let mut stats = IngestStats::default();
        let hash = self
            .ingest_file(session_id, file_path.as_ref(), &mut stats)
            .await?;

        if item.id.is_empty() {
            item.id = Ulid::new().to_string();
        }
        if item.created_at == 0 {
            item.created_at = unix_now();
        }
        item.blob = hash.to_string();

        let key = format!("crate/{}", item.id);
        let item_bytes = serde_json::to_vec(&item)?;
        doc.set_bytes(author, key.into_bytes(), item_bytes)
            .await
            .context("failed to write crate item")?;
        Ok(item)
    }

    /// List all items in the session's shared stem/MIDI/preset crate.
    pub async fn list_crate_items(&self, session_id: &str) -> Result<Vec<CrateItem>, SyncError> {
        let doc = self.open_session_doc(session_id).await?;
        let entries = doc.get_many(Query::key_prefix(PREFIX_CRATE)).await?;
        tokio::pin!(entries);
        let mut by_key: BTreeMap<String, CrateItem> = BTreeMap::new();
        while let Some(Ok(entry)) = entries.next().await {
            if let Ok(bytes) = self.blobs.blobs().get_bytes(entry.content_hash()).await {
                if let Ok(item) = serde_json::from_slice::<CrateItem>(&bytes) {
                    by_key.insert(String::from_utf8_lossy(entry.key()).to_string(), item);
                }
            }
        }
        Ok(by_key.into_values().collect())
    }

    /// Materialize a single blob into `<cache_dir>/<hash_prefix>_<filename>` for VST3 playback or
    /// drag-out, downloading it from session peers first if needed.
    pub async fn materialize_blob(
        &self,
        session_id: &str,
        hash_str: &str,
        cache_dir: impl AsRef<Path>,
        filename: &str,
        wait: Duration,
    ) -> Result<PathBuf, SyncError> {
        let hash = parse_hash(hash_str)?;
        std::fs::create_dir_all(cache_dir.as_ref())?;
        let safe_name = Path::new(filename)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("blob.bin");
        let dest = cache_dir
            .as_ref()
            .join(format!("{}_{}", short(hash_str.trim(), 8), safe_name));
        if !dest.exists() {
            let deadline = tokio::time::Instant::now() + wait;
            self.fetch_blobs(session_id, &[hash_str.to_string()], None, deadline)
                .await?;
            self.export_blob_to_path(hash, &dest).await?;
        }
        Ok(dest)
    }

    /// Subscribe to live P2P events (neighbor presence, remote inserts, content ready) for a session.
    pub async fn subscribe_session(
        &self,
        session_id: &str,
    ) -> Result<impl futures_lite::Stream<Item = anyhow::Result<LiveEvent>>, SyncError> {
        let doc = self.open_session_doc(session_id).await?;
        let stream = doc
            .subscribe()
            .await
            .context("failed to subscribe to session events")?;
        Ok(stream)
    }

    /// Live changes in a session as [`SessionEvent`]s (FLint's view of iroh-docs live events).
    pub async fn session_events(
        &self,
        session_id: &str,
    ) -> Result<impl futures_lite::Stream<Item = SessionEvent> + Send + Unpin + 'static, SyncError>
    {
        let stream = self.subscribe_session(session_id).await?;
        Ok(Box::pin(stream.filter_map(|ev| match ev.ok()? {
            LiveEvent::InsertLocal { entry } => Some(SessionEvent::EntryInserted {
                key: String::from_utf8_lossy(entry.key()).to_string(),
                content_hash: entry.content_hash().to_string(),
                remote: false,
                content_ready: true,
            }),
            LiveEvent::InsertRemote {
                entry,
                content_status,
                ..
            } => Some(SessionEvent::EntryInserted {
                key: String::from_utf8_lossy(entry.key()).to_string(),
                content_hash: entry.content_hash().to_string(),
                remote: true,
                content_ready: content_status == ContentStatus::Complete,
            }),
            LiveEvent::ContentReady { hash } => Some(SessionEvent::ContentReady {
                content_hash: hash.to_string(),
            }),
            LiveEvent::NeighborUp(id) => Some(SessionEvent::NeighborUp(id.to_string())),
            LiveEvent::NeighborDown(id) => Some(SessionEvent::NeighborDown(id.to_string())),
            LiveEvent::SyncFinished(_) => Some(SessionEvent::SyncFinished),
            LiveEvent::PendingContentReady => None,
        })))
    }

    /// Every session this machine has created or joined, except ones it rotated away from.
    pub async fn list_sessions(&self) -> Result<Vec<LocalSession>, SyncError> {
        let stream = self.docs.list().await.context("failed to list sessions")?;
        tokio::pin!(stream);
        let mut all = Vec::new();
        while let Some(item) = stream.next().await {
            let (ns, kind) = item.context("failed to list sessions")?;
            all.push(LocalSession {
                session_id: ns.to_string(),
                writable: matches!(kind, CapabilityKind::Write),
            });
        }
        // `rotate` leaves the old session but iroh-docs still lists it; hide it.
        let mut rotated_away = HashSet::new();
        for s in &all {
            let Ok(doc) = self.open_session_doc(&s.session_id).await else {
                continue;
            };
            if let Ok(Some(entry)) = doc.get_one(Query::key_exact(KEY_ROTATED_FROM)).await {
                if let Ok(bytes) = self.blobs.blobs().get_bytes(entry.content_hash()).await {
                    rotated_away.insert(String::from_utf8_lossy(&bytes).to_string());
                }
            }
        }
        all.retain(|s| !rotated_away.contains(&s.session_id));
        Ok(all)
    }

    /// Start live sync for a session that was joined in an earlier run (after a restart the
    /// docs engine does not reconnect on its own). Dials every known collaborator and seeder.
    /// Returns how many peers were dialled.
    pub async fn resume_sync(&self, session_id: &str) -> Result<usize, SyncError> {
        let doc = self.open_session_doc(session_id).await?;
        let peers: Vec<EndpointAddr> = self
            .providers_for(session_id, None)
            .await
            .into_iter()
            .map(EndpointAddr::from)
            .collect();
        let count = peers.len();
        doc.start_sync(peers)
            .await
            .context("failed to start session sync")?;
        Ok(count)
    }

    /// Node ids of the session's known collaborators (never this node).
    pub async fn collaborators(&self, session_id: &str) -> Vec<String> {
        self.providers_for(session_id, None)
            .await
            .into_iter()
            .map(|id| id.to_string())
            .collect()
    }

    /// Bring a running session back in step with its collaborators. iroh-docs announces each
    /// new record once, to the peers connected at that moment, and fetches a record's content
    /// once: a record announced while a connection was failing, or whose content download
    /// failed, otherwise stays missing until the next restart (testing log #5, #6, #10).
    /// This syncs with every known collaborator again and downloads the content of records
    /// that arrived without it. Returns how many contents were fetched.
    pub async fn repair_session(
        &self,
        session_id: &str,
        timeout: Duration,
    ) -> Result<usize, SyncError> {
        let doc = self.open_session_doc(session_id).await?;
        let peers = self.providers_for(session_id, None).await;
        if peers.is_empty() {
            return Ok(0);
        }
        doc.start_sync(peers.iter().copied().map(EndpointAddr::from).collect())
            .await
            .context("failed to sync the session again")?;

        let entries = doc.get_many(Query::all()).await?;
        tokio::pin!(entries);
        let mut missing: Vec<Hash> = Vec::new();
        while let Some(Ok(entry)) = entries.next().await {
            // Only FLint's own small records: never the files of very old sessions, whose
            // `blobs/` records carried whole samples.
            if entry.key().starts_with(PREFIX_LEGACY_BLOBS)
                || entry.content_len() > MAX_RECORD_BYTES
            {
                continue;
            }
            let hash = entry.content_hash();
            if !missing.contains(&hash) && !self.blobs.blobs().has(hash).await.unwrap_or(false) {
                missing.push(hash);
            }
        }
        if missing.is_empty() {
            return Ok(0);
        }
        let request = self.downloader.download(missing.clone(), peers);
        let _ = tokio::time::timeout(timeout, request).await;
        let mut fetched = 0usize;
        for hash in missing {
            if self.blobs.blobs().has(hash).await.unwrap_or(false) {
                fetched += 1;
            }
        }
        Ok(fetched)
    }

    /// Wait until the session's metadata has synced from a peer (or `timeout` elapses).
    pub async fn wait_for_sync_ready(
        &self,
        session_id: &str,
        timeout: Duration,
    ) -> Result<(), SyncError> {
        let doc = self.open_session_doc(session_id).await?;
        let events = doc
            .subscribe()
            .await
            .context("failed to subscribe while waiting for sync")?;
        tokio::pin!(events);
        let deadline = tokio::time::Instant::now() + timeout;

        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                break;
            }
            match tokio::time::timeout(remaining, events.next()).await {
                Ok(Some(Ok(LiveEvent::PendingContentReady))) => break,
                Ok(Some(Ok(_))) => continue,
                _ => break,
            }
        }
        Ok(())
    }

    /// Load pinned session tickets for `--seeder` mode from `<data_dir>/seeder_tickets.json`.
    pub fn load_seeder_tickets(&self) -> Result<Vec<String>, SyncError> {
        let path = self.data_dir.join("seeder_tickets.json");
        if !path.exists() {
            return Ok(Vec::new());
        }
        let raw = std::fs::read_to_string(path)?;
        Ok(serde_json::from_str(&raw)?)
    }

    /// Pin a session for `--seeder` mode and join it immediately.
    ///
    /// Unless `allow_write` is set the ticket is downgraded to read-only before it is used or
    /// stored, so the seeder can never write to (or be used to tamper with) the session.
    pub async fn add_seeder_ticket(
        &self,
        ticket_str: &str,
        allow_write: bool,
    ) -> Result<String, SyncError> {
        let (session_id, stored_ticket) = if allow_write {
            (
                self.join_session(ticket_str).await?,
                ticket_str.trim().to_string(),
            )
        } else {
            self.join_session_read_only(ticket_str).await?
        };
        let mut tickets = self.load_seeder_tickets()?;
        if !tickets.contains(&stored_ticket) {
            tickets.push(stored_ticket);
            let path = self.data_dir.join("seeder_tickets.json");
            std::fs::write(path, serde_json::to_string_pretty(&tickets)?)?;
        }
        Ok(session_id)
    }

    // -------------------------------------------------------------------------
    // Internal helpers
    // -------------------------------------------------------------------------

    fn default_addr_options(&self, hide_addresses: bool) -> AddrInfoOptions {
        // With relays disabled (local-only mode) direct addresses are the only way in.
        if hide_addresses && self.network == crate::NetworkMode::Internet {
            AddrInfoOptions::Relay
        } else {
            AddrInfoOptions::RelayAndAddresses
        }
    }

    async fn open_session_doc(&self, session_id: &str) -> Result<Doc, SyncError> {
        let ns = NamespaceId::from_str(session_id.trim())
            .map_err(|e| SyncError::InvalidSessionId(session_id.to_string(), e.to_string()))?;
        self.docs
            .open(ns)
            .await
            .context("failed to open session doc")?
            .ok_or_else(|| SyncError::SessionNotFound(session_id.to_string()))
    }

    /// Wait until the requested snapshot (or any snapshot) has synced, up to `deadline`.
    async fn wait_for_snapshot(
        &self,
        session_id: &str,
        snapshot_id: Option<&str>,
        deadline: tokio::time::Instant,
    ) -> Result<Snapshot, SyncError> {
        loop {
            let snapshots = self.list_snapshots(session_id).await?;
            let found = match snapshot_id {
                Some(id) => snapshots.into_iter().find(|s| s.id == id),
                None => snapshots.into_iter().last(),
            };
            if let Some(s) = found {
                return Ok(s);
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(SyncError::SnapshotNotFound(
                    snapshot_id
                        .map(str::to_string)
                        .unwrap_or_else(|| "no snapshots in session".into()),
                ));
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    }

    /// Endpoint IDs that may hold this session's files: the preferred node first (usually the
    /// snapshot's author), then every collaborator that published an environment record, then
    /// every peer we have synced the doc with (this includes read-only seeders).
    async fn providers_for(&self, session_id: &str, preferred: Option<&str>) -> Vec<EndpointId> {
        let me = self.endpoint_id();
        let mut out: Vec<EndpointId> = Vec::new();
        let push = |id: EndpointId, out: &mut Vec<EndpointId>| {
            if id != me && !out.contains(&id) {
                out.push(id);
            }
        };
        if let Some(id) = preferred.and_then(|s| EndpointId::from_str(s).ok()) {
            push(id, &mut out);
        }
        if let Ok(envs) = self.list_peer_envs(session_id).await {
            for env in envs {
                if let Ok(id) = EndpointId::from_str(&env.node_id) {
                    push(id, &mut out);
                }
            }
        }
        if let Ok(doc) = self.open_session_doc(session_id).await {
            // A collaborator whose profile record arrived without its content is still a
            // collaborator: its key names the node.
            if let Ok(entries) = doc.get_many(Query::key_prefix(PREFIX_PEERS)).await {
                tokio::pin!(entries);
                while let Some(Ok(entry)) = entries.next().await {
                    let node = std::str::from_utf8(entry.key())
                        .ok()
                        .and_then(|k| k.strip_prefix("peers/"))
                        .and_then(|k| k.strip_suffix("/env"))
                        .and_then(|k| EndpointId::from_str(k).ok());
                    if let Some(id) = node {
                        push(id, &mut out);
                    }
                }
            }
            if let Ok(Some(peers)) = doc.get_sync_peers().await {
                for bytes in peers {
                    if let Ok(id) = EndpointId::from_bytes(&bytes) {
                        push(id, &mut out);
                    }
                }
            }
        }
        out
    }

    /// Make sure every hash in `hashes` is stored locally and pinned for this session,
    /// downloading missing ones from session peers and retrying until `deadline`.
    /// Returns how many were downloaded.
    async fn fetch_blobs(
        &self,
        session_id: &str,
        hashes: &[String],
        preferred_provider: Option<&str>,
        deadline: tokio::time::Instant,
    ) -> Result<usize, SyncError> {
        let mut missing: Vec<Hash> = Vec::new();
        for h in hashes {
            let hash = parse_hash(h)?;
            // Pin first so GC can never delete it between download and use.
            self.tag_blob(session_id, hash).await?;
            if !self.blobs.blobs().has(hash).await.unwrap_or(false) {
                missing.push(hash);
            }
        }
        let total_missing = missing.len();

        while !missing.is_empty() {
            let providers = self
                .providers_for(session_id, preferred_provider.filter(|s| !s.is_empty()))
                .await;
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if !providers.is_empty() && !remaining.is_zero() {
                let request = self.downloader.download(missing.clone(), providers);
                // The download itself can fail or time out; we just re-check what arrived.
                let report = self.report_transfer(session_id, missing.len(), request);
                let _ = tokio::time::timeout(remaining, report).await;
                let _ = self.transfers.send(TransferProgress {
                    session_id: session_id.to_string(),
                    provider: None,
                    files: missing.len(),
                    bytes_done: 0,
                    finished: true,
                });
            }
            let mut still_missing = Vec::new();
            for hash in missing {
                if !self.blobs.blobs().has(hash).await.unwrap_or(false) {
                    still_missing.push(hash);
                }
            }
            missing = still_missing;
            if missing.is_empty() {
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                return Err(SyncError::BlobsUnavailable(
                    missing.iter().map(|h| h.to_string()).collect(),
                ));
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        Ok(total_missing)
    }

    /// Drive a download to completion, publishing [`TransferProgress`] as it goes
    /// (at most every 250 ms for byte counts, immediately when the provider changes).
    async fn report_transfer(
        &self,
        session_id: &str,
        files: usize,
        request: iroh_blobs::api::downloader::DownloadProgress,
    ) {
        use iroh_blobs::api::downloader::DownloadProgressItem as Item;
        let Ok(mut stream) = request.stream().await else {
            return;
        };
        let mut provider: Option<String> = None;
        let mut bytes_done = 0u64;
        let mut last_sent: Option<std::time::Instant> = None;
        while let Some(item) = stream.next().await {
            let force = match item {
                Item::TryProvider { id, .. } => {
                    provider = Some(id.to_string());
                    true
                }
                Item::ProviderFailed { .. } => {
                    provider = None;
                    true
                }
                Item::Progress(bytes) => {
                    bytes_done = bytes;
                    false
                }
                Item::PartComplete { .. } => true,
                Item::Error(_) | Item::DownloadError => break,
            };
            let due = last_sent.is_none_or(|t| t.elapsed() >= Duration::from_millis(250));
            if force || due {
                last_sent = Some(std::time::Instant::now());
                let _ = self.transfers.send(TransferProgress {
                    session_id: session_id.to_string(),
                    provider: provider.clone(),
                    files,
                    bytes_done,
                    finished: false,
                });
            }
        }
    }

    async fn tag_blob(&self, session_id: &str, hash: Hash) -> Result<(), SyncError> {
        self.blobs
            .tags()
            .set(session_tag(session_id, &hash), hash)
            .await
            .context("failed to tag blob")?;
        Ok(())
    }

    async fn ingest_project_files(
        &self,
        session_id: &str,
        input_path: &Path,
        manifest: &ProjectManifest,
        stats: &mut IngestStats,
    ) -> Result<IngestedProject, SyncError> {
        let is_zip = input_path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("zip"));
        if is_zip {
            self.ingest_zip(session_id, input_path, manifest, stats)
                .await
        } else {
            self.ingest_flp_folder(session_id, input_path, manifest, stats)
                .await
        }
    }

    /// Zipped loop package: every file in the zip is ingested at its own relative path, so two
    /// files with the same name in different folders no longer overwrite each other.
    async fn ingest_zip(
        &self,
        session_id: &str,
        zip_path: &Path,
        manifest: &ProjectManifest,
        stats: &mut IngestStats,
    ) -> Result<IngestedProject, SyncError> {
        let file = File::open(zip_path)?;
        let mut archive =
            zip::ZipArchive::new(BufReader::new(file)).map_err(flint_flp::FlpError::Zip)?;

        // The project file is the shallowest .flp in the archive.
        let mut flp_entry: Option<(usize, String)> = None;
        for i in 0..archive.len() {
            let entry = archive.by_index(i).map_err(flint_flp::FlpError::Zip)?;
            if entry.is_dir() {
                continue;
            }
            let Some(key) = sanitize_rel_key(entry.name()) else {
                continue;
            };
            if is_os_junk(&key) {
                continue;
            }
            if key.to_ascii_lowercase().ends_with(".flp") {
                let depth = key.matches('/').count();
                let better = match &flp_entry {
                    None => true,
                    Some((_, existing)) => depth < existing.matches('/').count(),
                };
                if better {
                    flp_entry = Some((i, key));
                }
            }
        }
        let (flp_index, flp_key) = flp_entry.ok_or(flint_flp::FlpError::NoFlpInZip)?;
        // Paths are stored relative to the folder containing the .flp.
        let flp_dir_prefix = match flp_key.rfind('/') {
            Some(i) => format!("{}/", &flp_key[..i]),
            None => String::new(),
        };
        let flp_filename = flp_key.rsplit('/').next().unwrap_or(&flp_key).to_string();

        let mut flp_hash = None;
        let mut assets = BTreeMap::new();
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).map_err(flint_flp::FlpError::Zip)?;
            if entry.is_dir() {
                continue;
            }
            let Some(key) = sanitize_rel_key(entry.name()) else {
                continue;
            };
            if is_os_junk(&key) {
                continue;
            }
            let tmp = self.data_dir.join("tmp").join(Ulid::new().to_string());
            {
                let mut out = File::create(&tmp)?;
                std::io::copy(&mut entry, &mut out)?;
            }
            let result = self.ingest_file(session_id, &tmp, stats).await;
            let _ = std::fs::remove_file(&tmp);
            let hash = result?;

            if i == flp_index {
                flp_hash = Some(hash);
            } else {
                let rel = key
                    .strip_prefix(&flp_dir_prefix)
                    .map(str::to_string)
                    .unwrap_or(key);
                assets.insert(rel, hash.to_string());
            }
        }

        // Map each sample path written in the .flp to the zip file with the same name.
        let mut by_basename: BTreeMap<String, String> = BTreeMap::new();
        for key in assets.keys() {
            by_basename
                .entry(basename(key).to_ascii_lowercase())
                .or_insert_with(|| key.clone());
        }
        let mut sample_paths = BTreeMap::new();
        let mut missing_samples = Vec::new();
        for raw in &manifest.samples {
            match by_basename.get(&basename(raw).to_ascii_lowercase()) {
                Some(key) => {
                    sample_paths.insert(raw.clone(), key.clone());
                }
                None => missing_samples.push(raw.clone()),
            }
        }

        Ok(IngestedProject {
            flp_filename,
            flp_hash: flp_hash.ok_or(flint_flp::FlpError::NoFlpInZip)?,
            assets,
            sample_paths,
            missing_samples,
        })
    }

    /// Unpacked `.flp`: ingest the project file plus every referenced sample we can find.
    async fn ingest_flp_folder(
        &self,
        session_id: &str,
        flp_path: &Path,
        manifest: &ProjectManifest,
        stats: &mut IngestStats,
    ) -> Result<IngestedProject, SyncError> {
        let flp_filename = flp_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("project.flp")
            .to_string();
        let flp_hash = self.ingest_file(session_id, flp_path, stats).await?;

        let project_dir = flp_path.parent().unwrap_or_else(|| Path::new("."));
        let project_dir_abs = absolute(project_dir)?;
        let mut assets: BTreeMap<String, String> = BTreeMap::new();
        let mut sample_paths = BTreeMap::new();
        let mut missing_samples = Vec::new();

        for raw_sample in &manifest.samples {
            let Some(resolved) =
                resolve_sample_path(raw_sample, project_dir, manifest.data_path.as_deref())
            else {
                missing_samples.push(raw_sample.clone());
                continue;
            };
            let hash = self.ingest_file(session_id, &resolved, stats).await?;
            let hash_str = hash.to_string();

            // Keep the folder layout for samples inside the project folder; put outside samples
            // under Samples/. Never let two different files share a key.
            let mut key = absolute(&resolved)?
                .strip_prefix(&project_dir_abs)
                .ok()
                .and_then(|rel| sanitize_rel_key(&rel.to_string_lossy()))
                .unwrap_or_else(|| format!("Samples/{}", basename(&resolved.to_string_lossy())));
            if assets
                .get(&key)
                .is_some_and(|existing| *existing != hash_str)
            {
                key = format!(
                    "Samples/{}/{}",
                    &hash_str[..8],
                    basename(&resolved.to_string_lossy())
                );
            }
            assets.insert(key.clone(), hash_str);
            sample_paths.insert(raw_sample.clone(), key);
        }

        Ok(IngestedProject {
            flp_filename,
            flp_hash,
            assets,
            sample_paths,
            missing_samples,
        })
    }

    /// Add one file to the blob store by streaming it from disk (never loading it whole into
    /// memory), and pin it for this session. Already-stored files are only hashed, not copied.
    async fn ingest_file(
        &self,
        session_id: &str,
        path: &Path,
        stats: &mut IngestStats,
    ) -> Result<Hash, SyncError> {
        let size = std::fs::metadata(path)?.len();
        let mut hasher = blake3::Hasher::new();
        {
            let mut reader = BufReader::new(File::open(path)?);
            hasher.update_reader(&mut reader)?;
        }
        let hash = Hash::from(hasher.finalize());

        if self.blobs.blobs().has(hash).await.unwrap_or(false) {
            self.tag_blob(session_id, hash).await?;
            stats.reused_blobs += 1;
            return Ok(hash);
        }

        let stored = self
            .blobs
            .blobs()
            .add_path(absolute(path)?)
            .with_named_tag(session_tag(session_id, &hash))
            .await
            .context("failed to add file to iroh-blobs store")?;
        debug_assert_eq!(stored.hash, hash);
        stats.new_blobs += 1;
        stats.total_bytes_ingested += size;
        Ok(stored.hash)
    }

    async fn export_blob_to_path(&self, hash: Hash, dest: &Path) -> Result<(), SyncError> {
        if !self.blobs.blobs().has(hash).await.unwrap_or(false) {
            return Err(SyncError::BlobUnavailable(hash.to_string()));
        }
        let abs_dest = absolute(dest)?;
        if abs_dest.exists() {
            std::fs::remove_file(&abs_dest)?;
        }
        self.blobs
            .blobs()
            .export(hash, abs_dest)
            .await
            .context("failed to export blob to disk")?;
        Ok(())
    }
}

#[derive(Debug, Default)]
struct IngestStats {
    new_blobs: usize,
    reused_blobs: usize,
    total_bytes_ingested: u64,
}

struct IngestedProject {
    flp_filename: String,
    flp_hash: Hash,
    assets: BTreeMap<String, String>,
    sample_paths: BTreeMap<String, String>,
    missing_samples: Vec<String>,
}

/// Maps a sample path stored in the `.flp` to the absolute path of the pulled copy.
struct SamplePathResolver {
    exact: BTreeMap<String, String>,
    by_basename: BTreeMap<String, String>,
}

impl SamplePathResolver {
    fn new(snapshot: &Snapshot, dest_by_asset_key: &BTreeMap<String, PathBuf>) -> Self {
        let to_str = |p: &PathBuf| p.to_string_lossy().to_string();
        let mut exact = BTreeMap::new();
        for (raw, key) in &snapshot.sample_paths {
            if let Some(dest) = dest_by_asset_key.get(key) {
                exact.insert(raw.clone(), to_str(dest));
            }
        }
        // Snapshots pushed before `sample_paths` existed: fall back to matching file names.
        let mut by_basename = BTreeMap::new();
        for (key, dest) in dest_by_asset_key {
            by_basename
                .entry(basename(key).to_ascii_lowercase())
                .or_insert_with(|| to_str(dest));
        }
        Self { exact, by_basename }
    }

    fn resolve(&self, raw: &str) -> Option<String> {
        self.exact
            .get(raw)
            .or_else(|| self.by_basename.get(&basename(raw).to_ascii_lowercase()))
            .cloned()
    }
}

fn parse_ticket(ticket_str: &str) -> Result<DocTicket, SyncError> {
    DocTicket::from_str(ticket_str.trim()).map_err(|e| SyncError::InvalidTicket(e.to_string()))
}

fn session_tag_prefix(session_id: &str) -> String {
    format!("flint/s/{}/", session_id.trim())
}

fn session_tag(session_id: &str, hash: &Hash) -> String {
    format!("{}{hash}", session_tag_prefix(session_id))
}

fn workspace_record_path(dir: &Path, session_id: &str) -> PathBuf {
    dir.join(WORKSPACE_DIR)
        .join(format!("{}.json", session_id.trim()))
}

/// Read which snapshot the folder `dir` is based on, for this session.
pub fn read_workspace_record(dir: &Path, session_id: &str) -> Option<WorkspaceRecord> {
    let raw = std::fs::read(workspace_record_path(dir, session_id)).ok()?;
    let rec: WorkspaceRecord = serde_json::from_slice(&raw).ok()?;
    (rec.session_id == session_id.trim()).then_some(rec)
}

fn write_workspace_record(
    dir: &Path,
    session_id: &str,
    snapshot_id: &str,
    pending_reload: Option<PendingReload>,
) -> Result<(), SyncError> {
    let path = workspace_record_path(dir, session_id);
    std::fs::create_dir_all(path.parent().expect("has parent"))?;
    let rec = WorkspaceRecord {
        session_id: session_id.trim().to_string(),
        base_snapshot_id: snapshot_id.to_string(),
        updated_at: unix_now(),
        pending_reload,
    };
    // Write a temp file and rename it over the record, so a reader (a status request, the
    // watcher) never sees a half-written record and falls back to "based on the newest".
    let tmp = path.with_extension(format!("json.{}.tmp", Ulid::new()));
    std::fs::write(&tmp, serde_json::to_vec_pretty(&rec)?)?;
    if let Err(err) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(err.into());
    }
    Ok(())
}

/// True when `path` was modified after `since_ms` (unix milliseconds). A file FLint wrote
/// itself just before recording `since_ms` is not.
fn modified_after(path: &Path, since_ms: u64) -> bool {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .is_some_and(|d| d.as_millis() > u128::from(since_ms))
}

/// How far a `peers/<node>/env` record can be trusted (ordered: higher is better).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum EnvTrust {
    /// Under another node's key, a bad signature, or written by an author the node did not sign.
    Invalid,
    /// No signature (written by a daemon before 0.3.0-beta.3).
    Unsigned,
    /// Signed by the node, and written by the author it signed.
    Verified,
}

fn env_signing_message(author_hex: &str) -> Vec<u8> {
    format!("flint/peer-env/author/v1/{author_hex}").into_bytes()
}

fn check_peer_env(key: &[u8], env: &PeerEnvironment, entry_author: &[u8; 32]) -> EnvTrust {
    let key_node = std::str::from_utf8(key)
        .ok()
        .and_then(|k| k.strip_prefix("peers/"))
        .and_then(|k| k.strip_suffix("/env"));
    if key_node != Some(env.node_id.as_str()) {
        return EnvTrust::Invalid;
    }
    let (author, sig) = match (&env.author_id, &env.node_sig) {
        (None, None) => return EnvTrust::Unsigned,
        (Some(author), Some(sig)) => (author, sig),
        _ => return EnvTrust::Invalid,
    };
    if *author != to_hex(entry_author) {
        return EnvTrust::Invalid;
    }
    let (Ok(node), Some(sig)) = (
        EndpointId::from_str(&env.node_id),
        from_hex(sig).and_then(|b| <[u8; 64]>::try_from(b).ok()),
    ) else {
        return EnvTrust::Invalid;
    };
    let signature = iroh::Signature::from_bytes(&sig);
    match node.verify(&env_signing_message(author), &signature) {
        Ok(()) => EnvTrust::Verified,
        Err(_) => EnvTrust::Invalid,
    }
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn from_hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

/// Set or clear the pending reload of a working copy, keeping its base.
pub fn set_pending_reload(
    project_dir: &Path,
    session_id: &str,
    pending: Option<PendingReload>,
) -> Result<(), SyncError> {
    let Some(rec) = read_workspace_record(project_dir, session_id) else {
        return Ok(());
    };
    if rec.pending_reload == pending {
        return Ok(());
    }
    write_workspace_record(project_dir, session_id, &rec.base_snapshot_id, pending)
}

/// Put backup `backup_id` back as the project file `flp_path`. The current file is backed up
/// first (so the restore can be undone), the folder's base becomes the backup's base, and a
/// reload is pending. Returns the backup that was restored.
pub fn restore_backup(
    flp_path: &Path,
    session_id: &str,
    backup_id: &str,
) -> Result<BackupInfo, SyncError> {
    let (project_dir, flp_name) = split_project_path(flp_path)?;
    let (restored, path) = backups::find_backup(&project_dir, &flp_name, backup_id)?;
    let bytes = std::fs::read(&path)?;
    let record = read_workspace_record(&project_dir, session_id);
    let still_open = still_open_backup(record.as_ref());
    let safety = if flp_path.is_file() {
        let base = record.map(|r| r.base_snapshot_id).filter(|b| !b.is_empty());
        Some(backups::create_backup(
            &project_dir,
            flp_path,
            base.as_deref(),
            BackupReason::Restore,
            Some(backup_id),
        )?)
    } else {
        None
    };
    backups::replace_file(flp_path, &bytes)?;
    let pending = PendingReload {
        snapshot_id: restored.base_snapshot_id.clone(),
        backup_id: safety.map(|s| s.backup_id),
        reason: BackupReason::Restore,
        since_ms: unix_ms(),
        open_backup_id: still_open,
    };
    let base = restored.base_snapshot_id.clone().unwrap_or_default();
    write_workspace_record(&project_dir, session_id, &base, Some(pending))?;
    Ok(restored)
}

/// After FL Studio saved the old project over a pulled (or restored) version, keep what was
/// saved: the folder goes back to the base the replaced file had, and nothing is pending.
pub fn keep_local_after_reload(flp_path: &Path, session_id: &str) -> Result<(), SyncError> {
    let (project_dir, flp_name) = split_project_path(flp_path)?;
    let Some(pending) =
        read_workspace_record(&project_dir, session_id).and_then(|r| r.pending_reload)
    else {
        return Ok(());
    };
    let base = pending
        .open_backup()
        .and_then(|id| backups::find_backup(&project_dir, &flp_name, id).ok())
        .and_then(|(info, _)| info.base_snapshot_id)
        .unwrap_or_default();
    write_workspace_record(&project_dir, session_id, &base, None)
}

fn split_project_path(flp_path: &Path) -> Result<(PathBuf, String), SyncError> {
    let dir = flp_path
        .parent()
        .ok_or_else(|| SyncError::BadRequest(format!("{} has no folder", flp_path.display())))?;
    let name = flp_path
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    Ok((dir.to_path_buf(), name))
}

/// True when two versions have no musical differences, whichever FL Studio version saved
/// each file (opening a project in another version and saving it changes no music).
fn same_music(a: &ProjectManifest, b: &ProjectManifest) -> bool {
    let diff = flint_flp::diff_manifests(a, b);
    diff.summary_lines.len() == usize::from(diff.fl_version_changed.is_some())
}

/// When the folder's file was replaced and FL Studio has not reopened it yet: the backup of
/// the project FL Studio still has open (to carry over to the next replacement).
fn still_open_backup(record: Option<&WorkspaceRecord>) -> Option<String> {
    record
        .and_then(|r| r.pending_reload.as_ref())
        .and_then(|p| p.open_backup().map(str::to_string))
}

/// `path`, or `name-2.ext`, `name-3.ext`, ... - the first one that does not exist yet.
fn unique_file(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2..)
        .map(|n| path.with_file_name(format!("{stem}-{n}{ext}")))
        .find(|candidate| !candidate.exists())
        .expect("unbounded search")
}

/// BLAKE3 hash of a file on disk (`None` if it cannot be read).
fn file_hash(path: &Path) -> Option<Hash> {
    let mut hasher = blake3::Hasher::new();
    let mut reader = BufReader::new(File::open(path).ok()?);
    hasher.update_reader(&mut reader).ok()?;
    Some(Hash::from(hasher.finalize()))
}

/// The file a sample path stored in a project points at on this computer, if it is a plain
/// absolute path or a path relative to the project folder (FL Studio's `%FLStudio...%`
/// placeholders are not resolved).
fn local_sample(project_dir: &Path, raw: &str) -> Option<PathBuf> {
    if raw.is_empty() || raw.contains('%') {
        return None;
    }
    let path = Path::new(raw);
    let local = if path.is_absolute() {
        path.to_path_buf()
    } else {
        project_dir.join(path)
    };
    local.is_file().then_some(local)
}

/// `dir`, or `dir-2`, `dir-3`, ... - the first one that does not exist yet.
fn unique_dir(dir: &Path) -> PathBuf {
    if !dir.exists() {
        return dir.to_path_buf();
    }
    let name = dir
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    (2..)
        .map(|n| dir.with_file_name(format!("{name}-{n}")))
        .find(|candidate| !candidate.exists())
        .expect("unbounded search")
}

fn absolute(path: &Path) -> Result<PathBuf, SyncError> {
    Ok(std::path::absolute(path)?)
}

fn basename(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// The parent of a push from `project_dir`: `explicit`, else the folder's `.flint` record,
/// else the newest snapshot, else none (first push).
fn choose_parent(
    existing: &[Snapshot],
    explicit: Option<String>,
    project_dir: &Path,
    session_id: &str,
) -> Result<(Option<String>, ParentSource), SyncError> {
    // Using "newest in the session" unconditionally was wrong whenever the pusher started
    // from an older version: the diff then showed other people's work as reverted and the
    // branch was hidden. The parent is the version this folder was pulled from (or last
    // pushed), unless told otherwise.
    if let Some(explicit) = explicit {
        if !existing.iter().any(|s| s.id == explicit) {
            return Err(SyncError::SnapshotNotFound(explicit));
        }
        return Ok((Some(explicit), ParentSource::Explicit));
    }
    // An empty base means "not known" (a restored backup that predates any pull or push).
    if let Some(rec) =
        read_workspace_record(project_dir, session_id).filter(|r| !r.base_snapshot_id.is_empty())
    {
        return Ok((Some(rec.base_snapshot_id), ParentSource::Workspace));
    }
    Ok(match existing.last() {
        Some(latest) => (Some(latest.id.clone()), ParentSource::Latest),
        None => (None, ParentSource::None),
    })
}

/// Human-readable musical diff of `manifest` against the parent snapshot.
fn diff_against_parent(
    existing: &[Snapshot],
    parent_id: Option<&str>,
    manifest: &ProjectManifest,
) -> Vec<String> {
    match parent_id {
        None => vec![format!(
            "Initial push ({} channels, {} patterns, {} samples)",
            manifest.channels.len(),
            manifest.patterns.len(),
            manifest.samples.len()
        )],
        Some(pid) => match existing.iter().find(|s| s.id == pid) {
            Some(parent) => flint_flp::diff_manifests(&parent.manifest, manifest).summary_lines,
            None => vec![format!(
                "Based on snapshot {pid}, which has not synced to this machine yet, so no diff is available"
            )],
        },
    }
}

/// Find a sample referenced by a `.flp` on this machine.
///
/// Paths inside `.flp` files are written by whichever OS saved the project: `C:\Users\...` or
/// `Drums\kick.wav` from Windows, `/Users/...` or `Drums/kick.wav` from macOS. Both separators
/// are accepted, and relative paths are resolved against the project folder (never the
/// daemon's working directory). Falls back to `Samples/<name>`, `<name>` and the project's
/// FL data folder.
fn resolve_sample_path(
    raw_sample: &str,
    project_dir: &Path,
    data_path: Option<&str>,
) -> Option<PathBuf> {
    let direct = Path::new(raw_sample);
    if direct.is_absolute() && direct.is_file() {
        return Some(direct.to_path_buf());
    }
    let segments: Vec<&str> = path_segments(raw_sample).collect();
    let basename = *segments.last()?;
    let mut candidates = Vec::new();
    if !looks_absolute_or_variable(raw_sample) {
        candidates.push(join_segments(project_dir, &segments));
    }
    candidates.push(project_dir.join("Samples").join(basename));
    candidates.push(project_dir.join(basename));
    if let Some(dp) = data_path {
        let dp_path = Path::new(dp);
        candidates.push(dp_path.join("Samples").join(basename));
        candidates.push(dp_path.join(basename));
    }
    candidates.into_iter().find(|c| c.is_file())
}

/// True for absolute paths of any OS (`/x`, `\\server\x`, `C:\x`, `C:/x`) and FL path
/// variables (`%FLStudioUserData%\...`), which are not relative to the project folder.
fn looks_absolute_or_variable(raw: &str) -> bool {
    let b = raw.as_bytes();
    raw.starts_with(['/', '\\', '%'])
        || (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
}

fn join_segments(root: &Path, segments: &[&str]) -> PathBuf {
    let mut out = root.to_path_buf();
    for seg in segments {
        out.push(seg);
    }
    out
}

/// Segments of a path written with either separator, without empty, `.`, `..` and drive-letter
/// (`C:`) segments, so the result can never escape the folder it is joined to.
fn path_segments(raw: &str) -> impl Iterator<Item = &str> {
    raw.split(['/', '\\'])
        .filter(|seg| !seg.is_empty() && *seg != "." && *seg != ".." && !is_drive_letter(seg))
}

fn is_drive_letter(seg: &str) -> bool {
    let b = seg.as_bytes();
    b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

/// Normalize a relative path from a zip or folder into a safe `a/b/c` key.
/// `None` if nothing is left.
fn sanitize_rel_key(raw: &str) -> Option<String> {
    let parts: Vec<&str> = path_segments(raw).collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// The folder name for a pulled snapshot. Snapshot ids are ULIDs; anything else (a path, `..`,
/// an absolute path written by a malicious collaborator) is rejected.
fn snapshot_dir_name(id: &str) -> Result<String, SyncError> {
    Ulid::from_string(id)
        .map(|u| u.to_string())
        .map_err(|_| SyncError::InvalidSnapshot(format!("bad snapshot id '{}'", short(id, 40))))
}

/// The local file name for a pulled `.flp`: only the last path segment of the name the author
/// recorded, made portable, so it can never escape the pull folder.
fn flp_file_name(recorded: &str) -> String {
    match path_segments(recorded).last() {
        Some(name) => portable_file_name(name),
        None => "project.flp".to_string(),
    }
}

/// Join an asset key under `root` for writing, making every segment a valid file name on
/// Windows, macOS and Linux (see [`portable_file_name`]).
fn sanitize_relative_join(root: &Path, rel: &str) -> PathBuf {
    let mut out = root.to_path_buf();
    for seg in path_segments(rel) {
        out.push(portable_file_name(seg));
    }
    out
}

/// A file name that every OS accepts. macOS and Linux allow `?`, `:`, `*`, `"`, `<`, `>`, `|`,
/// trailing dots and names like `CON`; Windows does not, so a sample named `Intro: Vox?.wav` on
/// a Mac would make the pull fail on Windows. Those characters become `_`, trailing dots and
/// spaces are dropped, and reserved Windows names get a `_` prefix. Applied on every OS so a
/// pulled project has the same layout everywhere (the pulled `.flp` is rewritten to match).
fn portable_file_name(name: &str) -> String {
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let mut out: String = name
        .chars()
        .map(|c| {
            if matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*') || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    while out.ends_with(['.', ' ']) {
        out.pop();
    }
    if out.is_empty() {
        return "_".to_string();
    }
    let stem = out
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    if RESERVED.contains(&stem.as_str()) {
        out.insert(0, '_');
    }
    out
}

/// OS metadata that zip tools add and that is never part of a project: macOS `__MACOSX/`
/// folders, `._*` AppleDouble files and `.DS_Store`; Windows `Thumbs.db` and `desktop.ini`.
fn is_os_junk(key: &str) -> bool {
    key.split('/')
        .any(|seg| seg.eq_ignore_ascii_case("__MACOSX"))
        || key.rsplit('/').next().is_some_and(|name| {
            name.starts_with("._")
                || name.eq_ignore_ascii_case(".DS_Store")
                || name.eq_ignore_ascii_case("Thumbs.db")
                || name.eq_ignore_ascii_case("desktop.ini")
        })
}

fn parse_hash(hex: &str) -> Result<Hash, SyncError> {
    Hash::from_str(hex.trim()).map_err(|e| SyncError::InvalidHash(hex.to_string(), e.to_string()))
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peer_env_records_must_be_signed_by_their_own_node() {
        let node_key = iroh::SecretKey::generate();
        let node_id = node_key.public().to_string();
        let author = [7u8; 32];
        let author_hex = to_hex(&author);
        let signed = PeerEnvironment {
            node_id: node_id.clone(),
            display_name: "Bob".into(),
            author_id: Some(author_hex.clone()),
            node_sig: Some(to_hex(
                &node_key.sign(&env_signing_message(&author_hex)).to_bytes(),
            )),
            ..Default::default()
        };
        let key = format!("peers/{node_id}/env");
        assert_eq!(
            check_peer_env(key.as_bytes(), &signed, &author),
            EnvTrust::Verified
        );
        // Copied into another author's entry (someone else re-publishing Bob's record).
        assert_eq!(
            check_peer_env(key.as_bytes(), &signed, &[8u8; 32]),
            EnvTrust::Invalid
        );
        // Under another node's key, or claiming another node in the payload.
        let other = iroh::SecretKey::generate().public().to_string();
        assert_eq!(
            check_peer_env(format!("peers/{other}/env").as_bytes(), &signed, &author),
            EnvTrust::Invalid
        );
        // Signed by a different key.
        let mut forged = signed.clone();
        forged.node_sig = Some(to_hex(
            &iroh::SecretKey::generate()
                .sign(&env_signing_message(&author_hex))
                .to_bytes(),
        ));
        assert_eq!(
            check_peer_env(key.as_bytes(), &forged, &author),
            EnvTrust::Invalid
        );
        forged.node_sig = Some("zz".into());
        assert_eq!(
            check_peer_env(key.as_bytes(), &forged, &author),
            EnvTrust::Invalid
        );
        // Old daemons: no signature at all.
        let old = PeerEnvironment {
            node_id: node_id.clone(),
            display_name: "Old".into(),
            ..Default::default()
        };
        assert_eq!(
            check_peer_env(key.as_bytes(), &old, &author),
            EnvTrust::Unsigned
        );
        assert!(EnvTrust::Verified > EnvTrust::Unsigned && EnvTrust::Unsigned > EnvTrust::Invalid);
    }

    #[test]
    fn sanitizes_zip_paths() {
        assert_eq!(
            sanitize_rel_key("Samples/Kick.wav").as_deref(),
            Some("Samples/Kick.wav")
        );
        assert_eq!(
            sanitize_rel_key("..\\..\\evil.wav").as_deref(),
            Some("evil.wav")
        );
        assert_eq!(sanitize_rel_key("C:\\x\\y.wav").as_deref(), Some("x/y.wav"));
        assert_eq!(sanitize_rel_key("./"), None);
        // A colon inside a (macOS) file name is kept; only drive letters are dropped.
        assert_eq!(
            sanitize_rel_key("Vox/Intro: Lead.wav").as_deref(),
            Some("Vox/Intro: Lead.wav")
        );
    }

    #[test]
    fn file_names_are_valid_on_every_os() {
        assert_eq!(portable_file_name("Intro: Lead?.wav"), "Intro_ Lead_.wav");
        assert_eq!(portable_file_name("a<b>c|d*e\"f.wav"), "a_b_c_d_e_f.wav");
        assert_eq!(portable_file_name("take 3. "), "take 3");
        assert_eq!(portable_file_name("CON.wav"), "_CON.wav");
        assert_eq!(portable_file_name("nul"), "_nul");
        assert_eq!(portable_file_name("Console.wav"), "Console.wav");
        assert_eq!(portable_file_name("..."), "_");
        assert_eq!(portable_file_name("Kick 808.wav"), "Kick 808.wav");
        let joined = sanitize_relative_join(Path::new("out"), "Vox/Intro: Lead.wav");
        assert_eq!(joined, Path::new("out").join("Vox").join("Intro_ Lead.wav"));
    }

    #[test]
    fn os_junk_is_recognised() {
        assert!(is_os_junk("__MACOSX/Drums/._kick.wav"));
        assert!(is_os_junk("Drums/._kick.wav"));
        assert!(is_os_junk(".DS_Store"));
        assert!(is_os_junk("Samples/Thumbs.db"));
        assert!(!is_os_junk("Drums/kick.wav"));
        assert!(!is_os_junk("song.flp"));
    }

    #[test]
    fn sample_paths_from_either_os_resolve_against_the_project_folder() {
        let dir = std::env::temp_dir().join(format!("flint_resolve_{}", Ulid::new()));
        std::fs::create_dir_all(dir.join("Drums")).unwrap();
        std::fs::create_dir_all(dir.join("Samples")).unwrap();
        std::fs::write(dir.join("Drums").join("kick.wav"), b"k").unwrap();
        std::fs::write(dir.join("Samples").join("snare.wav"), b"s").unwrap();
        let kick = dir.join("Drums").join("kick.wav");
        let snare = dir.join("Samples").join("snare.wav");

        // Relative, written on Windows or on macOS.
        assert_eq!(
            resolve_sample_path("Drums\\kick.wav", &dir, None),
            Some(kick.clone())
        );
        assert_eq!(
            resolve_sample_path("Drums/kick.wav", &dir, None),
            Some(kick.clone())
        );
        // Absolute path from the other OS: falls back to Samples/<name>.
        assert_eq!(
            resolve_sample_path("C:\\Users\\alex\\Loops\\snare.wav", &dir, None),
            Some(snare.clone())
        );
        assert_eq!(
            resolve_sample_path("/Users/alex/Music/snare.wav", &dir, None),
            Some(snare)
        );
        // A real absolute path on this machine.
        let abs = kick.to_string_lossy().to_string();
        assert_eq!(
            resolve_sample_path(&abs, Path::new("elsewhere"), None),
            Some(kick)
        );
        // Nothing to find.
        assert_eq!(resolve_sample_path("Drums/missing.wav", &dir, None), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unique_dir_never_reuses_an_existing_folder() {
        let base = std::env::temp_dir().join(format!("flint_unique_{}", Ulid::new()));
        std::fs::create_dir_all(&base).unwrap();
        let next = unique_dir(&base);
        assert_ne!(next, base);
        assert!(next.to_string_lossy().ends_with("-2"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn pulled_flp_name_never_escapes_the_pull_folder() {
        assert_eq!(flp_file_name("song.flp"), "song.flp");
        assert_eq!(flp_file_name(r"..\..\AppData\Startup\x.bat"), "x.bat");
        assert_eq!(flp_file_name("../../../.zshrc"), ".zshrc");
        assert_eq!(flp_file_name("/etc/passwd"), "passwd");
        assert_eq!(flp_file_name(r"C:\Windows\x.flp"), "x.flp");
        assert_eq!(flp_file_name("C:"), "project.flp");
        assert_eq!(flp_file_name(".."), "project.flp");
        assert_eq!(flp_file_name(""), "project.flp");
        assert_eq!(flp_file_name("Intro: Vox?.flp"), "Intro_ Vox_.flp");
    }

    #[test]
    fn snapshot_dir_must_be_a_ulid() {
        let id = Ulid::new().to_string();
        assert_eq!(snapshot_dir_name(&id).unwrap(), id);
        for bad in ["..", "../x", r"..\..\x", "/abs", "C:", "", "01SNAP"] {
            assert!(
                matches!(snapshot_dir_name(bad), Err(SyncError::InvalidSnapshot(_))),
                "{bad:?} must be rejected"
            );
        }
    }

    #[test]
    fn workspace_record_round_trips() {
        let dir = std::env::temp_dir().join(format!("flint_ws_{}", Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        write_workspace_record(&dir, "sess", "01SNAP", None).unwrap();
        let rec = read_workspace_record(&dir, "sess").unwrap();
        assert_eq!(rec.base_snapshot_id, "01SNAP");
        assert!(read_workspace_record(&dir, "other").is_none());
        // Rewriting leaves no temp files behind.
        write_workspace_record(&dir, "sess", "01NEXT", None).unwrap();
        assert_eq!(
            read_workspace_record(&dir, "sess")
                .unwrap()
                .base_snapshot_id,
            "01NEXT"
        );
        let leftovers: Vec<_> = std::fs::read_dir(dir.join(WORKSPACE_DIR))
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn only_saves_after_the_replacement_count() {
        let dir = std::env::temp_dir().join(format!("flint_mod_{}", Ulid::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("song.flp");
        std::fs::write(&file, b"x").unwrap();
        let at = |ms: u64| UNIX_EPOCH + Duration::from_millis(ms);
        File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(at(1_000_000))
            .unwrap();
        assert!(modified_after(&file, 999_999));
        assert!(!modified_after(&file, 1_000_000), "FLint's own write");
        assert!(!modified_after(&file, 2_000_000));
        assert!(!modified_after(&dir.join("missing.flp"), 0));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
