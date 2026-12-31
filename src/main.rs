#![windows_subsystem = "windows"]

mod config;
mod demo;
mod domain;
mod estimate;
mod i18n;
mod monitor;
mod screens;
mod sensor;
mod shortcuts;
mod sign;
mod sources;
mod system;
mod ui;
mod update;

fn main() {
    match std::env::args().nth(1).as_deref() {
        // Writes to a redirected or piped stdout; a GUI process has no console.
        Some("--probe") => probe(),
        Some("--check-update") => std::process::exit(update::check()),
        Some("--shortcut") => shortcuts::serve(&std::env::args().skip(2).collect::<Vec<_>>()),
        Some("--sensor") => sensor::serve(),
        Some("--sensor-enable") => finish(sensor::enable()),
        Some("--sensor-remove") => finish(sensor::remove()),
        #[cfg(debug_assertions)]
        Some("--render") => {
            let args: Vec<String> = std::env::args().skip(2).collect();
            let spanish = args.get(1).is_some_and(|l| l == "es");
            let language = if spanish { i18n::Language::Spanish } else { i18n::Language::English };
            ui::render(args.first().map_or("", String::as_str).as_ref(), language);
        }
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

/// Reports the failed step to the panel through the exit code.
fn finish(result: Result<(), sensor::Failure>) {
    std::process::exit(result.err().map_or(0, |failure| failure as i32));
}
