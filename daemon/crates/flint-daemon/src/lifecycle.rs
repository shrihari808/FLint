//! Daemon lifecycle: one process per data folder, log files, and starting at login.

use std::fs::{File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};

// -----------------------------------------------------------------------------
// Single instance
// -----------------------------------------------------------------------------

/// File locked by whichever process is using a data folder.
pub const LOCK_FILE: &str = "daemon.lock";

/// An exclusive OS-level lock on a data folder, held for as long as this value lives.
///
/// The P2P stores in a data folder can only be opened by one process. `serve`, `seeder` and
/// every `session` CLI command take this lock first, so a second process gets a clear message
/// instead of a database error. The OS releases the lock if the process crashes.
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
}

impl InstanceLock {
    /// Take the lock, or fail at once if another process holds it.
    pub fn acquire(data_dir: &Path) -> anyhow::Result<Self> {
        std::fs::create_dir_all(data_dir)?;
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(data_dir.join(LOCK_FILE))?;
        match file.try_lock() {
            Ok(()) => Ok(Self { _file: file }),
            Err(TryLockError::WouldBlock) => anyhow::bail!(
                "flint-daemon is already running for {}{}. Stop it first (POST /shutdown, or \
                 Ctrl+C in its window), or use its HTTP API instead of the CLI.",
                data_dir.display(),
                running_hint(data_dir)
            ),
            Err(TryLockError::Error(err)) => {
                Err(anyhow::Error::new(err).context("failed to lock the data folder"))
            }
        }
    }
}

/// " (pid N, port P)" from `daemon.json`, when there is one.
fn running_hint(data_dir: &Path) -> String {
    std::fs::read(data_dir.join(flint_core::api::DAEMON_INFO_FILE))
        .ok()
        .and_then(|raw| serde_json::from_slice::<flint_core::api::DaemonInfo>(&raw).ok())
        .map(|info| format!(" (pid {}, port {})", info.pid, info.port))
        .unwrap_or_default()
}

// -----------------------------------------------------------------------------
// Logs
// -----------------------------------------------------------------------------

/// Where `serve` writes its log files: `~/Library/Logs/FLint` on macOS (where Console.app
/// looks), `<data folder>/logs` elsewhere. With a custom `--data-dir`, always
/// `<data folder>/logs` so separate daemons don't mix their logs.
pub fn log_dir(data_dir: &Path, custom_data_dir: bool) -> PathBuf {
    if !custom_data_dir && cfg!(target_os = "macos") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Logs")
                .join("FLint");
        }
    }
    data_dir.join("logs")
}

/// Log files kept (one per day).
pub const LOG_FILES_KEPT: usize = 14;

// -----------------------------------------------------------------------------
// Auto-start at login (per user, no admin rights)
// -----------------------------------------------------------------------------

/// Where the "start at login" entry lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AutostartTarget {
    /// Windows: a string value under an `HKEY_CURRENT_USER` key (normally the `Run` key).
    WindowsRun { key: String, value: String },
    /// macOS: a LaunchAgent plist (normally in `~/Library/LaunchAgents`).
    LaunchAgent { plist: PathBuf, label: String },
    /// Linux desktops: an XDG autostart entry (normally in `~/.config/autostart`).
    XdgDesktop { file: PathBuf },
}

/// Turns "start `flint-daemon serve` at login" on and off for the current user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Autostart {
    pub target: AutostartTarget,
    /// Program and arguments to run at login.
    pub command: Vec<String>,
}

pub const WINDOWS_RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Name of the windowless daemon executable (no console window on Windows).
pub const BACKGROUND_EXE: &str = "flintd";
pub const AUTOSTART_NAME: &str = "FLint";
pub const LAUNCH_AGENT_LABEL: &str = "dev.flint.daemon";

impl Autostart {
    /// The standard per-user entry for this OS, running this executable with `serve`.
    /// `None` when the OS or environment isn't supported.
    pub fn for_current_user() -> Option<Self> {
        let exe = std::env::current_exe().ok()?;
        let command = login_command(&exe);
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let target = if cfg!(windows) {
            AutostartTarget::WindowsRun {
                key: WINDOWS_RUN_KEY.to_string(),
                value: AUTOSTART_NAME.to_string(),
            }
        } else if cfg!(target_os = "macos") {
            AutostartTarget::LaunchAgent {
                plist: home?
                    .join("Library")
                    .join("LaunchAgents")
                    .join(format!("{LAUNCH_AGENT_LABEL}.plist")),
                label: LAUNCH_AGENT_LABEL.to_string(),
            }
        } else {
            let config = std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .or_else(|| home.map(|h| h.join(".config")))?;
            AutostartTarget::XdgDesktop {
                file: config.join("autostart").join("flint-daemon.desktop"),
            }
        };
        Some(Self { target, command })
    }

    pub fn is_enabled(&self) -> bool {
        match &self.target {
            // The installer writes the same command, possibly quoted differently.
            AutostartTarget::WindowsRun { key, value } => windows_run::get(key, value)
                .is_some_and(|v| same_command_line(&v, &windows_command_line(&self.command))),
            AutostartTarget::LaunchAgent { plist, .. } => plist.is_file(),
            AutostartTarget::XdgDesktop { file } => file.is_file(),
        }
    }

    pub fn enable(&self) -> io::Result<()> {
        match &self.target {
            AutostartTarget::WindowsRun { key, value } => {
                windows_run::set(key, value, &windows_command_line(&self.command))
            }
            // Written only: it takes effect at the next login. Loading it now would start a
            // second daemon next to the running one.
            AutostartTarget::LaunchAgent { plist, label } => {
                write_file(plist, &launch_agent_plist(label, &self.command))
            }
            AutostartTarget::XdgDesktop { file } => {
                write_file(file, &xdg_desktop_entry(&self.command))
            }
        }
    }

    pub fn disable(&self) -> io::Result<()> {
        match &self.target {
            AutostartTarget::WindowsRun { key, value } => windows_run::delete(key, value),
            AutostartTarget::LaunchAgent { plist, .. }
            | AutostartTarget::XdgDesktop { file: plist } => match std::fs::remove_file(plist) {
                Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
                _ => Ok(()),
            },
        }
    }
}

/// What to run at login: `exe serve`, or on Windows `flintd.exe` (same server, no console
/// window) when it sits next to `exe` or `exe` is `flintd`. macOS and Linux ship `flint-daemon`
/// alone since beta.2; a `flintd` left next to it by beta.1 is ignored there.
pub fn login_command(exe: &Path) -> Vec<String> {
    let is_background = exe
        .file_stem()
        .is_some_and(|s| s.eq_ignore_ascii_case(BACKGROUND_EXE));
    if is_background {
        return vec![exe.to_string_lossy().to_string()];
    }
    if cfg!(windows) {
        let sibling = exe.with_file_name(format!("{BACKGROUND_EXE}.exe"));
        if sibling.is_file() {
            return vec![sibling.to_string_lossy().to_string()];
        }
    }
    vec![exe.to_string_lossy().to_string(), "serve".to_string()]
}

/// Compare two Windows command lines ignoring quotes, case and surrounding spaces.
fn same_command_line(a: &str, b: &str) -> bool {
    let norm = |s: &str| s.replace('"', "").trim().to_lowercase();
    norm(a) == norm(b)
}

fn write_file(path: &Path, contents: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, contents)
}

/// `"C:\path with spaces\flint-daemon.exe" serve`
pub fn windows_command_line(command: &[String]) -> String {
    command
        .iter()
        .map(|part| {
            if part.contains(' ') || part.is_empty() {
                format!("\"{part}\"")
            } else {
                part.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A LaunchAgent that runs the command once at login (no restart loop: if the daemon is
/// already running the second copy exits because of the instance lock).
pub fn launch_agent_plist(label: &str, command: &[String]) -> String {
    let args: String = command
        .iter()
        .map(|a| format!("        <string>{}</string>\n", xml_escape(a)))
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>{label}</string>
    <key>ProgramArguments</key>
    <array>
{args}    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>ProcessType</key>
    <string>Background</string>
</dict>
</plist>
"#,
        label = xml_escape(label)
    )
}

/// An XDG autostart entry for Linux desktops.
pub fn xdg_desktop_entry(command: &[String]) -> String {
    let exec = command
        .iter()
        .map(|a| {
            if a.contains([' ', '"', '\\']) {
                format!("\"{}\"", a.replace('\\', "\\\\").replace('"', "\\\""))
            } else {
                a.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "[Desktop Entry]\nType=Application\nName=FLint daemon\nExec={exec}\nX-GNOME-Autostart-enabled=true\nNoDisplay=true\n"
    )
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(windows)]
mod windows_run {
    use std::io;
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    pub fn get(key: &str, value: &str) -> Option<String> {
        RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey(key)
            .ok()?
            .get_value::<String, _>(value)
            .ok()
    }

    pub fn set(key: &str, value: &str, data: &str) -> io::Result<()> {
        let (k, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(key)?;
        k.set_value(value, &data.to_string())
    }

    pub fn delete(key: &str, value: &str) -> io::Result<()> {
        let Ok(k) = RegKey::predef(HKEY_CURRENT_USER)
            .open_subkey_with_flags(key, winreg::enums::KEY_SET_VALUE)
        else {
            return Ok(());
        };
        match k.delete_value(value) {
            Err(err) if err.kind() != io::ErrorKind::NotFound => Err(err),
            _ => Ok(()),
        }
    }
}

#[cfg(not(windows))]
mod windows_run {
    use std::io;

    pub fn get(_key: &str, _value: &str) -> Option<String> {
        None
    }

    pub fn set(_key: &str, _value: &str, _data: &str) -> io::Result<()> {
        Err(io::Error::new(io::ErrorKind::Unsupported, "Windows only"))
    }

    pub fn delete(_key: &str, _value: &str) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("flint_lifecycle_{name}_{}", ulid::Ulid::new()))
    }

    #[test]
    fn second_lock_on_the_same_folder_fails_until_the_first_is_dropped() {
        let dir = temp("lock");
        let first = InstanceLock::acquire(&dir).unwrap();
        let err = InstanceLock::acquire(&dir).unwrap_err().to_string();
        assert!(err.contains("already running"), "{err}");
        drop(first);
        InstanceLock::acquire(&dir).expect("lock is free again");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn launch_agent_runs_serve_at_login_without_a_restart_loop() {
        let cmd = vec![
            "/Applications/FLint/flint-daemon".to_string(),
            "serve".to_string(),
        ];
        let plist = launch_agent_plist(LAUNCH_AGENT_LABEL, &cmd);
        assert!(plist.contains("<string>dev.flint.daemon</string>"));
        assert!(plist.contains("<string>/Applications/FLint/flint-daemon</string>"));
        assert!(plist.contains("<string>serve</string>"));
        assert!(plist.contains("<key>RunAtLoad</key>\n    <true/>"));
        assert!(!plist.contains("KeepAlive"));
        let odd = launch_agent_plist("a&b", &["/x/<y>".to_string()]);
        assert!(odd.contains("a&amp;b") && odd.contains("/x/&lt;y&gt;"));
    }

    #[test]
    fn command_lines_are_quoted_for_paths_with_spaces() {
        let cmd = vec![
            r"C:\Users\Alex Smith\FLint\flint-daemon.exe".to_string(),
            "serve".to_string(),
        ];
        assert_eq!(
            windows_command_line(&cmd),
            r#""C:\Users\Alex Smith\FLint\flint-daemon.exe" serve"#
        );
        let desktop =
            xdg_desktop_entry(&["/opt/my apps/flint-daemon".to_string(), "serve".to_string()]);
        assert!(
            desktop.contains("Exec=\"/opt/my apps/flint-daemon\" serve\n"),
            "{desktop}"
        );
    }

    #[test]
    fn login_runs_the_windowless_daemon_when_installed() {
        let dir = temp("login");
        std::fs::create_dir_all(&dir).unwrap();
        let cli = dir.join(format!("flint-daemon{}", std::env::consts::EXE_SUFFIX));
        let bg = dir.join(format!("flintd{}", std::env::consts::EXE_SUFFIX));
        assert_eq!(
            login_command(&cli),
            vec![cli.to_string_lossy().to_string(), "serve".into()]
        );
        std::fs::write(&bg, b"").unwrap();
        if cfg!(windows) {
            assert_eq!(login_command(&cli), vec![bg.to_string_lossy().to_string()]);
        } else {
            // A beta.1 leftover flintd is not used on macOS / Linux.
            assert_eq!(
                login_command(&cli),
                vec![cli.to_string_lossy().to_string(), "serve".into()]
            );
        }
        assert_eq!(login_command(&bg), vec![bg.to_string_lossy().to_string()]);
        assert!(same_command_line(
            r#""C:\Users\Ann\AppData\Local\Programs\FLint\flintd.exe""#,
            r"c:\users\ann\appdata\local\programs\flint\flintd.exe"
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn file_based_autostart_round_trips() {
        let dir = temp("autostart");
        for target in [
            AutostartTarget::LaunchAgent {
                plist: dir.join("LaunchAgents").join("dev.flint.daemon.plist"),
                label: LAUNCH_AGENT_LABEL.to_string(),
            },
            AutostartTarget::XdgDesktop {
                file: dir.join("autostart").join("flint-daemon.desktop"),
            },
        ] {
            let a = Autostart {
                target,
                command: vec!["/x/flint-daemon".into(), "serve".into()],
            };
            assert!(!a.is_enabled());
            a.enable().unwrap();
            assert!(a.is_enabled());
            a.disable().unwrap();
            assert!(!a.is_enabled());
            a.disable().expect("disabling twice is fine");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Uses a throwaway key, never the real `Run` key.
    #[cfg(windows)]
    #[test]
    fn windows_registry_autostart_round_trips() {
        let key = format!(r"Software\FLintTest\{}", ulid::Ulid::new());
        let a = Autostart {
            target: AutostartTarget::WindowsRun {
                key: key.clone(),
                value: AUTOSTART_NAME.into(),
            },
            command: vec![
                r"C:\Program Files\FLint\flint-daemon.exe".into(),
                "serve".into(),
            ],
        };
        assert!(!a.is_enabled());
        a.enable().unwrap();
        assert!(a.is_enabled());
        assert_eq!(
            windows_run::get(&key, AUTOSTART_NAME).as_deref(),
            Some(r#""C:\Program Files\FLint\flint-daemon.exe" serve"#)
        );
        a.disable().unwrap();
        assert!(!a.is_enabled());
        let _ = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
            .delete_subkey_all(r"Software\FLintTest");
    }
}
