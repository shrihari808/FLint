FLint __VERSION__: peer-to-peer collaboration for FL Studio (Windows and macOS).

> **This is a beta.** It passes automated tests on Windows and macOS and has had a first round of testing inside FL Studio on both, but expect rough edges. Please report anything that goes wrong (with the daemon log: FLint plugin → Settings → **Open Log Folder**) at https://github.com/__REPO__/issues.

## Install

Close FL Studio first.

**Windows**: download `FLint-__VERSION__-windows-x64-setup.exe` and run it. Windows asks for administrator permission once, because FL Studio only finds VST3 plugins in `C:\Program Files\Common Files\VST3`.
- Windows SmartScreen may say *"Windows protected your PC"* because this beta isn't code-signed yet: click **More info → Run anyway**.
- Installs the plugin to `C:\Program Files\Common Files\VST3\FLint.vst3` and the FLint daemon to `C:\Program Files\FLint`. Upgrading from beta.1 removes its per-user copies.

**macOS** (Apple Silicon and Intel, macOS 11+): download `FLint-__VERSION__-macos-universal.zip` from the **Assets** list below (not *Source code*), unzip it, then **right-click `Install FLint.command` → Open → Open** (a plain double-click is blocked because this beta isn't notarized yet).
- Installs the VST3 and the Audio Unit into `~/Library/Audio/Plug-Ins/` and the daemon into `~/Library/Application Support/dev.FLint.FLint/bin`. No administrator password needed.

**Then, in FL Studio:** Options → Manage plugins → **Find plugins**, and add **FLint** to a mixer insert (the Master insert for previews).
If you added `%LOCALAPPDATA%\Programs\Common\VST3` as a search path for beta.1, you can remove it.

## First session

1. In the FLint window: enter your name, pick your project's `.flp`, and **Create Session**. The invite ticket is copied to your clipboard; send it to your collaborator.
2. Your collaborator installs FLint, opens a project, and uses **Join Session** with the ticket.
3. Save in FL Studio (Ctrl/Cmd+S): FLint shows the musical changes since your last push. Click **Push**. Your collaborator sees a "New version" prompt and clicks **Pull**: their project is updated in place (their current file is backed up first, and FLint asks before replacing unpushed changes), then **Reload now** opens it in FL Studio. **Open a copy** downloads a version into a separate folder instead.

## Downloads

| File | What it is |
|---|---|
| `FLint-__VERSION__-windows-x64-setup.exe` | Windows installer (plugin + daemon) |
| `FLint-__VERSION__-macos-universal.zip` | macOS plugin (VST3 + AU) + daemon + install / uninstall scripts |
| `flint-daemon-__VERSION__-linux-x64.tar.gz`, `-linux-arm64.tar.gz` | Daemon only, to run an always-on **seeder** on a server or Raspberry Pi |
| `flint-daemon-__VERSION__-windows-x64.zip`, `-macos-universal.tar.gz` | Daemon only (command line) |
| `THIRD_PARTY_NOTICES.txt` | Licences of the software FLint includes |
| `SHA256SUMS` | Checksums of the files above |

## Licence and source

The FLint plugin is free software under the **GNU AGPL v3 or later** (it uses JUCE under its AGPL option); the `flint-daemon` is **MIT**. The exact source code of this release is the tag `v__VERSION__` (commit `__SHA__`), also attached below as *Source code (zip / tar.gz)*.
