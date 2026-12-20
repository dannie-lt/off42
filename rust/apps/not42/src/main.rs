#![cfg_attr(windows, windows_subsystem = "windows")]
//! NOT42 for Windows (Win32 host) and Linux (egui host).

fn main() {
    let app = match not42::NotApp::open_default() {
        Ok(app) => app,
        Err(error) => {
            eprintln!("NOT42: {error}");
            std::process::exit(1);
        }
    };
    #[cfg(windows)]
    win42::pane::run(Box::new(app));
    #[cfg(not(windows))]
    egui42::pane::run(Box::new(app));
}
