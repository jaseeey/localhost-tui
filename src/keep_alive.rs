use std::path::Path;
use std::process::Command;

use localhost_core::remote::{Client, shared};

use crate::connection::describe;

/// Stays connected to the daemon as the app would, so it stops no Service when another client disconnects. Returns only
/// once the connection can't be made or is lost.
pub async fn run(storage_root: &Path, daemon: Option<Command>) -> Result<(), String> {
    let remote = shared::connect(storage_root, Client::App, daemon).await.map_err(|err| describe(&err))?;
    remote.closed().await;
    Err("The connection to localhost closed.".into())
}
