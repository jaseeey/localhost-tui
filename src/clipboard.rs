use std::io::Write;
use std::process::{Command, Stdio};

use crossterm::clipboard::CopyToClipboard;
use crossterm::execute;

/// Copies `text`, through the desktop's clipboard command if it has one, and through the terminal, which also works over
/// SSH but which some terminals ignore.
pub fn copy(text: &str) -> std::io::Result<()> {
    if let Some(command) = clipboard_command() {
        let text = text.to_string();
        std::thread::spawn(move || pipe(command, &text));
    }
    execute!(std::io::stdout(), CopyToClipboard::to_clipboard_from(text))
}

fn clipboard_command() -> Option<Command> {
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return Some(Command::new("wl-copy"));
    }
    std::env::var_os("DISPLAY")?;
    let mut command = Command::new("xclip");
    command.args(["-selection", "clipboard"]);
    Some(command)
}

/// Runs `command` with `text` as its input. It may not be installed, which leaves the copy to the terminal.
fn pipe(mut command: Command, text: &str) {
    let spawned = command.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    let Ok(mut child) = spawned else { return };
    if let Some(mut input) = child.stdin.take() {
        let _ = input.write_all(text.as_bytes());
    }
    let _ = child.wait();
}
