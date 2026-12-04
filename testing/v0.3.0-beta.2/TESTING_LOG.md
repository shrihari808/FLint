# FLint v0.3.0-beta.2 Testing Log

- **Release under test:** `v0.3.0-beta.2` (not yet published; built from branch `beta.2`)
- **Test setup:** Windows (x64) + macOS (friend), same FL Studio version
- **Status legend:** `[x]` Passed | `[!]` Tested with bug/issue logged | `[ ]` Not tested yet
- **Before you start:** keep beta.1 installed. Part A checks that beta.2 cleans it up. If something fails, open the log folder (plugin: Settings, Open Log Folder) and note the time.

Part A retests the beta.1 backlog (#1 to #7, see [../v0.3.0-beta.1/TESTING_LOG.md](../v0.3.0-beta.1/TESTING_LOG.md)). Part B covers the steps beta.1 never reached. Log new bugs in the backlog table at the end.

---

## Part A: Retest the beta.1 backlog

### A1. Windows installer (#1) *(verified with `v0.3.0-beta.3`)*

- [x] Run `FLint-0.3.0-beta.2-windows-x64-setup.exe` over the beta.1 install. Windows shows a UAC (admin) prompt.
- [x] `C:\Program Files\Common Files\VST3\FLint.vst3` exists. FL Studio's Plugin Manager finds FLint after a rescan with no manual copy and no extra search path.
- [x] `C:\Program Files\FLint\` contains `flint-daemon.exe` and `flintd.exe`.
- [x] beta.1 leftovers are gone: `%LOCALAPPDATA%\Programs\FLint\` and `%LOCALAPPDATA%\Programs\Common\VST3\FLint.vst3`.
- [x] Settings, Apps shows **one** FLint entry (not two).
- [x] With "start at login" ticked: sign out and back in, then the daemon is running with no console window (Task Manager: `flintd.exe`). Settings, This Computer shows the toggle on.
- [x] Your existing session, bindings and display name survived the upgrade.
- [x] If you had copied the beta.1 VST3 into Common Files by hand, the installer replaced it (Settings, About shows `0.3.0-beta.2`).

### A2. Settings from the Setup screen (#2)

- [x] On the Setup screen (no session bound, for example a new project), a **Settings** button is visible in the header.
- [x] It opens Settings with: display name, This Computer (start at login, auto-prune, Open Log Folder) and About. Sync, Prune, ticket buttons, Hide IP and Rotate are **not** shown.
- [x] Saving a display name there works and shows on the presence pill after you create or join a session.
- [x] Clicking it again (Back) returns to the Setup screen.

### A3. Text rendering (#3, #4)

- [x] Unpushed changes banner: no `â€"` or `â€¢`; bullets render as a round dot.
- [x] Timeline cards: diff bullets and the separators in the card header (`kshri · 2 min ago` style) render correctly.
- [x] Toasts, the header status and the Compatibility tab show no garbled characters on Windows or macOS.

### A4. macOS zip and installer (#5, #6) *(verified with `v0.3.0-beta.3`)*

- [x] `FLint-0.3.0-beta.2-macos-universal.zip` has **one** daemon binary (`flint-daemon`, about 70 MB), no `flintd`.
- [ ] Run `Install FLint.command` from the **source code** zip (`FLint-0.3.0-beta.2/installer/macos/`): it stops with a clear message pointing to the release Assets zip, and changes nothing.
- [x] Run it from the release zip: installs cleanly; `~/Library/Application Support/dev.FLint.FLint/bin/flintd` from beta.1 is removed (only `flint-daemon` remains there).
- [x] The daemon runs after install and after the next login (LaunchAgent).
- [x] FL Studio for Mac finds both `FLint.vst3` and `FLint.component` (AU). Optional: `auval -v aufx Flnt Flnt` passes.

### A5. Live presence (#7)

- [x] With the Windows plugin window open, the friend joins on macOS: they appear **online with their display name** within a few seconds, without reopening the plugin window.
- [x] The friend changes their display name in Settings: the new name shows on Windows without reopening.
- [ ] The friend quits FL Studio and stops their daemon: their pill turns offline within about 30 to 40 s.

### A6. Pull guard (part of #8)

- [ ] Click **Pull** several times quickly on one card: one pull folder is created (no `-2`, `-3` ...).
- [ ] While a push, pull or sync runs, Push, Sync, Prune and the cards' Pull / Continue from here buttons are disabled, and re-enable when it finishes.
- [ ] A small, fast pull still shows its "pulled" toast with Open in FL Studio / Show in Folder.

---

## Part B: Steps beta.1 did not reach

### B1. Solo checks (Windows)

- [x] Settings, This Computer: start-at-login toggle, auto-prune keep count, Open Log Folder, and the About panel (licence text, source link, version).
- [x] Save-watcher: change BPM or a few notes, `Ctrl+S`, and the unpushed banner updates within about 1 s with the right diff lines.
- [x] Save twice with no edits: the banner does not report changes.

### B2. Compatibility tab

- [!] A third-party plugin the other person does not have shows with its exact Channel or Mixer insert and slot (for example `Mixer 3, Slot 2`). *(Logged as beta.3 #10: `abee` added ShaperBox which `kshri` lacks, FL Studio warned on reload, but `kshri`'s Compatibility tab only showed `abee: Compatible` and did not warn about `kshri` missing ShaperBox.)*
- [x] FL Studio stock plugins never show as missing.
- [ ] Note how macOS AU plugins appear in the report (for Checklist 1.3).

### B3. Audio previews and A/B

- [x] Windows: Play and seek on a pushed preview while FL Studio's transport is stopped.
- [x] macOS: Play and seek on the Windows-recorded preview (downloads on demand).
- [!] Two versions recorded at different levels: toggle `Match -14 dB` and switch between them. No clicks, playhead position kept, loudness matched. *(Logged as beta.3 #12 and #13: bottom audition bar was clipped while Detached; preview audio plays through Master channel and loudness difference was not heard.)*
- [x] Re-record a preview several times before pushing: only the last take is pushed.

### B4. macOS to Windows sync, delta transfer, branching

- [!] macOS: small edit (1 or 2 notes), `Cmd+S`, banner shows the diff, Push. *(Logged as beta.3 #4: macOS `Cmd+S` did not show the unpushed banner.)*
- [x] Windows receives it quickly; the push summary's `reused` count shows unchanged samples were not sent again. *(Pull toast also confirmed `6 sample(s) already on this computer`.)*
- [x] Windows: Pull, Open in FL Studio, and no missing-sample dialogs. (Pull still creates a new folder in beta.2; the in-place Pull comes in beta.3.)
- [!] Both push from the same parent: the branch graph shows two branches, the divergence banner appears, and Continue from here / Set as Base work. *(Branch graph renders, but beta.3 #5 logged: peer timelines diverged with `#01M9192Z` missing on Windows.)*

### B5. Resilience and multi-instance

- [ ] Save, quit FL Studio, reopen the `.flp`: FLint reconnects to its session automatically.
- [ ] Kill the daemon (`flintd.exe` / `flint-daemon`) while FL Studio plays: no audio stutter or crash, the header shows reconnecting, and it recovers when the daemon restarts (reopen the plugin or wait).
- [ ] A second FLint instance on another mixer insert works, and closing FL Studio does not crash.
- [ ] Kill the daemon during a pull: the plugin does not stay stuck on "busy" after it reconnects.

### B6. Uninstall

- [ ] Windows: uninstall from Settings, Apps (admin prompt). Program Files copies and the login item are gone; `%LOCALAPPDATA%\FLint\` (sessions, keys, logs) is kept.
- [ ] macOS: `Uninstall FLint.command` removes the plugins, the daemon and the LaunchAgent, and keeps `~/Library/Application Support/dev.FLint.FLint/`.

### Bonus

- [ ] Save 1 or 2 small `.flp` files on macOS (with at least one AU and one VST3 plugin) for the parser fixtures (Checklist 1.3 / 1.4).

---

## Backlog: new bugs found in beta.2

| ID | Found in | Type | Summary | Planned Fix / Action |
|---|---|---|---|---|
| | | | | |

Done in `v0.3.0-beta.3` (see [../v0.3.0-beta.3/TESTING_LOG.md](../v0.3.0-beta.3/TESTING_LOG.md)): the Git-style Pull redesign (beta.1 #8: pull in place, same FL Studio window, auto-binding), duplicated or Saved As projects sharing one binding, the save watcher not retrying a missing bound folder, the plugin's single HTTP thread, and display-name spoofing between peers.
