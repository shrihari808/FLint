# FLint v0.3.0-beta.4 Testing Log

- **Release under test:** `v0.3.0-beta.4`
- **Test setup:** Windows (x64) + macOS (friend).
- **Status legend:** `[x]` Passed | `[!]` Tested with bug/issue logged | `[ ]` Not tested yet | `[-]` Not applicable
- **Write down the time (IST) of every failure.** The daemon log names times in UTC (IST minus 5:30), and a log file covers one UTC day: an evening session in India spans two files. Send both.

beta.4 fixes the beta.3 backlog (#1 to #13, see [../v0.3.0-beta.3/TESTING_LOG.md](../v0.3.0-beta.3/TESTING_LOG.md)) and adds a warning when you save a copy of the project FLint is not following. This run is a full pass: Part 0 sets up a clean start, Part A retests every beta.3 bug, Part B tests every feature again (including the steps beta.3 never reached), Part C finishes what is still open from beta.2. Log new bugs in the backlog at the end, with the step they came from.

Names used below: **A** pushes, **B** pulls. Swap roles for the other direction; each step says when both directions matter.

---

## Part 0: Clean start (both computers)

The beta.3 session was hard to read because the Mac had two copies of the project and two FL Studio versions. Start this run without either.

- [x] Both use the **same FL Studio version** (Help, About). If the Mac has FL Studio 2024 and 2026, decide which one you test with and use **Open with** that one every time; better, make it the default app for `.flp` files (Finder: Get Info on a `.flp`, Open with, Change All).
- [x] Install beta.4 over beta.3 on both (Windows asks for admin; macOS: right-click `Install FLint.command`, Open).
- [x] FLint, Settings, About shows `0.3.0-beta.4` on both. The daemon runs (Task Manager `flintd.exe` / Activity Monitor `flint-daemon`).
- [x] Start a **new session** for this run (do not reuse "techno some"): A creates it from a fresh copy of a project, in a folder of its own, and pushes once.
- [x] B keeps **one** copy of the project only. Old pulled folders (for example `Documents/FLint/techno some/`) are moved out of the way so they cannot be opened by mistake.
- [x] Hover any FLint button (Push, Pull, Backups..., Rec Preview): a tooltip appears. *(beta.3 #1 - passed on Windows)*

---

## Part A: Retest the beta.3 backlog

### A1. Saves are detected on both computers (#4, #2)

- [x] **macOS**, the joined computer: edit a note, `Cmd+S`. Within about a second the orange unpushed banner shows the change. Repeat 5 times over the session, including after a Pull and after Reload now. *(5/5 passed)*
- [x] **Windows**: same.
- [x] Settings, Open Log Folder: the daemon log has one `saved: <path> (binding ...): N unpushed change(s)` line per save. If a save shows no banner, check whether its line is there and note it. *(Verified in flint-daemon.2026-12-07.log)*
- [x] Edit **only** an automation clip's points (drag a point), save: the banner shows `Automation clip '<name>': points edited`. *(#2 - passed: #01M98R8M showed `Automation clip 'Fruity Parametric EQ 2 - Master - Band 3 freq': points edited`)*
- [ ] If the automation edit is not reported: keep a copy of the `.flp` from before the edit, save after it, and run `flint-daemon events before.flp after.flp` (Windows: `"C:\Program Files\FLint\flint-daemon.exe" events ...`; macOS: `~/Library/Application\ Support/dev.FLint.FLint/bin/flint-daemon events ...`). Paste the output in the backlog.

### A2. Saving a copy FLint is not following (new, from #4)

- [!] Make a second copy of the bound project in **another folder that a binding watches** (for example: pull a version with Open a copy, open that copy, then open the original again and use Browse to bind the original). Open the copy in FL Studio, edit, save. A cyan banner names both folders: "You saved ... in '<folder>', but FLint is linked to ... in '<other folder>' ...", with **Use this file** and **Keep '<other folder>'**. *(Tested via Open a copy -> Open in FL Studio -> edit + Ctrl+S: no "not following" banner appeared because Open a copy did not create a binding/watch on the copy folder, and FLint inside the opened copy still showed the original folder's BASE + "Pull latest" prompt - logged as #11)*
- [x] **Use this file**: the project row shows the copy's path; the next save shows unpushed changes; Push uploads the copy. *(Verified on Save As in same folder: clicking Use this file / Use the copy switched path to `testbeta4_copy.flp` and showed the orange unpushed banner)*
- [ ] Repeat with **Keep**: the banner goes away and does not come back for that copy.
- [x] Save As into the **same** folder still shows the old wording ("This project was saved as ...").

### A3. Saving the old project over a pull (#8)

- [x] B pulls a version and, **without** Reload now, saves in FL Studio. A red banner says FL Studio saved the old project over the pulled version, with **Restore #...** and **Keep mine**.
- [x] B pulls **twice** without reloading (two different versions), then saves: the red banner still appears and names the second version.
- [!] **Restore** puts the pulled version back (then Reload now). **Keep mine** removes the banner and the unpushed banner compares with the version from before the first pull. *(Restore verified on macOS; on Windows pressing Ctrl+S without reloading showed only orange banner, no red banner - logged as #8)*
- [x] Close and reopen the FLint window while the red banner is up: it is still there.
- [x] Repeat once on macOS.

### A4. Diffs without FLint noise, with mixer changes (#7, #11)

- [x] Open, move and close the FLint window, save: **no** `Mixer Master: FLint settings changed` line, on unpushed changes or on pushed cards. *(Verified on Windows; only cross-OS FL build diff 24.2.2.4259 -> 24.2.2.4597 appeared)*
- [x] Move the **Master** mixer fader, save: `Mixer Master: volume changed`. Pan an insert: `Mixer <name>: pan changed`. Change an insert's EQ or turn an effect slot off: `Mixer <name>: EQ, effect on/off or mix changed`. *(Verified: pushed card #01M98R27 showed Master volume and Master pan plus `(+2 more)`. Note: UnpushedBanner silently caps at 3 lines without `(+N more)` - logged as #2; expandable Show more/less and future Diffs tab logged as #3)*
- [ ] Moving the toolbar's main volume knob is **not** expected to show (not covered yet).
- [ ] If a mixer change is not reported, use `flint-daemon events` as in A1 and paste the output.

### A5. Timelines and presence stay in step (#5, #6)

- [x] Both computers: the Timeline shows the **same versions** and the same branch graph after every push in this run. Compare the newest 5 card ids (`#01M...`) on both screens at the end of each Part. *(Verified identical two-branch graph and newest 5 card ids on both screens)*
- [x] Both computers show **both** presence pills, the other one `Online`, without reopening the plugin. Check right after B joins, and again after each restart in Part B.
- [x] Disconnect one computer's network for about a minute while the other pushes, reconnect: within about 2 minutes the version arrives without restarting anything. *(Arrived instantly on reconnect)*
- [x] Quit FL Studio and the daemon on one computer, push from the other, start them again: the version arrives within about 2 minutes.

### A6. Compatibility (#10)

- [x] The Compatibility tab lists **your own computer first**, `<name> (You)`, then the collaborator.
- [x] A adds a third-party plugin B does not have, saves, pushes. On B: the card for B (You) says what is missing and where (`Mixer <insert>, Slot <n>` or `Channel <n> ('<name>')`). On A: the card for B shows the same.
- [x] On macOS, note how an Audio Unit plugin is named in the report (Checklist 1.3). *(ShaperBox 3 added as AU on macOS: diff showed `Mixer Master: +ShaperBox 3`, Compatibility showed `ShaperBox 3 (AU)` missing on Windows)*

### A7. Reload opens FLint as you left it (#9)

- [!] A (on the other computer) moves, detaches or minimizes FLint's window, saves, pushes. B pulls and clicks **Reload now**: B's FLint window opens where B had it (not minimized, not moved to A's position). *(Windows reload kept position on #01M98SFT; however on macOS moving+minimizing glitched FLint's view offset from its wrapper frame - logged as #4; and pulling #01M98RQW when A had minimized FLint + added ShaperBox 3 caused Master Slot 1 FLint to disappear on Windows - logged as #5)*
- [x] Both directions (Windows to macOS and macOS to Windows).
- [x] macOS: note whether Reload now opens the project in the **same** FL Studio window, and that it opens in the FL Studio you are using (not the other installed version). *(Passed: opened in the same FL Studio window and version; FLint window stayed where the user left it)*

### A8. Questions inside FLint (#3)

- [x] The unpushed-changes question on Pull, "FLint is not saved in this project" on Push, "Restore this backup?" and Rotate's question all appear **inside** the FLint window, in FLint's colours, not as a separate window. *(All four verified inside FLint)*
- [x] Escape cancels. The first button is the highlighted one.
- [x] Close the FLint window while a question is open, reopen: nothing is stuck, the question is gone.

### A9. Window size and the audition bar (#12)

- [x] With FL Studio's plugin menu **Detached** on, open FLint on a laptop screen: the whole window is visible, nothing cut off at the bottom. *(Passed on Windows; note macOS FL Studio plugin menu did not show a Detached option)*
- [x] Play a preview: the audition bar (Same loudness, Play, Stop) appears under the capture row, visible without resizing.

### A10. Previews (#13)

- [x] Start FL Studio's playback, then Play a preview: the project fades out and only the preview is heard; Stop: the project fades back in. No clicks.
- [x] Two versions recorded at different levels, **Same loudness** on: they play at about the same level and the label shows "level matched +/-x dB". Off: the louder one is louder.
- [x] Hover Play: the tooltip explains that effects after FLint and the Master fader still apply. Put FLint in the last Master slot and confirm a Master effect after it no longer colours the preview (the fader still does). *(Note: re-recording a preview before pushing did not update the audition bar's loaded Local Capture, though Push uploaded the new recording - logged as #9)*

---

## Part B: Full feature pass

### B1. Version cards and Pull

- [x] Each card has **Pull** and a small underlined **Open a copy**. Hovering shows what each does.
- [x] While a pull or push runs, Pull and Open a copy are disabled on every card; they come back after it finishes.
- [x] A pushes; B gets **New version from A (#...)** with **Pull latest** and **Not now**. Nothing downloads before B clicks.
- [x] **Not now** hides the banner until a newer version arrives.
- [x] B (no unpushed changes) clicks Pull latest: no question, toast says the project now has that version, a backup appears in `.flint/backups/`, no new folder under `Documents/FLint/`.
- [x] Green banner with **Reload now** / **Dismiss**. Reload now: same FL Studio window; if FL Studio asks to save, No. A's change is there, samples load, FLint reconnects by itself. Banner gone, unpushed banner empty.

### B2. Pull with unpushed changes

- [x] B edits and saves (unpushed banner shows it), A pushes, B clicks Pull: the question lists B's changes with **Push mine first**, **Pull anyway**, **Cancel**.
- [x] Cancel does nothing. Push mine first pushes B's change (a branch appears), then pulls A's version. Pull anyway replaces the file and keeps a backup of B's.
- [x] With a **read-only** ticket (Settings, Copy Read-Only Ticket; join with it on a third project or after Switch): the question has no Push mine first. *(Passed: no Push mine first button. Note: no orange unpushed banner appeared after Cmd+S on the read-only session, though clicking Pull detected the unpushed changes and showed the modal - logged as #13)*

### B3. Backups

- [x] **Backups...** lists one entry per pull or restore, newest first, with date and "before pulling #...". Restoring one asks first, restores, shows the reload banner; the restore made its own backup, so it can be undone.
- [ ] After more than 20 pulls, only the newest 20 backups are kept for that project.

### B4. Join without automatic download

- [x] B, on a new empty project, adds FLint and joins with A's ticket (optionally picking a folder). Nothing downloads by itself; a banner says how many versions there are and offers **Pull latest**.
- [x] Pull latest downloads into the folder (or `Documents/FLint/<session>`); **Open in FL Studio** opens it in the FL Studio you are using, and FLint in it is already linked.
- [ ] **Not now** on that banner hides it until a newer version arrives.

### B5. Versions saved without FLint

- [x] A creates a session from a project **not saved since adding FLint**, clicks Push: warning (inside FLint) with **Push anyway** / **Cancel**.
- [x] Push anyway: the card says "Saved without FLint".
- [ ] B pulls it and reloads: no FLint in it. Adding FLint shows Setup with **Choose project...**; picking the pulled project links it, and the reload banner does not come back.
- [x] A saves and pushes again: no warning, no "Saved without FLint" line.

### B6. Open a copy

- [x] **Open a copy** downloads into a new folder under `Documents/FLint/<session>/`, shows **Open in FL Studio** and **Show in Folder**, and does not change the bound project or its unpushed changes. *(Works as designed, though opening the copy in FL Studio is confusing because FLint inside it still displays the bound project's older BASE and "Pull latest" prompt and does not warn when saving edits in the copy - logged as #11)*

### B7. Save As

- [x] Save As into the **same folder** with a new name: banner "This project was saved as ..." with **Use the copy** and **Keep ...**. Use the copy: project row shows the new file; Push uses it. *(Verified: switched to `testbeta4_copy.flp` and showed unpushed changes)*
- [ ] Save As into a **folder no binding watches**: not detected (known limitation). Note what happens on the next Push (it uploads the bound file).

### B8. Project folder that appears later

- [ ] Bind a project on a USB stick or network drive (or `subst X: C:\some\folder` on Windows), close FL Studio, unplug it (or `subst X: /D`), start FL Studio, plug it back (or `subst` again). Within about 30 seconds, saving shows unpushed changes again.

### B9. Collaborator names

- [!] Both display names show on the presence pills and on cards. Change one name in Settings: it updates on the other computer without reopening. *(Both names show, but renaming in Settings did not update live on the other peer without closing and reopening FLint - logged as #10)*

### B10. Responsiveness

- [x] While a preview downloads (Play on a card never played), Push, Pull and the unpushed banner still respond.

### B11. Branching

- [x] Both push from the same version: the graph shows two branches on **both** computers, identical. **Set as Base** on a card makes the next push use it as parent; Clear base removes it. *(Clear base renders as a `Base: #01M98T x` pill button next to Push and removes it on click)*

---

## Part C: Still open from beta.2

### C1. Presence going offline

- [!] The friend quits FL Studio and stops the daemon: their pill turns offline within about 30 to 40 s. *(Turned Offline after ~40s, briefly flickered back to Online for ~2s while peer was still fully closed, then returned to Offline - logged as #12)*

### C2. Resilience and multiple instances

- [x] Save, quit FL Studio, reopen the `.flp`: FLint reconnects to its session by itself. *(Verified on macOS)*
- [x] Kill the daemon while FL Studio plays: no stutter or crash, the header shows reconnecting, and it recovers when the daemon starts again. *(Verified on Windows)*
- [ ] Kill the daemon during a pull: the plugin is not stuck on "busy" after it reconnects.
- [x] A second FLint on another mixer insert works; closing FL Studio does not crash. *(Verified on Windows)*

### C3. Installers

- [ ] macOS: run `Install FLint.command` from the **Source code** zip of the release: it stops with a message pointing to the Assets zip and changes nothing.
- [ ] At the very end only: Windows uninstall (Settings, Apps) removes Program Files copies and the login item, keeps `%LOCALAPPDATA%\FLint\`. macOS `Uninstall FLint.command` removes plugins, daemon and LaunchAgent, keeps `~/Library/Application Support/dev.FLint.FLint/`. Reinstall afterwards if you continue testing.

### C4. Parser fixtures

- [x] Save 1 or 2 small `.flp` files on macOS with at least one Audio Unit and one VST3 plugin, and send them (Checklist 1.3 / 1.4). Also useful: a before/after pair for an automation clip edit and for a Master fader move (checks A1 and A4 against real files). *(Collected `test-C-flint.flp` from macOS FL Studio 24.2.2.4259 with Vital + AU/VST3 wrapper plugins, plus before/after backups from `testbeta4/.flint/backups/`)*

---

## What to send at the end

- Daemon logs from **both** computers for every UTC day the session touched (Settings, Open Log Folder).
- From each computer's daemon data folder: `bindings.json` and `plugin_bindings.json` (Windows `%LOCALAPPDATA%\FLint\`, macOS `~/Library/Application Support/dev.FLint.FLint/`).
- Screenshots of anything that looks wrong, with the time.

---

## Backlog: new bugs found in beta.4

| ID | Found in | Type | Summary | Planned Fix / Action |
|---|---|---|---|---|
| **#1** | Part 0 (Windows, ~22:30 IST) | Bug (UI / Audition) | Clicking `X` to discard a recorded local preview removes the preview chip next to `Rec Preview`, but the bottom audition bar (`Local Capture 0:00 / 0:15 (level matched +2.3 dB) Same loudness Play Stop`) remains visible and loaded. | Clear/unload `AuditionPlayer` (when currently loaded with the local capture) and hide the audition bar when the user clicks `X` to discard a recorded preview. |
| **#2** | A4 (Windows, ~22:41 IST) | Bug (UI / UX) | `UnpushedBanner::paint()` in `PluginEditor.cpp` silently caps displayed diff bullets at 3 (`juce::jmin(3, lines.size())`) with no `(+N more)` line, making it look like the 4th+ changes (e.g. Master pan / EQ / mixer edits) were not detected even though the daemon logged `6 unpushed change(s)`. | Add a `(+N more)` summary line (matching the Pull unpushed-changes modal) or show more lines in `UnpushedBanner` and update its height calculation accordingly. |
| **#3** | A4 (Windows, ~22:51 IST) | Enhancement (UI / Scope) | On timeline cards (`(+2 more)`) and the unpushed banner, extra diff lines cannot be expanded inline. | Make `(+N more)` expandable/collapsible ("Show more" / "Show less") on cards and the unpushed banner; future scope: add a dedicated "Diffs" tab listing all changes for a selected version or working copy. |
| **#4** | A7 (macOS, ~23:00 IST) | Bug (UI / macOS Wrapper) | After moving and minimizing FLint on macOS, FLint's UI detached/rendered offset from its empty grey FL Studio wrapper frame. Closing and reopening FLint fixed it. | Investigate JUCE/FL Studio macOS NSView resize/minimize handling when the wrapper window is moved and minimized. |
| **#5** | A6 / A7 (Windows, ~23:09 IST) | Bug (Pull / FLP Wrapper) | After pulling `#01M98RQW` (where macOS added `ShaperBox 3` AU in Master Slot 2 and minimized FLint in Master Slot 1), FL Studio showed the expected missing-plugin error for `ShaperBox 3` in Slot 2, and Master Slot 1 became empty (FLint failed to load / vanished) even though backup `1796665243242.flp` still contained FLint `ev 213` (`len=617`, `160x25` minimized) in Slot 1 (`ev 98 = 0`). | Inspect `550a822` wrapper-preservation during Pull (why `1796665243242.flp` still had the `160x25` macOS payload instead of preserving Windows' `540x680` payload, and why FL Studio dropped Slot 1 when Slot 2 failed to load an AU). **Cause: not found yet (needs the files).** The pull is not the likely culprit: the Mac's FLint was not loaded as an Audio Unit (the Compatibility tab would have listed `FLint (AU)` as missing on Windows, and it listed only ShaperBox), and the window settings are kept from the project being replaced, so the 160x25 in `1796665243242.flp` means Windows' own file already had the Mac's minimized window from an earlier pull that was never saved over (FL Studio only writes the window back on a save). That leaves FL Studio dropping Slot 1 when the AU in Slot 2 fails to load. **beta.5:** each pull now logs whose FLint window it kept and from which file (`pull <id>: kept this computer's window for N FLint(s) from <file>`), and `flint-daemon slots <file.flp>` lists every plugin with its slot, window size and flags (visible, detached, minimized) and FLint's binding. **To do:** run `slots` on the backup named "before pulling #01M98SFT" (that is the file the #01M98RQW pull wrote, unless it was saved in between) and on `1796665243242.flp`; and, without FLint pulling anything, copy a Mac `.flp` with FLint in Master Slot 1 and an AU in Slot 2 to Windows by hand and open it. If Slot 1 vanishes there too, FL Studio is doing it. |
| **#6** | A6 / Backups (Windows, ~23:10 IST) | UX / Observation | Manually opening a `.flp` from `.flint/backups/` directly in FL Studio opens the older file, but FLint still displays the working copy's `BASE` commit (e.g. the ShaperBox commit) because the binding points to `testbeta4.flp` and `.flint/<session>.json`. | Document clearly to use the **Backups...** button (which restores into the working copy and updates state), and consider showing a warning if FL Studio opens a file inside `.flint/backups/`. |
| **#7** | General (Windows, ~23:13 IST) | Enhancement (Window / Multi-monitor) | User wants FLint to work cleanly with FL Studio's **Detached** mode so FLint can be dragged onto a second monitor. | Ensure FLint behaves cleanly when FL Studio's wrapper **Detached** option is enabled (and check A9 sizing/clipping across monitors). Note: macOS FL Studio wrapper did not expose Detached in the plugin menu. |
| **#8** | A3 (Windows, ~23:25 IST) | Bug (Pull overwrite guard) | On Windows, after pulling `#01M98SFT` and pressing `Ctrl+S` without reloading, only the orange unpushed banner appeared (no red `PullOverwritten` banner). Root cause in `flint-sync/src/session.rs` (`check_pending_reload`): it requires `same_music(&old, &saved) && !same_music(&old, &new_version)`. If the user edits anything before pressing `Ctrl+S` (so `same_music(&old, &saved)` is false), OR if the pulled version happens to match `old` musically (e.g. `#01M98SFT` removed ShaperBox back to `#01M98R8M`), `PullOverwritten` never fires. | Fire `PullOverwritten` whenever `pending_reload` is active and FL Studio saves a file that does not match `new_version` (even if the user made further edits to their old open project before saving), or track reload state via FLint's `project_opened` / wrapper marker rather than requiring exact `same_music(&old, &saved)`. **Cause:** confirmed in code: an edit before `Ctrl+S` made the save match neither version, so nothing was reported. (When the pulled version has the same music as the open one, saving over it loses nothing, so that case stays silent on purpose.) **Fixed (beta.5):** when the pulled version has this binding's FLint in it, FL Studio reopening it is reported by that FLint (`project_opened`), which clears the wait. So any save that does not match the pulled version while it is still waiting comes from the old project, edited or not, and shows the red banner. A pulled version saved without FLint keeps the old exact check (nothing reports its reopen). Test: `edited_old_project_saved_over_a_pull_is_reported` (fails on beta.4). |
| **#9** | A10 (Windows, ~23:34 IST) | Bug (UI / Audition) | Re-recording a local preview (e.g. after adding a low-pass filter on Parametric EQ 2) before pushing did not refresh the already-loaded `Local Capture` in `AuditionPlayer` / audition bar, so playing it still played the earlier take. After pushing, the pushed version's preview had the new recording as expected. (Same root cause family as #1.) | Reload or clear `AuditionPlayer` whenever a new local preview capture completes (or starts) so auditioning `Local Capture` always plays the latest take. |
| **#10** | B9 (Windows + macOS, Dec 09 ~19:20 IST) | Bug (Presence / Live Sync) | Collaborator changed their display name in Settings, and the new name did not update live on the other computer's presence pill until closing and reopening FLint. | Verify `peers/<id>/env` update broadcasts `PeerPresence` / `SessionUpdated` over WebSocket and that `PluginEditor` updates presence pills live on arrival. |
| **#11** | A2 / B6 (Windows, Dec 09 ~19:22 IST) | Bug / UX (Open a copy & Watcher) | After clicking **Open a copy** on latest `#01M9DGWX` and opening it in FL Studio, FLint inside the copy still displays the original bound project's path, older `BASE` (`#01M98TWN`), and the "Pull latest #01M9DGWX?" prompt (because the copy carries the same `binding_id`). Saving edits (`Ctrl+S`) in the copy then shows neither an unpushed banner nor the cyan "linked to another folder" warning because no binding watches the `Documents/FLint/<session>/<ulid>/` copy folder. | Either watch `Open a copy` output folders temporarily so saving triggers the cyan "linked to another folder" banner, or clearly indicate when the opened copy is an unbound preview copy (or strip/mark its `binding_id`). |
| **#12** | C1 (Windows + macOS, Dec 09 ~19:50 IST) | Bug (Presence / Minor) | After macOS peer quit FL Studio and stopped `flint-daemon`, Windows showed them `Offline` after ~40s, then briefly flickered back to `Online` for ~2s (while macOS was still completely closed), then settled back to `Offline`. | Check periodic sync / `is_peer_connected` / presence debounce so a failed reconnect probe or stale address state does not briefly flip an offline peer back to `Online`. |
| **#13** | B2 (macOS, Dec 09 ~20:05 IST) | Observation / UX (Read-only) | On a read-only ticket session on macOS, editing and pressing `Cmd+S` did not show the orange unpushed-changes banner, though clicking **Pull** did detect the unpushed changes and showed the modal without `Push mine first`. | Check whether `Cmd+S` missed emitting the banner (check macOS `~/Library/Logs/FLint/` logs) or if read-only sessions intentionally omit the "ready to Push" banner; if shown in read-only mode, reword header so it does not say "ready to Push". |
