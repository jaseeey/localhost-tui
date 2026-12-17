mod common;

use std::time::Duration;

use common::{Daemon, PATIENCE, wait_for};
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
    let agent_left = async {
        while watcher.agent_count().await.unwrap() > 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(PATIENCE, agent_left).await.unwrap();

    keep_alive.abort();
    wait_for(&watcher, web, ServiceState::Stopped).await;
    // The keep-alive leaving stopped it, as the app leaving would, and not the agent.
    assert_eq!(watcher.status(web).run.unwrap().stop_origin, Some(Origin::MainWindow));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_keep_alive_fails_when_the_daemon_goes_away() {
    let mut daemon = Daemon::start();
    let keep_alive = start_keep_alive(&daemon).await;

    daemon.stop();

    let outcome = tokio::time::timeout(PATIENCE, keep_alive).await.unwrap().unwrap();
    assert!(outcome.is_err());
}

/// Runs the keep-alive, already connected.
async fn start_keep_alive(daemon: &Daemon) -> JoinHandle<Result<(), String>> {
    let remote = keep_alive::connect(daemon.root(), None).await.unwrap();
    tokio::spawn(keep_alive::stay(remote))
}
