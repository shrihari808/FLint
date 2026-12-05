//! Library half of `flint-daemon`: the localhost API server and the helpers the CLI shares
//! with it. The binary (`main.rs`) is a thin CLI on top.

pub mod lifecycle;
pub mod profile;
pub mod server;
pub mod store;
pub mod watcher;

use anyhow::Context;
use directories::ProjectDirs;
use flint_core::PeerEnvironment;
use flint_sync::NetworkMode;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// FLint's local storage directory: the `--data-dir` override, else the OS app-data folder:
/// `%LOCALAPPDATA%\FLint\FLint\data` on Windows, `~/Library/Application Support/dev.FLint.FLint`
/// on macOS, `~/.local/share/flint` on Linux.
pub fn resolve_data_dir(override_dir: Option<PathBuf>) -> PathBuf {
    if let Some(dir) = override_dir {
        return dir;
    }
    if let Some(proj) = ProjectDirs::from("dev", "FLint", "FLint") {
        return proj.data_local_dir().to_path_buf();
    }
    PathBuf::from(".flint-data")
}

/// The environment record this machine publishes into each session (`peers/<node_id>/env`).
pub fn local_peer_env(
    node_id: String,
    display_name: &str,
    installed_plugins: Vec<String>,
) -> PeerEnvironment {
    PeerEnvironment {
        author_id: None,
        node_sig: None,
        node_id,
        display_name: display_name.to_string(),
        fl_version: None,
        installed_plugins,
        updated_at: unix_now(),
    }
}

/// How to run the API server (`flint-daemon serve` and `flintd`).
#[derive(Debug, Clone)]
pub struct ServeOptions {
    pub data_dir: PathBuf,
    pub log_dir: PathBuf,
    pub port: Option<u16>,
    pub local_only: bool,
    pub scan_plugins: bool,
    /// Print where the server is listening (for a terminal; `flintd` has none).
    pub print_banner: bool,
}

/// Run the API server until Ctrl+C or `POST /shutdown`. Logs go to the terminal (if any) and
/// to daily files in `log_dir`; startup errors are logged too, so a daemon started without a
/// console (`flintd`, login items) still leaves a trace.
pub async fn run_serve(opts: ServeOptions) -> anyhow::Result<()> {
    let _log_guard = init_logging(&opts.log_dir)?;
    let result = serve_until_stopped(&opts).await;
    if let Err(err) = &result {
        tracing::error!("flint-daemon stopped with an error: {err:#}");
    }
    result
}

async fn serve_until_stopped(opts: &ServeOptions) -> anyhow::Result<()> {
    let mut config = server::ServerConfig::new(&opts.data_dir);
    config.log_dir = opts.log_dir.clone();
    config.port = opts.port;
    config.scan_plugins = opts.scan_plugins;
    if opts.local_only {
        config.network = NetworkMode::LocalOnly;
    }
    let server = server::start(config).await?;
    tracing::info!(
        "flint-daemon {} serving on http://{} (node {})",
        env!("CARGO_PKG_VERSION"),
        server.addr,
        server.node().node_id()
    );
    if opts.print_banner {
        println!(
            "flint-daemon {} serving on http://{}",
            env!("CARGO_PKG_VERSION"),
            server.addr
        );
        println!("Node ID:   {}", server.node().node_id());
        println!(
            "Discovery: {} (port + token for clients)",
            opts.data_dir
                .join(flint_core::api::DAEMON_INFO_FILE)
                .display()
        );
        println!("Logs:      {}", opts.log_dir.display());
        println!("Stop with Ctrl+C or POST /shutdown.");
    }

    tokio::select! {
        _ = tokio::signal::ctrl_c() => server.request_shutdown(),
        // `pkill`, `launchctl bootout` and logout send SIGTERM on macOS / Linux: shut down
        // cleanly too, so daemon.json doesn't point clients at a dead port.
        _ = terminate_signal() => server.request_shutdown(),
        // Woken by POST /shutdown as well: wait() below returns right away then.
        _ = server.stopped() => {}
    }
    tracing::info!("shutting down");
    server.wait().await
}

/// Resolves when the process gets SIGTERM (never on Windows, which has no such signal).
async fn terminate_signal() {
    #[cfg(unix)]
    {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
                return;
            }
            Err(err) => tracing::warn!("cannot listen for SIGTERM: {err}"),
        }
    }
    std::future::pending::<()>().await
}

/// Log to the terminal and to a daily log file in `log_dir` (the last
/// [`lifecycle::LOG_FILES_KEPT`] are kept). FLint's own messages at INFO, dependencies at WARN.
fn init_logging(log_dir: &Path) -> anyhow::Result<tracing_appender::non_blocking::WorkerGuard> {
    use tracing_subscriber::filter::Targets;
    use tracing_subscriber::prelude::*;

    std::fs::create_dir_all(log_dir)
        .with_context(|| format!("cannot create log folder {}", log_dir.display()))?;
    let file = tracing_appender::rolling::Builder::new()
        .rotation(tracing_appender::rolling::Rotation::DAILY)
        .filename_prefix("flint-daemon")
        .filename_suffix("log")
        .max_log_files(lifecycle::LOG_FILES_KEPT)
        .build(log_dir)
        .context("cannot open the log file")?;
    let (file_writer, guard) = tracing_appender::non_blocking(file);
    let filter = Targets::new()
        .with_default(tracing::Level::WARN)
        .with_target("flint_daemon", tracing::Level::INFO)
        .with_target("flintd", tracing::Level::INFO)
        .with_target("flint_sync", tracing::Level::INFO);
    tracing_subscriber::registry()
        .with(tracing_subscriber::fmt::layer().with_target(false))
        .with(
            tracing_subscriber::fmt::layer()
                .with_ansi(false)
                .with_writer(file_writer),
        )
        .with(filter)
        .init();
    // A daemon started at login has no terminal: without this, a panic in a background task
    // (which ends only that task) would leave no trace anywhere.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        tracing::error!(
            "panic in thread {}: {info}",
            thread.name().unwrap_or("unnamed")
        );
        default_hook(info);
    }));
    Ok(guard)
}

pub(crate) fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
