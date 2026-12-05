# FLint - Development Checklist (v2 / Direction C)
### DAW-Aware, Pure-P2P Collaboration for FL Studio (Rust + Iroh + JUCE VST3)

> See [ARCHITECTURE.md](./ARCHITECTURE.md) for the full system design, data model, IPC contract, security model (§7) and disk-usage model (§8).
>
> **Current version:** `0.3.0-beta.4` (on branch `beta.4`): fixes for the beta.3 backlog #1 to #13 ([testing/v0.3.0-beta.3/TESTING_LOG.md](./testing/v0.3.0-beta.3/TESTING_LOG.md)); previous release `0.3.0-beta.3` published 2026-12-04 ([release](https://github.com/shrihari808/FLint/releases/tag/v0.3.0-beta.3)) · **Last updated:** 2026-12-05 · **Next:** publish `v0.3.0-beta.4`, then a full pass on Windows and macOS with [testing/v0.3.0-beta.4/TESTING_LOG.md](./testing/v0.3.0-beta.4/TESTING_LOG.md) (retest #1 to #13, every beta.3 feature, the open beta.2 items). To bump: `VERSION`, `daemon/Cargo.toml` and `daemon/Cargo.lock`, then push the tag

---

## How to Use This Checklist
- Build in **vertical slices**: each phase produces something real and testable on its own.
- Every phase ends with a **Done when** line. Don't start the next phase until it holds.
- **Phases 1–3** build the Rust daemon. You can test `.flp` diffing, missing-plugin checks and P2P sync from the CLI before touching C++.
- **Platforms:** Windows **and macOS** (Apple Silicon + Intel) are both V1.0 targets. Every item that names a Windows path has a macOS counterpart; ARCHITECTURE §3 *Platforms* lists them. CI tests both.
- **Phases 4–5** build the JUCE plugin (VST3, plus AU on macOS) and connect it to the daemon. With Phase 8 (real-world testing) and Phase 9 (packaging), this is **V1.0**.
- **Phases 6–7** (bar-locked comments, stem crate) are **V1.1**. They're deliberately after the first release so FLint ships with a small, solid core.
- Status markers: `[x]` done · `[ ]` to do · `[~]` done, but needs checking on real FL Studio projects.

---

## Release Plan

| Milestone | Scope | Exit criteria | Status |
|---|---|---|---|
| **M1**: Project intelligence | `.flp` parser, musical diff, plugin scanner | `inspect` / `diff` / `check` correct on real projects | ✅ Done (real-project checks pending, see 1.4) |
| **M2**: P2P engine | Iroh sync, dedup, multi-writer, seeder, prune, rotate | Two-peer tests pass offline + over internet | ✅ Done in code; physical two-machine test pending |
| **M3**: Daemon server | Background service, localhost API, file watcher, presence | Plugin-free end-to-end flow works through HTTP/WS only | ✅ Done in code (all items; `server_api` tests). Presence heartbeat and macOS start-at-login still to be checked on real machines |
| **M4**: Plugin MVP | Plugin connected to daemon: timeline, push/pull, diffs, warnings | Full push → pull loop from inside FL Studio, no UI stutter | 🔶 Done in code (incl. `/bindings` wiring); FL Studio host verification (4.5) pending |
| **M5**: Audio previews | Bar-synced capture + in-plugin audition | Every push can carry a playable preview | 🔶 Done in code (FLAC + `-14 dBFS` A/B); FL Studio audio/dropout verification (5.3) pending |
| **M8 + M9**: **V1.0** | Real-world testing, installers for Windows **and macOS**, GitHub Releases (9.4), CI, docs | A non-developer collaborator on either OS installs and syncs without help, including a Windows ↔ Mac session | 🔶 `v0.3.0-beta.1` to `v0.3.0-beta.3` published (unsigned installers, release pipeline, docs); beta.4 in progress; real-world testing and signing pending |
| **M6 + M7**: V1.1 | Bar-locked comments, stem fallback, shared crate | Collaborators exchange notes and stems without leaving FL | ⬜ |

---

## Phase 0 - Environment & Workspace Setup

### 0.1 - Rust Workspace (`daemon/`)
- [x] Install Rust toolchain (`rustup`, stable `cargo`) and verify `cargo --version`
- [x] Create Cargo workspace at `daemon/Cargo.toml` with member crates:
  - `crates/flint-core` (shared types: `ProjectManifest`, `MusicalDiff`, `Snapshot`, `Comment`, `CrateItem`)
  - `crates/flint-flp` (`.flp` binary parser & diff engine)
  - `crates/flint-vst-scan` (installed plugin scanner)
  - `crates/flint-sync` (`iroh` P2P layer)
  - `crates/flint-daemon` (HTTP/WS daemon + CLI + `seeder` mode)
- [x] Verify `cargo check --workspace` succeeds cleanly
- [x] Pin `iroh` / `iroh-blobs` / `iroh-docs` / `iroh-gossip` to exact versions; upgrade all four together (see comment in `daemon/Cargo.toml`) *(v0.2.1)*

### 0.2 - Migrate JUCE Plugin to CMake (`plugin/`)
- [x] Verify CMake 3.22+, Visual Studio C++ workload, and JUCE path (or fetch JUCE via `FetchContent` for reproducible builds)
- [x] Add `plugin/CMakeLists.txt` targeting `VST3` + `Standalone` (for rapid UI testing outside FL Studio)
- [x] Confirm `FLint.vst3` builds cleanly via CMake in both Debug and Release
- [x] Add `daemon/target/` and CMake `build/` directories to `.gitignore`
- [ ] Move/archive legacy `sidecar/` Node prototype (Phase 2 now passes, so this can be done any time; e.g. move it to an `archive/v1-sidecar` tag and delete the folder)

### 0.3 - Developer Machine Notes
- [x] **Keep build output out of OneDrive.** Set `CARGO_TARGET_DIR` (and the CMake build dir) to a folder outside OneDrive. Otherwise OneDrive syncs gigabytes of build output and builds slow down dramatically.
- [x] **Machines without Visual Studio C++ (no admin):** Rust works with the `x86_64-pc-windows-gnu` toolchain plus a portable MinGW-w64 GCC. Debug builds must optimise dependencies, because `iroh` also builds as a `cdylib` and the GNU linker otherwise fails with *export ordinal too large*:
  `cargo test --workspace --config 'profile.dev.package."*".opt-level=2'`
  The MSVC toolchain does not need this.
- [x] "Building from source" section (both Rust toolchains, CMake plugin build) in the root `README.md`
- [x] **The work laptop can't build the plugin** (no Visual Studio C++ workload, no admin rights). Plugin changes made there are compiled by CI on Windows and macOS; FL Studio testing happens on the personal computer.
- [x] **CI note:** GitHub's macOS runners sometimes cancel a job for lack of capacity ("job was not acquired by Runner"). That is not a code failure: re-run the failed job.

---

## Phase 1 - `flint-flp`: `.flp` Parser, Musical Diffs & Plugin Scanner (M1)

> **Goal:** Run a CLI command against two real `.flp` files and get an accurate musical diff + missing-plugin report.
>
> **Done when:** `inspect`, `diff` and `check` give correct output for at least 5 real projects of different sizes and FL versions.

### 1.1 - `.flp` Binary Parser (`flint-flp`)
- [x] Parse `FLhd` header (`format`, `num_channels`, `ppq`) and validate magic bytes
- [x] Parse `FLdt` chunk and implement the 4-band TLV event reader (`0..=63` byte, `64..=127` word, `128..=191` dword, `192..=255` varint length-prefixed data)
- [x] Extract core project metadata: FL Studio version string, BPM (including fine tempo), time signature, title
- [x] Extract **Channels**: index, name, generator/plugin name, sample file path (resolving `%FLStudioUserData%` / relative paths where applicable)
- [x] Extract **Mixer Inserts**: index, name, FX slot plugin names (handling Fruity Wrapper VST2/VST3 names)
- [x] Extract **Patterns**: index, name, note count + deterministic content hash of pattern notes
- [x] Support reading `.flp` directly *or* from inside a Zipped Loop `.zip` without manual extraction
- [x] Write unit tests and verify against real `.flp` / `.zip` projects *(verified on `first melodic techno.flp` (FL 24.2.2) and `im on team cece.zip` (macOS FL 26.1.5 with Serum 2 + ShaperBox 3))*
- [~] Extract **Arrangements**: name + hash/size of playlist clip data (events 99 / 241 / 233 per PyFLP) *(v0.2.1; synthetic tests only)*
- [~] Hash each channel's and mixer FX slot's saved plugin state, to detect "settings changed" *(v0.2.1)*
- [~] Find sample paths embedded in native plugin state (Slicex, DirectWave, FPC, …); third-party VSTs are skipped on purpose *(v0.2.1)*
- [x] `rewrite_sample_paths()`: rewrite channel sample paths (event 196) without touching anything else; a no-op rewrite is byte-identical *(v0.2.1)*

### 1.2 - Semantic Diff Engine (`flint-flp`)
- [x] Implement `diff_manifests(old, new) -> MusicalDiff`
- [x] Detect and format human-readable summaries for:
  - Tempo / FL version changes
  - Added / removed / renamed channels and plugins
  - Added / removed / reordered FX on mixer inserts
  - Added / removed / modified patterns (including note count deltas)
  - Added / removed audio sample files
- [x] CLI smoke test: `flint-daemon inspect project_v1.flp` and `flint-daemon diff project_v1.flp project_v2.flp`
- [x] Match channels and patterns by content → unique name → index, so inserting one item doesn't make everything after it look changed; moves are summarised in one line *(v0.2.1)*
- [~] Report plugin settings changes and arrangement edits (clips added / removed / moved) *(v0.2.1)*

### 1.3 - Installed Plugin Scanner (`flint-vst-scan`)
- [x] Scan Windows VST3 (`C:\Program Files\Common Files\VST3`), common VST2 paths, and configurable custom folders
- [x] Scan macOS `/Library/Audio/Plug-Ins/{VST3,VST,CLAP,Components}` and the per-user `~/Library/...` equivalents (AU included); bundle folders count as one plugin *(tested on any OS via `PluginOs`)*
- [x] Normalize plugin names (strip `.vst3`/`.dll`, handle architecture suffixes like `(x64)`) + maintain FL Studio stock plugin allowlist so native FL plugins never trigger false-positive warnings
- [x] Implement `check_compatibility(manifest, peer_env) -> CompatibilityReport` listing missing VSTs with their exact Channel / Mixer Insert location and FL version mismatch warnings
- [x] Scan per-user folders (`%LOCALAPPDATA%\Programs\Common\VST3` / `CLAP`) and the `FLINT_PLUGIN_DIRS` env var *(v0.2.1)*
- [x] Read FL Studio's own plugin database (`Documents\Image-Line\…\Plugin database\Installed`) for plugin names exactly as FL shows them *(v0.2.1)*
- [ ] Fill `PeerEnvironment.fl_version` (currently always `None`): Windows registry (`HKCU\Software\Image-Line\…`); macOS `CFBundleShortVersionString` of `/Applications/FL Studio*.app/Contents/Info.plist`; fallback: the newest `.flp` the user saved
- [ ] Check how FL Studio for Mac names AU plugins inside a `.flp` and make sure `normalize_plugin_key` matches them against scanned `.component` names (needs a real Mac project with an AU)

### 1.4 - Real-Project Verification *(do this first on your personal laptop)*
- [ ] Build a **fixture corpus** under `daemon/crates/flint-flp/tests/fixtures/`: 5–10 small real projects (different FL versions, **at least two saved on macOS**, one with Fruity Wrapper VSTs, one with Slicex/FPC, one with multiple arrangements). Strip or replace private samples. Add a test that parses every fixture without error.
- [ ] `inspect` each fixture: confirm arrangements, channels, mixer FX and samples look right
- [ ] **Noise check:** save a project twice with no edits and `diff` the two copies. Any "settings changed" line means that plugin saves view state; add it to an ignore-list (or hash only its real state sub-chunk)
- [ ] Make one edit of each kind (move a clip, tweak a knob, add a note, insert a channel) and confirm each produces exactly one sensible diff line
- [ ] **Fuzz the parser** (`cargo fuzz` on `parse_flp_bytes` and `rewrite_sample_paths`): a corrupt `.flp` must return an error, never panic or hang

---

## Phase 2 - `flint-sync`: Pure-P2P Multi-Writer Engine with Iroh (M2)

> **Goal:** Two machines on different networks exchange deduplicated `.flp` snapshots, samples, comments, and crate items via pure P2P, with multi-writer support and an optional always-on seeder.
>
> **Done when:** the physical two-machine test in 2.5 passes on a real project.

### 2.1 - Iroh Core + Blobs (`iroh` + `iroh-blobs`)
- [x] Set up persistent `iroh::Endpoint` with stored Ed25519 secret key in the data folder (owner-only `0600` on macOS / Linux)
- [x] Initialize persistent `iroh-blobs` store (BLAKE3 content-addressed storage)
- [x] Implement project ingest: hashes `.flp` and each referenced sample individually into `iroh-blobs` (no zipping, automatic deduplication)
- [x] Stream files from disk when hashing/adding; never load whole samples into memory *(v0.2.1)*
- [x] Keep zip folder structure (`Drums/kick.wav` and `Bass/kick.wav` both survive) *(v0.2.1)*
- [x] Report samples missing on the pusher's disk (`missing_samples`) instead of silently skipping them *(v0.2.1)*
- [x] Pull = download missing files on demand from the author / collaborators / seeders, with retry until `--wait-secs` *(v0.2.1)*
- [x] Pull writes to a **new** folder every time (`<id>`, `<id>-2`, …) and rewrites sample paths in the pulled `.flp` (original kept in `.flint/original.flp`) *(v0.2.1)*
- [x] `session sync [--all]` and prefetch-on-join to download files ahead of time *(v0.2.1)*
- [x] Blob garbage collection (protected by FLint tags + iroh-docs entries) and `session prune --keep N` *(v0.2.1)*

### 2.2 - Multi-Writer Session Sync (`iroh-docs` + `iroh-gossip`)
- [x] Implement `create_session()` → creates an `iroh-docs` namespace and returns a shareable invite ticket
- [x] Implement `join_session(ticket)` → joins namespace and starts document sync
- [x] Publish local environment (`peers/<node_id>/env`) on join and startup
- [x] Implement multi-writer push writing `snapshots/<ulid>_<author>` with `parent_ids`, `manifest`, `diff_summary`, `flp_blob`, `assets`, and optional `preview_audio_blob`
- [x] Track each folder's base version in `.flint/<session_id>.json`; parent = `--parent` → folder record → newest; diff against the real parent; flag `diverged_from_latest` *(v0.2.1)*
- [x] Implement `upsert_comment()` (`comments/<snapshot_id>/<ulid>`) and `add_crate_item()` (`crate/<ulid>`)
- [x] Saved display name: `flint-daemon profile set --name` *(v0.2.1)*
- [x] **Live peer presence**: implemented in the daemon server (3.4: presence state, `peer_presence` events, heartbeat, `syncing`)

### 2.3 - Optional Always-On Seeder Mode
- [x] Add `flint-daemon seeder` headless mode (`--data-dir <path>`)
- [x] `seeder --add <ticket>` pins a session; write tickets are downgraded to read-only unless `--allow-write` *(v0.2.1)*
- [x] Seeder prefetches every snapshot's files on a loop (`--prefetch-interval-secs`) *(v0.2.1)*
- [ ] Document a 5-minute VPS / Raspberry Pi setup (systemd unit file + firewall notes) in the README
- [ ] Run the seeder as a background service on Windows (per-user scheduled task; no admin) and macOS (per-user LaunchAgent)

### 2.4 - Access Control
- [x] `session share --read-only` / `--hide-ip` *(v0.2.1)*
- [x] `session rotate` to remove a collaborator (history copied to a new namespace; old one left) *(v0.2.1)*
- [ ] **Client-side encryption** so seeders store files they cannot read: per-session symmetric key shared only in write/collaborator tickets, encrypt blob contents + snapshot JSON before ingest. Needs a design note first (key rotation interacts with `session rotate`; dedup only works within a session).
- [ ] Restrict `iroh-blobs` serving to session members (currently anyone who knows a hash can fetch it). Look at `BlobsProtocol` event hooks for an allow-list of endpoint IDs from `peers/*`.

### 2.5 - Physical Two-Machine Test
- [x] Automated two-peer tests: offline (`two_peer_sync_local`) and over the internet (`two_peer_sync_over_internet`, run with `--ignored`) *(v0.2.1)*
- [ ] Two real machines on **different networks** (e.g. home Wi-Fi + phone hotspot): push a real project with samples from A, pull on B, open in FL Studio, no missing-sample dialog
- [ ] Edit on B and push; confirm A sees B's version with the right parent and a sensible diff
- [ ] Push #2 after a one-note edit: confirm only the `.flp` transfers
- [ ] A pushes, A goes offline, B pulls via the seeder

---

## Phase 3 - `flint-daemon`: Persistent Local Server & File Watcher (M3)

> **Goal:** `flint-daemon` runs quietly in the background, watches bound FL Studio project folders, and exposes a clean localhost REST + WebSocket API for the VST3 plugin.
>
> **Done when:** the whole create → push → pull → comment flow can be driven with `curl` + a WebSocket client, with no CLI subprocesses.

### 3.0 - API Contract First
- [x] Define request/response/event types as `serde` structs in `flint-core` (`flint_core::api` + `DaemonEvent`); `flint-sync`'s result types moved there too, so the daemon and any future clients share one definition *(M3)*
- [x] Add an `api_version` field to `GET /health` and `daemon.json` (currently `1`; rules for when it changes are in ARCHITECTURE §5.4). The plugin side ("Please update FLint") is Phase 4.2.
- [x] Write the contract into `ARCHITECTURE.md` §5.4 (the source of truth for the C++ side)

### 3.1 - Localhost HTTP + WebSocket Server (`axum` + `tokio`)
- [x] `flint-daemon serve` runs one long-lived `SyncNode` (the CLI keeps its start-act-stop behaviour for scripting). On start it resumes sync for every session joined earlier and republishes this machine's environment.
- [x] Bind to `127.0.0.1:47821` (falls back to a free port) and write `{ port, token, pid, api_version, daemon_version, started_at }` to `daemon.json` in the data folder (Windows `%LOCALAPPDATA%\FLint\FLint\data\`, macOS `~/Library/Application Support/dev.FLint.FLint/`, `0600` there)
- [x] Require `X-FLint-Token` on all requests/WS upgrades; reject any request with an `Origin` header **or a foreign `Host`** (DNS rebinding) → the C++ client must not send `Origin`
- [x] Implement REST endpoints (exact shapes in ARCHITECTURE §5.4):
  - `GET /health`
  - `GET /profile`, `PUT /profile`
  - `GET /sessions`, `POST /sessions` and `POST /sessions/join`
  - `GET /sessions/{id}/state` (peers + presence, timeline, compatibility report, comments, crate)
  - `POST /sessions/{id}/push` and `POST /sessions/{id}/pull` (snapshot ID moved into the body; defaults to newest)
  - `POST /sessions/{id}/sync`, `/prune`, `/rotate`, `/share`
  - `POST /sessions/{id}/comments` (add, or update/resolve with `id`)
  - `POST /sessions/{id}/crate`
  - `GET /sessions/{id}/blobs/{hash}/path` (moved under the session, which says whom to download from)
  - `GET /jobs`, `GET /jobs/{id}`, `POST /shutdown`
- [x] Long operations (push, pull, sync, join) return a job ID immediately; `job_updated` events report start and finish (with output or error)
- [x] `WS /events`: `snapshot_received`, `comment_added`, `crate_item_added`, `peer_presence` (with `syncing`), `job_updated`, `sessions_changed`, `events_dropped`, `sync_progress` (bytes + file count while downloading) and `flp_modified_on_disk` (3.2)

### 3.2 - Project Watcher & Local Cache
- [x] Watch bound projects with `notify` (the `.flp`'s folder, non-recursive, so FL's `Backup/` autosaves are ignored), debounced 500 ms; paths matched case-insensitively on Windows/macOS and through symlinks (`/var` → `/private/var`)
- [x] On `.flp` save, re-parse and compute the "unpushed changes" against the folder's base version (same parent/diff logic as push, shared in `flint-sync`), emit `flp_modified_on_disk`; also after a push from that file (then empty)
- [x] Local bindings `binding_id → session_id + .flp path`: `GET/PUT/DELETE /bindings/{id}`, `GET /bindings` (contract in ARCHITECTURE §5.4). Stored in `bindings.json` (atomic writes) rather than SQLite: a handful of records, easy to inspect, no C dependency
- [x] A bound folder that can't be watched yet (missing, disconnected drive) is retried every 30 s and on every `PUT /bindings` *(0.3.0-beta.3)*
- [x] Save As next to the project: a newer `.flp` in the watched folder that carries the binding of another file there sends `project_copy_detected`; the plugin offers to switch to the copy *(0.3.0-beta.3; a copy saved into another folder can't be seen)*
- [x] Read FLint's saved state (`<FLintState bindingId=.. role=../>`, plain text in event 213) from any `.flp`: `flint_flp::flint_instances`, printed by `flint-daemon inspect`; recorded per snapshot as `manifest.flint_instances` and in `ProjectStatus.flint_saved` *(0.3.0-beta.3)*
- [x] Auto-prefetch the newest snapshot's files when a collaborator pushes (so pulls are instant and survive the author going offline) *(M3, in `serve`)*
- [x] Run `prune` automatically after each push and each collaborator version (keep the newest 20 snapshots' files by default; `PUT /settings {"auto_prune_keep": N}`, 0 = off; saved in `settings.json`)

### 3.3 - Daemon Lifecycle
- [x] Single instance: OS-level lock on `daemon.lock` (std `File::try_lock`, released by the OS on crash). A second `serve`, `seeder` or `session` command on the same data folder exits with "already running (pid, port)" instead of a database error
- [x] Auto-start on login **without admin**: Windows `HKCU\…\Run` value `FLint`; macOS LaunchAgent `~/Library/LaunchAgents/dev.flint.daemon.plist` (RunAtLoad, no KeepAlive restart loop); Linux XDG autostart entry. `flint-daemon autostart enable|disable|status`, and `PUT /settings {"auto_start": bool}` for the plugin's Settings tab. Login items run **`flintd`**, a second daemon binary built as a Windows GUI-subsystem program, so no console window opens at login; the plugin also prefers `flintd` when it starts the daemon. Registry tested on Windows with a throwaway key; macOS plist written only (takes effect at next login) - **check on a real Mac login**
- [x] Logs with daily rotation, 14 files kept (`tracing-appender`): `<data folder>\logs\` on Windows, `~/Library/Logs/FLint/` on macOS; FLint at INFO, dependencies at WARN; `flint-daemon logs` prints the folder
- [x] Clean shutdown (`POST /shutdown` + Ctrl+C): closes WebSockets, stops background tasks, shuts down the node, removes `daemon.json` (tested)

### 3.4 - Live Presence *(moved from 2.2)*
- [x] Turn `NeighborUp/Down` events into per-session presence state, mapping endpoint IDs to display names via `peers/*/env` (`online` in `GET /sessions/{id}/state`)
- [x] Emit `peer_presence` events
- [x] `syncing` on `peer_presence` events and in `GET /sessions/{id}/state` while this daemon downloads from that peer (from the blob downloader's progress stream)
- [x] Heartbeat: every 10 s each online peer's connection is checked (`Endpoint::remote_info`, active address); 3 misses in a row → shown offline (~30 s). **Not yet observed on two real machines**

### 3.5 - Tests
- [x] Integration tests for every endpoint, the security checks, `daemon.json` and single-instance refusal (`crates/flint-daemon/tests/server_api.rs`, random port, `NetworkMode::LocalOnly`, runs offline)
- [x] Two in-process daemons: create → join → push → `snapshot_received` on the other → pull → comment (`comment_added` back) → crate → blob path → sync → prune, all over HTTP + WebSocket
- [x] Bindings + save detection + settings end-to-end (`bindings_watch_saves_and_settings_work`), `sync_progress` in the two-daemon test; unit tests for the lock, auto-start entries, stores and watcher
- [ ] Presence (online/offline/heartbeat) is not asserted in tests yet (gossip neighbour timing on loopback); check it on two real machines (2.5)

---

## Phase 4 - VST3 Foundation: Plugin Connected to Daemon (M4)

> **Goal:** `FLint.vst3` loads inside FL Studio, remembers its session, connects non-blockingly to `flint-daemon`, and renders a live timeline, diffs, peer presence, and missing-plugin warnings.
>
> **Done when:** two people complete a push → pull → edit → push loop entirely inside FL Studio, and reopening the project reconnects automatically.

### 4.0 - Build & Install Without Admin
- [~] Install the built plugin where the host finds it: Windows `C:\Program Files\Common Files\VST3` (the only VST3 folder FL Studio scans; the installer needs admin since 0.3.0-beta.2, beta.1's per-user folder was never scanned); macOS `~/Library/Audio/Plug-Ins/VST3` and `~/Library/Audio/Plug-Ins/Components` (AU) *(the release's `Install FLint.command` does it; pending Mac test)*
- [x] CMake builds AU on macOS (as well as VST3), as a universal arm64 + x86_64 binary for macOS 11+ *(built in CI on macOS; `auval` passes)*
- [ ] Confirm FL Studio finds and loads it after a plugin scan, on Windows and on macOS (both VST3 and AU), and that `auval -v aufx Flnt Flnt` passes

### 4.1 - Processor State & Transport Tracking (`PluginProcessor`)
- [~] Ensure `processBlock()` is a transparent, allocation-free stereo passthrough *(implemented; verify in FL Studio)*
- [~] Track live `AudioPlayHead::PositionInfo` (BPM, time signature, current bar & beat, playing state) into lock-free atomics for the UI and recorder *(implemented; verify live readout in FL Studio)*
- [~] Persist a random **binding ID** (not the session ID) and plugin role (`Master` vs `Track`) via `getStateInformation()` / `setStateInformation()`. The plugin keeps `plugin_bindings.json` as a fast local cache and registers every bind / move / restore with the daemon (`PUT /bindings/{id}`, again on each daemon connect; `DELETE` on unbind). If the daemon knows a binding the cache doesn't, the plugin adopts it. Save notifications (`flp_modified_on_disk`) are matched by `binding_id`, and the unpushed banner is loaded from `GET /bindings/{id}` when the session view opens. *Compiles in CI; not yet run in FL Studio.*
- [~] Handle a project opened on a machine with no binding: show "This project was linked to a FLint session on another computer. Join it?" *(implemented; verify by opening `.flp` on a second machine / cleared bindings)*

### 4.2 - Async Daemon Client (`DaemonClient`)
- [~] Read `daemon.json` from the data folder (Windows `%LOCALAPPDATA%\FLint\FLint\data\`, macOS `~/Library/Application Support/dev.FLint.FLint/`) and auto-launch `flint-daemon` if not already running *(implemented; verify end-to-end against `flint-daemon serve`)*
- [~] Check `api_version` on connect; show a clear message on mismatch *(implemented; verify against mismatched daemon)*
- [~] Run HTTP requests and WebSocket event loop on a dedicated background thread (never on the JUCE Message Thread or Audio Thread) *(implemented over `juce::StreamingSocket`, no `Origin` header)*
- [~] Marshal incoming WebSocket state updates to the UI safely via `juce::MessageManager::callAsync` *(implemented; verify live events)*
- [~] Reconnect with backoff if the daemon restarts; never crash or block FL Studio when the daemon is missing *(implemented; verify in 4.5)*
- [~] Multiple FLint instances (several inserts / projects) share one daemon connection model without duplicate work *(implemented via `SharedResourcePointer<DaemonClient>`; verify with 2+ inserts in FL Studio)*
- [~] Two HTTP lanes: slow requests (blob path, rotate, session state) run on their own thread so job polls and bindings never wait behind them *(0.3.0-beta.3; compiles in CI)*

### 4.3 - Core Plugin UI (`PluginEditor`)
- [~] Build a clean, resizable tabbed panel (`540×680`) with dark DAW-native styling *(implemented; verify layout & workflows against live daemon)*:
  - **Header bar:** Session name, Copy Invite Ticket button, live Peer Presence pills (`● Alex - Online`, ` -  Syncing` while downloading from them, `○ Sam - Offline`), Daemon connection indicator
  - **Timeline tab:** Unpushed changes banner (from `flp_modified_on_disk`, matched by `binding_id`, and loaded from `GET /bindings/{id}` when the view opens), Push bar (optional note + Push button), version list showing timestamp, author, note, diff tags, missing-sample warnings, and Pull button
  - **Compatibility tab / banner:** Missing-plugin & FL version mismatch alerts with exact Channel / Mixer Insert callouts
  - **Session setup view:** "Create Session" (pick project `.flp`/folder), "Join Session" (paste invite ticket + pick local folder), or bind existing local session
  - **Settings:** display name, sync, prune keep-count + dry-run, "Share read-only ticket" (for seeders) + Hide IP, "Rotate session…", About FLint
- [~] After "Open a copy": "Open in FL Studio" button (opens the pulled `.flp`) + "Show in Folder" *(implemented; verify in FL Studio)*
- [~] Show download progress from `sync_progress` in the header status badge ("Downloading 3 files · 12.4 MB" instead of "Connected"; no toasts, since auto-prefetch downloads after every collaborator push) *(compiles in CI; verify in FL Studio)*
- [~] Settings tab, "This Computer" card: **Start FLint in the background when I log in** (`PUT /settings {"auto_start"}`), automatic prune keep-count (`auto_prune_keep`, 0 = keep all) and **Open Log Folder** (`log_dir`) *(compiles in CI; verify in FL Studio)*

### 4.4 - Branches & Divergence
- [~] Draw the timeline as a graph using `parent_ids`, so parallel branches are visible *(implemented in `TimelineView.h`; verify on diverged history)*
- [~] When a push is `diverged_from_latest`, explain it in the status banner *(implemented; verify with concurrent pushes)*
- [~] **Working copy (0.3.0-beta.3, backlog #8):** the bound project folder is the working copy. **Pull** replaces the bound `.flp` in place after a backup (`.flint/backups/`, newest 20 kept) and makes that version the base; it never overwrites another user file and reuses samples with the same hash. With unpushed changes it asks: Push mine first / Pull anyway (backed up) / Cancel. **Open a copy** (link-style, low emphasis) keeps the old folder-per-pull. "Continue from here" is merged into Pull. "Set as Base" explicit parent override stays *(daemon tested in `server_api`; plugin compiles in CI; verify in FL Studio)*
- [~] Reload: a "reload required" banner with **Reload now** (FL Studio on Windows opens the file in its current window); `project_opened` from `setStateInformation` clears it. If FL Studio saves the old project over the pull, `pull_overwritten` offers Restore / Keep mine. **Backups...** restores any of the last 20 replaced files (the restore is backed up too) *(verify in FL Studio)*
- [~] Nothing downloads without a click: after Join and whenever a newer version arrives, a "Pull latest / Not now" prompt *(verify)*
- [~] Warn before pushing a project with no FLint saved in it; cards show "Saved without FLint"; the setup screen offers to link this FLint to a project FLint already knows *(verify)*
- [ ] Support recording a manual merge: push with two parents (`--parent a --parent b`) after combining ideas by hand *(needs multi-parent field in daemon API + UI picker)*

### 4.5 - Verify *(pending FL Studio testing)*
- [ ] Load plugin in FL Studio, create/join session, push & pull, save `.flp`, close & reopen FL Studio; session reconnects with zero UI stutters
- [ ] Kill `flint-daemon` while FL Studio is playing: plugin shows "Reconnecting…", audio keeps playing cleanly, and plugin reconnects when daemon restarts
- [ ] Load 2+ FLint instances on separate mixer inserts and confirm shared daemon connection works cleanly with no crashes on close

---

## Phase 5 - Bar-Synced Audio Capture & Version Previews (M5)

> **Goal:** Every pushed version can include a playable audio preview captured directly inside FL Studio, so collaborators can A/B audition versions without reloading projects.
>
> **Done when:** a preview recorded on A plays on B inside FLint, and recording causes no audio dropouts.

### 5.1 - Lock-Free Audio Capture Engine
- [~] Add a `juce::AbstractFifo` lock-free ring buffer in `PluginProcessor` (`AudioCaptureEngine`, zero audio-thread allocations/locks) *(implemented; verify zero dropouts in FL Studio)*
- [~] Support **Bar-Synced Capture**: when armed, wait for DAW playback / next bar boundary (`AudioPlayHead`), record cleanly for 4/8/16 bars or until Stop, and write a compressed file + 96-bin waveform peaks on a background thread *(implemented; verify bar-alignment accuracy in FL Studio)*
- [x] Choose the preview format: **16-bit stereo FLAC** (`juce::FlacAudioFormat`, lossless + ~50% smaller than WAV, zero external codec deps, automatic WAV fallback)
- [~] Add quick "Rec Preview" toggle + bar-length selector + local preview audition/discard right under the Push bar in the Timeline tab *(implemented; verify attach-on-Push)*

### 5.2 - In-Plugin Waveform Audition Player
- [~] Render clickable waveform previews (`WaveformStrip` from `preview_peaks`) on each version card in the Timeline *(implemented; verify seek & playhead animation)*
- [~] Stream audition audio through `PluginProcessor` (`AuditionPlayer`, lock-free double-buffered playback fetched via `GET /sessions/{id}/blobs/{hash}/path`, works while DAW transport is stopped and in Standalone) *(implemented; verify in FL Studio)*
- [~] Loudness-match A/B playback targeting `-14 dBFS` RMS with `-0.5 dBFS` peak ceiling + toggleable `Match -14 dB` switch and position-preserving A/B switching *(implemented; verify A/B level matching & click-free transitions)*

### 5.3 - Verify *(pending FL Studio testing)*
- [ ] Arm 4-bar / 8-bar capture in FL Studio, hit Play, confirm capture starts cleanly on bar 1, encodes FLAC + peaks, and causes zero audio dropouts or xruns
- [ ] Push with the captured preview attached; verify preview blob uploads and appears with a waveform on the new Timeline card
- [ ] Click the waveform to play & seek while FL Studio's transport is stopped; switch between two versions at different mix volumes and confirm `-14 dB` loudness matching + click-free Play/Pause/Stop/Seek
- [ ] Verify preview recorded on Machine A plays inside FLint on Machine B (fetches blob on demand via `/blobs/{hash}/path`)

---

## Phase 6 - Bar/Beat-Locked Comments & Missing-Plugin Stem Fallback (M6, V1.1)

> **Goal:** Collaborators leave mix notes pinned to exact bars/beats, and can solve missing-VST conflicts in one click.

### 6.1 - Bar/Beat-Locked Comments
- [ ] Show current playhead position (`Bar 33 • Beat 1`) in the comment input box; **"Pin Current Bar"** attaches the comment to that bar/beat
- [ ] Render comment markers visually along the version's waveform preview
- [ ] Support marking comments as **Resolved** and syncing updates live over `iroh-docs`
- [ ] Carry unresolved comments forward to child versions ("3 open notes from v4")

### 6.2 - Missing-Plugin → Stem Fallback Loop
- [ ] Next to every missing-VST warning (e.g. *"Alex is missing RC-20 on Mixer Insert 5"*), show a **"Capture Stem for Collaborator"** action
- [ ] Capture the bar-synced audio straight off that mixer insert (or guide the user to capture the soloed track) and post it to the Shared Crate tagged with BPM, bar offset, and source mixer track

---

## Phase 7 - Shared Stem / MIDI / Preset Crate (M7, V1.1)

> **Goal:** Collaborators exchange stems, vocal takes, MIDI clips, and `.fst` presets and drag them straight out of FLint onto FL Studio's Playlist or Channel Rack.

### 7.1 - Crate UI & Drag-In / Drag-Out
- [ ] Build **Crate tab** listing shared stems, MIDI files, and presets with BPM, bar length, author, and mini-waveform audition
- [ ] Support **drag-and-drop INTO** FLint (`juce::FileDragAndDropTarget`) to share any WAV, MIDI, or `.fst`/`.fxp` preset via `iroh-blobs`
- [ ] Support **drag-and-drop OUT OF** FLint (`juce::DragAndDropContainer::performExternalDragDropOfFiles`) onto FL Studio's Playlist, Channel Rack, or Mixer
- [ ] Ensure `GET /sessions/{id}/blobs/{hash}/path?name=...` materializes dragged files with descriptive filenames (e.g. `Ch5_RC20_Guitar_132bpm_8bars.wav`) so FL Studio names the clip cleanly on drop
- [ ] Crate items keep their files through `prune` (already true in v0.2.1); add "remove from crate" for cleanup

---

## Phase 8 - Real-World Integration Testing (M8, part of V1.0)

- [ ] Test full loop on two separate machines across different networks (and via a seeder while one machine is offline)
- [ ] **Cross-OS session:** Windows ↔ Mac push/pull both ways with samples in subfolders; the pulled project opens with no missing-sample dialog on each side
- [ ] Test with real multi-hundred-MB FL Studio projects (push #2 after a small MIDI edit takes < 2 seconds and only transfers changed files)
- [ ] Verify missing-VST detection catches third-party plugins without false-flagging stock FL plugins
- [ ] Verify audio capture produces zero dropouts, zero clicks, and zero allocations on the audio thread
- [ ] Verify pulled projects open in FL Studio with no missing-sample dialog (sample-path rewrite)
- [ ] Verify pulling a version never overwrites local edits (new folder every pull; already true in v0.2.1)
- [ ] Verify clean shutdown on FL Studio close (no crashes, daemon stays healthy for other open sessions)
- [ ] **Beta test** with 2–3 real producer pairs for two weeks; log every confusion and crash as an issue

---

## Phase 9 - Packaging, CI & Release Engineering (M9, part of V1.0)

> **Done when:** a collaborator who has never seen the repo installs FLint from a single download and joins a session in under 5 minutes (on Windows one UAC prompt, because FL Studio only scans the system VST3 folder; no admin on macOS).

### 9.1 - Continuous Integration (GitHub Actions)
- [x] Daemon job on `windows-latest`, `macos-latest` (Apple Silicon) and `macos-15-intel` (Intel): `cargo test --workspace --locked` (`.github/workflows/ci.yml`; first run passed on all three, 2026-11-30)
- [x] Lint job: `scripts/check_text.py` (no em dashes in tracked files, ASCII-only string literals in `plugin/Source`), `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `VERSION` = `daemon/Cargo.toml` version
- [x] Daemon tests on Linux (`ubuntu-latest`) as well, since seeders run there
- [x] Plugin job on Windows and macOS: CMake build (JUCE via `FetchContent`), plus `auval` validation of the AU on macOS *(first run passed, 2026-11-30)*
- [ ] Nightly job running the `--ignored` internet test
- [x] Release workflow `.github/workflows/release.yml` (details in 9.4): builds and packages everything on a `v*` tag (publishes) or a `release/**` branch (dry run, artifacts only). Dry run and the `v0.3.0-beta.1` release both passed first time (2026-12-01). Signing is still to do (9.2).

### 9.2 - Installer & Updates
- [~] **Windows installer** (admin since 0.3.0-beta.2), Inno Setup `installer/windows/FLint.iss`: `flint-daemon.exe` + `flintd.exe` → `C:\Program Files\FLint\`, `FLint.vst3` → `C:\Program Files\Common Files\VST3\` (where FL Studio looks), optional start-at-login (`flint-daemon autostart enable` run as the signed-in user), starts the daemon after install, stops it before upgrades, removes beta.1's per-user copies and uninstall entry, uninstaller (keeps user data) *(beta.1 install tested: the VST3 was in a folder FL Studio never scans; beta.2 fix pending retest)*
- [~] **macOS (beta):** `FLint-<v>-macos-universal.zip` with one ad-hoc-signed universal `flint-daemon` (`lipo` of arm64 and x86_64; the Windows-only `flintd` is no longer shipped since 0.3.0-beta.2), `FLint.vst3`, `FLint.component`, and `installer/macos/Install FLint.command` / `Uninstall FLint.command` (copy into `~/Library/...`, clear quarantine, write and start the LaunchAgent, refresh the AU cache; no admin; refuses to run from the source-code zip) *(beta.1 installed on a Mac; beta.2 changes pending retest)*
- [ ] **macOS (V1.0):** signed + notarized per-user `.pkg` or `.dmg` replacing the scripts
- [ ] Code-sign the executables: Windows Authenticode (avoid SmartScreen "unknown publisher"); macOS Developer ID signing + notarization + stapling (Gatekeeper blocks unsigned plugins and binaries). Needs an Apple Developer account.
- [ ] Update check: daemon checks GitHub Releases weekly and tells the plugin "Update available"
- [ ] Data/format versioning: add `schema_version` to snapshot records; newer daemons must read older records (already done for v0.2.1 fields via `serde(default)`); document the policy

### 9.3 - Licensing & Docs
- [x] **JUCE licence decided (2026-11-30): open source.** JUCE is used under its AGPLv3 option, so the **plugin is AGPL-3.0-or-later** (`plugin/LICENSE`, SPDX headers in `plugin/Source`); the **daemon stays MIT** (`daemon/LICENSE`) because it doesn't use JUCE and runs as a separate program. Overview for users in the root `LICENSE.md`.
- [~] Plugin shows its licence: an *About* panel with "FLint is free software under the GNU AGPL v3, no warranty", a link to the source code, and JUCE's notice (AGPL §5d "Appropriate Legal Notices") *(implemented in Settings tab; verify visually)*
- [x] Every release links to its exact source: the release notes template (`.github/release-notes.md`) names the tag and commit; GitHub attaches the source archives
- [x] `CONTRIBUTING.md`: contributions to `plugin/` are AGPL-3.0-or-later, to `daemon/` MIT; checks to run before a pull request
- [ ] Legacy `sidecar/` is ISC (its `package.json`); archive it (0.2) rather than relicensing
- [x] `THIRD_PARTY_NOTICES.txt` generated for each release by `scripts/third_party_notices.py`: all ~495 Rust crates (licence + their licence/notice files, deduplicated), JUCE's licence and the bundled VST3 SDK licence. All crates are permissive (MIT / Apache-2.0 / BSD / ISC / Zlib / Unicode) plus one MPL-2.0; shipped in every package
- [ ] Double-check the AU SDK / Apple and VST3 SDK terms for the signed V1.0 release
- [x] `README.md`: what FLint is, install (Windows / macOS, SmartScreen / Gatekeeper notes), first session, how it works, building from source; seeder setup in `installer/linux/README-seeder.md` (systemd unit)
- [ ] Troubleshooting section (firewall, "files unavailable" = author offline, plugin not found by FL Studio) once real testing shows what people hit
- [ ] Privacy note for users: what is stored where, what seeders can see, how to remove a collaborator

### 9.4 - Releases & Distribution (GitHub Releases)

> Users download FLint from the repository's **GitHub Releases** page. A release is created by pushing a version tag; CI builds every file and attaches it, so nothing is built on a developer machine.

- [x] **Versioning:** one version in the root `VERSION` file (now `0.3.0-beta.4`). CMake reads it (numeric part for JUCE, full string as `FLINT_VERSION_STRING`, shown in the plugin's About); `daemon/Cargo.toml` must match (CI lint job + release workflow check it) and `daemon/Cargo.lock` must be updated with it (`cargo update -w`; CI builds with `--locked`); the release tag must be `v<VERSION>`.
- [~] **Release workflow** (`.github/workflows/release.yml`, on `v*` tags; dry run on `release/**` branches): builds on Windows, macOS and Linux (x64 + arm64) runners, then creates a GitHub Release (marked *pre-release* for `-beta` versions) with these files *(used for `v0.3.0-beta.1`)*:
  | File | Contents |
  |---|---|
  | `FLint-<ver>-windows-x64-setup.exe` | installer (admin): daemon, `FLint.vst3`, auto-start (9.2) |
  | `FLint-<ver>-macos-universal.pkg` | per-user installer: universal daemon, `FLint.vst3`, `FLint.component`, LaunchAgent (9.2) |
  | `flint-daemon-<ver>-linux-x64.tar.gz`, `-linux-arm64.tar.gz` | daemon only, for seeders on a VPS / Raspberry Pi |
  | `flint-daemon-<ver>-windows-x64.zip`, `-macos-universal.tar.gz` | daemon only (seeder / CLI use without the plugin) |
  | `SHA256SUMS` | checksums of every file above |
- [x] **Linux seeder builds:** x64 on `ubuntu-latest`, arm64 on the `ubuntu-24.04-arm` runner (release workflow); the test suite runs on Linux in CI
- [x] **Release notes:** `.github/release-notes.md` template (install steps per OS, first session, downloads table, licence + exact source); add `api_version` / data-format changes to it when they happen
- [x] **Beta phase (before signing certificates exist):** publish GitHub *pre-releases* for testers, unsigned (macOS builds ad-hoc signed). Include a "first launch" note: Windows SmartScreen → *More info → Run anyway*; macOS → ad-hoc signed build (`codesign -s -`) so it runs on Apple Silicon, opened with *right-click → Open* (or `xattr -dr com.apple.quarantine` on the plugin bundles). Testers on both OSes.
- [ ] **Signed releases (V1.0):** the release workflow signs and notarizes using secrets stored in GitHub (Apple Developer ID certificate + notarization API key; Windows signing certificate or Azure Trusted Signing). Costs: Apple Developer Program yearly fee; Windows signing certificate or service.
- [ ] **Update check** (9.2) reads the newest non-pre-release from the GitHub Releases API; beta testers can opt into pre-releases. Notify only (no auto-updater in V1.0).
- [ ] **Smoke test each release** on a clean Windows and a clean Mac user account: download, install (admin on Windows only), plugin appears in FL Studio, join a session made on the other OS.

---

## Phase 10 - Stretch Roadmap (Post-V1.1)

- [ ] **Client-side encryption / blind seeders** (design in 2.4)
- [ ] **System Tray / Companion App:** tray icon to manage the daemon, view the sync queue, and pull/open versions before launching FL Studio
- [ ] **Notifications:** Windows toast / macOS Notification Center when a collaborator pushes or comments
- [ ] **Live P2P Audio Streaming:** low-latency Opus stream over `iroh` QUIC datagrams from the Master bus to a collaborator's FLint plugin (open-source Audiomovers alternative)
- [ ] **Cross-DAW Expansion:** Shared Crate + Audio Preview + Bar Comments for Ableton Live, Reaper, and Logic (plus an Ableton `.als` gzipped-XML parser alongside `flint-flp`)
- [ ] **Open-Source `flint-flp` Crate:** publish `flint-flp` on crates.io as a reusable Rust `.flp` parser (after the fixture corpus and fuzzing in 1.4)

---

## Change Log

| Version | Date | Highlights |
|---|---|---|
| 0.3.0-beta.4 *(in progress)* | 2026-12-05 | Fixes from beta.3 testing (#1 to #13): saving a different copy of the project than the one FLint follows is reported, with both folders named (the cause of the macOS saves that showed no changes); watcher errors and panics are logged and one failed save no longer stops save handling; every 2 minutes each session syncs again and fetches versions that were announced but never arrived; connected collaborators always show online; saving the old project over two pulls is still caught; FLint's own state and window are not a change; mixer fader, pan and EQ/effect changes and automation clip edits show in diffs; Compatibility lists this computer first; a pull keeps this computer's FLint window; on macOS Reload now opens the project in the running FL Studio. Plugin: questions inside FLint's window, an editor that fits the screen, the audition bar under the capture row, the project muted while a preview plays, clearer loudness labels and tooltips. New `flint-daemon events old.flp new.flp`. API additions only (`api_version` 1) |
| [0.3.0-beta.3](https://github.com/shrihari808/FLint/releases/tag/v0.3.0-beta.3) | 2026-12-04 | Git-style working copy: Pull updates the bound project in place after a backup (last 20 kept, any can be restored), reuses samples already on disk, asks first when there are unpushed changes (Push mine first / Pull anyway / Cancel), and shows a "reload required" banner with Reload now. Saving the old project over a pull is detected (Restore / Keep mine). Join and new versions only offer "Pull latest". "Open a copy" keeps the old folder-per-pull. The daemon reads FLint's state from `.flp` files: pulled projects reconnect by themselves, versions saved without FLint are flagged, Save As copies are detected. Also: the watcher retries missing folders, the plugin has a second HTTP lane for slow requests, and peer names are signed so nobody can take another collaborator's name. API additions only (`api_version` 1) |
| 0.3.0-beta.2 | 2026-12-03 | Fixes from beta.1 testing: Windows installer puts the VST3 in `C:\Program Files\Common Files\VST3` (admin) and cleans up beta.1; Settings reachable from the Setup screen; garbled UI text fixed (ASCII-only string literals, checked in CI) and no em dashes anywhere; macOS zip ships one daemon binary and the installer refuses the source zip; joining peers and renames show up live. Review fixes: pulled files can no longer be written outside the pull folder; `wait_secs` capped; a crashed job ends Failed; one Pull / Push per session at a time (daemon dedupe, plugin buttons disabled while a job runs, no lost "job finished" events); coalesced prefetch on join; bindings saved before memory is changed; SIGTERM handled on macOS/Linux; plugin bindings cached; reconnect backoff fixed; preview and audition fixes. The Git-style Pull redesign moves to beta.3 |
| [0.3.0-beta.1](https://github.com/shrihari808/FLint/releases/tag/v0.3.0-beta.1) | 2026-12-01 | **First beta, published as a GitHub pre-release** (Windows installer, macOS zip, Linux seeder builds, notices, checksums): `VERSION` file as the single version; windowless `flintd` for login items and plugin launches; Windows Inno Setup per-user installer; macOS zip with install / uninstall scripts; Linux seeder builds; release workflow (`v*` tag → GitHub Release, `release/**` → dry run); generated third-party notices; README, CONTRIBUTING, seeder guide; plugin Settings "This Computer" card (start at login, auto-prune, log folder) and download progress in the header; CI lint (rustfmt + clippy) and Linux tests |
| *(unreleased)* | 2026-12-01 | Plugin registers its bindings with the daemon (`PUT/GET/DELETE /bindings/{id}`; `plugin_bindings.json` kept as a local cache, migrated on first connect), save notifications matched by `binding_id`, unpushed banner loaded on open, "Syncing" peer pills. Compiled in CI on Windows + macOS; not yet run in FL Studio |
| *(unreleased)* | 2026-11-30 | M4 + M5 plugin implementation (pending FL Studio verification): lock-free `PluginProcessor` transport tracking & `bindingId` state, shared background HTTP/1.1 + WebSocket `DaemonClient`, dark DAW-native tabbed UI (Setup, branch-graph Timeline, Compatibility, Settings + AGPL About), lock-free `AudioCaptureEngine` (bar-synced FLAC + 96-bin peaks), and `-14 dBFS` loudness-matched A/B `AuditionPlayer` with clickable waveform strips. M3 complete in code: project bindings API + save watcher with live unpushed diff, auto-prune, settings API, OS-level instance lock, rotating log files, start at login (Windows/macOS/Linux), presence heartbeat + `syncing`, `sync_progress`. Earlier today: Licensing: plugin AGPL-3.0-or-later (JUCE AGPL option), daemon MIT; release plan (9.4). macOS is a V1.0 target: cross-OS sample paths, portable pulled file names, macOS zip junk ignored, macOS per-user plugin folders (AU), owner-only key/token files, AU + universal plugin build, Windows + macOS CI. M3 API server: `flint-daemon serve` (axum HTTP + WebSocket on 127.0.0.1), token/Origin/Host checks, `daemon.json` discovery, jobs, live events from P2P changes, presence, auto-prefetch, API contract in `flint_core::api` + ARCHITECTURE §5.4, two-daemon HTTP test |
| 0.2.1 | 2026-11-25 | 16 review fixes: correct parents via `.flint` records, on-demand downloads, zip folder structure, missing-sample reports, sample-path rewrite, streaming ingest, GC + `prune`, read-only seeders, `rotate`, `--hide-ip`, arrangement + plugin-setting diffs, smarter channel/pattern matching, embedded-sample detection, FL plugin database scan, saved profile, pinned Iroh versions, offline tests |
| 0.2.0 | 2026-11 | Direction C: Rust workspace, `.flp` parser + musical diff, VST scanner, Iroh sync engine, seeder, JUCE CMake migration |
| 0.1 | 2026-11 | Node.js + Hypercore sidecar prototype (`sidecar/`, to be archived) |
