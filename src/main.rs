#![windows_subsystem = "windows"]

mod config;
mod demo;
mod domain;
mod i18n;
mod sources;
mod system;
mod ui;

fn main() {
    match std::env::args().nth(1).as_deref() {
        // Writes to a redirected or piped stdout; a GUI process has no console.
        Some("--probe") => {
            for r in sources::poll() {
                println!("{r:?}");
            }
        }
        Some("--demo") => _ = ui::run(demo::poll, config::Config { ephemeral: true, ..Default::default() }),
        _ => _ = ui::run(sources::poll, config::Config::load()),
    }
}
