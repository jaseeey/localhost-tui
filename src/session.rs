use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use localhost_core::{
    ExecutionTarget, Id, LocalhostError, LogStore, Origin, OutputLine, Project, ProjectLibrary, ServiceEvent,
    ServiceState, ServiceStatus, Targets,
};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinHandle;

use crate::app::{Action, App};
use crate::clipboard;
use crate::connection::{DaemonCommand, describe, open_targets};

const RECONNECT_INTERVAL: Duration = Duration::from_secs(2);

/// The App, kept up to date with the daemon and able to act through it.
pub struct Session {
    pub app: App,
    library: Arc<ProjectLibrary>,
    targets: Targets,
    stored_logs: Arc<LogStore>,
    followed_id: Option<Id>,
    following: Option<JoinHandle<()>>,
    is_connected: bool,
    updates: UnboundedReceiver<Update>,
    sender: UnboundedSender<Update>,
}

/// Something that happened outside the App. Log updates name their Service, so ones queued before the selection moved
/// on can be ignored.
enum Update {
    Status(Box<ServiceStatus>),
    Projects,
    ActionFailed(String),
    LogOpened(Id, Vec<OutputLine>),
    LogLines(Id, Vec<OutputLine>),
    Disconnected(Option<String>),
}

impl Session {
    /// Connects to the daemon of `storage_root`, starting it with `daemon` if needed, and follows the first Service.
    pub async fn open(
        library: Arc<ProjectLibrary>,
        storage_root: &Path,
        daemon: DaemonCommand,
    ) -> Result<Session, String> {
        let targets = open_targets(library.clone(), storage_root, daemon);
        targets.connect(&ExecutionTarget::ThisMachine).await.map_err(|err| describe(&err))?;
        let (sender, updates) = mpsc::unbounded_channel();
        let (statuses, events) = targets.subscribe();
        let (projects, changes) = library.subscribe();
        forward(events, sender.clone(), |event| match event {
            ServiceEvent::ServiceStateChanged(status) => Some(Update::Status(Box::new(status))),
            _ => None,
        });
        forward(changes, sender.clone(), |_| Some(Update::Projects));
        tokio::spawn(stay_connected(targets.clone(), sender.clone()));
        let mut session = Session {
            app: App::new(on_this_machine(projects), statuses),
            library,
            targets,
            stored_logs: Arc::new(LogStore::new(storage_root)),
            followed_id: None,
            following: None,
            is_connected: true,
            updates,
            sender,
        };
        session.follow(session.app.selected_service().map(|service| service.id));
        Ok(session)
    }

    /// Carries out what the user asked for, without waiting for it to finish.
    pub fn perform(&mut self, action: Action) {
        match action {
            Action::FollowLogs(service_id) => self.follow(service_id),
            Action::CopySelection => self.copy_selection(),
            Action::Quit => {}
            _ => {
                let targets = self.targets.clone();
                let sender = self.sender.clone();
                tokio::spawn(async move {
                    if let Err(err) = act(&targets, action).await {
                        let _ = sender.send(Update::ActionFailed(describe(&err)));
                    }
                });
            }
        }
    }

    fn copy_selection(&mut self) {
        let Some(text) = self.app.log.selected_text() else { return };
        let count = text.lines().count();
        match clipboard::copy(&text) {
            Ok(()) => self.app.notice = Some(format!("Copied {count} {}", if count == 1 { "line" } else { "lines" })),
            Err(err) => self.app.message = Some(format!("Couldn't copy: {err}")),
        }
    }

    fn follow(&mut self, service_id: Option<Id>) {
        if let Some(following) = self.following.take() {
            following.abort();
        }
        self.followed_id = service_id;
        self.app.log.replace(&[]);
        self.following = service_id.map(|service_id| {
            tokio::spawn(follow_log(self.targets.clone(), self.stored_logs.clone(), service_id, self.sender.clone()))
        });
    }

    /// Waits for something to change, then applies it and everything else already waiting.
    pub async fn next(&mut self) {
        if let Some(update) = self.updates.recv().await {
            self.apply(update);
        }
        while let Ok(update) = self.updates.try_recv() {
            self.apply(update);
        }
    }

    fn apply(&mut self, update: Update) {
        match update {
            Update::Status(status) => self.app.set_status(*status),
            Update::Projects => {
                if let Some(action) = self.app.set_projects(on_this_machine(self.library.projects())) {
                    self.perform(action);
                }
            }
            Update::ActionFailed(message) => self.app.message = Some(message),
            Update::LogOpened(service_id, lines) if self.followed_id == Some(service_id) => {
                self.app.log.replace(&lines);
            }
            Update::LogLines(service_id, lines) if self.followed_id == Some(service_id) => {
                self.app.log.append(&lines);
            }
            Update::LogOpened(..) | Update::LogLines(..) => {}
            Update::Disconnected(Some(problem)) => {
                self.is_connected = false;
                self.app.message = Some(problem);
            }
            Update::Disconnected(None) => {
                if !self.is_connected {
                    self.is_connected = true;
                    self.app.message = None;
                }
            }
        }
    }
}

/// Passes on what `convert` makes of each item until either end closes.
fn forward<T: Send + 'static>(
    mut receiver: UnboundedReceiver<T>,
    sender: UnboundedSender<Update>,
    convert: fn(T) -> Option<Update>,
) {
    tokio::spawn(async move {
        while let Some(item) = receiver.recv().await {
            if convert(item).is_some_and(|update| sender.send(update).is_err()) {
                return;
            }
        }
    });
}

/// Connects again whenever the connection is lost. While there is one, connecting does nothing.
async fn stay_connected(targets: Targets, sender: UnboundedSender<Update>) {
    loop {
        tokio::time::sleep(RECONNECT_INTERVAL).await;
        let problem = targets.connect(&ExecutionTarget::ThisMachine).await.err();
        let problem = problem.map(|err| format!("Connection lost. Reconnecting… {}", describe(&err)));
        if sender.send(Update::Disconnected(problem)).is_err() {
            return;
        }
    }
}

fn on_this_machine(projects: Vec<Project>) -> Vec<Project> {
    projects.into_iter().filter(|project| project.execution_target.is_this_machine()).collect()
}

async fn act(targets: &Targets, action: Action) -> Result<(), LocalhostError> {
    let status = match action {
        Action::Start(service_id) => targets.start(service_id, None, Origin::Cli).await?,
        Action::Restart(service_id) => targets.restart(service_id, Origin::Cli).await?,
        Action::Stop(service_id) => targets.stop(service_id, Origin::Cli).await?,
        Action::StartAll(project_id) => return targets.start_all(project_id, Origin::Cli).await,
        Action::StopAll(project_id) => return targets.stop_all(project_id, Origin::Cli).await,
        Action::FollowLogs(_) | Action::CopySelection | Action::Quit => return Ok(()),
    };
    match status.run.and_then(|run| run.failure) {
        Some(failure) if status.state == ServiceState::Failed => Err(failure),
        _ => Ok(()),
    }
}

/// Sends a Service's lines as they come, opening its log again whenever the connection is lost.
async fn follow_log(targets: Targets, stored_logs: Arc<LogStore>, service_id: Id, sender: UnboundedSender<Update>) {
    loop {
        if let Ok((lines, mut receiver)) = targets.subscribe_to_services(HashSet::from([service_id])).await {
            let mut lines: Vec<OutputLine> = lines.into_iter().map(|line| line.line).collect();
            if lines.is_empty() {
                let stored_logs = stored_logs.clone();
                let stored = tokio::task::spawn_blocking(move || stored_logs.stored_lines(service_id));
                lines = stored.await.unwrap_or_default();
            }
            if sender.send(Update::LogOpened(service_id, lines)).is_err() {
                return;
            }
            while let Some(line) = receiver.recv().await {
                let mut lines = vec![line.line];
                while let Ok(line) = receiver.try_recv() {
                    lines.push(line.line);
                }
                if sender.send(Update::LogLines(service_id, lines)).is_err() {
                    return;
                }
            }
            let _ = sender.send(Update::Disconnected(Some("Connection lost. Reconnecting…".into())));
        }
        tokio::time::sleep(RECONNECT_INTERVAL).await;
    }
}
