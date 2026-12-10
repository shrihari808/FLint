# FLint - Context Handover

*Written 2026-12-01; updated 2026-12-05: **`v0.3.0-beta.1`** (https://github.com/shrihari808/FLint/releases/tag/v0.3.0-beta.1) was tested on Windows and macOS (results: [`testing/v0.3.0-beta.1/TESTING_LOG.md`](testing/v0.3.0-beta.1/TESTING_LOG.md)); its backlog #1 to #7 shipped in **`v0.3.0-beta.2`** (published 2026-12-03, https://github.com/shrihari808/FLint/releases/tag/v0.3.0-beta.2). **`v0.3.0-beta.3`** (Git-style working copy and Pull, published 2026-12-04) was tested on Windows and macOS (results: [`testing/v0.3.0-beta.3/TESTING_LOG.md`](testing/v0.3.0-beta.3/TESTING_LOG.md)); its backlog #1 to #13 is fixed in **`0.3.0-beta.4`** on branch `beta.4`, not yet released. Read this first, then [`FLint_Dev_Checklist.md`](FLint_Dev_Checklist.md) (what's done / left) and [`ARCHITECTURE.md`](ARCHITECTURE.md) (design, API contract in §5.4).*

## 1. What FLint is

Peer-to-peer collaboration for FL Studio producers, with no central server. Two parts:

- **`flint-daemon`** (Rust, `daemon/`): parses `.flp` files into musical diffs ("BPM 124 → 128, added Serum on Ch 6"), checks collaborators' installed plugins, syncs versions between machines with Iroh (QUIC P2P; BLAKE3-deduplicated files, so a one-note edit only sends the `.flp`), and serves a localhost HTTP + WebSocket API.
- **`FLint` plugin** (JUCE C++, `plugin/`): VST3 on Windows and macOS, plus AU on macOS. Lives in FL Studio: timeline of versions with branch graph, push/pull, missing-plugin warnings, bar-synced audio preview capture and loudness-matched A/B playback. Talks only to the local daemon.

Platforms: **Windows and macOS (Apple Silicon + Intel) are both V1.0 targets**, and Windows ↔ Mac sessions must work.

## 2. Where things stand

| Milestone | State |
|---|---|
| M1 parser / diff / plugin scanner | Done; real-project verification (checklist 1.4) not done |
| M2 P2P engine | Done; physical two-machine test (2.5) not done |
| M3 daemon server | Done in code, all tests pass on Windows + macOS CI |
| M4 plugin MVP | Done in code; beta.1 ran in FL Studio on Windows and macOS (setup, create/join, push/pull worked; bugs fixed in beta.2). beta.3 replaces folder-per-pull with a working copy (Pull updates the bound project in place). Compatibility tab and multi-instance not yet checked (4.5) |
| M5 audio previews | Done in code, builds in CI; **not yet tested in FL Studio** (5.3) |
| M6/M7 comments, stem crate | V1.1, not started |
| M8/M9 real-world testing, installers, releases | `v0.3.0-beta.1` published and installed by two testers (Windows + macOS). Its Windows installer put the VST3 where FL Studio never looks, and the macOS zip shipped a stale `flintd`; both fixed in `v0.3.0-beta.2` (published) along with the rest of the backlog. The Git-style Pull redesign (backlog #8) shipped in `v0.3.0-beta.3`; its test found 13 issues, fixed on `beta.4` |

**Releases:** develop on the work laptop, verify with CI, then: push a `release/v<version>` branch for a **dry run** of `release.yml` (builds every download as workflow artifacts, publishes nothing) → fast-forward `main` → push tag `v<version>` (publishes a public GitHub pre-release; ask the owner first). The owner installs the published beta at home and tests with a friend on macOS. To bump the version: `VERSION`, `daemon/Cargo.toml` **and** `daemon/Cargo.lock` (`cargo update -w`, or edit the five `flint-*` entries; CI builds with `--locked` and fails otherwise). The `release-prep` and `release/v0.3.0-beta.1` branches are leftovers from the first release and can be deleted.

CI (`.github/workflows/ci.yml`, runs on every branch push; a new push to the same branch cancels the running one): lint (`scripts/check_text.py`, rustfmt, clippy, version match), daemon tests on `ubuntu-latest`, `windows-latest`, `macos-latest`, `macos-15-intel`; plugin build on Windows and macOS with `auval` on the AU.

**Most important next step:** release `v0.3.0-beta.4` (after the owner approves) and have both testers go through [`testing/v0.3.0-beta.4/TESTING_LOG.md`](testing/v0.3.0-beta.4/TESTING_LOG.md): a clean start (same FL Studio version, one copy of the project), a retest of the beta.3 backlog, the full feature pass and the open beta.2 items. Several fixes (#2 automation, #9 FLint window, #11 mixer) are unit-tested on synthetic files only: if one still misses, `flint-daemon events old.flp new.flp` on a before/after pair shows which FLP events changed.

## 3. Repository map

```
VERSION                   the one version number (CMake reads it; daemon/Cargo.toml must match)
README.md, CONTRIBUTING.md
ARCHITECTURE.md           design; §3 Platforms table; §5.4 = API contract (source of truth for C++)
.github/workflows/release.yml   v* tag -> GitHub Release; release/** branch -> dry run
.github/release-notes.md  release notes template (__VERSION__, __REPO__, __SHA__)
installer/windows/FLint.iss     Inno Setup installer (admin: the VST3 goes to Program Files\Common Files\VST3)
installer/macos/*.command       macOS install / uninstall scripts (shipped in the zip)
installer/linux/README-seeder.md
scripts/third_party_notices.py  generates THIRD_PARTY_NOTICES.txt for each release
scripts/check_text.py     CI text check: no em dashes in tracked files, ASCII-only C++ string literals
testing/                  test logs, plans and screenshots per beta
FLint_Dev_Checklist.md    phases, status, release plan, change log
LICENSE.md                plugin AGPL-3.0-or-later, daemon MIT (why: JUCE's AGPL option)
.github/workflows/ci.yml  Windows + macOS CI
daemon/crates/
  flint-core     shared types; api.rs = every request/response/event of the localhost API
  flint-flp      .flp parser, musical diff, sample-path rewrite
  flint-vst-scan installed-plugin scanner (per-OS folder lists are testable functions)
  flint-sync     Iroh node: sessions, push/pull, prefetch, prune, rotate, preview_push, transfers
  flint-daemon   CLI + `serve` (server.rs; run_serve in lib.rs), bin/flintd.rs (same server,
                 no console window; Windows only, macOS/Linux ship just flint-daemon),
                 lifecycle.rs (lock/logs/autostart), store.rs
                 (bindings.json, settings.json), watcher.rs (.flp save detection)
  flint-daemon/tests/server_api.rs  end-to-end HTTP/WS tests (two daemons, offline)
plugin/Source/
  DaemonClient.*   background HTTP/1.1 + WebSocket client (no Origin header - required)
  DaemonTypes.h    C++ mirrors of the API types; LocalBindingsStore (plugin_bindings.json cache)
  PluginProcessor.* transport atomics, binding ID in plugin state, registers bindings with daemon
  PluginEditor.*   UI; TimelineView.h; AudioCaptureEngine.*; AuditionPlayer.*
sidecar/          legacy Node V1 prototype (ISC), to be archived
```

## 4. Key decisions (and why)

- **Rust + Iroh instead of Node + Hypercore (V1):** Hypercore is single-writer, V1 base64-zipped whole projects, the plugin spawned a CLI per action. Iroh gives multi-writer docs, deduplicated blobs and NAT traversal in one native binary.
- **Files download on pull, not eagerly:** the shared doc holds only small records; files are tagged per session and garbage-collected; `prune` / auto-prune frees space.
- **Push parent = the folder's `.flint/<session>.json` record**, not "newest": otherwise parallel work looks like reverts. `preview_push` shares exactly this logic, so the live "unpushed changes" always match a real push.
- **The bound project folder is the working copy (beta.3).** Pull replaces the bound `.flp` in place after a backup in `.flint/backups/` (newest 20 kept), never touches any other user file, and reuses samples with the same hash. FL Studio on Windows opens a `.flp` in its current window, so the plugin's "Reload now" just opens the file. Nothing downloads without a click: Join and new versions only show a "Pull latest" prompt. "Open a copy" keeps the old folder-per-pull and is styled as a link so it doesn't compete with Pull.
- **FLint's state is plain text in the `.flp`** (`<FLintState bindingId=.. role=../>` inside event 213), so the daemon reads binding ids from saved files: it auto-binds them after a pull (the project reconnects when reopened), records them per snapshot (`flint_instances`, "saved without FLint" warnings) and spots Save As copies.
- **Peer env records are signed** by the node key over the doc author id, so display names can't be spoofed; old unsigned records show with a node-id suffix.
- **The session ID never goes in the `.flp`** (it is a read key). The plugin stores a random binding ID; the daemon maps it to session + `.flp` per machine (`/bindings`). 404 on another machine = "join this session?".
- **Localhost API security:** 127.0.0.1 only, token from `daemon.json`, reject `Origin` header and foreign `Host` (stops web pages / DNS rebinding).
- **`api_version` = 1**, changes only when something existing changes meaning or is removed. Everything since has been additive.
- **Bindings in JSON, not SQLite:** few records, no C dependency on every platform.
- **Licensing:** plugin AGPL-3.0-or-later (JUCE's free option requires it), daemon MIT. Any public download, betas included, must link to its source.
- **Distribution:** GitHub Releases from version tags, unsigned betas first, signed V1.0 (plan: checklist 9.4). The Windows installer needs admin since beta.2: FL Studio only scans `C:\Program Files\Common Files\VST3`, so beta.1's per-user install was never found. macOS stays admin-free (`~/Library/Audio/Plug-Ins`).
- **No em dashes anywhere** (code, UI, docs, commits), and C++ string literals stay ASCII: `juce::String(const char*)` reads bytes as Latin-1, which garbled beta.1's UI. Use `flint::text::bullet` / `dot` (`FLintLookAndFeel.h`) for symbols. `scripts/check_text.py` enforces both in CI.

## 5. Working on the two computers

- **Personal computer:** has Visual Studio + FL Studio. Plugin development and FL Studio testing happen there. It pushes straight to `main`.
- **Work laptop (this repo in OneDrive):** no MSVC, no admin. Daemon work happens here with the GNU Rust toolchain; plugin changes made here are compiled by CI only.
- **Always `git fetch` before merging**: `main` may have moved on the other computer. History has been kept linear (rebase/cherry-pick + fast-forward).
- Workflow used so far: feature branch → push → CI green on all 5 jobs → fast-forward `main` → push.

### Building the daemon on the work laptop

The toolchain isn't on the default PATH, and build output must stay out of OneDrive:

```bash
export PATH="$HOME/.cargo/bin:$HOME/mingw64/bin:$PATH"
export CARGO_TARGET_DIR="$HOME/flint-target"           # outside OneDrive
cd daemon
cargo test --workspace --config 'profile.dev.package."*".opt-level=2'   # GNU linker needs opt-level=2 deps
```

Run the daemon: `flint-daemon --data-dir <tmp> serve --local-only --port 0` (data dir with `daemon.json`, `daemon.lock`, `bindings.json`, `settings.json`, `logs/`). `rustfmt` and `clippy` are installed; run clippy with plain `cargo` (a `--config` flag appended after `--` would go to clippy): `cargo clippy --config 'profile.dev.package."*".opt-level=2' --workspace --all-targets -- -D warnings`. Third-party notices: `python scripts/third_party_notices.py --daemon daemon --out <file>`.

## 6. Gotchas

- **macOS CI runners sometimes don't start** ("job was not acquired by Runner" / capacity). Not a code failure; re-run the job on GitHub (needs a signed-in account; `gh` CLI isn't installed on the work laptop).
- **Unauthenticated GitHub API** (used to check CI from the work laptop) is limited to 60 requests/hour; poll slowly.
- **Tests that make HTTP requests** must install a rustls provider first (Iroh builds `reqwest` with rustls but no provider): `rustls::crypto::ring::default_provider().install_default()`.
- **The daemon holds an OS lock on its data folder**; `session` CLI commands refuse to run while `serve` is running (use the HTTP API instead).
- **Presence:** a peer's `NeighborUp` fires before its `peers/<id>/env` record (display name) syncs, so the daemon also emits `peer_presence` when that record arrives (beta.2; covered by `joining_peer_and_rename_reach_the_other_daemon_live`). Heartbeat timeouts and "Syncing" are still not asserted in tests.
- **Jobs:** a job can finish before the HTTP reply with its id reaches the plugin, so the plugin re-checks the job with `GET /jobs/{id}` after it gets the id, on reconnect and on `events_dropped`. The daemon returns the running job's id for a second Pull or Push on the same session.
- **macOS start-at-login** writes a LaunchAgent that only takes effect at the next login; untested on a real Mac.
- **Working copy:** after a pull, FL Studio still has the old project open. If the user saves it, the old version goes back over the pulled file; the daemon notices (the save matches the backup, or, when the pulled version has this binding's FLint in it, any save that is not the pulled version before FLint reported the reopen; beta.5) and sends `pull_overwritten`, and the plugin offers Restore / Keep mine. The plugin sends `project_opened` from `setStateInformation` to clear "reload required". On Windows the watcher reports `\\?\` canonical paths; the server turns them back into user-facing paths before sending them.
- **Save As into another folder** can't be detected (only the bound folder is watched). Snapshot `author_node_id` claims are still unverified (only peer names are signed).

## 7. Next steps (in order)

0. ~~Ship the betas~~ - `v0.3.0-beta.1` (2026-12-01), `v0.3.0-beta.2` (2026-12-03) and `v0.3.0-beta.3` (2026-12-04) are published. **beta.4** (the beta.3 backlog #1 to #13) is on `beta.4`. Next: CI green, `release/v0.3.0-beta.4` dry run, then tag `v0.3.0-beta.4` (ask the owner first).
1. **Test beta.4** using `testing/v0.3.0-beta.4/TESTING_LOG.md` (it includes the beta.3 retests and the still-open beta.2 items).
2. **Real-project checks** (1.4): a fixture corpus of 5–10 real projects (two saved on a Mac), the "save twice, diff" noise check, fuzzing the parser.
3. **Two-machine test** (2.5) on different networks, including presence and a Windows ↔ Mac session.
4. Open daemon items: fill `fl_version` (1.3), how FL for Mac names AU plugins in a `.flp` (1.3), multi-parent "manual merge" push (4.4), seeder as a background service on Windows/macOS (2.3).
5. Later release work: code signing + notarization and a macOS `.pkg` (9.2), update check (9.2), nightly internet test (9.1), troubleshooting docs, archive `sidecar/` (0.2).
