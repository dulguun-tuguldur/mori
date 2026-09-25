// ABOUTME: Entry point for the mori binary.
// ABOUTME: Parses arguments, runs the CLI, and prints errors as "mori: ...".

use std::process::ExitCode;

use clap::Parser;

fn main() -> ExitCode {
    let cli = mori::cli::Cli::parse();
    match mori::cli::run(cli) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("mori: {err:#}");
            ExitCode::FAILURE
        }
    }
}
