#![cfg_attr(windows, windows_subsystem = "windows")]
//! CAL42 on Windows (Win32 host) and Linux (egui host).

fn main() {
    let app = match cal42::CalApp::open_default() {
        Ok(app) => app,
        Err(error) => {
            eprintln!("CAL42: {error}");
            std::process::exit(1);
        }
    };
    #[cfg(windows)]
    win42::pane::run(Box::new(app));
    #[cfg(not(windows))]
    egui42::pane::run(Box::new(app));
}
