# Review of the beta.2 plan

A check of [beta.2-plan.md](beta.2-plan.md) and the backlog in [TESTING_LOG.md](TESTING_LOG.md) against the code on `main` @ `cb7633a`. Written 2026-12-03.

## Verdict per backlog item

| # | Diagnosis in the plan | Verdict |
|---|---|---|
| 1 | VST3 lands in `%LOCALAPPDATA%\Programs\Common\VST3` (`installer/windows/FLint.iss:64`), which FL Studio does not scan | Correct. Installing to `C:\Program Files\Common Files\VST3` with an admin prompt is the standard fix. |
| 2 | Settings only reachable after Create/Join | Correct. |
| 3 | Mojibake caused by MSVC compiling without `/utf-8` | **Wrong cause; `/utf-8` alone will not fix it.** See below. |
| 4 | 119 em dashes in 13 files | Close. Also present in `scripts/third_party_notices.py` and `daemon/crates/flint-sync/tests/p2p_sync.rs`. |
| 5 | macOS installer run from the source zip fails with a raw `cp` error | Correct, trivial guard. |
| 6 | macOS ships `flint-daemon` and `flintd` (two ~70 MB universal binaries) | Correct. `flintd` only exists to set the Windows GUI subsystem (`src/bin/flintd.rs:7`), and `lifecycle.rs::login_command()` already falls back to `flint-daemon serve`. |
| 7 | `on_entry()` ignores `peers/<node>/env` (`flint-daemon/src/server.rs:596`) | Correct. Precisely: `NeighborUp` fires before the joiner's env record has synced, so the plugin's `refreshSessionState()` returns a peer list without them, and nothing fires again when the env arrives. |
| 8 | Pull should behave like a Git working tree | Right direction, with the gaps below. |

## #3: the real cause of the mojibake

Screenshot 03 shows the header `124.0 BPM • Bar 1.1` rendering correctly while the banner header and diff bullets are garbled. The difference is how JUCE turns a `const char*` into a `juce::String`:

- `String::operator+= (const char*)` (used by `str + " • "`) reads the bytes as **UTF-8**, so it renders correctly.
- The `String (const char*)` constructor (used by `"• " + line`, or a literal passed straight to `drawText`) reads the bytes as **Latin-1**, so `E2 80 A2` becomes `â€¢`.

Confirmed in JUCE 8.0.12 `juce_core/text/juce_String.cpp`: the constructor uses `CharPointer_ASCII` (line 308, with a comment saying non-ASCII input cannot be converted correctly), while `operator+= (const char*)` uses `CharPointer_UTF8` (line 775). That is compiler independent, so the macOS build almost certainly shows the same garbling. There are 19 such literals in `PluginEditor.cpp`, `TimelineView.h` and `DaemonClient.cpp`.

**Fix:** make them plain ASCII (the no-em-dash rule removes most of them) or wrap them in `juce::CharPointer_UTF8`, and add a CI check that rejects non-ASCII string literals in `plugin/Source`.

## #8: gaps in the in-place Pull design

1. **Ctrl+S before reloading reverts the pull.** FL Studio holds the project in memory. If Pull replaces the `.flp` on disk and the user saves before reloading, FL writes the old project over the pulled one. The collaborator's changes vanish, and the save watcher reports the revert as "unpushed changes". The plugin needs a sticky "Reload required" state after a pull, and the daemon should warn when a save matches the pre-pull base.
2. **A live update of the open project is not possible.** A plugin cannot replace FL Studio's in-memory project, so the realistic target is "click Pull, then reload the same file": no new folders, no re-adding FLint, no tickets. Before choosing a reload option, test on Windows whether double-clicking a `.flp` while FL Studio is open reuses the window. `Open in FL Studio` (`startAsProcess()`) behaves the same as a double-click.
3. **The current behaviour is deliberate.** `flint-sync/src/session.rs:491` says "Never write into an existing folder". Writing in place removes that safety, so the `.flint/backups/` copy is required, not optional.
4. **Duplicate pulls.** Nothing stops repeated clicks, and the plugin tracks a single `activeJobId` (`PluginEditor.cpp:1202`), so a second click replaces the first job's tracking. Do both fixes from the plan (disable the button while pulling, return 409 for a second pull of the same session). With in-place writes, concurrent pulls would race on the same file.
5. **Sample duplication.** Pulled sample paths get rewritten to `<project>/Samples/`, including samples that already exist at their original location on this machine. Keep the original path when a file with the same hash is already there.
6. **Binding auto-registration needs a real file.** Extracting `bindingId` from `<FLintState>` inside event 213 assumes FL Studio stores the JUCE state uncompressed. Verify against a real `.flp` saved with FLint loaded before building on it.

### Answers to the plan's open questions

1. **Windows reload UX:** option A, after the double-click test above.
2. **Merge Pull and "Continue from here":** yes. The code already treats "Continue from here" as "switch my working copy" (`PluginEditor.cpp:920`).
3. **Unpushed edits on Pull:** a dialog with three choices: Push mine first / Pull anyway (backed up) / Cancel.

## Suggested release split

- **beta.2:** #1, #3, #4, #5, #6, #7, plus the Pull button lock and daemon-side pull dedupe. All small and low risk, and they unblock the untested steps (Compatibility, previews, macOS to Windows sync, resilience), none of which depend on #8.
- **beta.3:** #8 on its own branch once the design above is settled.
