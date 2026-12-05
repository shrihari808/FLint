# FLint - Architecture Specification (v2 / Direction C)

> **DAW-Aware, Local-First, Pure-P2P Collaboration for FL Studio**  
> Combining `.flp` project intelligence (semantic musical diffs, missing-plugin detection, deduplicated sync) with VST3 superpowers inside the DAW (bar-synced audio previews, bar-locked comments, and drag-and-drop stem/MIDI sharing).

---

## 1. Product Vision & The Killer Loop

Generic sync tools (Syncthing, Google Drive, Dropbox) treat DAW projects as opaque blobs. They create conflicted copies, re-upload hundreds of megabytes for a one-note change, can't tell you what changed musically, and leave you stranded when your collaborator uses a VST you don't own.

FLint splits collaboration cleanly across **two collaborating components**, so each does only what it is uniquely good at:

1. **A Persistent Local Rust Daemon (`flint-daemon`)**: handles `.flp` parsing, musical diffing, installed-VST scanning, file watching, content-addressed deduplication, and pure-P2P replication.
2. **A Lightweight Plugin (`FLint.vst3`, plus `FLint.component` (AU) on macOS)**: lives inside FL Studio's audio engine to capture bar-synced audio previews & stems, read live playhead/BPM transport info (`AudioPlayHead`), host bar-locked mix comments, and drag-and-drop shared stems/MIDI straight onto FL Studio's Playlist or Channel Rack.

### The Signature Workflow Loop
1. Producer A edits their FL Studio project and saves (`Ctrl+S`).
2. `flint-daemon` parses the `.flp`, computes a **semantic musical diff** (e.g., *"BPM 128→132, added Serum on Ch 6, edited 'Chorus Chords' (+14 notes)"*), hashes only newly added audio files, and checks against Producer B's advertised VST inventory.
3. FLint warns inside the VST3: *"Alex doesn't have RC-20 on Mixer Insert 5."*
4. Producer A clicks **Capture Stem** in the VST3 (bar-synced automatically to the loop region) and hits **Push**. FLint attaches both a master audio preview and the bounced stem.
5. Producer B opens FLint, auditions v3 vs v4 directly from the waveform preview, reads bar-locked notes (*"Bar 33.1 - snare feels slightly late"*), and **drags the RC-20 stem straight from the FLint VST3 window onto their Playlist**.

---

## 2. Key Technical Decision: Why `iroh` Replaces Hyperswarm in Rust

The original V1 prototype (`sidecar/`) used Node.js + Holepunch (`hypercore` / `hyperswarm` / `corestore`). Moving the daemon to **Rust** gives us a single native binary, zero Node/`pkg` native-addon headaches, and fast binary `.flp` parsing - however, **Hyperswarm and Autobase have no production-ready Rust implementation**.

Instead, FLint v2 uses **[Iroh](https://iroh.computer/) (v1.x)**: a modern, production-grade Rust P2P stack built on QUIC by n0-computer that preserves the exact same pure-P2P, zero-central-database philosophy while solving every V1 limitation natively:

| Requirement | V1 (Node + Hypercore) | V2 (Rust + Iroh) |
|---|---|---|
| **Peer discovery & NAT traversal** | Hyperswarm DHT | `iroh` (dial by 32-byte Ed25519 NodeId over QUIC, UDP hole-punching + relay fallback) |
| **Multi-writer history** | Broken (Hypercore is single-writer; required Autobase) | `iroh-docs` (multi-writer eventually-consistent document store out of the box) |
| **Deduplicated audio/project sync** | Broken (base64 full `.zip` in JSON) | `iroh-blobs` (BLAKE3 content-addressed verified streaming; only new/changed files transfer) |
| **Live peer presence & signals** | Polling CLI every 10s (froze UI) | `iroh-gossip` (lightweight P2P pub-sub for live online/offline status & live notifications) |
| **True offline async P2P** | Impossible when peers aren't online together | Optional **`flint-daemon --seeder`** mode - any self-hosted VPS, Raspberry Pi, or always-on home PC can join a session with a **read-only** ticket as an always-on peer. It is *not* blind: it stores and can read everything (see §6) |

---

## 3. System Architecture

```mermaid
flowchart LR
    subgraph DAW["FL Studio (Host Process)"]
        VST["FLint.vst3 (JUCE / C++)<br/>• AudioPlayHead (BPM / Bar / Beat)<br/>• Master Preview & Stem Recorder<br/>• Waveform Audition & Bar Comments<br/>• Drag-and-Drop Stem/MIDI Crate"]
    end

    subgraph LOCAL["Local Machine (Background Process)"]
        DAEMON["flint-daemon (Rust)"]
        FLP["flint-flp<br/>FLP Binary Parser,<br/>Semantic Diff, VST Scanner"]
        SYNC["flint-sync<br/>iroh + iroh-blobs +<br/>iroh-docs + iroh-gossip"]
        WATCH["File Watcher (notify)<br/>+ Local SQLite Cache"]

        DAEMON --> FLP
        DAEMON --> SYNC
        DAEMON --> WATCH
    end

    subgraph NET["Pure P2P Network (QUIC / NAT Hole-Punching)"]
        PEER["Collaborator's flint-daemon"]
        SEED["Optional Always-On Seeder<br/>(flint-daemon --seeder)"]
    end

    VST <-->|"localhost HTTP + WebSocket<br/>(Non-blocking, zero subprocesses)"| DAEMON
    SYNC <-->|"iroh QUIC (Direct P2P / Relay)"| PEER
    SYNC <-->|"Optional 24/7 Async Sync"| SEED
```

### Platforms

FLint ships for **Windows and macOS** (Apple Silicon and Intel), the two platforms FL Studio runs on, and collaborators on either can work together on the same session. Rules that keep it that way:
- **Daemon:** one Rust codebase. OS-specific code is limited to folder locations (plugin folders, app-data folder) and file permissions, and the per-OS lists are plain functions unit-tested on every OS.
- **Projects move between OSes.** Sample paths inside a `.flp` may be Windows (`C:\...`, `Drums\kick.wav`) or macOS (`/Users/...`, `Drums/kick.wav`) style; both are understood. Pulled files get names valid on every OS (`Intro: Vox?.wav` → `Intro_ Vox_.wav`), and the pulled `.flp` is rewritten to point at them. Zips made on a Mac have their `__MACOSX/`, `._*` and `.DS_Store` entries ignored.
- **Plugin:** VST3 on both; AU as well on macOS; universal (arm64 + x86_64) macOS build.
- **CI** builds and tests the daemon on Windows, macOS arm64 and macOS Intel, and builds the plugin (validating the AU with `auval`) on Windows and macOS.

| | Windows | macOS |
|---|---|---|
| Data folder (`daemon.json`, keys, blobs) | `%LOCALAPPDATA%\FLint\FLint\data\` | `~/Library/Application Support/dev.FLint.FLint/` |
| Plugin formats | VST3 | VST3 + AU |
| Plugin install | `C:\Program Files\Common Files\VST3\` (installer needs admin: FL Studio ignores the per-user folder) | `~/Library/Audio/Plug-Ins/VST3/` and `.../Components/` |
| Plugin folders scanned | `Program Files\Common Files\VST3`/`CLAP`/`VST2`, `VSTPlugins`, per-user `Programs\Common` | `/Library/Audio/Plug-Ins/{VST3,VST,CLAP,Components}` and the same under `~/Library` |
| FL plugin database | `Documents\Image-Line\<FL>\Presets\Plugin database\Installed` | `~/Documents/Image-Line/<FL>/Presets/Plugin database/Installed` |
| Default pull folder | `Documents\FLint\<session>` | `~/Documents/FLint/<session>` |
| Private files | protected by the per-user AppData ACL | `0600` files, `0700` data folder |
| Daemon install (release) | `C:\Program Files\FLint\` (`flint-daemon.exe` CLI + `flintd.exe`) | `~/Library/Application Support/dev.FLint.FLint/bin/` (`flint-daemon` only; `flintd` exists to hide the Windows console) |
| Auto-start (installer, `flint-daemon autostart enable`, or `PUT /settings`) | per-user `HKCU\...\Run` value `FLint` → `flintd.exe` (no console window) | per-user LaunchAgent `~/Library/LaunchAgents/dev.flint.daemon.plist` → `flintd` |
| Log files (`flint-daemon logs`) | `<data folder>\logs\` | `~/Library/Logs/FLint/` |

### Core Architectural Rules (Eliminating All V1 Pitfalls)
1. **No Subprocess Spawning:** `flint-daemon` runs as a persistent background service (auto-started on login or launched once if not running). `FLint.vst3` communicates over `http://127.0.0.1:<port>` and `ws://127.0.0.1:<port>/events` on a background network thread - **never blocking JUCE's audio thread or message thread**.
2. **Content-Addressed Storage, Never Zipped Blobs:** Projects are unpacked/read directly from FL Studio project folders (or extracted once if opened from a `.zip`). Every `.flp`, audio sample, preview clip, and stem is hashed with **BLAKE3** into `iroh-blobs`. Changing 1 MIDI note syncs only the ~500 KB `.flp` + metadata.
3. **Separate Metadata from Heavy Blobs:** Version logs, diffs, comments, and crate entries live in `iroh-docs` as tiny JSON records referencing BLAKE3 blob hashes. Reading full version history is instant and uses kilobytes of RAM.
4. **Session Binding Persisted in the DAW Project:** `FLintAudioProcessor::getStateInformation` / `setStateInformation` saves the `session_id` (and project path hint) inside the `.flp`, so reopening a project automatically reconnects to the right FLint session.

---

## 4. Proposed Repository Structure

```text
FLint/
├── ARCHITECTURE.md            ← This document
├── FLint_Dev_Checklist.md     ← Phased implementation checklist
├── README.md                  ← Setup & usage guide
├── daemon/                    ← Rust Cargo Workspace
│   ├── Cargo.toml
│   └── crates/
│       ├── flint-flp/         ← Standalone FL Studio .flp binary parser + diff engine
│       ├── flint-vst-scan/    ← Installed VST2/VST3/CLAP scanner (Windows/macOS)
│       ├── flint-sync/        ← iroh (blobs + docs + gossip) P2P layer + seeder logic
│       ├── flint-core/        ← Shared domain models (Session, Snapshot, Comment, CrateItem)
│       └── flint-daemon/      ← Persistent HTTP/WS server, file watcher, CLI & --seeder mode
├── plugin/                    ← JUCE plugin: VST3 (Windows + macOS) and AU (macOS), CMake
│   ├── CMakeLists.txt
│   └── Source/
│       ├── PluginProcessor.*  ← Audio passthrough, PlayHead tracker, ring-buffer recorder, state
│       ├── PluginEditor.*     ← Main tabbed UI (Timeline, Crate, Plugins, Settings)
│       ├── DaemonClient.*     ← Async HTTP/WebSocket client talking to 127.0.0.1
│       └── UI/                ← Waveform view, Version list, Comments panel, Drag-out Crate
└── sidecar/                   ← (Legacy Node.js V1 prototype - archive/remove once Phase 2 works)
```

---

## 5. Deep Dive Into Subsystems

### 5.1 `flint-flp`: FL Studio `.flp` Binary Parser & Musical Diff Engine
FL Studio's `.flp` format consists of two chunks:
- **`FLhd` (Header):** 6-byte payload containing format version, channel count, and PPQ (pulses per quarter note).
- **`FLdt` (Data):** A Type-Length-Value (TLV) event stream partitioned by event ID byte:
  - `0..=63` → 1-byte value (`u8`)
  - `64..=127` → 2-byte value (`u16`)
  - `128..=191` → 4-byte value (`u32` / `f32`)
  - `192..=255` → varint length-prefixed payload (strings, plugin state, pattern note arrays, automation)

**What `flint-flp` extracts into a normalized `ProjectManifest`:**
- FL Studio version string, BPM, time signature, PPQ, project title
- **Channels:** index, name, type (Sampler / Generator / Automation), plugin name, referenced sample path
- **Mixer Inserts:** index, name, volume/pan, ordered list of FX slot plugin names (native + VST wrapper plugin names)
- **Patterns:** index, name, note count & hash of MIDI note events
- **Audio Assets:** complete deduplicated set of referenced audio sample paths

**Semantic Diffing (`diff(prev: &ProjectManifest, next: &ProjectManifest) -> MusicalDiff`):**
Produces human-readable structured changes automatically on every push:
- Tempo / FL version changes
- Added / removed / renamed channels and plugins
- Added / removed FX on specific mixer inserts
- Modified / added / removed patterns (with note deltas)
- Added / removed audio sample dependencies

### 5.2 Missing-Plugin & Environment Compatibility Guard
- `flint-vst-scan` scans the standard plugin folders of the OS it runs on (see *Platforms* in §3: VST3 / VST2 / CLAP on Windows, plus AU `Components` on macOS, system-wide and per-user), FL Studio's own plugin database, and `FLINT_PLUGIN_DIRS`. On macOS plugins are bundle folders; each counts as one plugin.
- Each peer publishes its installed plugin list + FL Studio version into the session's `iroh-docs` namespace (`peers/<node_id>/env`).
- Before pushing or pulling, `flint-daemon` cross-references the `.flp`'s plugin inventory against every collaborator's `env` record and flags:
  - Missing third-party VSTs (with exact Channel or Mixer Insert number so you know which track to stem-capture!)
  - FL Studio version mismatches (e.g., saving in FL 2024.2 while a peer is on FL 2024.1)

### 5.3 `flint-sync`: Data Model on `iroh-docs` + `iroh-blobs`
Every FLint collaboration session corresponds to one `iroh-docs` namespace (shared via an invite ticket string, e.g. `flint1...`).

**Keys stored inside the session's `iroh-docs` namespace:**
- `meta/session` → `{ name, created_at, created_by }`
- `peers/<author_id>/env` → `{ display_name, fl_version, installed_plugins: [...], updated_at }`
- `snapshots/<timestamp_ulid>_<author_id>` →
  ```json
  {
    "id": "01J...",
    "parent_ids": ["01H..."],
    "author": "alex",
    "created_at": 1763915400,
    "note": "Tightened chorus drums + new lead",
    "flp_blob": "<blake3>",
    "flp_filename": "midnight_drive.flp",
    "manifest": { "bpm": 132.0, "fl_version": "24.2.1", "plugins": [...], "samples": [...] },
    "diff_summary": ["BPM 128 → 132", "Added Serum on Ch 6", "Mixer 5: +RC-20"],
    "assets": {
      "Samples/vox_hook.wav": "<blake3>",
      "Samples/808_punch.wav": "<blake3>"
    },
    "preview_audio_blob": "<blake3 | null>",
    "preview_peaks": [0.12, 0.48, 0.91, ...]
  }
  ```
- `comments/<snapshot_id>/<ulid>` →
  ```json
  {
    "id": "01J...",
    "author": "kshri",
    "bar": 33,
    "beat": 1.0,
    "time_sec": 60.0,
    "text": "Snare feels a touch late here",
    "resolved": false,
    "created_at": 1763915900
  }
  ```
- `crate/<ulid>` →
  ```json
  {
    "id": "01J...",
    "author": "alex",
    "kind": "stem" | "midi" | "preset",
    "name": "Ch5_RC20_Guitar_132bpm_8bars.wav",
    "bpm": 132.0,
    "start_bar": 17,
    "length_bars": 8,
    "source_track": "Mixer Insert 5",
    "blob": "<blake3>",
    "peaks": [...],
    "created_at": 1763915600
  }
  ```

**Why this data model works cleanly for multi-writer P2P:**
- Every snapshot, comment, and crate item has a unique `(timestamp_ulid, author_id)` key - **concurrent pushes from two collaborators never overwrite each other**. Both snapshots appear in the timeline as parallel branches with `parent_ids` preserved.
- Because `assets` maps relative paths to BLAKE3 hashes, `iroh-blobs` automatically skips downloading any sample you already have locally.

### 5.4 Localhost IPC Contract (`flint-daemon` ↔ `FLint.vst3`)

This section is the source of truth for the C++ client. The Rust definitions of every body and event are in `daemon/crates/flint-core/src/api.rs` (plus `Snapshot`, `Comment`, `CrateItem` and `DaemonEvent` in `flint-core/src/lib.rs`); keep the two in step. Run the server with `flint-daemon serve`.

**API version.** `api_version` is currently **1**. It changes only when an existing endpoint, field or event changes meaning or is removed. Adding endpoints, optional request fields, response fields or event types does not change it. Clients must refuse a daemon with a different `api_version` ("Please update FLint"), and must ignore fields and event `type`s they don't know.

**Discovery.** On start the daemon writes `daemon.json` to its data directory (`%LOCALAPPDATA%\FLint\FLint\data\daemon.json` on Windows, `~/Library/Application Support/dev.FLint.FLint/daemon.json` on macOS, mode `0600`) and removes it on clean shutdown:
```json
{ "port": 47821, "token": "<64 hex chars>", "pid": 1234, "api_version": 1, "daemon_version": "0.2.1", "started_at": 1764500000 }
```
The daemon tries port 47821 and falls back to a free port, so always read the port from this file. If the file exists and its port accepts connections, a second daemon refuses to start.

**Security.**
- Binds `127.0.0.1` only.
- Every request, including the WebSocket upgrade, needs header `X-FLint-Token: <token>` → else `401 unauthorized`.
- Any request with an `Origin` header, or a `Host` other than `127.0.0.1:<port>` / `localhost:<port>`, gets `403 forbidden`. This stops web pages (including DNS-rebinding attacks) from using the daemon. The C++ HTTP/WebSocket client must therefore **not send an `Origin` header**.

**Errors.** Every non-2xx response has the body `{ "code": "<code>", "message": "<text for humans>" }`. Codes: `unauthorized` (401), `forbidden` (403), `bad_request` (400), `invalid_ticket` (400), `not_found` (404), `session_not_found` (404), `snapshot_not_found` (404), `parse_error` (422, `.flp` could not be parsed), `job_busy` (409, e.g. a push while a pull replaces the same session's project file, or a restore while either runs), `blobs_unavailable` (503, no online peer has the files), `internal` (500).

**Jobs.** Push, pull, sync and join can take seconds to minutes, so they return `{ "job_id": "..." }` at once. The outcome arrives as a `job_updated` event, or by polling `GET /jobs/{id}`:
```json
{ "job_id": "01J...", "kind": "push|pull|sync|join", "session_id": "...", "status": "running|succeeded|failed",
  "started_at": 1764500000, "finished_at": 1764500004,
  "output": { "push": { ...PushResult } },          // when succeeded; key = kind
  "error": { "code": "blobs_unavailable", "message": "..." } }   // when failed
```
Request validation (unknown session, bad path) still fails synchronously with an error response, before a job is created. The daemon keeps the last 200 finished jobs.

**REST endpoints** (all paths absolute, all paths in bodies must be absolute):

| Method & path | Body | Response |
|---|---|---|
| `GET /health` | | `{ daemon_version, api_version, node_id, uptime_secs, features }`. `features` lists optional abilities: `"working_copy_pull"` (0.3.0-beta.3) means the daemon supports `binding_id` on pull and the backup, restore and reload-state endpoints. Older daemons omit the field. |
| `GET /profile` | | `{ display_name, saved }` (`saved: false` = OS user name fallback) |
| `PUT /profile` | `{ display_name }` | same as GET |
| `GET /sessions` | | `[{ session_id, meta: { name, created_by, created_at } \| null, writable }]` |
| `POST /sessions` | `{ name }` | `{ session_id, invite_ticket, meta }` (write ticket) |
| `POST /sessions/join` | `{ ticket }` | `{ session_id, job_id }`; the join job waits for the first sync and downloads the newest version's files |
| `GET /sessions/{id}/state` | | `{ session, peers: [{ node_id, display_name, fl_version, installed_plugin_count, online, is_self, updated_at }], snapshots (oldest first), comments, crate_items, compatibility: [CompatibilityReport] }` (newest snapshot vs every other peer) |
| `POST /sessions/{id}/push` | `{ flp_path, note?, parent?, preview_audio_path?, preview_peaks? }` | job → `PushResult { snapshot, new_blobs, reused_blobs, total_bytes_ingested, missing_samples, parent_source, diverged_from_latest, latest_snapshot_id }` |
| `POST /sessions/{id}/pull` | `{ snapshot_id?, out_dir?, wait_secs? (30), rewrite_sample_paths? (true), binding_id? }` | job → `PullResult { snapshot, output_dir, flp_path, files_written, downloaded_blobs, rewritten_sample_paths, original_flp_path, in_place, backup_id, reused_local_samples, flint_instances }`. **Without `binding_id` (copy mode):** a new folder every time; default `out_dir`: `Documents\FLint\<session name>`. **With `binding_id` (working copy, see below):** replaces that binding's `.flp` in place after a backup; when this computer has no such binding yet (first checkout) the project is written into `out_dir` (required, absolute). Conflicts with a running push on the session: `409 job_busy`. |
| `POST /sessions/{id}/sync` | `{ all?, wait_secs? }` or empty | job → `{ requested, already_local, downloaded, unavailable }` |
| `POST /sessions/{id}/prune` | `{ keep, dry_run? }` | `{ kept_snapshots, pruned_snapshots, released_blobs, legacy_pinned_blobs, dry_run }` |
| `POST /sessions/{id}/share` | `{ read_only?, hide_ip? }` or empty | `{ ticket }` |
| `POST /sessions/{id}/rotate` | | `{ old_session_id, created: { session_id, invite_ticket, meta }, copied_entries }` |
| `POST /sessions/{id}/comments` | `{ id?, snapshot_id, bar?, beat?, time_sec?, text, resolved? }` | `Comment`. With `id`: updates that comment (keeps author and time), e.g. to resolve it. |
| `POST /sessions/{id}/crate` | `{ file_path, kind: "stem"\|"midi"\|"preset", name?, bpm?, start_bar?, length_bars?, source_track?, peaks? }` | `CrateItem` |
| `GET /sessions/{id}/blobs/{hash}/path?name=<file name>&wait_secs=<n>` | | `{ path }`: a local copy for playback or drag-out, downloaded first if needed (waits up to `wait_secs`, default 30). Moved under `/sessions/{id}` because the session says which peers to download from. |
| `GET /bindings` | | `[Binding]`: `{ binding_id, session_id, flp_path, created_at, updated_at }` |
| `PUT /bindings/{binding_id}` | `{ session_id, flp_path, project_opened? }` | `ProjectStatus` (below). Creates or moves the binding and starts watching the `.flp`. `project_opened: true` (sent once, when FL Studio has just loaded the project) clears a pending "reload required". |
| `GET /bindings/{binding_id}` | | `ProjectStatus`, or `404 not_found` when this computer has no such binding |
| `DELETE /bindings/{binding_id}` | | `204`; stops watching |
| `GET /bindings/{binding_id}/backups` | | `[BackupInfo { backup_id, flp_name, base_snapshot_id, reason: "pull"\|"restore", replaced_by, size }]`, newest first. `backup_id` is the creation time in unix milliseconds. |
| `POST /bindings/{binding_id}/restore` | `{ backup_id }` | `ProjectStatus`. Backs up the current file first (so a restore can be undone), replaces the project with the backup, sets the base to the backup's base and marks a reload as required. `409 job_busy` while a pull or push runs for the session. |
| `POST /bindings/{binding_id}/reload-state` | `{ action: "keep_local"\|"dismiss" }` | `ProjectStatus`. `keep_local`: FL Studio saved the old project over a pull and the user keeps it; the base goes back to the pre-pull base. `dismiss`: forget the pending reload. |
| `GET /settings` | | `{ auto_prune_keep, auto_start, auto_start_supported, log_dir }` |
| `PUT /settings` | `{ auto_prune_keep?, auto_start? }` | same as GET. `auto_prune_keep: 0` turns automatic pruning off. |
| `GET /jobs` / `GET /jobs/{id}` | | `[JobInfo]` / `JobInfo` |
| `POST /shutdown` | | `202`; the daemon stops cleanly |
| `GET /events` | | WebSocket upgrade (below) |

**WebSocket stream (`ws://127.0.0.1:<port>/events`).** One JSON text message per event, tagged by `type`. Clients only receive; anything they send is ignored.

| `type` | Fields | When |
|---|---|---|
| `snapshot_received` | `session_id, snapshot_id, remote` | A snapshot record became readable here (`remote: true` = from a peer). Its files may still be downloading; the daemon starts fetching the newest version's files automatically. |
| `comment_added` | `session_id, comment_id` | A comment was added or updated, here or by a peer |
| `crate_item_added` | `session_id, item_id` | A crate item was added |
| `peer_presence` | `session_id, node_id, display_name, online, syncing` | A collaborator connected or disconnected, or this daemon started/stopped downloading from them (`syncing`). A peer that stops responding is shown offline after ~30 s (3 missed 10 s heartbeat checks). Since 0.3.0-beta.4 each heartbeat also marks every connected collaborator online, so a peer whose "neighbor up" event was missed still shows. |
| `job_updated` | `job: JobInfo` | A job started or finished |
| `sessions_changed` | | A session was created, joined or rotated, or a joined session's name arrived: refresh `GET /sessions` |
| `events_dropped` | `count` | This client fell behind and missed events: refresh everything |
| `sync_progress` | `session_id, peer_node_id, files, bytes_done, finished` | Files are downloading (pull, sync, auto-prefetch, blob path). Sent when the source peer changes and at most every 250 ms; `finished: true` at the end. The total size isn't known in advance: show bytes and file count. |
| `flp_modified_on_disk` | `session_id, binding_id, flp_path, diff_summary` | A bound `.flp` was saved (after 500 ms of quiet), or a push from it finished. `diff_summary` = unpushed changes; empty = nothing to push. |
| `pull_overwritten` | `session_id, binding_id, snapshot_id, restore_backup_id, flp_path` | After a working-copy pull (or restore), FL Studio saved the project it still had open, writing the old version back. `snapshot_id` = the version that was pulled; `restore_backup_id` = the backup that was restored, when a restore was overwritten. The plugin offers to restore it or keep what was saved. |
| `project_copy_detected` | `session_id, binding_id, bound_flp, copy_flp` | A `.flp` saved in a watched folder carries a FLint whose binding points at another, older file: the project was saved under a new name (Save As), or the user works in another copy of it (for example one FLint pulled and one in their own folder, each bound). Sent once per binding and copy. A copy in a folder no binding watches cannot be seen. |

The usual client loop: connect the WebSocket first, then `GET` the state, then refresh the affected session whenever an event names it.

**Project bindings (how a plugin instance finds its session).** The plugin never stores the session ID in the `.flp` (it is a read key, §7). Instead:
1. The first time a project is linked, the plugin generates a random `binding_id` (a UUID: 8–64 characters of `A-Z a-z 0-9 - _`), saves it in its state (`getStateInformation`), and calls `PUT /bindings/{binding_id}` with the session and the project's `.flp` path.
2. When the project is opened again, the plugin calls `GET /bindings/{binding_id}`. On this computer it gets the `ProjectStatus` back. On a collaborator's computer the daemon answers `404 not_found`, so the plugin offers "This project was linked to a FLint session on another computer. Join it?" and, after the user joins with a ticket, makes the same `PUT` there.
3. While bound, the daemon watches the `.flp` (its folder, non-recursively, so FL's `Backup/` autosaves are ignored) and sends `flp_modified_on_disk` after each save. A folder that does not exist yet (e.g. a disconnected drive) is retried every 30 s and on every `PUT`.

**FLint's state inside the `.flp`.** JUCE saves the plugin state as plain text inside the FL plugin-state event (213): `<FLintState version="1" bindingId="..." role="master|track"/>`. The daemon reads every such tag (`flint_flp::flint_instances`, also printed by `flint-daemon inspect <file>`). A push records them in the snapshot manifest as `flint_instances: [{ binding_id, role }]` (missing = pushed by a daemon before 0.3.0-beta.3, unknown; `[]` = saved without FLint), and `ProjectStatus.flint_saved` says whether the bound file has FLint in it.

**Working copy (Pull in place, 0.3.0-beta.3).** The bound project folder is the working copy. A pull with `binding_id`:
1. copies the current `.flp` to `<project>/.flint/backups/<unix_ms>.flp` with a `.json` sidecar (the newest 20 per file name are kept);
2. reuses samples already on this computer with the same BLAKE3 hash (the author's path, or the project-relative destination), and never overwrites a different file: a clashing sample goes to `Samples/<hash8>/<name>` and the `.flp` points there;
3. keeps this computer's FLint window (position, detached, minimized: the FL plugin-wrapper event 212 before FLint's state, matched by binding id) from the project FL Studio has open, so a reload opens FLint where this user left it (0.3.0-beta.4, `flint_flp::keep_flint_window_state`);
4. writes the new `.flp` to a temp file in `.flint/` and renames it over the bound file (the file name is kept), so a locked file leaves the original untouched;
5. records the new base and a `pending_reload` in `.flint/<session>.json`, binds the requesting id and every FLint id found in the pulled file to it (ids already used by another project are skipped), and re-stamps the watcher so FLint's own write is not reported as a save.

FL Studio still has the old project open, so `ProjectStatus.reload_required` stays set until the plugin reports `project_opened` or a save contains the new version. If the next save is the replaced project instead, the daemon sends `pull_overwritten`. A second pull (or a restore) before reloading keeps `open_backup_id` in `pending_reload`: the backup of the project FL Studio still has open, so saving it over two pulls is still caught (0.3.0-beta.4). Pull and restore only ever replace the bound `.flp`, always after a backup.

`ProjectStatus`:
```json
{ "binding": { "binding_id": "...", "session_id": "...", "flp_path": "C:\\Music\\Track\\track.flp", "created_at": 0, "updated_at": 0 },
  "flp_exists": true,
  "base_snapshot_id": "01J...",        // what a push would be based on (.flint record, else newest)
  "latest_snapshot_id": "01J...",
  "behind_latest": false,              // true: someone pushed after the base; a push starts a branch
  "unpushed_changes": ["BPM: 124 → 128"],   // [] = nothing to push; null = see "error"
  "error": null,
  "reload_required": { "snapshot_id": "01J...", "backup_id": "1764500000000", "open_backup_id": "1764400000000", "reason": "pull", "since_ms": 0 },  // or null; open_backup_id only after two pulls without a reload
  "flint_saved": true,                 // FLint is saved in the .flp; null = unknown
  "latest_author": "Bob" }             // who pushed latest_snapshot_id
```

**Collaborator names.** Each daemon publishes its environment under `peers/<node_id>/env` with `author_id` (the document author that writes it) and `node_sig` (that author id signed with the node's key). A record counts only when it sits under its own node's key, the signature verifies and the entry's author is the signed one, so nobody can take another collaborator's name. Unsigned records from daemons before 0.3.0-beta.3 are still shown, with the node's short id after the name. Snapshot `author_node_id` claims are not verified yet.

**Sync repair (0.3.0-beta.4).** iroh-docs announces a record once and fetches its content once, so a version announced while a connection failed could stay missing. Every 2 minutes the daemon syncs each session again with its known collaborators (from snapshot authors and `peers/<node>/env` keys) and downloads record contents it is missing (not `blobs/`, nothing over 1 MiB); if anything arrived it sends `sessions_changed`.

**What the diff reads (0.3.0-beta.4).** Besides channels, plugins, patterns and tempo, the manifest records per mixer insert `volume`, `pan` and `mixer_params_hash` (FLP event 225: fader, pan, EQ, effect on/off and mix; Master is always listed) and per channel `automation_hash` (event 234, automation clip points). FLint's own saved state and window are ignored, so moving FLint is never a change. `flint-daemon events <old.flp> <new.flp>` lists the FLP events that differ between two saves, to find what a missed change is stored in.

**Daemon files.** In the data folder: `daemon.json` (discovery), `daemon.lock` (held by the running daemon; `serve`, `seeder` and `session` commands refuse to start while another process holds it), `bindings.json`, `settings.json`, `profile.json`, and the P2P stores.

### 5.5 VST3 Audio Engine Design (`FLint.vst3`)
- **Zero-latency transparent passthrough** in `processBlock()`: FLint never colors your mix.
- **Lock-free Ring Buffer (`juce::AbstractFifo`):** When Capture Mode is armed (either for a version preview on Master or a stem capture on a mixer insert), `processBlock()` copies float samples into a lock-free FIFO while tracking `AudioPlayHead::PositionInfo` (BPM, PPQ position, bar/beat start, playing state).
- A dedicated **background writer thread** drains the FIFO to a temporary `.wav` (or lossless `.flac`) file, computes waveform peaks, and POSTs it to `flint-daemon`. **Zero allocations, zero disk I/O, and zero locks ever happen on the audio thread.**
- **Drag-and-Drop to Playlist:** Clicking and dragging any item in the **Shared Crate** calls `juce::DragAndDropContainer::performExternalDragDropOfFiles({ localFilePath }, false)` so the producer can drop stems, vocals, MIDI clips, or `.fst` presets straight onto FL Studio's Playlist or Channel Rack.

---

## 6. Always-On Seeder Mode (Optional Self-Hosted Async)

To keep FLint 100% pure P2P while still supporting true offline async collaboration (Producer A pushes at 2 AM, shuts down laptop, Producer B wakes up at 9 AM and pulls):
- `flint-daemon` ships with a headless `seeder` command:
  ```bash
  flint-daemon session share <session_id> --read-only      # on your machine
  flint-daemon --data-dir /var/lib/flint-seeder seeder --add <read-only ticket>
  ```
- You (or a team/studio) can run this single Rust binary on a \$4/mo VPS, Raspberry Pi, or home NAS.
- It joins the session's `iroh-docs` namespace, downloads every snapshot's files on a loop (`--prefetch-interval-secs`, default 60), and serves them over QUIC whenever any collaborator comes online - no custom cloud backend or SaaS lock-in required.
- Write tickets are downgraded to read-only before being used or saved unless `--allow-write` is passed, so a compromised seeder cannot rewrite session history.

## 7. Security Model (what FLint does and does not protect)

- **Invite tickets.** A write ticket lets the holder add snapshots, comments, and crate items forever. A read-only ticket (`session share --read-only`) lets them sync and download only. Tickets also contain your IP addresses unless you use `--hide-ip`.
- **The session ID is a read key.** In iroh-docs the namespace ID is the read capability: anyone who has it and can reach a peer can sync the session. Treat it like a ticket. This matters for Phase 4, which plans to save the session ID inside the `.flp`: sharing that `.flp` outside the group would share read access.
- **No revocation.** iroh-docs cannot revoke a ticket. `session rotate` copies the history into a new namespace and stops syncing the old one; send the new ticket only to the people who should keep access. Removed people keep everything they had before the rotation.
- **Seeders are not blind.** Files and metadata are stored unencrypted, so whoever runs a seeder can read the project. Making seeders blind needs client-side encryption with a session key that is never given to the seeder (not implemented).
- **Blob serving.** `iroh-blobs` serves any stored file to any peer that asks for its BLAKE3 hash. Hashes are only learned by reading the session, so this is fine for trusted groups, but it is another reason to keep session IDs private.
- **Transport.** All traffic is QUIC with TLS keyed by each node's Ed25519 identity. n0's public relays forward encrypted packets when direct hole-punching fails; they cannot read them.

## 8. Disk Usage

Files are kept by FLint *tags* (`flint/s/<session_id>/<hash>`) and blob garbage collection runs every 10 minutes in the daemon. A file is deleted only when no FLint tag and no iroh-docs entry references it. `session prune --keep N` releases the tags of files that only snapshots older than the newest N need; history records are never deleted and other collaborators are unaffected. Pulling an old snapshot later re-downloads its files from any peer that still has them.

Sessions created before v0.2.1 registered every file under a `blobs/<hash>` doc entry; those files stay pinned by the doc and cannot be pruned. `session rotate` starts a clean session without that registry.
