//! Executable entry point for the `koma-vm` binary.

use crate::cli::run_cli;

fn main() {
    if let Err(err) = run_cli(std::env::args().skip(1)) {
        eprintln!("koma-vm error: {err}");
        std::process::exit(1);
    }
}