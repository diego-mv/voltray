#![windows_subsystem = "windows"]

mod config;
mod demo;
mod domain;
mod estimate;
mod i18n;
mod monitor;
mod sources;
mod system;
mod ui;

fn main() {
    match std::env::args().nth(1).as_deref() {
        // Writes to a redirected or piped stdout; a GUI process has no console.
        Some("--probe") => probe(),
        #[cfg(debug_assertions)]
        Some("--render") => ui::render(std::env::args().nth(2).unwrap_or_default().as_ref()),
        Some("--demo") => _ = ui::run(demo::poll, config::Config { ephemeral: true, ..Default::default() }),
        _ => _ = ui::run(sources::poll, config::Config::load()),
    }
}

fn probe() {
    for r in sources::poll() {
        println!("{r:?}");
    }
    let (commands, receiver) = std::sync::mpsc::channel();
    let everything = monitor::Need { live: true, net: true, processes: true, disks: true, audio: true };
    _ = commands.send(monitor::Command::Need(everything));
    let mut samples = 0;
    monitor::run(receiver, |snapshot| {
        samples += 1;
        if samples == 5 {
            println!("{snapshot:#?}");
        }
        samples < 5
    });
}
