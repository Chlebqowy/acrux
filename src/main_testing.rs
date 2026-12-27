//! Acrux Testing's entry point: Acrux's own `main`, under another binary name (see Cargo.toml).

use std::process::ExitCode;

#[path = "main.rs"]
mod app;

fn main() -> ExitCode {
    app::main()
}
