# FLint v0.3.0-beta.1 Live Testing Log & Fix Tracker

- **Release under test:** `v0.3.0-beta.1` (`main` @ `cb7633a`)
- **Date started:** 2026-12-01
- **Test setup:** Windows (x64) + macOS (friend, same FL Studio version)
- **Status legend:** `[x]` Passed | `[!]` Tested with bug/issue logged | `[ ]` Not tested yet

---

## Step-by-Step Testing Checklist

### Step 1: Install & Plugin Scan (Windows + macOS)

- [!] **Windows installer (`FLint-0.3.0-beta.1-windows-x64-setup.exe`)**
  - **Result:** Installer ran cleanly without admin rights. `flintd.exe` started silently in the background on `127.0.0.1:47821` with no console window and wrote `daemon.json`.
  - **Bug #1 (Blocker):** Installer placed `FLint.vst3` into `%LOCALAPPDATA%\Programs\Common\VST3\`. FL Studio Plugin Manager only scans `C:\Program Files\Common Files\VST3\` for VST3 plugins, and adding `%LOCALAPPDATA%\Programs\Common\VST3\` manually tags it as `VST` (VST2 `.dll` only), ignoring `.vst3` bundles.
  - **Workaround used:** Manually copied `FLint.vst3` into `C:\Program Files\Common Files\VST3\` and rescanned; FL Studio found and loaded it immediately.
  - **Planned fix:** Update `installer/windows/FLint.iss` (and README/release notes) so Windows installs `FLint.vst3` into `C:\Program Files\Common Files\VST3\` (or prompts/elevates cleanly for the VST3 copy).
- [!] **macOS installer (`FLint-0.3.0-beta.1-macos-universal.zip` + `Install FLint.command`)**
  - **Result:** Installed and worked cleanly using the `FLint-0.3.0-beta.1-macos-universal.zip` bundle (flat folder containing `flint-daemon` 72.9 MB, `flintd` 68.6 MB, `FLint.vst3` 12.9 MB, `FLint.component` 12.7 MB, `Install FLint.command`, `Uninstall FLint.command`, licenses, `README.md`, and `THIRD_PARTY_NOTICES.txt`).
  - **UX/Issue #5:** When running `Install FLint.command` from the repo/source archive (`FLint-0.3.0-beta.1/installer/macos/Install FLint.command`), it fails with a raw `cp: .../FLint.vst3: No such file or directory` error because the built binaries aren't present there.
  - **Refactor #6 (Package size):** On macOS, `flint-daemon` (72.9 MB) and `flintd` (68.6 MB) are shipped as two nearly identical universal binaries (~141.5 MB uncompressed). `flintd` is only needed as a separate GUI-subsystem binary on Windows (to hide the console window); on macOS a tiny wrapper/symlink to `flint-daemon serve` would cut the macOS download roughly in half.
  - Still to verify: LaunchAgent starts `flintd` on real macOS login and `auval -v aufx Flnt Flnt` locally.
- [ ] **macOS FL Studio plugin scan**
  - Confirm both `FLint.vst3` and `FLint.component` (AU) appear and load cleanly in FL Studio.

---

### Step 2: Solo Smoke Test (Windows)

- [x] **Plugin load & live transport**
  - **Result:** Loaded cleanly inside FL Studio (tested on Insert 4 and Master). Live transport readout (`124.0 BPM`, `Bar 1.1`) and green `Connected` badge appeared immediately with no UI lag.
- [!] **Settings tab & Display Name**
  - **Result:** Display name saved cleanly as `"kshri"`, confirmation banner shown, presence pill updated to `kshri (You)`.
  - **UX/Refactor #2:** The `Timeline / Compatibility / Settings` tabs only appear *after* creating or joining a session. Users cannot set their display name, check app version, or open logs from the initial Setup screen.
  - **Planned fix:** Expose a Settings button/icon (or top-level tabs) on the Setup view so Display Name, daemon settings, and Open Log Folder are reachable before creating/joining a session.
- [x] **Create & Bind Session**
  - **Result:** Bound `first melodic techno.flp`; daemon immediately parsed the `.flp` and surfaced `Initial push (11 channels, 5 patterns, 6 samples)` in the unpushed changes banner.
- [!] **Unpushed banner & Timeline card text rendering**
  - **Result:** Text rendered with UTF-8 mojibake (`â€"` in the unpushed banner header and `â€¢` on diff bullets in both the unpushed banner and the pushed Timeline card).
  - **Bug #3:** Windows MSVC compiled UTF-8 string literals without `/utf-8` / `CharPointer_UTF8`, corrupting non-ASCII punctuation in `PluginEditor.cpp` and `TimelineView.h`.
  - **Refactor #4 (Global project rule):** **No em dashes allowed anywhere in the project.** Remove all em dashes across plugin UI, daemon strings, CLI output, and docs, and add `/utf-8` for MSVC in `plugin/CMakeLists.txt` (plus proper UTF-8 handling or plain ASCII characters for bullets/separators).
- [x] **First Push + 8-bar Audio Preview Capture**
  - **Result:** Recorded an 8-bar preview on Master and pushed `#01M8SB3N (8 new, 0 reused)` (1 `.flp` + 6 samples + 1 FLAC preview). Unpushed banner cleared, Timeline card rendered with `LATEST` / `BASE` badges, waveform strip, and `Play` / `Pull` / `Continue from here` / `Set as Base` buttons.
- [ ] **Verify Settings "This Computer" card**
  - Check start-at-login toggle, auto-prune keep count (`20`), `Open Log Folder`, and `About` panel visually.
- [ ] **Incremental save-watcher diff test**
  - Change BPM / edit pattern notes -> `Ctrl+S` -> confirm unpushed changes banner updates within ~1s with accurate musical diff lines.

---

### Step 3: Cross-OS P2P Sync (Windows -> macOS)

- [x] **Copy Ticket & Join on macOS**
  - **Result:** Friend joined the session on macOS via invite ticket.
- [!] **Live Peer Presence & Auto-Refresh**
  - **Result:** After the friend joined on macOS, they did NOT appear as online on Windows until closing and reopening the FLint plugin window.
  - **Bug #7 (Blocker / Live UX):** In `daemon/crates/flint-daemon/src/server.rs`, `on_entry()` handles `snapshots/`, `comments/`, `crate/`, and `meta/session`, but completely ignores `peers/<node_id>/env` entries (and `SessionEvent::SyncFinished` is a no-op). When a new peer joins and publishes their `peers/<node_id>/env` (display name + installed plugins), or updates their display name, no WebSocket event is emitted to the plugin, so the UI never refreshes until reopened.
  - **Planned fix:** Emit an event (e.g. `PeerPresence` / `SessionUpdated`) in `server.rs` whenever a `peers/*/env` entry arrives (and mark/re-emit online state + trigger a full `refreshSessionState()` in `PluginEditor.cpp` on any relevant session/peer/sync event so peers, display names, and Compatibility reports update live without reopening the window).
  - Still to verify: `Syncing` pill and header download progress during auto-prefetch.
- [ ] **Compatibility Tab Verification**
  - Confirm missing third-party VSTs show exact Channel / Mixer Insert callouts.
  - Confirm FL Studio stock plugins do not trigger false positives.
  - Note how macOS AU plugins appear in compatibility reports.
- [!] **Pull & Open in FL Studio (Workflow Redesign #8)**
  - **Result:** Pulling v1 (`init`) and v2 (BPM change) created separate ULID folders under `Documents/FLint/<session>/`, spawned a new FL Studio window on open, and opened a project without FLint / without an active binding (forcing re-adding FLint and re-pasting the ticket).
  - Logged as **#8** + dedicated **Required Functionality Changes** section below (single workspace folder with in-place `.flp` replacement + `.flint/backups/`, auto-binding pulled `.flp` files, pusher warning if FLint isn't saved in `.flp`, and clean reload flow).
  - Still to verify: whether pulled samples opened with zero missing-sample dialogs on macOS / Windows.

---

### Step 4: Bar-Synced Audio Previews & A/B Loudness Matching

- [ ] **Local preview playback (Windows)**
  - Click `Play` and seek on the waveform of `#01M8SB3N` while FL Studio transport is stopped.
- [ ] **Cross-machine preview playback (macOS)**
  - Friend clicks `Play` / seeks on the Windows-recorded preview inside FLint on macOS (verifies on-demand blob fetch via `/blobs/{hash}/path`).
- [ ] **A/B Loudness Matching (`Match -14 dB`)**
  - Compare two versions recorded at different mix levels; toggle `Match -14 dB` on/off and switch back and forth. Verify click-free transitions, preserved playhead position, and matched loudness.

---

### Step 5: Reverse Sync (macOS -> Windows), Delta Transfer & Branching

- [ ] **Edit & Push from macOS**
  - Small edit (e.g. 1-2 MIDI notes) -> `Cmd+S` -> confirm unpushed diff banner on macOS -> Push.
- [ ] **Deduplicated Delta Transfer**
  - Confirm version arrives on Windows quickly and reuses unchanged sample blobs (`reused` count matches).
- [ ] **Pull on Windows & Open in FL Studio**
  - Pull macOS version -> `Open in FL Studio` -> verify zero missing-sample dialogs and fresh pull folder (no overwrite of local project).
- [ ] **Branching & Divergence**
  - Concurrent pushes from same parent -> verify branch graph renders, divergence banner appears, and `Continue from here` / `Set as Base` work.

---

### Step 6: Resilience, Multi-Instance & Presence Edge Cases

- [ ] **Close & reopen FL Studio**
  - Save `.flp`, quit FL Studio, reopen `.flp` -> verify FLint reconnects to the bound session automatically.
- [ ] **Kill `flintd` mid-playback**
  - Kill daemon while FL Studio plays -> verify zero audio stutter/crash, `Reconnecting...` state, and clean recovery on restart.
- [ ] **Multi-instance check**
  - Add a second FLint instance on another mixer insert -> verify shared connection works cleanly and closing FL Studio does not crash.
- [ ] **Offline presence timeout**
  - Friend stops daemon / disconnects -> confirm presence pill flips to `Offline` within ~30-40s.
- [ ] **Uninstall test**
  - Verify uninstallers remove plugin/binaries while preserving user data.

---

### Bonus Checks

- [ ] **Collect macOS `.flp` fixtures**
  - Save 1-2 small `.flp` files from macOS (including at least one AU `.component` plugin and one VST3) for Phase 1.4 fixtures and AU name normalization (Checklist 1.3).
- [ ] **Save-twice noise check**
  - Save project twice with zero edits -> confirm unpushed banner does not falsely trigger for any plugin.

---

## Backlog: Bugs, Fixes & Refactors (Target: `v0.3.0-beta.2`)

**Outcome (2026-12-03):** #1 to #7 are fixed on branch `beta.2` (release `v0.3.0-beta.2`, retest steps in [../v0.3.0-beta.2/TESTING_LOG.md](../v0.3.0-beta.2/TESTING_LOG.md)). #8 moves to `v0.3.0-beta.3`, except its duplicate-pull bug, which beta.2 fixes (one Pull per session at a time; Pull buttons disabled while a job runs).

**Update (2026-12-04):** #8 is done on branch `beta.3` (release `v0.3.0-beta.3`, test steps in [../v0.3.0-beta.3/TESTING_LOG.md](../v0.3.0-beta.3/TESTING_LOG.md)): the bound project is the working copy, Pull replaces it in place after a backup in `.flint/backups/` (last 20 kept, any can be restored), pulled projects reconnect by themselves (the daemon reads FLint's binding ids from the `.flp`), pushing a project without FLint saved in it warns, and "Reload now" reopens the project in the same FL Studio window.

| ID | Found in | Type | Summary | Planned Fix / Action | Status |
|---|---|---|---|---|---|
| **#1** | Step 1 (Windows) | Bug (Blocker) | FL Studio ignores `%LOCALAPPDATA%\Programs\Common\VST3\` and treats custom paths as VST2 only. | Update `installer/windows/FLint.iss` to install `FLint.vst3` into `C:\Program Files\Common Files\VST3\` (and update install docs/release notes). | Fixed in beta.2: the installer asks for admin and installs `FLint.vst3` to `C:\Program Files\Common Files\VST3\`, the daemon to `C:\Program Files\FLint\`; beta.1's per-user copies and uninstall entry are removed |
| **#2** | Step 2 (Windows) | UX / Refactor | Settings tab is inaccessible on the initial Setup screen before creating/joining a session. | Add Settings access (display name, autostart/logs, About) from the Setup view too. | Fixed in beta.2: a Settings button on the Setup screen (display name, This Computer, About; session-only controls hidden) |
| **#3** | Step 2 (Windows) | Bug (UI) | UTF-8 mojibake (`â€"`, `â€¢`) in unpushed banner and timeline diff bullets on Windows (`PluginEditor.cpp`, `TimelineView.h`). | Add `/utf-8` compiler flag for MSVC in `plugin/CMakeLists.txt` and ensure all non-ASCII strings use `juce::CharPointer_UTF8` or clean ASCII. | Fixed in beta.2: every non-ASCII string literal replaced (ASCII, or `CharPointer_UTF8` for bullets); `/utf-8` added; CI rejects non-ASCII literals |
| **#4** | Step 2 (Global) | Refactor (Policy) | **No em dashes allowed anywhere in the project.** | Audit and replace every em dash across `plugin/`, `daemon/`, `installer/`, `.github/`, and all Markdown docs with plain punctuation (e.g. `:`, `-`, `,`, or parentheses). | Fixed in beta.2: no em dashes left in tracked files; CI check `scripts/check_text.py` |
| **#5** | Step 1 (macOS) | UX / Installer | Running `Install FLint.command` from the source archive fails with raw `cp: .../FLint.vst3: No such file or directory`. | Add a pre-check in `installer/macos/Install FLint.command` verifying `FLint.vst3` / `flint-daemon` exist next to the script and printing a clear message pointing users to `FLint-<ver>-macos-universal.zip`. | Fixed in beta.2: the script checks for its files first and points to the release Assets zip |
| **#6** | Step 1 (macOS) | Refactor (Size) | macOS zip ships both `flint-daemon` (72.9 MB) and `flintd` (68.6 MB) as duplicate universal binaries (~141.5 MB uncompressed). | Keep a single `flint-daemon` binary on macOS (make `flintd` a 2-line shell wrapper or teach `flint-daemon` / LaunchAgent / plugin to invoke `flint-daemon serve` directly on macOS). | Fixed in beta.2: macOS and Linux ship only `flint-daemon`; the installer removes an old `flintd` |
| **#7** | Step 3 (Windows + macOS) | Bug (Live Sync / UI) | New collaborator joining does not appear online in the plugin UI until closing and reopening the plugin window. | In `daemon/crates/flint-daemon/src/server.rs`, `on_entry()` currently ignores `peers/*/env` entries (and `SyncFinished` is a no-op). Emit an event whenever `peers/*/env` arrives or changes, and ensure `PluginEditor.cpp` refreshes session state (presence, display names, compatibility) live on every new event. | Fixed in beta.2: the daemon emits `peer_presence` when a peer's `peers/<id>/env` arrives or changes; the plugin refreshes on every presence event (two-daemon test added) |
| **#8** | Step 3 / Step 5 (Workflow) | Architecture / UX Redesign | Pull does not work like Git: it dumps ULID folders (`<ulid>-2`..`-8`) into `Documents/FLint/<session>/` instead of updating the bound project directory, forces opening new FL Studio windows, and requires re-adding FLint and re-pasting project paths / tickets. | Redesign around a Git-style working tree: bound project directory is the single source of truth, metadata/backups/history live in `.flint/`, Pull updates in place and reloads into the same FL Studio session seamlessly, and Pull is locked/debounced to prevent duplicate pulls (see dedicated section below). | Done in beta.3 (working copy, in-place Pull with backups, auto-binding, reload flow). The duplicate-pull part (section 3 below) was fixed in beta.2 |

---

## Required Functionality Changes: Git-Style Working Tree & Seamless Pull

### The Core Problem (Why the Current Flow Is Broken)
In `v0.3.0-beta.1`, pulling creates an explosion of ULID-named folders under `Documents/FLint/<session>/` (e.g. `01M8W01FV...`, `01M8W06V0...`, `-2`, `-3`, and even `-2` through `-8` created in the same minute at `00:15`). Every time a collaborator pushes:
1. The pulled version lands in a completely different folder from the project the user already has open.
2. The user has to hunt for the newly downloaded `.flp` path and open a brand-new FL Studio window.
3. That newly opened `.flp` may not even have FLint loaded (or carries the collaborator's foreign `binding_id`), forcing the user to add FLint again, browse/paste the new `.flp` path, and reconnect/paste the invite ticket all over again.

**This breaks the entire collaboration loop.** FLint must behave like **Git**, not like manually downloading zip folders.

---

### How Functionality Must Change

#### 1. The Opened Project Directory Is the Single Source of Truth (Like a Git Repo)
- Once a user opens and binds a project (e.g. `%USERPROFILE%\Music\Projects\first melodic techno\`), **that directory is the working tree and single source of truth** for the session.
- **No more `Documents/FLint/<session>/<ULID>/` sprawl.** Pulling any commit/version updates **that exact bound directory** in place (replacing `<project>.flp` and syncing samples into that directory's sample folder).
- **Separate hidden `.flint/` folder (like `.git/`):** Store all FLint internals (base commit pointer, commit/change metadata, local logs, and automatic pre-pull safety backups of overwritten `.flp` files) inside a dedicated `.flint/` directory (or app data folder), keeping the user's project directory completely clean.
- **For a collaborator joining fresh (who does not have the project yet):** They choose one local destination folder once on Join (e.g. `~/Music/Projects/techno some/`), and from that moment on, that single folder is their permanent working tree for every future pull and push.

#### 2. Pull Must Reflect in the Same Open FL Studio Session (No Re-Adding FLint or Re-Pasting Paths)
- When a collaborator pushes while you are working on the same project:
  1. The new commit appears live on your Timeline (fixed together with **Bug #7**).
  2. Clicking **Pull** updates the bound `.flp` and its samples **in place** in your active project directory (while saving a hidden backup of your previous `.flp` in `.flint/backups/` so unpushed work is never lost).
  3. **No re-pasting paths, no re-adding FLint, no re-pasting invite tickets:**
     - The session binding stays permanently anchored to your single project directory / `.flp` path.
     - During Pull, auto-bind any FLint `binding_id` stored inside the pulled `.flp` to your local `session_id` + working `.flp` path in `bindings.json`, so reloading immediately reconnects with zero prompts.
     - On Push, warn if FLint is not yet saved inside the `.flp` (`Ctrl/Cmd+S` first) so collaborators always receive a `.flp` with FLint already loaded on the mixer.
  4. **Same-window FL Studio reload (research & implement best mechanism):**
     - Note on DAW constraint: standard VST3/AU plugin APIs cannot directly mutate FL Studio's in-memory project graph live while it is open; FL Studio has to reload the updated `.flp` from disk.
     - Investigate and implement the cleanest way to reload the updated `.flp` **inside the same running FL Studio window** rather than spawning a second FL Studio process:
       - On **macOS**, `open <path>.flp` (or `open -a "FL Studio" <path>.flp`) routes to the already-running FL Studio instance and reloads in place.
       - On **Windows**, investigate FL Studio's single-instance / command-line / shell behavior (or FL Studio Python/MIDI scripting API if applicable, or `File -> Recent` / automated reopen) so pulling reflects in the same open FL session without spawning multiple FL windows.
     - Suppress false-positive `flp_modified_on_disk` "Unpushed changes" banners triggered by FLint's own file write during Pull.

#### 3. Bug Spotted in Screenshot: Duplicate Pulls (`-2` through `-8` in One Minute)
- The screenshot showed `01M8W15P03X7RWRPN4SP07ET0K` through `-8` all created at `00:15`.
- **Action item:** Audit `handlePull` in `PluginEditor.cpp` and `POST /sessions/{id}/pull` in `server.rs` to ensure:
  - The `Pull` button is disabled while a pull job is in flight (preventing double/multi-clicks or event-triggered re-pulls).
  - Pull jobs are deduplicated/serialized per session on the daemon side.
