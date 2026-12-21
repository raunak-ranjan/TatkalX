#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
fn main() {
    let is_native_host = std::env::args()
        .skip(1)
        .any(|arg| arg == "--native-messaging-host" || arg.starts_with("chrome-extension://"));

    if is_native_host {
        if let Some(app_data) = dirs_app_data_dir() {
            let db_path = app_data.join("tatkalx.sqlite3");
            if let Err(err) = tatkalx_lib::native_host::run_stdio_loop(&db_path) {
                eprintln!("TatkalX native host error: {err}");
                std::process::exit(1);
            }
        }
        return;
    }

    tatkalx_lib::run()
}

fn dirs_app_data_dir() -> Option<std::path::PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("APPDATA").map(|p| std::path::PathBuf::from(p).join("com.tatkalx.desktop"))
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME")
            .map(|p| std::path::PathBuf::from(p).join(".local/share/com.tatkalx.desktop"))
    }
}
