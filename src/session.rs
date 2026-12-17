use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use localhost_core::{
    ExecutionTarget, Id, LocalhostError, LogStore, Origin, OutputLine, Project, ProjectLibrary, ProjectScanner,
    ServiceEvent, ServiceState, ServiceStatus, ServiceSuggestion, Targets, VariableLayer, editing,
    existing_project_folder,
};
use tokio::sync::mpsc::{self, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinHandle;

use crate::app::{Action, App};
use crate::clipboard;
use crate::connection::{DaemonCommand, describe, open_targets};
use crate::editor::{Form, Request};

const RECONNECT_INTERVAL: Duration = Duration::from_secs(2);
const RELOAD_INTERVAL: Duration = Duration::from_secs(2);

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
    Saved(Result<Saved, String>),
    Scanned(String, Result<Vec<ServiceSuggestion>, String>),
    SecretRead(VariableLayer, String, Result<Option<String>, String>),
}

/// What a form saved, to select it.
struct Saved {
    project_id: Id,
    service_id: Option<Id>,
    name: String,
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
        tokio::spawn(reload_projects(library.clone(), sender.clone()));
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
            Action::Save => self.save(),
            Action::ScanFolder => self.scan_folder(),
            Action::DetectPythonEnvironment => self.detect_python_environment(),
            Action::ReadSecret(variable_id) => self.read_secret(variable_id),
            Action::TurnKeepAlive(_) | Action::CloseEditor | Action::Quit => {}
            _ => {
                let library = self.library.clone();
                let targets = self.targets.clone();
                let sender = self.sender.clone();
                tokio::spawn(async move {
                    if let Err(err) = act(&library, &targets, action).await {
                        let _ = sender.send(Update::ActionFailed(describe(&err)));
                    }
                });
            }
        }
    }

    /// Saves the open form away from this thread, since the secret store may ask the user to unlock it.
    fn save(&mut self) {
        self.detect_python_environment();
        let Some(editor) = &mut self.app.editor else { return };
        let request = match editor.form.fields().request() {
            Ok(request) => request,
            Err(problem) => return editor.fail(problem),
        };
        let (library, targets, sender) = (self.library.clone(), self.targets.clone(), self.sender.clone());
        tokio::spawn(async move {
            let saving = tokio::task::spawn_blocking(move || save(&library, request)).await;
            let saved = saving.unwrap_or_else(|err| Err(err.to_string()));
            if sender.send(Update::Saved(saved)).is_ok() {
                // A client that misses this reads the change at its next launch.
                let _ = targets.announce_projects_saved(Origin::Cli).await;
            }
        });
    }

    fn scan_folder(&mut self) {
        let Some(Form::Project(form)) = self.app.editor.as_ref().map(|editor| &editor.form) else { return };
        let Some(folder) = form.scanning().map(str::to_string) else { return };
        let sender = self.sender.clone();
        tokio::task::spawn_blocking(move || {
            let found = existing_project_folder(&folder).map(|path| ProjectScanner::default().scan_folder(&path));
            let _ = sender.send(Update::Scanned(folder, found.map_err(|err| err.message())));
        });
    }

    fn detect_python_environment(&mut self) {
        if let Some(Form::Service(form)) = self.app.editor.as_mut().map(|editor| &mut editor.form) {
            form.detect_python_environment();
        }
    }

    fn read_secret(&mut self, variable_id: Id) {
        let Some(editor) = &mut self.app.editor else { return };
        let Some((layer, name)) = editor.form.tables().iter().find_map(|table| table.stored_secret(variable_id)) else {
            return;
        };
        let (library, sender) = (self.library.clone(), self.sender.clone());
        tokio::task::spawn_blocking(move || {
            let value = library.secret_value(&name, layer).map_err(|err| err.message());
            let _ = sender.send(Update::SecretRead(layer, name, value));
        });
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
            Update::Saved(saved) => self.finish_saving(saved),
            Update::Scanned(folder, found) => self.finish_scan(&folder, found),
            Update::SecretRead(layer, name, value) => self.finish_reading(layer, &name, value),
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

    fn finish_saving(&mut self, saved: Result<Saved, String>) {
        let saved = match saved {
            Ok(saved) => saved,
            Err(problem) => {
                if let Some(editor) = &mut self.app.editor {
                    editor.fail(problem);
                }
                return;
            }
        };
        let editor = self.app.editor.take();
        let is_environment = editor.is_some_and(|editor| matches!(editor.form, Form::Environment(_)));
        let is_running = saved.service_id.is_some_and(|id| self.app.status(id).state.is_active());
        let hint = match saved.service_id {
            Some(_) if is_running => ". Restart it to apply the changes",
            None if is_environment => ". Restart running services to apply it",
            _ => "",
        };
        self.app.notice = Some(format!("Saved {}{hint}", saved.name));
        self.apply(Update::Projects);
        if let Some(action) = self.app.select(saved.project_id, saved.service_id) {
            self.perform(action);
        }
    }

    fn finish_scan(&mut self, folder: &str, found: Result<Vec<ServiceSuggestion>, String>) {
        let Some(editor) = &mut self.app.editor else { return };
        let Form::Project(form) = &mut editor.form else { return };
        if form.scanning() != Some(folder) {
            return;
        }
        match found {
            Ok(found) => form.scanned(Some(found)),
            Err(problem) => {
                form.scanned(None);
                editor.fail(problem);
            }
        }
    }

    fn finish_reading(&mut self, layer: VariableLayer, name: &str, value: Result<Option<String>, String>) {
        let Some(editor) = &mut self.app.editor else { return };
        match value {
            Ok(value) => {
                let value = value.unwrap_or_default();
                editor.form.tables().into_iter().for_each(|table| table.secret_read(layer, name, &value));
            }
            Err(problem) => editor.error = Some(problem),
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

/// Reads the saved Projects again now and then, because the desktop app doesn't say when it changes them.
async fn reload_projects(library: Arc<ProjectLibrary>, sender: UnboundedSender<Update>) {
    while !sender.is_closed() {
        tokio::time::sleep(RELOAD_INTERVAL).await;
        let library = library.clone();
        let _ = tokio::task::spawn_blocking(move || library.reload(Origin::Cli)).await;
    }
}

/// Saves on top of what is stored now, so a change made elsewhere a moment ago isn't undone.
fn save(library: &ProjectLibrary, request: Request) -> Result<Saved, String> {
    library.reload(Origin::Cli).and_then(|()| apply_request(library, request)).map_err(|err| err.message())
}

fn apply_request(library: &ProjectLibrary, request: Request) -> Result<Saved, LocalhostError> {
    match request {
        Request::AddService { project_id, service, variables, dependencies } => {
            let service = library.add_service(project_id, service, variables, dependencies, Origin::Cli)?;
            Ok(Saved { project_id, service_id: Some(service.id), name: service.name })
        }
        Request::EditService { service_id, changes } => {
            let service = library.edit_service(service_id, *changes, Origin::Cli)?;
            let (project, _) = library.service(service_id)?;
            Ok(Saved { project_id: project.id, service_id: Some(service_id), name: service.name })
        }
        Request::AddProject { name, key, folder, services } => {
            let folder = existing_project_folder(&folder)?;
            let project = library.add_project(&name, key, &folder, services, Origin::Cli)?;
            Ok(Saved { project_id: project.id, service_id: None, name: project.name })
        }
        Request::EditProject { project_id, mut changes } => {
            changes.path = changes.path.map(|path| existing_project_folder(&path)).transpose()?;
            let project = library.edit_project(project_id, changes, Origin::Cli)?;
            Ok(Saved { project_id, service_id: None, name: project.name })
        }
        Request::SaveEnvironment { project_id, variables, profiles, active } => {
            editing::save_environment(library, project_id, variables, profiles, active, Origin::Cli)?;
            Ok(Saved { project_id, service_id: None, name: "the environment".into() })
        }
    }
}

fn on_this_machine(projects: Vec<Project>) -> Vec<Project> {
    projects.into_iter().filter(|project| project.execution_target.is_this_machine()).collect()
}

async fn act(library: &ProjectLibrary, targets: &Targets, action: Action) -> Result<(), LocalhostError> {
    let status = match action {
        Action::Start(service_id) => targets.start(service_id, None, Origin::Cli).await?,
        Action::Restart(service_id) => targets.restart(service_id, Origin::Cli).await?,
        Action::Stop(service_id) => targets.stop(service_id, Origin::Cli).await?,
        Action::StartAll(project_id) => return targets.start_all(project_id, Origin::Cli).await,
        Action::StopAll(project_id) => return targets.stop_all(project_id, Origin::Cli).await,
        Action::DeleteService(service_id) => {
            library.reload(Origin::Cli)?;
            let deleted = editing::remove_service(library, targets, service_id, Origin::Cli).await;
            let _ = targets.announce_projects_saved(Origin::Cli).await;
            return deleted;
        }
        Action::DeleteProject(project_id) => {
            library.reload(Origin::Cli)?;
            let deleted = editing::remove_project(library, targets, project_id, Origin::Cli).await;
            let _ = targets.announce_projects_saved(Origin::Cli).await;
            return deleted;
        }
        _ => return Ok(()),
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
