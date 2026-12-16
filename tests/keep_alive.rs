mod common;

use std::time::Duration;

use common::{Daemon, wait_for};
use localhost_core::remote::Client;
use localhost_core::{Origin, ServiceState};
use localhost_tui::keep_alive;
use tokio::task::JoinHandle;

#[tokio::test(flavor = "multi_thread")]
async fn services_survive_their_agent_while_the_keep_alive_runs() {
    let daemon = Daemon::start();
    let web = daemon.add_project("shop", &[("web", "sleep 1000")]).services[0].id;
    let keep_alive = start_keep_alive(&daemon).await;
    let watcher = daemon.connect(Client::Cli).await;
    let agent = daemon.connect(Client::Agent).await;

    agent.start(web, None, Origin::Agent).await.unwrap();
    wait_for(&watcher, web, ServiceState::Running).await;
    drop(agent);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(watcher.status(web).state, ServiceState::Running);

    keep_alive.abort();
    wait_for(&watcher, web, ServiceState::Stopped).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_keep_alive_fails_when_the_daemon_goes_away() {
    let mut daemon = Daemon::start();
    let keep_alive = start_keep_alive(&daemon).await;

    daemon.stop();

    let outcome = tokio::time::timeout(common::PATIENCE, keep_alive).await.unwrap().unwrap();
    assert!(outcome.is_err());
}

/// Runs the keep-alive and gives it time to connect.
async fn start_keep_alive(daemon: &Daemon) -> JoinHandle<Result<(), String>> {
    let root = daemon.root().to_path_buf();
    let keep_alive = tokio::spawn(async move { keep_alive::run(&root, None).await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!keep_alive.is_finished());
    keep_alive
}
