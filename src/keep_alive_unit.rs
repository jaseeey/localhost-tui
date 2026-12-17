use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::process::Command;
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinHandle;

use crate::app::KeepAlive;

const UNIT_NAME: &str = "localhost-tui.service";
const UNIT_TEXT: &str = include_str!("../systemd/localhost-tui.service");
const CHECK_INTERVAL: Duration = Duration::from_secs(10);
const FINISH_LIMIT: Duration = Duration::from_secs(5);

/// The keep-alive as a systemd user service, switched and watched on a task of its own.
pub struct KeepAliveUnit {
    orders: UnboundedSender<bool>,
    updates: UnboundedReceiver<Update>,
    task: JoinHandle<()>,
}

/// What became of the service.
pub enum Update {
    Status(KeepAlive),
    Failed(String),
}

impl KeepAliveUnit {
    /// Starts watching the service. Turning it on has it run this program, from where it is now.
    pub fn watch() -> KeepAliveUnit {
        // Read now, since replacing the program while it runs changes the answer.
        let program = std::env::current_exe().map_err(|err| err.to_string());
        let (orders, received_orders) = mpsc::unbounded_channel();
        let (sender, updates) = mpsc::unbounded_channel();
        let task = tokio::spawn(follow_orders(program, received_orders, sender));
        KeepAliveUnit { orders, updates, task }
    }

    /// Turns the service on or off, both now and at login, without waiting for it.
    pub fn turn(&self, is_on: bool) {
        let _ = self.orders.send(is_on);
    }

    /// Waits for news of the service.
    pub async fn next(&mut self) -> Option<Update> {
        self.updates.recv().await
    }

    /// Lets a change that was just asked for finish.
    pub async fn finish(self) {
        drop(self.orders);
        let _ = tokio::time::timeout(FINISH_LIMIT, self.task).await;
    }
}

/// Carries out one order at a time, and checks the service after each and now and then.
async fn follow_orders(
    program: Result<PathBuf, String>,
    mut orders: UnboundedReceiver<bool>,
    updates: UnboundedSender<Update>,
) {
    loop {
        let _ = updates.send(Update::Status(read_status().await));
        let order = tokio::select! {
            order = orders.recv() => order,
            _ = tokio::time::sleep(CHECK_INTERVAL) => continue,
        };
        let Some(is_on) = order else { return };
        let outcome = if is_on { turn_on(&program).await } else { turn_off().await };
        if let Err(problem) = outcome {
            let state = if is_on { "on" } else { "off" };
            let _ = updates.send(Update::Failed(format!("Couldn't turn the keep-alive {state}: {problem}")));
        }
    }
}

async fn read_status() -> KeepAlive {
    match Command::new("systemctl").args(["--user", "is-active", UNIT_NAME]).output().await {
        Ok(output) => describe_status(String::from_utf8_lossy(&output.stdout).trim()),
        Err(_) => KeepAlive::Unavailable,
    }
}

/// Reads the state systemd gives. It gives none when it can't be reached.
fn describe_status(state: &str) -> KeepAlive {
    match state {
        "" => KeepAlive::Unavailable,
        "active" => KeepAlive::On,
        // It waits here between attempts when it can't reach localhost.
        "activating" => KeepAlive::Restarting,
        _ => KeepAlive::Off,
    }
}

async fn turn_on(program: &Result<PathBuf, String>) -> Result<(), String> {
    let program = program.clone()?;
    let path = unit_path().ok_or("there is no home folder.")?;
    let installing = tokio::task::spawn_blocking(move || {
        install(&path, &program).map_err(|err| format!("{}: {err}", path.display()))
    });
    installing.await.map_err(|err| err.to_string())??;
    systemctl(&["daemon-reload"]).await?;
    systemctl(&["enable", "--now", UNIT_NAME]).await
}

/// Where systemd looks for a user's own services.
fn unit_path() -> Option<PathBuf> {
    let config_home = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|path| path.is_absolute());
    let config_home = config_home.or_else(|| Some(std::env::home_dir()?.join(".config")))?;
    Some(config_home.join("systemd/user").join(UNIT_NAME))
}

/// Writes the service file, or points the one that is there at `program` and leaves the rest of it alone.
fn install(path: &Path, program: &Path) -> std::io::Result<()> {
    let current = match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(err) if err.kind() == ErrorKind::NotFound => None,
        Err(err) => return Err(err),
    };
    let text = point_at(current.as_deref().unwrap_or(UNIT_TEXT), program)?;
    if current.as_ref() == Some(&text) {
        return Ok(());
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(path, text)
}

fn point_at(text: &str, program: &Path) -> std::io::Result<String> {
    let program = program.to_str().ok_or_else(|| std::io::Error::other("this program's path isn't valid text"))?;
    let program = program.replace('\\', r"\\").replace('"', r#"\""#).replace('%', "%%");
    let command = format!("ExecStart=\"{program}\" keep-alive");
    let is_command = |line: &str| line.starts_with("ExecStart=") && line.trim_end().ends_with(" keep-alive");
    let lines = text.lines().map(|line| if is_command(line) { command.as_str() } else { line });
    Ok(lines.flat_map(|line| [line, "\n"]).collect())
}

async fn turn_off() -> Result<(), String> {
    systemctl(&["disable", "--now", UNIT_NAME]).await
}

async fn systemctl(arguments: &[&str]) -> Result<(), String> {
    let output = Command::new("systemctl").arg("--user").args(arguments).output().await;
    let output = output.map_err(|err| format!("systemctl: {err}"))?;
    if output.status.success() {
        return Ok(());
    }
    let problem = String::from_utf8_lossy(&output.stderr).trim().to_string();
    Err(if problem.is_empty() { format!("systemctl: {}", output.status) } else { problem })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_states_systemd_gives() {
        for (state, expected) in [
            ("active", KeepAlive::On),
            ("activating", KeepAlive::Restarting),
            ("inactive", KeepAlive::Off),
            ("failed", KeepAlive::Off),
            ("", KeepAlive::Unavailable),
        ] {
            assert_eq!(describe_status(state), expected, "{state}");
        }
    }

    #[test]
    fn installs_a_service_that_runs_this_program() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("systemd/user/localhost-tui.service");

        install(&path, Path::new("/opt/my 100% \"tools\"/localhost-tui")).unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("\nExecStart=\"/opt/my 100%% \\\"tools\\\"/localhost-tui\" keep-alive\n"), "{text}");
        assert_eq!(text.matches("ExecStart=").count(), 1);
        assert!(text.contains("KillMode=process") && text.contains("WantedBy=default.target"));
    }

    #[test]
    fn keeps_the_users_changes_to_the_service() {
        let home = tempfile::tempdir().unwrap();
        let path = home.path().join("localhost-tui.service");
        std::fs::write(&path, "[Service]\nExecStart=/old/localhost-tui keep-alive\nRestartSec=60\n").unwrap();

        install(&path, Path::new("/new/localhost-tui")).unwrap();

        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text, "[Service]\nExecStart=\"/new/localhost-tui\" keep-alive\nRestartSec=60\n");
    }
}
