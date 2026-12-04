# FLint

**Peer-to-peer collaboration for FL Studio.** Push and pull versions of a project with your collaborators, see what changed musically ("BPM 124 → 128, added Serum on Ch 6, edited 'Chorus' +14 notes"), get warned when a collaborator is missing a plugin, and audition each version's audio preview - all from a plugin inside FL Studio, with no account and no central server.

Works on **Windows and macOS** (Apple Silicon and Intel), and Windows and Mac users can collaborate in the same session.

> **Status: beta.** The daemon is covered by automated tests on Windows, macOS and Linux; the plugin builds on Windows and macOS but has had little testing inside FL Studio so far. Expect rough edges and please [report issues](https://github.com/shrihari808/FLint/issues).

## Install

Download the latest release from **[Releases](https://github.com/shrihari808/FLint/releases)**. Close FL Studio first.

- **Windows:** run `FLint-<version>-windows-x64-setup.exe` (Windows asks for administrator permission once: FL Studio only finds VST3 plugins in `C:\Program Files\Common Files\VST3`). If SmartScreen warns about an unrecognized app, click **More info → Run anyway** (betas aren't code-signed yet).
- **macOS:** unzip `FLint-<version>-macos-universal.zip`, then **right-click `Install FLint.command` → Open → Open** (betas aren't notarized yet). Uninstall with `Uninstall FLint.command`.

Then in FL Studio: **Options → Manage plugins → Find plugins**, and add **FLint** to a mixer insert (the Master insert if you want audio previews of the whole mix).

## First session

1. In FLint, set your display name, choose your project's `.flp`, and click **Create Session**. The invite ticket is copied to your clipboard - send it to your collaborator (it grants write access, so only to them).
2. Your collaborator clicks **Join Session** and pastes the ticket.
3. Work as usual. Each time you save (Ctrl/Cmd+S), FLint shows the musical changes since your last push. Add a note and click **Push**. Optionally record a bar-synced preview first.
4. Your collaborator sees a "New version" prompt, can play its preview, and clicks **Pull**. Pull updates the project they bound in place, like `git pull`: their current file is backed up first (the last 20 backups can be restored from **Backups...**), and if they have changes that are not pushed yet FLint asks first (**Push mine first**, **Pull anyway** or **Cancel**). Then **Reload now** opens the updated project in FL Studio. Samples come along (or are reused when they are already on disk) and the project points at them, so it opens without a "missing samples" dialog. Nothing is downloaded into a project without a click.

If you both push from the same version, FLint keeps both as parallel branches; Pull the one you want to continue from. To look at a version without touching your project, use **Open a copy**: it downloads into a separate folder.

**Offline collaborators:** versions sync whenever both of you are online. To sync while the other person is offline, run an always-on **seeder** (any Linux/Windows/Mac machine, e.g. a $4 VPS or a Raspberry Pi) - see `README-seeder.md` in the Linux download.

## How it works

FLint has two parts:

- **`flint-daemon`** (Rust) runs in the background on your computer. It reads `.flp` files, works out musical diffs, scans your installed plugins, watches your project for saves, and syncs versions with your collaborators' daemons directly over encrypted peer-to-peer connections ([Iroh](https://iroh.computer)). Files are deduplicated, so pushing after a one-note edit only sends the `.flp`.
- **The FLint plugin** (JUCE, VST3 on Windows and macOS, plus AU on macOS) is the window inside FL Studio. It talks only to the local daemon.

Details: [ARCHITECTURE.md](ARCHITECTURE.md) (design, data model, the daemon's localhost API, security model) and [FLint_Dev_Checklist.md](FLint_Dev_Checklist.md) (status and roadmap).

**Privacy and security, in short:** nothing goes through a FLint server. Invite tickets grant access - share them only with collaborators; use **Rotate session** to remove someone. A seeder can read the sessions it stores (encryption at rest isn't implemented yet). See ARCHITECTURE §7.

## Building from source

**Daemon** (Rust stable, `daemon/`):

```bash
cd daemon
cargo test --workspace          # offline tests: parser, P2P sync, the localhost API
cargo build --release           # target/release/flint-daemon (CLI) and flintd (background, no console window)
```

On Windows without Visual Studio C++ tools, use the `x86_64-pc-windows-gnu` toolchain with MinGW-w64 and optimise dependencies in debug builds (otherwise the GNU linker fails with *export ordinal too large*):

```bash
cargo test --workspace --config 'profile.dev.package."*".opt-level=2'
```

Keep `CARGO_TARGET_DIR` outside synced folders such as OneDrive.

Run the daemon by hand: `flint-daemon serve` (API on `127.0.0.1:47821`, discovery file `daemon.json` in the data folder). Other commands: `flint-daemon --help` (inspect / diff a `.flp`, sessions from the CLI, `autostart`, `logs`, `seeder`).

**Plugin** (CMake 3.22+, a C++17 compiler: Visual Studio on Windows, Xcode on macOS; JUCE 8 is downloaded automatically, or point `JUCE_DIR` at a checkout):

```bash
cmake -S plugin -B build -DCMAKE_BUILD_TYPE=Release
cmake --build build --config Release
```

The plugin finds the daemon in the install locations, next to itself, or in `daemon/target/{release,debug}` of this repo; set `FLINT_DAEMON_BIN` to override.

**Releases** are built by GitHub Actions (`.github/workflows/release.yml`) when a `v<VERSION>` tag is pushed; the version lives in [`VERSION`](VERSION).

## License

The plugin is licensed under the **GNU AGPL v3 or later** (it uses JUCE under JUCE's AGPL option); the daemon is **MIT**. See [LICENSE.md](LICENSE.md). Contributions: [CONTRIBUTING.md](CONTRIBUTING.md).
