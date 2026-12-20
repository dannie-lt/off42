//! COM42 for Windows (Win32 host) and Linux (egui host): calls and chats on the com.off42.cc relay. The hosts pass
//! command-line join links to `PaneApp::open_args`.
#![cfg_attr(windows, windows_subsystem = "windows")]

fn main() {
    let app = match com42::ComApp::open_default() {
        Ok(app) => app,
        Err(e) => {
            eprintln!("COM42: {e}");
            std::process::exit(1);
        }
    };
    #[cfg(windows)]
    win42::pane::run(Box::new(app));
    #[cfg(not(windows))]
    egui42::pane::run(Box::new(app));
}
