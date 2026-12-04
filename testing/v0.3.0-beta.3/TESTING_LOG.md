# FLint v0.3.0-beta.3 Testing Log

- **Release under test:** `v0.3.0-beta.3` (not yet published; built from branch `beta.3`)
- **Test setup:** Windows (x64) + macOS (friend), same FL Studio version
- **Status legend:** `[x]` Passed | `[!]` Tested with bug/issue logged | `[ ]` Not tested yet
- **Before you start:** install beta.3 over beta.2 on both computers (Windows: the installer asks for admin). Keep a copy of any project you care about. If something fails, open the log folder (plugin: Settings, Open Log Folder) and note the time.

beta.3 replaces "a new folder per pull" with a Git-style working copy (beta.1 backlog #8, see [../v0.3.0-beta.1/TESTING_LOG.md](../v0.3.0-beta.1/TESTING_LOG.md)): **the project you bound is the working copy, and Pull updates it in place**, after a backup. Part A covers that. Part B covers the other beta.3 changes. Whatever is still open in [../v0.3.0-beta.2/TESTING_LOG.md](../v0.3.0-beta.2/TESTING_LOG.md) can be done in the same session. Log new bugs in the backlog table at the end.

Names used below: **A** is the person who pushes, **B** is the person who pulls. Swap roles for the macOS to Windows direction.

---

## Part A: Working copy and Pull

### A1. Version cards

- [ ] Each card has a **Pull** button and, on the right, a small underlined **Open a copy** link. There is no "Continue from here" any more.
- [ ] Hovering shows what each does: Pull updates your project (backed up first); Open a copy downloads into a separate folder and leaves your project alone.
- [ ] While a pull or push runs, Pull and Open a copy are disabled on every card.

### A2. Pull updates the open project

- [ ] A pushes a change (for example a new pattern or a BPM change). On B's computer a **New version from A (#...)** banner appears with **Pull latest** and **Not now**. Nothing downloads before B clicks.
- [ ] B (no unpushed changes) clicks **Pull latest** (or Pull on the card). No dialog. The toast says the project now has that version.
- [ ] No new folder appears under `Documents/FLint/`. B's project folder has a new `.flint/backups/<number>.flp` and `.json`.
- [ ] A green banner says the project file was updated, with **Reload now** and **Dismiss**.
- [ ] **Reload now** opens the project in the same FL Studio window. If FL Studio asks to save, choose **No**. A's change is there, samples load without a "missing samples" dialog, and FLint reconnects to the session by itself (no ticket, no path to pick).
- [ ] After the reload the banner is gone, and the unpushed changes banner is empty.
- [ ] macOS: note what **Reload now** does (same window or a new one).

### A3. Pull with unpushed changes

- [ ] B makes a change and saves (the unpushed changes banner shows it). A pushes another version. B clicks Pull.
- [ ] A dialog lists B's unpushed changes with **Push mine first**, **Pull anyway** and **Cancel**.
- [ ] **Cancel** does nothing.
- [ ] **Push mine first** pushes B's change (a branch appears in the timeline), then pulls A's version. B's change is still in the history.
- [ ] Repeat, then **Pull anyway**: A's version replaces the file, and a backup of B's file is in `.flint/backups/`.
- [ ] With a read-only ticket, the dialog has no Push mine first.

### A4. Saving the old project after a pull

- [ ] B pulls, but instead of reloading, saves in FL Studio (Ctrl+S / Cmd+S) with the old project still open.
- [ ] A red banner says FL Studio saved the old project over the pulled version, with **Restore #...** and **Keep mine**.
- [ ] **Restore** puts the pulled version back (then reload as in A2).
- [ ] Repeat, then **Keep mine**: the banner goes away and the unpushed changes banner shows B's changes compared with the version before the pull.
- [ ] Close and reopen the FLint window while the red banner is up: it is still there.

### A5. Backups

- [ ] **Backups...** (next to Browse in the project row) lists one entry per pull or restore, newest first, with the date and "before pulling #...".
- [ ] Choosing one asks for confirmation, then restores it and shows the reload banner. After the reload the project is the older file.
- [ ] The restore itself made a backup, so restoring the newest entry undoes it.
- [ ] After more than 20 pulls, only the newest 20 backups are kept for that project.

### A6. Join without automatic download

- [ ] B, on a new empty project, adds FLint and joins with A's ticket (optionally picking a folder). Nothing is downloaded into a project by itself.
- [ ] A banner says how many versions the session has and offers **Pull latest** into the folder (or `Documents/FLint/<session name>`).
- [ ] **Pull latest** downloads the project there. The banner says to open it, with **Open in FL Studio**.
- [ ] Opening it (choose whether to save the empty project) loads A's project, and FLint in it is already linked to the session.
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

- [ ] Both display names show correctly on the presence pills and on cards after the upgrade.
- [ ] A collaborator still on beta.2 shows with a short id after the name (for example `Sam (1a2b3c4d)`) until they upgrade.

### B4. Responsiveness

- [ ] While a preview is downloading from a collaborator (Play on a card that has never been played), Push, Pull and the unpushed changes banner still respond.

---

## Backlog: new bugs found in beta.3

| ID | Found in | Type | Summary | Planned Fix / Action |
|---|---|---|---|---|
| | | | | |
