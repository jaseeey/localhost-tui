use std::process::ExitCode;

use localhost_core::default_storage_root;
use localhost_tui::{connection, keep_alive, runtime};

const USAGE: &str = "\
Usage: localhost-tui [command]

Without a command, opens the terminal interface.

Commands:
  keep-alive       Keep Services running while no localhost window or agent is open

Options:
  -h, --help       Show this help
  -V, --version    Show the version";

#[tokio::main]
async fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let storage_root = default_storage_root();
    let outcome = match arguments.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [] => runtime::run(&storage_root).await,
        ["keep-alive"] => keep_alive::run(&storage_root, connection::daemon_command(&storage_root)).await,
        ["-h" | "--help"] => {
            println!("{USAGE}");
            Ok(())
        }
        ["-V" | "--version"] => {
            println!("localhost-tui {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("localhost-tui: {message}");
            ExitCode::FAILURE
        }
    }
}
