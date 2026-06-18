use std::process::ExitCode;

use aer_cli::Cli;
use aer_cli::run_cli;
use clap::Parser;

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run_cli(cli) {
        Ok(code) => ExitCode::from(code),
        Err(err) => {
            eprintln!("{err}");
            ExitCode::from(1)
        }
    }
}
