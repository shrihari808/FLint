//! `flintd`: the FLint daemon without a console window.
//!
//! Same server as `flint-daemon serve`, but built as a Windows GUI-subsystem program so that
//! starting it at login (or from the plugin) doesn't open a terminal window. It takes no
//! options: the data folder is the default one, or `FLINT_DATA_DIR` (the plugin honours the
//! same variable). Any arguments (e.g. a leading `serve`) are ignored.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let custom = std::env::var_os("FLINT_DATA_DIR").map(std::path::PathBuf::from);
    let custom_data_dir = custom.is_some();
    let data_dir = flint_daemon::resolve_data_dir(custom);
    let log_dir = flint_daemon::lifecycle::log_dir(&data_dir, custom_data_dir);
    flint_daemon::run_serve(flint_daemon::ServeOptions {
        data_dir,
        log_dir,
        port: None,
        local_only: false,
        scan_plugins: true,
        print_banner: false,
    })
    .await
}
