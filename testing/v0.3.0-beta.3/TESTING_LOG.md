# FLint v0.3.0-beta.3 Testing Log

- **Release under test:** `v0.3.0-beta.3` (published 2026-12-04; tested 2026-12-04 to 2026-12-05). Fixes are in beta.4, retest with [../v0.3.0-beta.4/TESTING_LOG.md](../v0.3.0-beta.4/TESTING_LOG.md)
- **Test setup:** Windows (x64) + macOS (friend). FL Studio was **not** the same version: the cards show Windows on 24.2.2.4597 and macOS on 24.2.2.4259, and one macOS push came from FL Studio 2026 (26.2.0.5708), which macOS opens `.flp` files with by default.
- **Status legend:** `[x]` Passed | `[!]` Tested with bug/issue logged | `[ ]` Not tested yet
- **Before you start:** install beta.3 over beta.2 on both computers (Windows: the installer asks for admin). Keep a copy of any project you care about. If something fails, open the log folder (plugin: Settings, Open Log Folder) and note the time.

beta.3 replaces "a new folder per pull" with a Git-style working copy (beta.1 backlog #8, see [../v0.3.0-beta.1/TESTING_LOG.md](../v0.3.0-beta.1/TESTING_LOG.md)): **the project you bound is the working copy, and Pull updates it in place**, after a backup. Part A covers that. Part B covers the other beta.3 changes. Whatever is still open in [../v0.3.0-beta.2/TESTING_LOG.md](../v0.3.0-beta.2/TESTING_LOG.md) can be done in the same session. Log new bugs in the backlog table at the end.

Names used below: **A** is the person who pushes, **B** is the person who pulls. Swap roles for the macOS to Windows direction.

---

## Part A: Working copy and Pull

### A1. Version cards

- [x] Each card has a **Pull** button and, on the right, a small underlined **Open a copy** link. There is no "Continue from here" any more.
- [!] Hovering shows what each does: Pull updates your project (backed up first); Open a copy downloads into a separate folder and leaves your project alone. *(Logged as #1: hovering does nothing on Windows.)*
- [ ] While a pull or push runs, Pull and Open a copy are disabled on every card.

### A2. Pull updates the open project

- [x] A pushes a change (for example a new pattern or a BPM change). On B's computer a **New version from A (#...)** banner appears with **Pull latest** and **Not now**. Nothing downloads before B clicks.
- [x] B (no unpushed changes) clicks **Pull latest** (or Pull on the card). No dialog. The toast says the project now has that version.
- [x] No new folder appears under `Documents/FLint/`. B's project folder has a new `.flint/backups/<number>.flp` and `.json`.
- [x] A green banner says the project file was updated, with **Reload now** and **Dismiss**.
- [x] **Reload now** opens the project in the same FL Studio window. If FL Studio asks to save, choose **No**. A's change is there, samples load without a "missing samples" dialog, and FLint reconnects to the session by itself (no ticket, no path to pick).
- [x] After the reload the banner is gone, and the unpushed changes banner is empty.
- [ ] macOS: note what **Reload now** does (same window or a new one).

### A3. Pull with unpushed changes

- [!] B makes a change and saves (the unpushed changes banner shows it). A pushes another version. B clicks Pull. *(Logged as #2 and #4: first save after editing an automation clip on Windows did not trigger the banner until a second edit/save; macOS `Cmd+S` also failed to show the unpushed banner.)*
- [!] A dialog lists B's unpushed changes with **Push mine first**, **Pull anyway** and **Cancel**. *(Functional, logged as #3: uses default JUCE AlertWindow with mismatched theme and spawns as a separate window outside FL Studio.)*
- [x] **Cancel** does nothing.
- [x] **Push mine first** pushes B's change (a branch appears in the timeline), then pulls A's version. B's change is still in the history.
- [x] Repeat, then **Pull anyway**: A's version replaces the file, and a backup of B's file is in `.flint/backups/`.
- [ ] With a read-only ticket, the dialog has no Push mine first.

### A4. Saving the old project after a pull

- [!] B pulls, but instead of reloading, saves in FL Studio (Ctrl+S / Cmd+S) with the old project still open. *(Logged as #8: no red banner appears; the green reload banner stays up and the orange unpushed changes banner appears instead.)*
- [!] A red banner says FL Studio saved the old project over the pulled version, with **Restore #...** and **Keep mine**. *(Failed: see #8.)*
- [ ] **Restore** puts the pulled version back (then reload as in A2).
- [ ] Repeat, then **Keep mine**: the banner goes away and the unpushed changes banner shows B's changes compared with the version before the pull.
- [ ] Close and reopen the FLint window while the red banner is up: it is still there.

### A5. Backups

- [x] **Backups...** (next to Browse in the project row) lists one entry per pull or restore, newest first, with the date and "before pulling #...".
- [x] Choosing one asks for confirmation, then restores it and shows the reload banner. After the reload the project is the older file.
- [x] The restore itself made a backup, so restoring the newest entry undoes it.
- [ ] After more than 20 pulls, only the newest 20 backups are kept for that project.

### A6. Join without automatic download

- [x] B, on a new empty project, adds FLint and joins with A's ticket (optionally picking a folder). Nothing is downloaded into a project by itself.
- [x] A banner says how many versions the session has and offers **Pull latest** into the folder (or `Documents/FLint/<session name>`).
- [x] **Pull latest** downloads the project there. The banner says to open it, with **Open in FL Studio**.
- [x] Opening it (choose whether to save the empty project) loads A's project, and FLint in it is already linked to the session.
- [ ] **Not now** hides the banner until a newer version arrives.

### A7. Versions saved without FLint

- [ ] A creates a session from a project that was **not saved since adding FLint**, then clicks Push. A warning says FLint is not saved in the project, with **Push anyway** and **Cancel**.
- [ ] After Push anyway, that version's card says "Saved without FLint".
- [ ] B pulls it and reloads: the project opens without FLint. Adding FLint shows the Setup screen with a banner offering **Choose project...**; picking the pulled project links it, and the reload banner does not come back.
- [ ] A saves (Ctrl+S) and pushes again: no warning, and the new card has no "Saved without FLint" line.

### A8. Open a copy

- [ ] **Open a copy** downloads into a new folder under `Documents/FLint/<session>/`, shows **Open in FL Studio** and **Show in Folder**, and does not change the bound project or its unpushed changes.

---

## Part B: Other beta.3 changes

### B1. Save As copies

- [ ] In a bound project, File, Save As into the **same folder** with a new name. A banner says the project was saved as the new name, with **Use the copy** and **Keep ...**.
- [ ] **Use the copy**: the project row shows the new file; Push uses it.
- [ ] Save As into a **different folder** is not detected (known limitation). Note what happens when you push afterwards.

### B2. Project folder that appears later

- [ ] Bind a project on a USB stick or network drive, close FL Studio, unplug it, start FL Studio, then plug it back in. Within about 30 seconds, saving shows unpushed changes again.

### B3. Collaborator names

- [x] Both display names show correctly on the presence pills and on cards after the upgrade.
- [ ] A collaborator still on beta.2 shows with a short id after the name (for example `Sam (1a2b3c4d)`) until they upgrade.

### B4. Responsiveness

- [x] While a preview is downloading from a collaborator (Play on a card that has never been played), Push, Pull and the unpushed changes banner still respond.

---

## Backlog: new bugs found in beta.3

| ID | Found in | Type | Summary | Planned Fix / Action |
|---|---|---|---|---|
| **#1** | A1 (Windows) | Bug (UI) | Hovering **Pull** and **Open a copy** on version cards shows no tooltip. | Verify `juce::TooltipWindow` is instantiated in `PluginEditor` and tooltips are wired on card buttons. **Cause:** the editor had no `TooltipWindow`, so no tooltip anywhere showed. **Fixed (beta.4):** added one to `PluginEditor`. |
| **#2** | A3 (Windows) | Bug (Watcher / Diff) | Editing an automation clip graph and pressing `Ctrl+S` did not show the unpushed changes banner; editing a piano roll note and saving afterwards then showed *both* the arrangement/automation clip change and the note change. | Investigate why the first save was missed or suppressed by the save watcher or diff check. **Likely cause:** automation clip points (FLP event 234) were not read, so the edit alone was no change; the later save showed the note edit plus a playlist change. **beta.4:** automation clip edits show as "Automation clip '...': points edited", and the watcher fixes in #4 apply. Not checked against a real file yet: if it still misses, save before and after an edit and run `flint-daemon events old.flp new.flp`. |
| **#3** | A3 (Windows) | UX / UI | Confirmation dialog ("You have changes that are not pushed") uses default JUCE AlertWindow styling (inconsistent with FLint theme) and spawns as a separate window outside FL Studio. | Replace `AlertWindow` popups with an in-plugin themed modal overlay inside `PluginEditor`. **Fixed (beta.4):** questions (unpushed changes, push without FLint, restore, rotate) are drawn inside FLint's window in its colours; Escape cancels. |
| **#4** | A3 (macOS) | Bug (Blocker / Watcher) | **Crucial:** On macOS (joined peer), saving with `Cmd+S` never shows the unpushed changes orange banner on its own. The unpushed changes only surface when the user triggers a Pull (e.g. pulling latest or pushing a blank commit and pulling it), which then shows the exact unpushed edits. Unclear yet whether this is macOS-specific (FSEvents / watcher) or specific to a joined/auto-bound session after Join + Pull. | Check whether the save watcher is registered/restarted for auto-bound pulled paths after Join/Pull and check macOS `notify` / FSEvents watcher behavior in daemon logs. **Not confirmed yet.** In this session the macOS save was first checked after Join, Pull latest, Open, an in-place Pull and Reload now, and never worked. Suspects: (a) the daemon handled every save in one background task, and a panic there stopped save detection until a restart with nothing in the log; (b) two FL Studio versions on the Mac: Open in FL Studio and Reload now opened the macOS default (FL Studio 2026), not the FL Studio in use. **beta.4:** a failed save no longer stops detection, panics and every detected save are written to the daemon log, a folder-level macOS event counts as a save, and on macOS Reload now / Open in FL Studio open the FL Studio that runs FLint. **Likely cause (from the Mac's bindings.json, 2026-12-05):** the Mac had two copies of the project, `Documents/FLint/techno some/` (pulled by Join) and `Image-Line/FL Studio/Projects/flint_test/` (his own folder), and 7 bindings across them. The FLint he looked at followed the pulled copy while he saved his own: no banner, and Push uploaded the untouched copy (the blank commits). **beta.4:** saving a project whose FLint is linked to another copy shows a banner naming both folders, with **Use this file** and **Keep**. Retest from one copy only, and send both daemon logs if it still fails. |
| **#5** | A3 / B4 (Windows + macOS) | Bug (Sync / Timeline) | Timeline state diverged between peers while both showed Connected: macOS shows commit `#01M9192Z` (18m ago) which is missing on Windows; `#01M919YP` also renders without a `BRANCH` badge and with a disconnected graph node on Windows vs connected with `BRANCH` on macOS. | Investigate iroh-docs entry sync reconciliation and `TimelineView` graph/branch-head calculation when a parent or sibling snapshot is missing. **Likely cause (logs):** at 01:09 IST Windows rejected the Mac's connections ("authentication failed") just before #01M9192Z. iroh-docs announces a record once and fetches its content once, so a version announced during a failed connection never arrived. **beta.4:** every 2 minutes each session syncs with its collaborators again and fetches missing record contents (also recovers a daemon started before the network, as the Mac's was on 2026-12-05). |
| **#6** | A3 / B3 (macOS) | Bug (Presence) | On macOS (`abee`), `kshri` does not appear in the presence pills at all (only `abee (You)` is shown), even though Windows shows `abee · Online` and commits are syncing between them. | Check why `peers/<kshri>/env` or presence state is missing on macOS after reload/rebind. **Cause:** presence came only from iroh's "neighbor up" event, sent once: the computer that joined while the other was already connected never saw it. **Fixed (beta.4):** each heartbeat marks connected collaborators online; the sync repair in #5 also fetches profiles that never arrived. |
| **#7** | A3 (Windows + macOS) | UX / Diff noise | `Mixer Master: FLint settings changed` appears repeatedly in commit diffs across pushes. | Ignore FLint's own plugin chunk changes in `flint-flp` diffing so FLint state updates do not pollute musical diffs or trigger false unpushed changes. **Fixed (beta.4):** FLint's own saved state is no longer hashed, so it never shows as "settings changed" or as an unpushed change. |
| **#8** | A4 (Windows) | Bug (Pull overwrite guard) | After pulling `#01M91A7S`, pressing `Ctrl+S` in FL Studio without reloading did NOT show the red "saved over pulled version" banner (`Restore` / `Keep mine`). Instead, the green reload banner stayed up and the normal orange unpushed-changes banner appeared (`BPM: 128 -> 124`, etc.), and stayed green + orange even after closing and reopening the FLint window. | Check daemon overwrite detection (`pending_reload` / file hash check in save watcher) and persistence/UI state for the red banner. **Cause (from the screenshots):** two pulls without a reload in between (#01M919YP, then #01M91A7S, FL Studio still at 124 BPM). The second pull backed up the first pulled file, not the project open in FL Studio, so the "saved file = what was open" check failed. The FL Studio version and FLint settings lines also counted as differences. **Fixed (beta.4):** chained pulls and restores keep the backup of the project FL Studio still has open (`open_backup_id`), Keep mine goes back to its base, and the check ignores the FL Studio version. |
| **#9** | A2 (Windows) | UX / Reload | After clicking **Reload now**, FLint opens as a minimized application. | Check window focus/state behavior during Reload now on Windows. On macOS, Reload now now opens the FL Studio running FLint (see #4). Windows unchanged. **Cause:** it is the FLint window. FL Studio saves each plugin's window settings (position, detached, minimized) in the project, so a pulled project reopened FLint the way it was on the pusher's computer. **Fixed (beta.4):** a pull puts back the window settings this computer's FLint had in the project it replaced (also covers a window opening detached or off screen). Not checked against a real file yet. |
| **#10** | beta.2 B2 (Windows + macOS) | Bug (Compatibility) | `abee` added third-party plugin ShaperBox (which `kshri` does not have; FL Studio popped up a missing-plugin dialog on reload). On `kshri`'s Compatibility tab (both before and after pull/reload), only `abee: Compatible` is shown, with no entry/warning for `kshri` (You) missing ShaperBox. | Show local user's own compatibility against the latest version on the Compatibility tab, and verify `flint-flp` extracts macOS AU/VST3 plugin names (e.g. ShaperBox) plus fix #6 so remote peers see `kshri`'s plugin env too. **Fixed (beta.4):** the Compatibility tab lists this computer first, "(You)", with the plugins it is missing. Seeing the collaborator's own entry depends on #5/#6. AU names from macOS still need a real file to confirm. |
| **#11** | beta.2 B3 (Windows) | Enhancement (FLP Diff) | Changing the Master mixer fader or main volume and pressing `Ctrl+S` does not show up as an unpushed change in the `.flp` diff. | Check whether mixer track volume/fader params are parsed/diffed in `flint-flp`. **Cause:** the mixer parameters event (225) was not read. **Fixed (beta.4):** fader, pan and EQ/effect on-off/mix changes per insert (Master always listed). The toolbar main volume knob is not covered. Not checked against a real file yet. |
| **#12** | beta.2 B3 (Windows) | Bug (UI / Layout) | The bottom audition transport bar (`Match -14 dB`, `Play`, `Stop`) did not appear / was clipped off-screen until unchecking **Detached** in FL Studio's plugin wrapper menu. | Review default plugin editor height, minimum size, and resize/layout behavior when FL Studio opens the plugin in Detached mode. **Fixed (beta.4):** the editor's starting height fits the screen (FL Studio's detached window cut it off), and the audition bar sits under the capture row instead of at the bottom. |
| **#13** | beta.2 B3 (Windows) | Bug / Design (Audio Preview) | Preview audition playback routes through FL Studio's Master channel (`processBlock` output), so Master fader / post-FLint processing affects playback, and user reported not hearing loudness differences between `#01M91BMP` (quiet waveform) and `#01M91BHY` (loud waveform). | Verify `AuditionPlayer` gain/LUFS matching (`Match -14 dB`) vs raw preview playback and document/check Master chain placement (post-fader effects / Master fader). **Explained:** "Match -14 dB" plays every version at the same loudness on purpose, so loud and quiet versions sounded alike. **beta.4:** the project is muted while a preview plays, the toggle is now "Same loudness" with a tooltip, the label shows the applied level, and a tooltip explains that effects after FLint and the Master fader still apply (put FLint last on Master). |
