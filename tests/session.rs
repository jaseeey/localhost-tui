mod common;

use std::sync::Arc;

use common::{Daemon, PATIENCE, open_library, wait_for};
use localhost_core::remote::Client;
use localhost_core::{Id, Origin, ServiceState};
use localhost_tui::app::{Action, App};
use localhost_tui::session::Session;

async fn open(daemon: &Daemon) -> Session {
    Session::open(Arc::new(open_library(daemon.root())), daemon.root(), |_| None).await.unwrap()
}

/// Applies updates until `condition` holds.
async fn until(session: &mut Session, what: &str, mut condition: impl FnMut(&mut App) -> bool) {
    let met = async {
        while !condition(&mut session.app) {
            session.next().await;
        }
    };
    tokio::time::timeout(PATIENCE, met).await.unwrap_or_else(|_| panic!("never happened: {what}"));
}

fn state(app: &App, service_id: Id) -> ServiceState {
    app.status(service_id).state
}

fn log_text(app: &mut App) -> String {
    app.log.visible(1_000).iter().map(|line| format!("{line}\n")).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn starts_restarts_and_stops_a_service() {
    let daemon = Daemon::start();
    let web = daemon.add_project("shop", &[("web", "sleep 1000")]).services[0].id;
    let mut session = open(&daemon).await;

    session.perform(Action::Start(web));
    until(&mut session, "started", |app| state(app, web) == ServiceState::Running).await;
    let first_run = session.app.status(web).run.unwrap().id;

    session.perform(Action::Restart(web));
    until(&mut session, "restarted", |app| {
        state(app, web) == ServiceState::Running && app.status(web).run.unwrap().id != first_run
    })
    .await;

    session.perform(Action::Stop(web));
    until(&mut session, "stopped", |app| state(app, web) == ServiceState::Stopped).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn starts_and_stops_a_whole_project() {
    let daemon = Daemon::start();
    let shop = daemon.add_project("shop", &[("web", "sleep 1000"), ("api", "sleep 1000")]);
    let ids = [shop.services[0].id, shop.services[1].id];
    let mut session = open(&daemon).await;

    session.perform(Action::StartAll(shop.id));
    until(&mut session, "all started", |app| ids.iter().all(|id| state(app, *id) == ServiceState::Running)).await;

    session.perform(Action::StopAll(shop.id));
    until(&mut session, "all stopped", |app| ids.iter().all(|id| state(app, *id) == ServiceState::Stopped)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn follows_the_selected_services_log() {
    let daemon = Daemon::start();
    let shop =
        daemon.add_project("shop", &[("web", "echo from web; sleep 1000"), ("api", "echo from api; sleep 1000")]);
    let mut session = open(&daemon).await;

    session.perform(Action::StartAll(shop.id));
    until(&mut session, "web's line", |app| log_text(app).contains("from web")).await;
    assert!(!log_text(&mut session.app).contains("from api"));

    session.perform(Action::FollowLogs(Some(shop.services[1].id)));
    until(&mut session, "api's line", |app| log_text(app).contains("from api")).await;
    assert!(!log_text(&mut session.app).contains("from web"));
}

#[tokio::test(flavor = "multi_thread")]
async fn shows_the_last_log_after_the_daemon_restarted() {
    let mut daemon = Daemon::start();
    let web = daemon.add_project("shop", &[("web", "echo remembered; sleep 1000")]).services[0].id;
    let mut session = open(&daemon).await;
    session.perform(Action::Start(web));
    until(&mut session, "the line", |app| log_text(app).contains("remembered")).await;
    drop(session);
    daemon.stop();
    daemon.serve();

    let mut session = open(&daemon).await;

    until(&mut session, "the stored line", |app| log_text(app).contains("remembered")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn shows_what_an_agent_starts() {
    let daemon = Daemon::start();
    let web = daemon.add_project("shop", &[("web", "sleep 1000")]).services[0].id;
    let mut session = open(&daemon).await;
    let agent = daemon.connect(Client::Agent).await;

    agent.start(web, None, Origin::Agent).await.unwrap();

    until(&mut session, "started by the agent", |app| state(app, web) == ServiceState::Running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn shows_a_project_added_elsewhere() {
    let daemon = Daemon::start();
    let mut session = open(&daemon).await;
    let agent = daemon.connect(Client::Agent).await;

    daemon.add_project("shop", &[("web", "echo hello; sleep 1000")]);
    agent.announce_projects_saved(Origin::Agent).await.unwrap();

    until(&mut session, "the new Project", |app| app.selected_service().is_some()).await;
    assert_eq!(session.app.selected_project().unwrap().name, "shop");
}

#[tokio::test(flavor = "multi_thread")]
async fn reports_why_a_start_failed() {
    let daemon = Daemon::start();
    let shop = daemon.add_project("shop", &[("web", "sleep 1000")]);
    let mut session = open(&daemon).await;
    std::fs::remove_dir_all(&shop.path).unwrap();

    session.perform(Action::Start(shop.services[0].id));

    until(&mut session, "the reason", |app| app.message.is_some()).await;
    let message = session.app.message.unwrap();
    assert!(message.contains("shop"), "{message}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_slow_action_does_not_block_events() {
    let daemon = Daemon::start();
    let stubborn = "trap '' INT TERM; while true; do echo tick; sleep 0.1; done";
    let web = daemon.add_project("shop", &[("web", stubborn)]).services[0].id;
    let mut session = open(&daemon).await;
    session.perform(Action::Start(web));
    until(&mut session, "started", |app| state(app, web) == ServiceState::Running).await;

    session.perform(Action::Stop(web));
    until(&mut session, "stopping", |app| state(app, web) == ServiceState::Stopping).await;
    let lines_before = log_text(&mut session.app).lines().count();

    until(&mut session, "a line while stopping", |app| {
        assert_eq!(state(app, web), ServiceState::Stopping);
        log_text(app).lines().count() > lines_before
    })
    .await;
    until(&mut session, "stopped", |app| state(app, web) == ServiceState::Stopped).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn reconnects_after_the_daemon_restarts() {
    let mut daemon = Daemon::start();
    let web = daemon.add_project("shop", &[("web", "echo hello; sleep 1000")]).services[0].id;
    let mut session = open(&daemon).await;

    until(&mut session, "connected", |app| app.message.is_none()).await;
    daemon.stop();
    until(&mut session, "the loss", |app| app.message.as_ref().is_some_and(|text| text.contains("Connection lost")))
        .await;
    daemon.serve();
    until(&mut session, "connected again", |app| app.message.is_none()).await;

    session.perform(Action::Start(web));
    until(&mut session, "started", |app| state(app, web) == ServiceState::Running).await;
    until(&mut session, "its log", |app| log_text(app).contains("hello")).await;
    let watcher = daemon.connect(Client::Cli).await;
    wait_for(&watcher, web, ServiceState::Running).await;
}
