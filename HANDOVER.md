# FLint — Context Handover

*Written 2026-12-01 at `main` = `54228aa`; updated the same day: **`v0.3.0-beta.1` is published** (https://github.com/shrihari808/FLint/releases/tag/v0.3.0-beta.1), `main` = `e7e8d08` (the tagged commit). Read this first, then [`FLint_Dev_Checklist.md`](FLint_Dev_Checklist.md) (what's done / left) and [`ARCHITECTURE.md`](ARCHITECTURE.md) (design, API contract in §5.4).*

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
| M4 plugin MVP | Done in code, builds in CI; **never run inside FL Studio** (4.5) |
| M5 audio previews | Done in code, builds in CI; **never run inside FL Studio** (5.3) |
| M6/M7 comments, stem crate | V1.1, not started |
| M8/M9 real-world testing, installers, releases | First beta `v0.3.0-beta.1` **published** as a GitHub pre-release (unsigned Windows installer, macOS zip + install scripts, Linux seeder builds). Installers not yet tried on real machines; real-world testing not started |

**Releases:** develop on the work laptop, verify with CI, then: push a `release/v<version>` branch for a **dry run** of `release.yml` (builds every download as workflow artifacts, publishes nothing) → fast-forward `main` → push tag `v<version>` (publishes a public GitHub pre-release; ask the owner first). The owner installs the published beta at home and tests with a friend on macOS. Fixes ship as `v0.3.0-beta.2`, … (bump `VERSION` **and** `daemon/Cargo.toml`). The `release-prep` and `release/v0.3.0-beta.1` branches are leftovers from the first release and can be deleted.

CI (`.github/workflows/ci.yml`, runs on every branch push): daemon tests on `windows-latest`, `macos-latest`, `macos-15-intel`; plugin build on Windows and macOS with `auval` on the AU. Last run on `main`: all green.

**Most important next step:** load the plugin in FL Studio on the personal computer and go through checklist 4.5 and 5.3. Quick check that the newest wiring works: open a bound project → the daemon's `bindings.json` lists the `.flp` → Ctrl+S after a change → the "Unpushed changes" banner shows the diff within a second → Push → banner clears → reopen → banner shows unpushed changes immediately.

## 3. Repository map

```
VERSION                   the one version number (CMake reads it; daemon/Cargo.toml must match)
README.md, CONTRIBUTING.md
ARCHITECTURE.md           design; §3 Platforms table; §5.4 = API contract (source of truth for C++)
.github/workflows/release.yml   v* tag -> GitHub Release; release/** branch -> dry run
.github/release-notes.md  release notes template (__VERSION__, __REPO__, __SHA__)
installer/windows/FLint.iss     Inno Setup per-user installer
installer/macos/*.command       macOS install / uninstall scripts (shipped in the zip)
installer/linux/README-seeder.md
scripts/third_party_notices.py  generates THIRD_PARTY_NOTICES.txt for each release
FLint_Dev_Checklist.md    phases, status, release plan, change log
LICENSE.md                plugin AGPL-3.0-or-later, daemon MIT (why: JUCE's AGPL option)
.github/workflows/ci.yml  Windows + macOS CI
daemon/crates/
  flint-core     shared types; api.rs = every request/response/event of the localhost API
  flint-flp      .flp parser, musical diff, sample-path rewrite
  flint-vst-scan installed-plugin scanner (per-OS folder lists are testable functions)
  flint-sync     Iroh node: sessions, push/pull, prefetch, prune, rotate, preview_push, transfers
  flint-daemon   CLI + `serve` (server.rs; run_serve in lib.rs), bin/flintd.rs (same server,
                 no console window on Windows: used at login and by the plugin),
                 lifecycle.rs (lock/logs/autostart), store.rs
                 (bindings.json, settings.json), watcher.rs (.flp save detection)
  flint-daemon/tests/server_api.rs  end-to-end HTTP/WS tests (two daemons, offline)
plugin/Source/
  DaemonClient.*   background HTTP/1.1 + WebSocket client (no Origin header — required)
  DaemonTypes.h    C++ mirrors of the API types; LocalBindingsStore (plugin_bindings.json cache)
  PluginProcessor.* transport atomics, binding ID in plugin state, registers bindings with daemon
  PluginEditor.*   UI; TimelineView.h; AudioCaptureEngine.*; AuditionPlayer.*
sidecar/          legacy Node V1 prototype (ISC), to be archived
```

## 4. Key decisions (and why)

- **Rust + Iroh instead of Node + Hypercore (V1):** Hypercore is single-writer, V1 base64-zipped whole projects, the plugin spawned a CLI per action. Iroh gives multi-writer docs, deduplicated blobs and NAT traversal in one native binary.
- **Files download on pull, not eagerly:** the shared doc holds only small records; files are tagged per session and garbage-collected; `prune` / auto-prune frees space.
- **Push parent = the folder's `.flint/<session>.json` record**, not "newest": otherwise parallel work looks like reverts. `preview_push` shares exactly this logic, so the live "unpushed changes" always match a real push.
- **The session ID never goes in the `.flp`** (it is a read key). The plugin stores a random binding ID; the daemon maps it to session + `.flp` per machine (`/bindings`). 404 on another machine = "join this session?".
- **Localhost API security:** 127.0.0.1 only, token from `daemon.json`, reject `Origin` header and foreign `Host` (stops web pages / DNS rebinding).
- **`api_version` = 1**, changes only when something existing changes meaning or is removed. Everything since has been additive.
- **Bindings in JSON, not SQLite:** few records, no C dependency on every platform.
- **Licensing:** plugin AGPL-3.0-or-later (JUCE's free option requires it), daemon MIT. Any public download, betas included, must link to its source.
- **Distribution:** GitHub Releases from version tags, per-OS installers without admin rights, unsigned betas first, signed V1.0 (plan: checklist 9.4).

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
- **Presence (online/offline, heartbeat, "Syncing")** isn't asserted in tests (loopback gossip timing); it has never been observed on two real machines.
- **macOS start-at-login** writes a LaunchAgent that only takes effect at the next login; untested on a real Mac.

## 7. Next steps (in order)

0. ~~Ship the beta~~ — done: `v0.3.0-beta.1` published 2026-12-01 (dry run and release passed first time). Next is acting on test feedback: collect logs (plugin → Settings → Open Log Folder), fix, release `-beta.2`.
1. **FL Studio verification** on the personal computer, from the installed beta: checklist 4.5 and 5.3, plus the binding check in §2 above. Also check the installers themselves (per-user install, start at login without a console window, uninstall keeps data) and the Settings "This Computer" card.
2. **Real-project checks** (1.4): a fixture corpus of 5–10 real projects (two saved on a Mac), the "save twice, diff" noise check, fuzzing the parser.
3. **Two-machine test** (2.5) on different networks, including presence and a Windows ↔ Mac session.
4. Open daemon items: fill `fl_version` (1.3), how FL for Mac names AU plugins in a `.flp` (1.3), multi-parent "manual merge" push (4.4), seeder as a background service on Windows/macOS (2.3).
5. Later release work: code signing + notarization and a macOS `.pkg` (9.2), update check (9.2), nightly internet test (9.1), troubleshooting docs, archive `sidecar/` (0.2).
