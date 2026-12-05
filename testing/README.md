# Testing

Manual test runs of FLint releases on real machines, one folder per release under test. Automated tests live with the code (`cargo test --workspace` in `daemon/`, CI in `.github/workflows/`).

## v0.3.0-beta.4

Fixes for the beta.3 backlog #1 to #13, plus a warning when a different copy of the project is saved.

| File | What it is |
|---|---|
| [TESTING_LOG.md](v0.3.0-beta.4/TESTING_LOG.md) | Full pass: clean start, retest of #1 to #13, every beta.3 feature again (including the steps beta.3 never reached), the open beta.2 items, and what logs to send |

## v0.3.0-beta.3

Git-style working copy and Pull (beta.1 #8), plus Save As detection, watcher retry, a second HTTP lane in the plugin and signed collaborator names.

| File | What it is |
|---|---|
| [TESTING_LOG.md](v0.3.0-beta.3/TESTING_LOG.md) | Pull in place, reload, the unpushed-changes dialog, undone pulls, backups, Join without auto-download, versions saved without FLint, Save As copies |

## v0.3.0-beta.2

Fixes for the beta.1 backlog #1 to #7 plus review fixes (#8 moves to beta.3).

| File | What it is |
|---|---|
| [TESTING_LOG.md](v0.3.0-beta.2/TESTING_LOG.md) | Retest checklist for #1 to #7, then the steps beta.1 never reached (Compatibility, previews, macOS to Windows sync, branching, resilience, uninstall) |

## v0.3.0-beta.1

First live test: Windows (x64) + a collaborator on macOS, 2026-12-01 to 2026-12-02.

| File | What it is |
|---|---|
| [TESTING_LOG.md](v0.3.0-beta.1/TESTING_LOG.md) | Step-by-step checklist with results, the beta.2 backlog (#1 to #8), and the required Git-style Pull redesign |
| [beta.2-plan.md](v0.3.0-beta.1/beta.2-plan.md) | Implementation plan for beta.2 drafted during the test session (superseded: beta.2 shipped #1 to #7, see the backlog's Status column) |
| [beta.2-plan-review.md](v0.3.0-beta.1/beta.2-plan-review.md) | Review of that plan against the code: corrections, gaps in the Pull redesign, suggested release split |

### Screenshots

| File | Shows | Backlog |
|---|---|---|
| [01](v0.3.0-beta.1/screenshots/01-windows-plugin-manager-vst3-path.png) | FL Studio Plugin Manager: the per-user VST3 folder added as a search path is tagged `VST`, 0 plugins found | #1 |
| [02](v0.3.0-beta.1/screenshots/02-setup-screen-no-settings.png) | Setup screen with no way to reach Settings | #2 |
| [03](v0.3.0-beta.1/screenshots/03-unpushed-banner-mojibake.png) | Unpushed changes banner with garbled dash and bullet | #3 |
| [04](v0.3.0-beta.1/screenshots/04-first-push-timeline.png) | First push on the Timeline (garbled bullet in the diff line) | #3 |
| [05](v0.3.0-beta.1/screenshots/05-release-assets.png) | GitHub release assets for beta.1 | #5 |
| [06](v0.3.0-beta.1/screenshots/06-macos-release-zip-contents.jpg) | macOS release zip contents: two ~70 MB daemon binaries | #6 |
| [07](v0.3.0-beta.1/screenshots/07-pull-folders-after-two-pulls.png) | `Documents/FLint/<session>/` after two pulls: one folder per pull | #8 |
| [08](v0.3.0-beta.1/screenshots/08-pull-folders-duplicates.png) | Same folder later: `-2` to `-8` duplicates created in the same minute | #8 |
