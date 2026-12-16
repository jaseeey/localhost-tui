//! Adding, editing and deleting, through a real daemon and the files it shares with the desktop app.

mod common;

use std::sync::Arc;

use common::{Daemon, PATIENCE, open_library};
use localhost_core::remote::Client;
use localhost_core::{Origin, Project, ProjectChanges, ServiceChanges, ServiceState, VariableInput, VariableLayer};
use localhost_tui::app::{Action, App, Pane};
use localhost_tui::session::Session;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

async fn open(daemon: &Daemon) -> Session {
    Session::open(Arc::new(open_library(daemon.root())), daemon.root(), |_| None).await.unwrap()
}

async fn until(session: &mut Session, what: &str, mut condition: impl FnMut(&mut App) -> bool) {
    let met = async {
        while !condition(&mut session.app) {
            session.next().await;
        }
    };
    tokio::time::timeout(PATIENCE, met).await.unwrap_or_else(|_| panic!("never happened: {what}"));
}

fn press(session: &mut Session, code: KeyCode) {
    press_with(session, code, KeyModifiers::NONE);
}

fn press_with(session: &mut Session, code: KeyCode, modifiers: KeyModifiers) {
    if let Some(action) = session.app.handle_key(KeyEvent::new(code, modifiers)) {
        session.perform(action);
    }
}

fn type_text(session: &mut Session, text: &str) {
    for character in text.chars() {
        press(session, KeyCode::Char(character));
    }
}

async fn save(session: &mut Session) {
    press_with(session, KeyCode::Char('s'), KeyModifiers::CONTROL);
    until(session, "saved", |app| app.notice.as_ref().is_some_and(|notice| notice.starts_with("Saved"))).await;
    assert!(session.app.editor.is_none());
}

/// The Projects as another client reads them from disk.
fn stored(daemon: &Daemon) -> Vec<Project> {
    open_library(daemon.root()).projects()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_added_here_is_saved_selected_and_can_run() {
    let daemon = Daemon::start();
    daemon.add_project("shop", &[("web", "sleep 1000")]);
    let mut session = open(&daemon).await;
    session.app.focus = Pane::Services;

    press(&mut session, KeyCode::Char('a'));
    type_text(&mut session, "Job Queue");
    for _ in 0..3 {
        press(&mut session, KeyCode::Down);
    }
    type_text(&mut session, "echo working; sleep 1000");
    save(&mut session).await;

    let service = stored(&daemon)[0].services[1].clone();
    assert_eq!((service.name.as_str(), service.key.as_str()), ("Job Queue", "job-queue"));
    assert_eq!(session.app.selected_service().unwrap().id, service.id);
    session.perform(Action::Start(service.id));
    until(&mut session, "running", |app| app.status(service.id).state == ServiceState::Running).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_change_keeps_the_form_open() {
    let daemon = Daemon::start();
    daemon.add_project("shop", &[("web", "sleep 1000")]);
    let mut session = open(&daemon).await;
    session.app.focus = Pane::Services;

    press(&mut session, KeyCode::Char('a'));
    type_text(&mut session, "Worker");
    press_with(&mut session, KeyCode::Char('s'), KeyModifiers::CONTROL);

    until(&mut session, "the reason", |app| app.editor.as_ref().is_some_and(|editor| editor.error.is_some())).await;
    assert_eq!(stored(&daemon)[0].services.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn saving_keeps_what_another_app_changed_meanwhile() {
    let daemon = Daemon::start();
    let shop = daemon.add_project("shop", &[("web", "sleep 1000"), ("api", "sleep 1000")]);
    let mut session = open(&daemon).await;
    session.app.focus = Pane::Services;
    press(&mut session, KeyCode::Char('e'));
    type_text(&mut session, "site");

    let changes = ServiceChanges { command_line: Some("sleep 2000".into()), ..Default::default() };
    daemon.library().edit_service(shop.services[1].id, changes, Origin::MainWindow).unwrap();
    save(&mut session).await;

    let services = stored(&daemon)[0].services.clone();
    assert_eq!(services[0].name, "website");
    assert_eq!(services[1].command_line, "sleep 2000");
}

#[tokio::test(flavor = "multi_thread")]
async fn shows_changes_saved_without_an_announcement() {
    let daemon = Daemon::start();
    let shop = daemon.add_project("shop", &[("web", "sleep 1000")]);
    let mut session = open(&daemon).await;

    let changes = ProjectChanges { name: Some("Corner shop".into()), ..Default::default() };
    daemon.library().edit_project(shop.id, changes, Origin::MainWindow).unwrap();

    until(&mut session, "the new name", |app| app.selected_project().unwrap().name == "Corner shop").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tells_other_clients_what_was_saved() {
    let daemon = Daemon::start();
    daemon.add_project("shop", &[("web", "sleep 1000")]);
    let mut session = open(&daemon).await;
    let app = daemon.connect(Client::App).await;
    let mut saves = app.projects_saved();

    press(&mut session, KeyCode::Char('e'));
    press(&mut session, KeyCode::Tab);
    type_text(&mut session, " front");
    save(&mut session).await;

    assert_eq!(tokio::time::timeout(PATIENCE, saves.recv()).await.unwrap(), Some(Origin::Cli));
    assert_eq!(stored(&daemon)[0].name, "shop front");
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_running_service_stops_and_removes_it() {
    let daemon = Daemon::start();
    let web = daemon.add_project("shop", &[("web", "sleep 1000"), ("api", "sleep 1000")]).services[0].id;
    let mut session = open(&daemon).await;
    session.app.focus = Pane::Services;
    session.perform(Action::Start(web));
    until(&mut session, "running", |app| app.status(web).state == ServiceState::Running).await;

    press(&mut session, KeyCode::Char('d'));
    press(&mut session, KeyCode::Char('y'));

    until(&mut session, "gone", |app| app.selected_service().is_some_and(|service| service.name == "api")).await;
    assert_eq!(session.app.status(web).state, ServiceState::Stopped);
    assert_eq!(stored(&daemon)[0].services.len(), 1);
    assert_eq!(session.app.message, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_project_leaves_its_folder() {
    let daemon = Daemon::start();
    let shop = daemon.add_project("shop", &[("web", "sleep 1000")]);
    let mut session = open(&daemon).await;

    press(&mut session, KeyCode::Char('d'));
    press(&mut session, KeyCode::Char('y'));

    until(&mut session, "gone", |app| app.projects().is_empty()).await;
    assert!(stored(&daemon).is_empty());
    assert!(std::path::Path::new(&shop.path).is_dir());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_project_is_added_with_the_services_found_in_its_folder() {
    let daemon = Daemon::start();
    let folder = daemon.home().join("my-app");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("package.json"), r#"{"scripts":{"dev":"vite"},"devDependencies":{"vite":"5"}}"#)
        .unwrap();
    let mut session = open(&daemon).await;

    press(&mut session, KeyCode::Char('a'));
    type_text(&mut session, folder.to_str().unwrap());
    press(&mut session, KeyCode::Tab);
    until(&mut session, "the scan", |app| !screen(app).contains("Looking for services")).await;
    assert!(screen(&mut session.app).contains("package.json"), "{}", screen(&mut session.app));
    save(&mut session).await;

    let project = stored(&daemon)[0].clone();
    assert_eq!((project.name.as_str(), project.services.len()), ("my-app", 1));
    assert_eq!(session.app.selected_project().unwrap().id, project.id);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_missing_folder_is_reported() {
    let daemon = Daemon::start();
    let mut session = open(&daemon).await;

    press(&mut session, KeyCode::Char('a'));
    type_text(&mut session, "/no/such/folder");
    press_with(&mut session, KeyCode::Char('s'), KeyModifiers::CONTROL);

    until(&mut session, "the reason", |app| app.editor.as_ref().is_some_and(|editor| editor.error.is_some())).await;
    assert!(stored(&daemon).is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_stored_secret_is_shown_on_request_and_survives_saving() {
    let daemon = Daemon::start();
    let shop = daemon.add_project("shop", &[("web", "sleep 1000")]);
    let library = Arc::new(open_library(daemon.root()));
    let web = shop.services[0].id;
    let changes =
        ServiceChanges { variables: Some(vec![VariableInput::secret("TOKEN", "hunter2")]), ..Default::default() };
    library.edit_service(web, changes, Origin::MainWindow).unwrap();
    let mut session = Session::open(library.clone(), daemon.root(), |_| None).await.unwrap();
    session.app.focus = Pane::Services;

    press(&mut session, KeyCode::Char('e'));
    type_text(&mut session, "site");
    assert!(screen(&mut session.app).contains("saved, type to replace"));
    save(&mut session).await;
    assert_eq!(library.secret_value("TOKEN", VariableLayer::Service(web)).unwrap().as_deref(), Some("hunter2"));

    press(&mut session, KeyCode::Char('e'));
    for _ in 0..3 {
        press(&mut session, KeyCode::BackTab);
    }
    press(&mut session, KeyCode::Enter);
    until(&mut session, "the value", |app| screen(app).contains("hunter2")).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn saves_project_variables_and_an_active_profile() {
    let daemon = Daemon::start();
    daemon.add_project("shop", &[("web", "echo level is $LEVEL; sleep 1000")]);
    let mut session = open(&daemon).await;

    press(&mut session, KeyCode::Char('v'));
    press(&mut session, KeyCode::Enter);
    type_text(&mut session, "LEVEL");
    press(&mut session, KeyCode::Tab);
    type_text(&mut session, "low");
    press(&mut session, KeyCode::BackTab);
    press(&mut session, KeyCode::BackTab);
    press(&mut session, KeyCode::Enter);
    press(&mut session, KeyCode::Tab);
    press(&mut session, KeyCode::Enter);
    for _ in 0..2 {
        press(&mut session, KeyCode::Tab);
    }
    press(&mut session, KeyCode::Enter);
    type_text(&mut session, "LEVEL");
    press(&mut session, KeyCode::Tab);
    type_text(&mut session, "high");
    save(&mut session).await;

    let project = stored(&daemon)[0].clone();
    assert_eq!(project.variables.values["LEVEL"], "low");
    assert_eq!(project.active_profile().unwrap().variables.values["LEVEL"], "high");
    press(&mut session, KeyCode::Char('s'));
    until(&mut session, "its log", |app| {
        app.log.visible(100).iter().any(|line| line.to_string().contains("level is high"))
    })
    .await;
}

fn screen(app: &mut App) -> String {
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
    terminal.draw(|frame| localhost_tui::ui::draw(frame, app)).unwrap();
    terminal.backend().to_string()
}
