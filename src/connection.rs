use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use localhost_core::remote::{Client, shared};
use localhost_core::{Link, LocalhostError, ProjectLibrary, ServiceManagerOptions, Targets};

/// The localhost release whose library, and so whose protocol, this program is built with.
pub const SUPPORTED_VERSION: &str = "0.6.1";

/// Makes the command that starts the daemon of a storage root, or `None` if localhost isn't installed.
pub type DaemonCommand = fn(&Path) -> Option<Command>;

/// Reaches this machine's Services through the shared daemon, starting it with `daemon` when none is running.
pub fn open_targets(library: Arc<ProjectLibrary>, storage_root: &Path, daemon: DaemonCommand) -> Targets {
    let root = storage_root.to_path_buf();
    Targets::open(
        library,
        storage_root,
        ServiceManagerOptions::default(),
        Box::new(move |target| {
            if !target.is_this_machine() {
                return Link::Unavailable("Open the localhost app to use Projects on other machines.".into());
            }
            let root = root.clone();
            Link::Remote(Box::pin(async move { shared::connect(&root, Client::Cli, daemon(&root)).await }))
        }),
    )
}

pub fn daemon_command(storage_root: &Path) -> Option<Command> {
    let mut command = Command::new(installed_localhost()?);
    command.arg("daemon").arg(storage_root);
    Some(command)
}

/// What to tell the user about `error`.
pub fn describe(error: &LocalhostError) -> String {
    match error {
        LocalhostError::IncompatibleCore { version } => {
            format!("localhost {version} is running, but this localhost-tui supports {SUPPORTED_VERSION}.")
        }
        LocalhostError::CoreUnavailable(_) if installed_localhost().is_none() => {
            "localhost isn't installed. Get it from https://www.getlocalhost.app".into()
        }
        _ => error.message(),
    }
}

fn installed_localhost() -> Option<PathBuf> {
    find_localhost(std::env::var_os("PATH").as_deref(), &std::env::home_dir()?)
}

/// The `localhost` command, on `path` or in `~/.local/bin`, which a systemd user service may not have on its `PATH`.
pub fn find_localhost(path: Option<&OsStr>, home: &Path) -> Option<PathBuf> {
    path.map(|path| std::env::split_paths(path).collect::<Vec<_>>())
        .unwrap_or_default()
        .into_iter()
        .chain([home.join(".local/bin")])
        .map(|folder| folder.join("localhost"))
        .find(|candidate| candidate.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn install(folder: &Path) -> PathBuf {
        std::fs::create_dir_all(folder).unwrap();
        let command = folder.join("localhost");
        std::fs::write(&command, "").unwrap();
        command
    }

    #[test]
    fn finds_localhost_on_the_path_before_the_home_folder() {
        let home = tempfile::tempdir().unwrap();
        let bin = home.path().join("bin");
        let on_path = install(&bin);
        install(&home.path().join(".local/bin"));
        assert_eq!(find_localhost(Some(bin.as_os_str()), home.path()), Some(on_path));
    }

    #[test]
    fn falls_back_to_local_bin() {
        let home = tempfile::tempdir().unwrap();
        let in_home = install(&home.path().join(".local/bin"));
        assert_eq!(find_localhost(Some(OsStr::new("/nowhere")), home.path()), Some(in_home));
    }

    #[test]
    fn finds_nothing_when_it_is_not_installed() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(find_localhost(None, home.path()), None);
    }
}
