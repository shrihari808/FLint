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

- [ ] Both use the **same FL Studio version** (Help, About). If the Mac has FL Studio 2024 and 2026, decide which one you test with and use **Open with** that one every time; better, make it the default app for `.flp` files (Finder: Get Info on a `.flp`, Open with, Change All).
- [ ] Install beta.4 over beta.3 on both (Windows asks for admin; macOS: right-click `Install FLint.command`, Open).
- [ ] FLint, Settings, About shows `0.3.0-beta.4` on both. The daemon runs (Task Manager `flintd.exe` / Activity Monitor `flint-daemon`).
- [ ] Start a **new session** for this run (do not reuse "techno some"): A creates it from a fresh copy of a project, in a folder of its own, and pushes once.
- [ ] B keeps **one** copy of the project only. Old pulled folders (for example `Documents/FLint/techno some/`) are moved out of the way so they cannot be opened by mistake.
- [ ] Hover any FLint button (Push, Pull, Backups..., Rec Preview): a tooltip appears. *(beta.3 #1)*

---

## Part A: Retest the beta.3 backlog

### A1. Saves are detected on both computers (#4, #2)

- [ ] **macOS**, the joined computer: edit a note, `Cmd+S`. Within about a second the orange unpushed banner shows the change. Repeat 5 times over the session, including after a Pull and after Reload now.
- [ ] **Windows**: same.
- [ ] Settings, Open Log Folder: the daemon log has one `saved: <path> (binding ...): N unpushed change(s)` line per save. If a save shows no banner, check whether its line is there and note it.
- [ ] Edit **only** an automation clip's points (drag a point), save: the banner shows `Automation clip '<name>': points edited`. *(#2)*
- [ ] If the automation edit is not reported: keep a copy of the `.flp` from before the edit, save after it, and run `flint-daemon events before.flp after.flp` (Windows: `"C:\Program Files\FLint\flint-daemon.exe" events ...`; macOS: `~/Library/Application\ Support/dev.FLint.FLint/bin/flint-daemon events ...`). Paste the output in the backlog.

### A2. Saving a copy FLint is not following (new, from #4)

- [ ] Make a second copy of the bound project in **another folder that a binding watches** (for example: pull a version with Open a copy, open that copy, then open the original again and use Browse to bind the original). Open the copy in FL Studio, edit, save. A cyan banner names both folders: "You saved ... in '<folder>', but FLint is linked to ... in '<other folder>' ...", with **Use this file** and **Keep '<other folder>'**.
- [ ] **Use this file**: the project row shows the copy's path; the next save shows unpushed changes; Push uploads the copy.
- [ ] Repeat with **Keep**: the banner goes away and does not come back for that copy.
- [ ] Save As into the **same** folder still shows the old wording ("This project was saved as ...").

### A3. Saving the old project over a pull (#8)

- [ ] B pulls a version and, **without** Reload now, saves in FL Studio. A red banner says FL Studio saved the old project over the pulled version, with **Restore #...** and **Keep mine**.
- [ ] B pulls **twice** without reloading (two different versions), then saves: the red banner still appears and names the second version.
- [ ] **Restore** puts the pulled version back (then Reload now). **Keep mine** removes the banner and the unpushed banner compares with the version from before the first pull.
- [ ] Close and reopen the FLint window while the red banner is up: it is still there.
- [ ] Repeat once on macOS.

### A4. Diffs without FLint noise, with mixer changes (#7, #11)

- [ ] Open, move and close the FLint window, save: **no** `Mixer Master: FLint settings changed` line, on unpushed changes or on pushed cards.
- [ ] Move the **Master** mixer fader, save: `Mixer Master: volume changed`. Pan an insert: `Mixer <name>: pan changed`. Change an insert's EQ or turn an effect slot off: `Mixer <name>: EQ, effect on/off or mix changed`.
- [ ] Moving the toolbar's main volume knob is **not** expected to show (not covered yet).
- [ ] If a mixer change is not reported, use `flint-daemon events` as in A1 and paste the output.

### A5. Timelines and presence stay in step (#5, #6)

- [ ] Both computers: the Timeline shows the **same versions** and the same branch graph after every push in this run. Compare the newest 5 card ids (`#01M...`) on both screens at the end of each Part.
- [ ] Both computers show **both** presence pills, the other one `Online`, without reopening the plugin. Check right after B joins, and again after each restart in Part B.
- [ ] Disconnect one computer's network for about a minute while the other pushes, reconnect: within about 2 minutes the version arrives without restarting anything.
- [ ] Quit FL Studio and the daemon on one computer, push from the other, start them again: the version arrives within about 2 minutes.

### A6. Compatibility (#10)

- [ ] The Compatibility tab lists **your own computer first**, `<name> (You)`, then the collaborator.
- [ ] A adds a third-party plugin B does not have, saves, pushes. On B: the card for B (You) says what is missing and where (`Mixer <insert>, Slot <n>` or `Channel <n> ('<name>')`). On A: the card for B shows the same.
- [ ] On macOS, note how an Audio Unit plugin is named in the report (Checklist 1.3).

### A7. Reload opens FLint as you left it (#9)

- [ ] A (on the other computer) moves, detaches or minimizes FLint's window, saves, pushes. B pulls and clicks **Reload now**: B's FLint window opens where B had it (not minimized, not moved to A's position).
- [ ] Both directions (Windows to macOS and macOS to Windows).
- [ ] macOS: note whether Reload now opens the project in the **same** FL Studio window, and that it opens in the FL Studio you are using (not the other installed version).

### A8. Questions inside FLint (#3)

- [ ] The unpushed-changes question on Pull, "FLint is not saved in this project" on Push, "Restore this backup?" and Rotate's question all appear **inside** the FLint window, in FLint's colours, not as a separate window.
- [ ] Escape cancels. The first button is the highlighted one.
- [ ] Close the FLint window while a question is open, reopen: nothing is stuck, the question is gone.

### A9. Window size and the audition bar (#12)

- [ ] With FL Studio's plugin menu **Detached** on, open FLint on a laptop screen: the whole window is visible, nothing cut off at the bottom.
- [ ] Play a preview: the audition bar (Same loudness, Play, Stop) appears under the capture row, visible without resizing.

### A10. Previews (#13)

- [ ] Start FL Studio's playback, then Play a preview: the project fades out and only the preview is heard; Stop: the project fades back in. No clicks.
- [ ] Two versions recorded at different levels, **Same loudness** on: they play at about the same level and the label shows "level matched +/-x dB". Off: the louder one is louder.
- [ ] Hover Play: the tooltip explains that effects after FLint and the Master fader still apply. Put FLint in the last Master slot and confirm a Master effect after it no longer colours the preview (the fader still does).

---

## Part B: Full feature pass

### B1. Version cards and Pull

- [ ] Each card has **Pull** and a small underlined **Open a copy**. Hovering shows what each does.
- [ ] While a pull or push runs, Pull and Open a copy are disabled on every card; they come back after it finishes.
- [ ] A pushes; B gets **New version from A (#...)** with **Pull latest** and **Not now**. Nothing downloads before B clicks.
- [ ] **Not now** hides the banner until a newer version arrives.
- [ ] B (no unpushed changes) clicks Pull latest: no question, toast says the project now has that version, a backup appears in `.flint/backups/`, no new folder under `Documents/FLint/`.
- [ ] Green banner with **Reload now** / **Dismiss**. Reload now: same FL Studio window; if FL Studio asks to save, No. A's change is there, samples load, FLint reconnects by itself. Banner gone, unpushed banner empty.

### B2. Pull with unpushed changes

- [ ] B edits and saves (unpushed banner shows it), A pushes, B clicks Pull: the question lists B's changes with **Push mine first**, **Pull anyway**, **Cancel**.
- [ ] Cancel does nothing. Push mine first pushes B's change (a branch appears), then pulls A's version. Pull anyway replaces the file and keeps a backup of B's.
- [ ] With a **read-only** ticket (Settings, Copy Read-Only Ticket; join with it on a third project or after Switch): the question has no Push mine first.

### B3. Backups

- [ ] **Backups...** lists one entry per pull or restore, newest first, with date and "before pulling #...". Restoring one asks first, restores, shows the reload banner; the restore made its own backup, so it can be undone.
- [ ] After more than 20 pulls, only the newest 20 backups are kept for that project.

### B4. Join without automatic download

- [ ] B, on a new empty project, adds FLint and joins with A's ticket (optionally picking a folder). Nothing downloads by itself; a banner says how many versions there are and offers **Pull latest**.
- [ ] Pull latest downloads into the folder (or `Documents/FLint/<session>`); **Open in FL Studio** opens it in the FL Studio you are using, and FLint in it is already linked.
- [ ] **Not now** on that banner hides it until a newer version arrives.

### B5. Versions saved without FLint

- [ ] A creates a session from a project **not saved since adding FLint**, clicks Push: warning (inside FLint) with **Push anyway** / **Cancel**.
- [ ] Push anyway: the card says "Saved without FLint".
- [ ] B pulls it and reloads: no FLint in it. Adding FLint shows Setup with **Choose project...**; picking the pulled project links it, and the reload banner does not come back.
- [ ] A saves and pushes again: no warning, no "Saved without FLint" line.

### B6. Open a copy

- [ ] **Open a copy** downloads into a new folder under `Documents/FLint/<session>/`, shows **Open in FL Studio** and **Show in Folder**, and does not change the bound project or its unpushed changes.

### B7. Save As

- [ ] Save As into the **same folder** with a new name: banner "This project was saved as ..." with **Use the copy** and **Keep ...**. Use the copy: project row shows the new file; Push uses it.
- [ ] Save As into a **folder no binding watches**: not detected (known limitation). Note what happens on the next Push (it uploads the bound file).

### B8. Project folder that appears later

- [ ] Bind a project on a USB stick or network drive (or `subst X: C:\some\folder` on Windows), close FL Studio, unplug it (or `subst X: /D`), start FL Studio, plug it back (or `subst` again). Within about 30 seconds, saving shows unpushed changes again.

### B9. Collaborator names

- [ ] Both display names show on the presence pills and on cards. Change one name in Settings: it updates on the other computer without reopening.

### B10. Responsiveness

- [ ] While a preview downloads (Play on a card never played), Push, Pull and the unpushed banner still respond.

### B11. Branching

- [ ] Both push from the same version: the graph shows two branches on **both** computers, identical. **Set as Base** on a card makes the next push use it as parent; Clear base removes it.

---

## Part C: Still open from beta.2

### C1. Presence going offline

- [ ] The friend quits FL Studio and stops the daemon: their pill turns offline within about 30 to 40 s.

### C2. Resilience and multiple instances

- [ ] Save, quit FL Studio, reopen the `.flp`: FLint reconnects to its session by itself.
- [ ] Kill the daemon while FL Studio plays: no stutter or crash, the header shows reconnecting, and it recovers when the daemon starts again.
- [ ] Kill the daemon during a pull: the plugin is not stuck on "busy" after it reconnects.
- [ ] A second FLint on another mixer insert works; closing FL Studio does not crash.

### C3. Installers

- [ ] macOS: run `Install FLint.command` from the **Source code** zip of the release: it stops with a message pointing to the Assets zip and changes nothing.
- [ ] At the very end only: Windows uninstall (Settings, Apps) removes Program Files copies and the login item, keeps `%LOCALAPPDATA%\FLint\`. macOS `Uninstall FLint.command` removes plugins, daemon and LaunchAgent, keeps `~/Library/Application Support/dev.FLint.FLint/`. Reinstall afterwards if you continue testing.

### C4. Parser fixtures

- [ ] Save 1 or 2 small `.flp` files on macOS with at least one Audio Unit and one VST3 plugin, and send them (Checklist 1.3 / 1.4). Also useful: a before/after pair for an automation clip edit and for a Master fader move (checks A1 and A4 against real files).

---

## What to send at the end

- Daemon logs from **both** computers for every UTC day the session touched (Settings, Open Log Folder).
- From each computer's daemon data folder: `bindings.json` and `plugin_bindings.json` (Windows `%LOCALAPPDATA%\FLint\`, macOS `~/Library/Application Support/dev.FLint.FLint/`).
- Screenshots of anything that looks wrong, with the time.

---

## Backlog: new bugs found in beta.4

| ID | Found in | Type | Summary | Planned Fix / Action |
|---|---|---|---|---|
