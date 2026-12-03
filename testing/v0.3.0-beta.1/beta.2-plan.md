# FLint v0.3.0-beta.2 Implementation Plan (Beta Test Fixes & Git-Style Pull Redesign)

This plan addresses all 8 issues discovered during live Windows + macOS testing of `v0.3.0-beta.1` (tracked in [`TESTING_LOG.md`](TESTING_LOG.md)). The centerpiece change is redesigning **Pull** to behave like a **Git working tree** (single bound project directory, in-place `.flp` and sample updates, hidden `.flint/` metadata/backups, automatic binding preservation, and zero invite-ticket re-pasting), alongside fixing live peer refresh, the Windows VST3 install path, Setup-screen Settings access, Windows UTF-8 rendering, the global no-em-dash policy, and macOS installer/package polish.

---

## User Review Required

> [!IMPORTANT]
> **Windows Installer Elevation (`#1`):** FL Studio on Windows ignores `%LOCALAPPDATA%\Programs\Common\VST3\` and only scans `C:\Program Files\Common Files\VST3\` for VST3 plugins. Writing to `C:\Program Files\Common Files\VST3\` requires Windows UAC elevation (admin permission).
> - Moving `installer/windows/FLint.iss` to `PrivilegesRequired=admin` will show a standard UAC prompt (just like every commercial VST3 installer) and install `FLint.vst3` into `C:\Program Files\Common Files\VST3\` and `flint-daemon.exe` / `flintd.exe` into `C:\Program Files\FLint\` (while user data still lives in each user's own `%LOCALAPPDATA%\FLint\FLint\data\`).
> - Note: When an installer runs elevated under a *different* admin account on Windows, `{localappdata}` points to the admin account rather than the standard user. Installing the daemon binaries into `{autopf}\FLint` (Program Files) and registering autostart under `HKLM` or via the plugin's Settings tab avoids that pitfall cleanly.

> [!WARNING]
> **Reloading an Open `.flp` Inside the Same FL Studio Window (`#8`):** Standard VST3/AU plugins cannot directly hot-swap FL Studio's in-memory project state while a `.flp` is open.
> - **What FLint CAN do automatically:** Update `<project>.flp` and its samples **in place** inside your single bound project folder (with a hidden backup in `.flint/backups/`), and auto-register the pulled `.flp`'s FLint `binding_id` so reloading reconnects instantly with zero prompts.
> - **What happens on reload:**
>   - On **macOS**, `open <project>.flp` routes to the already-running FL Studio instance and reloads the project in the same app window.
>   - On **Windows**, calling `startAsProcess()` on a `.flp` launches a **second** FL Studio window by default. We need to choose the preferred Windows UX after Pull (see Open Questions below).

---

## Open Questions

> [!IMPORTANT]
> Please weigh in on these 3 design choices before we start implementing:
>
> 1. **Windows Post-Pull Reload UX (`#8`):** When you click **Pull** on Windows and FLint updates your bound `.flp` in place, what should happen next?
>    - **Option A (Recommended):** Show a clear inline banner: *"Updated `<project>.flp` in place. Reload it in FL Studio (`File -> Recent -> 1` or `Ctrl+O`) to load the changes."* plus a `Show in Folder` button (no extra FL Studio window spawned).
>    - **Option B:** Keep a secondary `Open File` button alongside Option A, with a tooltip noting it opens in FL Studio (which may open a second window on Windows).
>    - **Option C:** Research if Windows `WM_COPYDATA` / FL Studio single-instance CLI flags exist to reload in-place in the existing `FL64.exe` window (and fall back to Option A if FL Studio does not expose one).
>
> 2. **Pull vs. Continue From Here (`#8`):** Once Pull always checks out into your single active working directory (like `git checkout` / `git pull`) and sets that commit as your folder's new base version, **Pull** and **Continue from here** become the same action! Should we simplify the Timeline card buttons from `[Pull] [Continue from here] [Set as Base]` down to `[Pull] [Set as Base]` (with an optional `Export Copy...` action only if needed)?
>
> 3. **Overwriting Local Unpushed Changes on Pull (`#8`):** Before Pull replaces `<project>.flp` in place, the daemon will ALWAYS save a backup of the previous `.flp` into `.flint/backups/<timestamp>.flp`. If the daemon detects unpushed local changes on disk when you click Pull, should it:
>    - **Option A (Recommended):** Show a quick confirmation dialog (*"You have unpushed edits in `<project>.flp`. Pulling will back them up to `.flint/backups/` and replace the file. Continue?"*).
>    - **Option B:** Back up silently to `.flint/backups/` and replace immediately without a confirmation dialog.

---

## Proposed Changes

### 1. Git-Style Single Workspace & Seamless Pull Redesign (`#8`)

```mermaid
flowchart TD
    A["Collaborator pushes v2"] --> B["Daemon syncs snapshot + auto-prefetches blobs"]
    B --> C["Plugin Timeline updates live via WebSocket"]
    C --> D["User clicks Pull (button locked while in flight)"]
    D --> E["Daemon resolves single bound project dir (source of truth)"]
    E --> F["Backup existing .flp to .flint/backups/timestamp.flp"]
    F --> G["Write new/changed samples to project_dir/Samples/"]
    G --> H["Rewrite sample paths & atomically replace project.flp in place"]
    H --> I["Extract FLint binding_id(s) from pulled .flp -> auto-register in bindings.json"]
    I --> J["Update .flint/session_id.json base + suppress watcher self-trigger"]
    J --> K["User reloads project.flp -> FLint auto-reconnects (0 tickets, 0 path pasting)"]
```

#### [MODIFY] [parser.rs](../../daemon/crates/flint-flp/src/parser.rs) & [lib.rs](../../daemon/crates/flint-flp/src/lib.rs)
- Add `pub fn extract_flint_binding_ids(bytes: &[u8]) -> Vec<String>` to scan `DATA_PLUGIN_STATE` (event 213) payloads for JUCE's `<FLintState ... bindingId="..."/>` XML attribute.
  - Because `PluginProcessor::getStateInformation()` writes plain ASCII XML (`<FLintState version="1" bindingId="<32-hex>" role="..."/>`) inside the VST3/AU state chunk, this reliably finds every FLint instance's `bindingId` saved inside a `.flp` without altering the file bytes.
- Add `pub fn manifest_has_flint_plugin(manifest: &ProjectManifest) -> bool` (checks mixer inserts and channels for `FLint`) so Push can warn the user if FLint wasn't saved into the `.flp` yet.
- Add unit tests covering extraction from synthetic `.flp` files with and without `<FLintState>` payloads.

#### [MODIFY] [api.rs](../../daemon/crates/flint-core/src/api.rs)
- Extend `PullRequest` (backwards-compatible via `#[serde(default)]`):
  - `in_place: bool` (defaults to `true` when called by the plugin, preserving optional folder-copy mode for CLI scripting if needed).
  - `target_flp_path: Option<PathBuf>` (when set, replaces that exact `.flp` path in place rather than guessing a filename inside `Documents/FLint/<session>/`).
- Extend `PullResult` (additive, `api_version` remains `1`):
  - `backup_flp_path: Option<PathBuf>` (path to the pre-overwrite safety backup in `.flint/backups/`).
  - `registered_binding_ids: Vec<String>` (any FLint `binding_id`s discovered in the pulled `.flp` and auto-registered on the daemon).
- Extend `PushResult` (additive):
  - `has_flint_plugin: bool` (lets the plugin warn if the user forgot to hit `Ctrl/Cmd+S` after inserting FLint).

#### [MODIFY] [session.rs](../../daemon/crates/flint-sync/src/session.rs)
- Refactor `pull_snapshot()` to support **Git-style in-place checkout** (`options.in_place = true`):
  1. Target directory is `workspace_dir` itself (NO `unique_dir(&target_dir.join(&snapshot.id))` ULID subfolder creation!).
  2. Target `.flp` path is `options.target_flp_path` if provided (keeping the user's exact open filename, e.g. `first melodic techno.flp`), otherwise `workspace_dir.join(portable_file_name(&snapshot.flp_filename))`.
  3. **Safety backup before overwrite:** If `target_flp_path` already exists on disk and differs in BLAKE3 hash from the incoming rewritten `.flp`, copy the existing `.flp` to `workspace_dir/.flint/backups/<unix_ts>_<short_prev_id>.flp` (auto-pruning backups older than the newest 20).
  4. **In-place sample sync:** Materialize referenced audio assets into `workspace_dir/Samples/<rel_path>` (skipping re-export if a file with matching BLAKE3 hash already exists there, so pulling a BPM edit touches zero sample files!).
  5. **Atomic `.flp` write:** Rewrite sample paths pointing to `workspace_dir/Samples/...`, write to `workspace_dir/.flint/tmp_pull.flp`, and atomically rename over `target_flp_path`.
  6. Update `workspace_dir/.flint/<session_id>.json` with the pulled `snapshot.id` as the new base version (and keep `.flint/original.flp` for exact diffs if needed).
- Preserve `in_place: false` behavior for CLI `session pull --new-folder` if explicitly requested, and update unit/integration tests in `session.rs` and `p2p_sync.rs`.

#### [MODIFY] [server.rs](../../daemon/crates/flint-daemon/src/server.rs) & [watcher.rs](../../daemon/crates/flint-daemon/src/watcher.rs)
- **Fix duplicate pulls (`-2`..`-8` bug):** Track active pull jobs per `session_id` in `AppState`; if a Pull is already running for that session, return `409 Conflict` (or return the existing in-flight `job_id`) instead of spawning parallel pulls.
- **Resolve workspace from existing binding:** In `POST /sessions/{id}/pull`, if `req.target_flp_path` is omitted, check `state.bindings` for an active binding for `session_id` and use its `.flp` path / parent folder as the working tree before ever falling back to `Documents/FLint/<session>/`.
- **Auto-bind pulled `.flp`:** Immediately after `pull_snapshot()` completes:
  1. Call `flint_flp::extract_flint_binding_ids(&pulled_flp_bytes)`.
  2. For every extracted `binding_id`, automatically insert/update `binding_id -> { session_id, flp_path }` in `bindings.json` and register it with `ProjectWatcher`.
  3. Re-sync any existing bindings for that session whose `.flp` lives in that workspace.
- **Suppress self-triggered watcher alerts:** Add a short-lived suppressed-path map (e.g. 2 seconds) on `AppState` around the atomic `.flp` write during Pull, and immediately emit an empty `FlpModifiedOnDisk` (cleared unpushed state) for all bindings watching that `.flp`, matching what `push()` already does via `report_project_status_for_file`.

#### [MODIFY] [PluginEditor.cpp](../../plugin/Source/PluginEditor.cpp), [PluginEditor.h](../../plugin/Source/PluginEditor.h), [TimelineView.h](../../plugin/Source/TimelineView.h), [DaemonClient.cpp](../../plugin/Source/DaemonClient.cpp), [DaemonTypes.h](../../plugin/Source/DaemonTypes.h)
- **Lock Pull UI while pulling:** Track `bool pullInFlight` in `PluginEditor` and pass it into `TimelineView` so `Pull` buttons are disabled while a pull job is running (fixes double/multi-click duplicate pulls).
- **Pass active project `.flp` path on Pull:** Send `in_place: true` and `target_flp_path: binding->flpPath` (or the chosen working folder on first pull after Join). When a fresh collaborator joins and does their first Pull, automatically bind `binding->flpPath` to the pulled `.flp` path so they never have to browse/paste it manually.
- **Warn pusher if FLint isn't saved in `.flp`:** If `PushResult.hasFlintPlugin == false`, append a clear tip to the push toast (*"Tip: Press Ctrl/Cmd+S in FL Studio so collaborators have FLint pre-loaded when they pull."*).
- **Post-pull reload UX:** Update `openInFlBtn` / post-pull toast according to Open Question #1 (and on macOS, open cleanly in the running FL Studio app without creating ULID folders).
- **Clear unpushed banner on Pull:** When a Pull succeeds, clear `unpushedBanner` and refresh session state so `BASE` moves to the pulled commit immediately.

---

### 2. Live Peer Presence & Event Auto-Refresh (`#7`)

#### [MODIFY] [server.rs](../../daemon/crates/flint-daemon/src/server.rs)
- In `on_entry()` (lines 596-635), add a branch for `peers/<node_id>/env`:
  ```rust
  } else if let Some(rest) = key.strip_prefix("peers/") {
      if let Some(node_id) = rest.strip_suffix("/env") {
          let st = state.clone();
          let node_id = node_id.to_string();
          spawn_task(state, async move {
              if remote {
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
              }
              let online = st.presence
                  .lock()
                  .unwrap()
                  .get(&sid)
                  .is_some_and(|set| set.contains(&node_id));
              st.emit_presence(&sid, &node_id, online).await;
          });
      }
  }
  ```
- Also in `watch_session()`, when `SessionEvent::SyncFinished` fires, trigger a lightweight `SessionsChanged` or presence check if any peer env entries synced without firing `NeighborUp` first.
- Add an integration test in `daemon/crates/flint-daemon/tests/server_api.rs` asserting that when Daemon B joins Daemon A's session (and updates its display name), Daemon A's WebSocket receives a `peer_presence` event with Daemon B's display name and `online: true` without needing to reconnect.

#### [MODIFY] [PluginEditor.cpp](../../plugin/Source/PluginEditor.cpp)
- In `daemonEventReceived()` for `DaemonEvent::Type::PeerPresence`:
  - Always call `refreshSessionState()` when an unknown peer arrives OR when a peer's `displayName` changes OR when `sessionState` isn't loaded yet, so both the presence strip AND the Compatibility tab (missing plugins for the newly joined peer) update immediately in place.
  - When updating an existing peer in place, call `presenceStrip.setPeers(...)` AND `resized()` / `repaint()` so newly added or renamed pills reflow properly.

---

### 3. Windows Installer VST3 Path Fix (`#1`)

#### [MODIFY] [FLint.iss](../../installer/windows/FLint.iss)
- Change VST3 install/delete destination from `{localappdata}\Programs\Common\VST3\FLint.vst3` to `{commonpf}\Common Files\VST3\FLint.vst3` (`C:\Program Files\Common Files\VST3\FLint.vst3`), which is the only path FL Studio Plugin Manager scans for VST3 plugins.
- Change `PrivilegesRequired=admin` and install daemon binaries (`flint-daemon.exe`, `flintd.exe`, `docs\`) to `{autopf}\FLint` (`C:\Program Files\FLint\`) so elevation under a different admin account never misplaces files into an admin's `%LOCALAPPDATA%`.
- Also remove any legacy copy in `{localappdata}\Programs\Common\VST3\FLint.vst3` during upgrade so users don't end up with two versions on disk.
- Update `DaemonClient::findDaemonExecutable()` in [`DaemonClient.cpp`](../../plugin/Source/DaemonClient.cpp) to check `C:\Program Files\FLint\` in addition to `%LOCALAPPDATA%\Programs\FLint\`.
- Update [`README.md`](../../README.md) and [`.github/release-notes.md`](../../.github/release-notes.md) to reflect the `C:\Program Files\Common Files\VST3\` path.

---

### 4. Settings Accessible on the Setup Screen (`#2`)

#### [MODIFY] [PluginEditor.cpp](../../plugin/Source/PluginEditor.cpp) & [PluginEditor.h](../../plugin/Source/PluginEditor.h)
- Add a compact `Settings` toggle button in the top header bar (next to `Connected`) that is visible whenever `! isBound` (on the Setup screen).
- Clicking it switches between the Setup cards (`Create / Join / Bind`) and the existing `settingsTab` view (Display Name, This Computer autostart / auto-prune / Open Log Folder, and About FLint) with a `Back` button.
- Also display a quick "Your name: `<name>`" hint or inline Display Name field on Setup so first-time users can set their name before creating or joining a session.
- Move the "Bind Existing Local Session" card to the top (or show a 1-click list of already-joined sessions) when local sessions already exist on this machine.

---

### 5. Windows UTF-8 Rendering (`#3`) & Global No-Em-Dash Policy (`#4`)

#### [MODIFY] [CMakeLists.txt](../../plugin/CMakeLists.txt)
- Add MSVC UTF-8 source/execution charset flag:
  ```cmake
  if(MSVC)
      target_compile_options(FLint PRIVATE /utf-8)
  endif()
  ```

#### [MODIFY] [PluginEditor.cpp](../../plugin/Source/PluginEditor.cpp) & [TimelineView.h](../../plugin/Source/TimelineView.h)
- Ensure all bullet/separator literals (`•`, `·`) use `juce::CharPointer_UTF8` (or clean ASCII `-` / `|`) so MSVC and Clang render identically with zero mojibake (`â€¢` / `â€"`).

#### [MODIFY] All 13 files containing em dashes (`#4`)
Audit found 119 em-dash occurrences across:
- **Daemon:** `main.rs` (10), `diff.rs` (3), `parser.rs` (3), `session.rs` (2), `lib.rs` (3)
- **Plugin:** `PluginEditor.cpp` (9), `DaemonClient.cpp` (3)
- **Docs & Release:** `ARCHITECTURE.md` (15), `FLint_Dev_Checklist.md` (56), `HANDOVER.md` (3), `LICENSE.md` (2), `README.md` (4), `.github/release-notes.md` (3)
- Replace every em dash with plain punctuation (`:`, `-`, `,`, or parentheses).
- Add a check in [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) lint job that fails CI if an em dash (`U+2014`) is introduced in any tracked source/doc file.

---

### 6. macOS Installer Guard (`#5`) & Single Universal Daemon Binary (`#6`)

#### [MODIFY] [Install FLint.command](../../installer/macos/Install%20FLint.command) & [Uninstall FLint.command](../../installer/macos/Uninstall%20FLint.command)
- **Source-archive guard (`#5`):** Before stopping daemons or copying files, verify `$HERE/FLint.vst3`, `$HERE/FLint.component`, and `$HERE/flint-daemon` exist. If missing, print a clear error telling the user they downloaded the source archive and must grab `FLint-<version>-macos-universal.zip` from GitHub Releases, then exit non-zero.
- **Single binary (`#6`):** Stop copying/shipping a separate 68.6 MB `flintd` binary on macOS. Install only `flint-daemon` into `~/Library/Application Support/dev.FLint.FLint/bin/` (and remove any stale `flintd` from `beta.1` during upgrade/uninstall). Because `lifecycle.rs::login_command()` already falls back to `[".../flint-daemon", "serve"]` when `flintd` does not exist, LaunchAgent works out of the box with half the disk/download footprint.

#### [MODIFY] [release.yml](../../.github/workflows/release.yml) & [DaemonClient.cpp](../../plugin/Source/DaemonClient.cpp)
- In `release.yml`, only build and package `flintd` on Windows (macOS `daemon-macos` builds and `lipo`s `flint-daemon` only, cutting the macOS zip roughly in half).
- Verify `DaemonClient.cpp::findDaemonExecutable()` on macOS launches `flint-daemon` with the `serve` argument cleanly when `flintd` is absent (it already supports fallback; verify argument passing in `launchDaemon()`).

---

## Verification Plan

### Automated Tests
1. **Rust daemon workspace tests** (run in `daemon/`):
   ```powershell
   cargo test --workspace
   cargo fmt --check
   cargo clippy --workspace --all-targets -- -D warnings
   ```
   - New tests to add:
     - `flint-flp`: `extract_flint_binding_ids` + `manifest_has_flint_plugin` unit tests.
     - `flint-sync`: in-place pull replaces `.flp` in single workspace folder, creates `.flint/backups/` backup before overwriting modified `.flp`, reuses unchanged sample blobs without rewriting, and updates `.flint/<session>.json`.
     - `flint-daemon` (`tests/server_api.rs`):
       - Peer join / display-name change emits live `peer_presence` event over WebSocket (Bug `#7`).
       - In-place pull auto-registers embedded `binding_id`s in `bindings.json` and suppresses false-positive `flp_modified_on_disk` events (Bug `#8`).
       - Concurrent pull requests for the same session are deduplicated/rejected cleanly (Bug `#8`).
2. **Plugin CMake Release build** (local Windows Visual Studio + GitHub Actions CI on Windows & macOS including `auval -v aufx Flnt Flnt`):
   ```powershell
   cmake -S plugin -B build -DCMAKE_BUILD_TYPE=Release
   cmake --build build --config Release
   ```
3. **Em-dash CI check:** Verify zero `U+2014` matches across the entire repo.

### Manual Verification (Windows + macOS with Friend)
1. **Installers (`#1`, `#5`, `#6`):**
   - Windows: Run new `setup.exe` -> verify `FLint.vst3` lands in `C:\Program Files\Common Files\VST3\` and FL Studio finds it on first scan with no manual copy.
   - macOS: Verify zip size dropped by ~50% (single `flint-daemon`), test running `Install FLint.command` from a source tree prints the friendly error, and test running from the release zip installs cleanly.
2. **UI & Text (`#2`, `#3`, `#4`):**
   - Verify `Settings` button works from the Setup screen before joining a session.
   - Verify zero `â€"` / `â€¢` mojibake anywhere in unpushed banners, timeline cards, or toasts.
3. **Live Presence (`#7`):**
   - Friend joins on macOS -> appears `Online` on Windows within seconds **without closing/reopening** the FLint plugin window, and Compatibility tab updates live.
4. **Git-Style Pull Workflow (`#8`):**
   - Bind a project folder (`%USERPROFILE%\Music\Projects\first melodic techno\`).
   - Collaborator pushes BPM edit -> appears live on Timeline -> click **Pull** (verify button disables during pull, zero duplicate folders created!).
   - Verify `first melodic techno.flp` updated in place inside the **exact same folder**, previous `.flp` backed up in `.flint/backups/`, zero ULID folders created under `Documents/FLint/`, and reloading `first melodic techno.flp` in FL Studio immediately reconnects to the session with **zero invite ticket pasting and zero missing samples**.
