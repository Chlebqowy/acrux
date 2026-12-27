//! Binary entry point.
//!
//! ```text
//! cargo run                          # built-in config from src/setup.rs
//! cargo run -- --config my.ron       # config file (falls back to built-in on error)
//! cargo run -- --dump-config         # print the built-in config as a starting point
//! ```

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use acrux::config::Config;
use acrux::error::{Result, panic};
use acrux::palette::UserPalette;
use acrux::theme::Theme;
use acrux::{setup, window};

const HELP: &str = "\
usage: acrux-ai [--config <file>] [--dump-config] [--restart]

Started again while it runs, Acrux opens another window.

  -c, --config <file>  load a RON config file
      --dump-config    print the built-in config and exit
      --restart        ask the running Acrux to restart when idle, and exit
      --screen           Linux X11 screen controls (run alone for usage)
  -h, --help           show this help";

/// The help, with this app's own command name.
fn help() -> String {
    HELP.replace("acrux-ai", acrux::APP_ID)
}

pub fn main() -> ExitCode {
    acrux::restart::remember_exe();
    let mut config_path = None;
    let mut window = None;
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_string_lossy().as_ref() {
            "-h" | "--help" => {
                println!("{}", help());
                return ExitCode::SUCCESS;
            }
            #[cfg(target_os = "linux")]
            "--isolated-bridge" => {
                return match acrux::orbit::remote::sandbox::worker(args) {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(error) => {
                        eprintln!("Isolated bridge failed: {error}");
                        ExitCode::FAILURE
                    }
                };
            }
            #[cfg(target_os = "linux")]
            "--screen" => {
                use std::os::unix::process::CommandExt;
                let error = std::process::Command::new("/usr/bin/python3")
                    .args(["-I", "-c", include_str!("screen.py")])
                    .args(args)
                    .exec();
                eprintln!("Cannot launch screen control: {error}");
                return ExitCode::FAILURE;
            }
            "--restart" => {
                return match acrux::restart::request() {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(error) => {
                        eprintln!("error: {error}");
                        ExitCode::FAILURE
                    }
                };
            }
            "--dump-config" => {
                // Every theme key with its effective style (built-in < palette < setup).
                let mut config = setup::config();
                let mut theme = Theme::default();
                theme.merge(&UserPalette::load_user(acrux::APP_ID).0.under(&config.theme));
                config.theme = theme;
                return match config.to_text() {
                    Ok(text) => {
                        println!("{text}");
                        ExitCode::SUCCESS
                    }
                    Err(error) => {
                        eprintln!("error: {error}");
                        ExitCode::FAILURE
                    }
                };
            }
            "-c" | "--config" => match args.next() {
                Some(path) => config_path = Some(PathBuf::from(path)),
                None => {
                    eprintln!("{} needs a file path\n\n{}", arg.to_string_lossy(), help());
                    return ExitCode::from(2);
                }
            },
            // Set by another window (`acrux::windows`), so not in the help.
            acrux::restart::WINDOW_ARG => window = args.next().and_then(|id| id.to_str()?.parse().ok()),
            other => {
                eprintln!("unknown argument `{other}`\n\n{}", help());
                return ExitCode::from(2);
            }
        }
    }

    apphost::memory::limit_heaps();
    // From here on panics are recorded and shown in the error popup. Panics nobody caught
    // (outside components and hooks) are printed after the window closes.
    panic::install();
    if let Some(dir) = acrux::state_dir() {
        acrux::crash::install(&dir);
    }
    if std::env::var_os("ACRUX_DEMO").is_none_or(|value| value.is_empty()) {
        if let Err(error) = acrux::event_log::install() {
            eprintln!("Couldn't open Acrux event log: {error}");
        }
        // Before anything reads the settings: the tabs are the window's own.
        if let Err(error) = acrux::windows::claim(window) {
            eprintln!("Windows won't know of each other: {error}");
        }
    }
    let outcome = std::panic::catch_unwind(|| run(config_path.as_deref()));
    for report in panic::drain() {
        eprintln!("{report}");
    }
    let restart = acrux::restart::relaunch_if_asked();
    if let Err(error) = &restart {
        eprintln!("error: couldn't restart: {error}");
    }
    match outcome {
        Ok(Ok(())) if restart.is_ok() => ExitCode::SUCCESS,
        Ok(Ok(())) => ExitCode::FAILURE,
        Ok(Err(error)) => {
            eprintln!("error: {error}");
            ExitCode::FAILURE
        }
        Err(_) => ExitCode::from(101),
    }
}

fn run(config_path: Option<&Path>) -> Result<()> {
    let (mut config, load_error) = match config_path {
        None => (setup::config(), None),
        Some(path) => match Config::load(path) {
            Ok(config) => (config, None),
            Err(error) => (setup::config(), Some(error)),
        },
    };
    // The user's chezmoi palette (~/.config/<package name>/theme.toml): egui's visuals, plus
    // the role keys between the built-in theme and the config file's own `theme` overrides.
    let (palette, palette_error) = UserPalette::load_user(acrux::APP_ID);
    config.theme = palette.under(&config.theme);
    let mut app = setup::try_build(config)?.with_visuals(palette.visuals());
    if let Some(error) = load_error {
        app.report(error.context("config not loaded, using the built-in one").warning());
    }
    if let Some(error) = palette_error {
        app.report(error);
    }
    window::run(app)
}
