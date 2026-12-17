use std::path::Path;
use std::process::Command;

use localhost_core::remote::{Client, Remote, shared};

use crate::connection::describe;

/// Stays connected to the daemon, so it keeps Services running. Returns only once the connection can't be made or is
/// lost.
pub async fn run(storage_root: &Path, daemon: Option<Command>) -> Result<(), String> {
    stay(connect(storage_root, daemon).await?).await
}

/// Connects to the daemon as the app would, so it stops no Service when another client disconnects.
pub async fn connect(storage_root: &Path, daemon: Option<Command>) -> Result<Remote, String> {
    shared::connect(storage_root, Client::App, daemon).await.map_err(|err| describe(&err))
}

/// Keeps a connection open until it is lost.
pub async fn stay(remote: Remote) -> Result<(), String> {
    remote.closed().await;
    Err("The connection to localhost closed.".into())
}
