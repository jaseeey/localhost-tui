use std::collections::HashMap;

use localhost_core::{Id, Project, Service, ServiceStatus};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};

use crate::log_view::LogView;

const PAGE_LINES: usize = 10;
const SIDEWAYS_COLUMNS: i32 = 8;

/// The part of the screen that receives the navigation keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Projects,
    Services,
    Logs,
}

/// A request the caller carries out, such as starting a Service or quitting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Start(Id),
    Stop(Id),
    Restart(Id),
    StartAll(Id),
    StopAll(Id),
    FollowLogs(Option<Id>),
    Quit,
}

/// A control, pressed by a key or a mouse click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Start,
    Stop,
    Restart,
    StartAll,
    StopAll,
    Quit,
    Confirm,
    Cancel,
}

/// The interface state: the Projects, the selection, the focused pane and any Project awaiting confirmation.
pub struct App {
    pub focus: Pane,
    pub message: Option<String>,
    pub is_keep_alive_on: bool,
    pub confirming: Option<Id>,
    pub log: LogView,
    projects: Vec<Project>,
    statuses: HashMap<Id, ServiceStatus>,
    selected_project_id: Option<Id>,
    selected_service_id: Option<Id>,
}

impl App {
    /// An App that selects the first Project and its first Service, if there are any.
    pub fn new(projects: Vec<Project>, statuses: HashMap<Id, ServiceStatus>) -> App {
        let selected_project_id = projects.first().map(|project| project.id);
        let selected_service_id = first_service_id(projects.first());
        App {
            focus: Pane::Projects,
            message: None,
            is_keep_alive_on: false,
            confirming: None,
            log: LogView::default(),
            projects,
            statuses,
            selected_project_id,
            selected_service_id,
        }
    }

    /// Replaces the Projects, keeping the selection on its Project and Service wherever they still exist.
    pub fn set_projects(&mut self, projects: Vec<Project>) -> Option<Action> {
        let previous_project_id = self.selected_project_id;
        let previous_service_id = self.selected_service_id;
        let project_index = self.project_index().unwrap_or_default();
        let service_index = self.service_index().unwrap_or_default();
        self.projects = projects;
        let project_ids = self.project_ids();
        self.selected_project_id = resolve_selection(&project_ids, previous_project_id, project_index);
        self.selected_service_id = if self.selected_project_id == previous_project_id {
            resolve_selection(&self.service_ids(), previous_service_id, service_index)
        } else {
            first_service_id(self.selected_project())
        };
        self.confirming = self.confirming.filter(|id| project_ids.contains(id));
        (self.selected_service_id != previous_service_id).then_some(Action::FollowLogs(self.selected_service_id))
    }

    /// Handles a key press, returning the Action it asks for.
    pub fn handle_key(&mut self, key: KeyEvent) -> Option<Action> {
        if key.kind == KeyEventKind::Release {
            return None;
        }
        if self.confirming.is_some() {
            return self.press(confirmation_button(key));
        }
        match key_button(key) {
            Some(button) => self.press(button),
            None => self.navigate(key),
        }
    }

    fn navigate(&mut self, key: KeyEvent) -> Option<Action> {
        if is_ctrl(key) {
            return None;
        }
        match key.code {
            KeyCode::Tab => {
                self.focus = self.focus.following();
                None
            }
            KeyCode::BackTab => {
                self.focus = self.focus.preceding();
                None
            }
            KeyCode::Up | KeyCode::Char('k') if self.focus != Pane::Logs => self.move_selection(-1),
            KeyCode::Down | KeyCode::Char('j') if self.focus != Pane::Logs => self.move_selection(1),
            _ => {
                self.scroll_log(key.code);
                None
            }
        }
    }

    fn move_selection(&mut self, step: isize) -> Option<Action> {
        match self.focus {
            Pane::Projects => {
                let index = self.project_index()?.checked_add_signed(step)?;
                self.select_project(index)
            }
            Pane::Services => {
                let index = self.service_index()?.checked_add_signed(step)?;
                self.select_service(index)
            }
            Pane::Logs => None,
        }
    }

    fn scroll_log(&mut self, code: KeyCode) {
        match code {
            KeyCode::PageUp => self.log.scroll_up(PAGE_LINES),
            KeyCode::PageDown => self.log.scroll_down(PAGE_LINES),
            KeyCode::End => self.log.follow(),
            KeyCode::Up | KeyCode::Char('k') => self.log.scroll_up(1),
            KeyCode::Down | KeyCode::Char('j') => self.log.scroll_down(1),
            KeyCode::Left if self.focus == Pane::Logs => self.log.scroll_sideways(-SIDEWAYS_COLUMNS),
            KeyCode::Right if self.focus == Pane::Logs => self.log.scroll_sideways(SIDEWAYS_COLUMNS),
            _ => {}
        }
    }

    fn select_project(&mut self, index: usize) -> Option<Action> {
        let project = self.projects.get(index)?;
        if self.selected_project_id == Some(project.id) {
            return None;
        }
        self.selected_project_id = Some(project.id);
        let service_id = first_service_id(Some(project));
        self.change_service(service_id)
    }

    fn select_service(&mut self, index: usize) -> Option<Action> {
        let service_id = self.selected_project()?.services.get(index)?.id;
        self.change_service(Some(service_id))
    }

    fn change_service(&mut self, service_id: Option<Id>) -> Option<Action> {
        let is_changed = service_id != self.selected_service_id;
        self.selected_service_id = service_id;
        is_changed.then_some(Action::FollowLogs(service_id))
    }

    /// Presses a button, as a key or a mouse click does.
    pub fn press(&mut self, button: Button) -> Option<Action> {
        match button {
            Button::Start => self.act(self.selected_service_id, Action::Start),
            Button::Stop => self.act(self.selected_service_id, Action::Stop),
            Button::Restart => self.act(self.selected_service_id, Action::Restart),
            Button::StartAll => self.act(self.selected_project_id, Action::StartAll),
            Button::StopAll => {
                self.confirming = self.selected_project_id;
                None
            }
            Button::Quit => Some(Action::Quit),
            Button::Confirm => {
                self.message = None;
                self.confirming.take().map(Action::StopAll)
            }
            Button::Cancel => {
                self.confirming = None;
                None
            }
        }
    }

    fn act(&mut self, target_id: Option<Id>, action: fn(Id) -> Action) -> Option<Action> {
        self.message = None;
        target_id.map(action)
    }

    pub fn selected_project(&self) -> Option<&Project> {
        let project_id = self.selected_project_id?;
        self.projects.iter().find(|project| project.id == project_id)
    }

    pub fn selected_service(&self) -> Option<&Service> {
        self.selected_project()?.service(self.selected_service_id?)
    }

    /// The stored status of a Service, or the status of one that has never run.
    pub fn status(&self, service_id: Id) -> ServiceStatus {
        self.statuses.get(&service_id).cloned().unwrap_or_else(|| ServiceStatus::never_run(service_id))
    }

    /// Stores the latest status of a Service.
    pub fn set_status(&mut self, status: ServiceStatus) {
        self.statuses.insert(status.service_id, status);
    }

    fn project_index(&self) -> Option<usize> {
        self.projects.iter().position(|project| Some(project.id) == self.selected_project_id)
    }

    fn service_index(&self) -> Option<usize> {
        self.selected_project()?.services.iter().position(|service| Some(service.id) == self.selected_service_id)
    }

    fn project_ids(&self) -> Vec<Id> {
        self.projects.iter().map(|project| project.id).collect()
    }

    fn service_ids(&self) -> Vec<Id> {
        match self.selected_project() {
            Some(project) => project.services.iter().map(|service| service.id).collect(),
            None => Vec::new(),
        }
    }
}

fn confirmation_button(key: KeyEvent) -> Button {
    match key.code {
        KeyCode::Char('c') if is_ctrl(key) => Button::Quit,
        KeyCode::Char('y') | KeyCode::Enter => Button::Confirm,
        _ => Button::Cancel,
    }
}

fn key_button(key: KeyEvent) -> Option<Button> {
    if is_ctrl(key) {
        return (key.code == KeyCode::Char('c')).then_some(Button::Quit);
    }

    match key.code {
        KeyCode::Char('q') => Some(Button::Quit),
        KeyCode::Char('s') => Some(Button::Start),
        KeyCode::Char('x') => Some(Button::Stop),
        KeyCode::Char('r') => Some(Button::Restart),
        KeyCode::Char('S') => Some(Button::StartAll),
        KeyCode::Char('X') => Some(Button::StopAll),
        _ => None,
    }
}

fn is_ctrl(key: KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL)
}

fn first_service_id(project: Option<&Project>) -> Option<Id> {
    project?.services.first().map(|service| service.id)
}

/// Keeps `selected_id` when it is still in `ids`, else takes the Id at `index`, else the last one.
fn resolve_selection(ids: &[Id], selected_id: Option<Id>, index: usize) -> Option<Id> {
    match selected_id {
        Some(id) if ids.contains(&id) => Some(id),
        _ => ids.get(index).or(ids.last()).copied(),
    }
}

impl Pane {
    fn following(self) -> Pane {
        match self {
            Pane::Projects => Pane::Services,
            Pane::Services => Pane::Logs,
            Pane::Logs => Pane::Projects,
        }
    }

    fn preceding(self) -> Pane {
        match self {
            Pane::Projects => Pane::Logs,
            Pane::Services => Pane::Projects,
            Pane::Logs => Pane::Services,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use localhost_core::{Key, MemorySecretStore, NewService, Origin, OutputChannel, OutputLine, ProjectLibrary};

    use super::*;

    fn fixture() -> Vec<Project> {
        let library = ProjectLibrary::mirror(Arc::new(MemorySecretStore::new()));
        let path = std::env::temp_dir().to_string_lossy().into_owned();
        let shop = library
            .add_project(
                "Shop",
                Key::new("shop").unwrap(),
                &path,
                vec![
                    NewService::new("Web", Key::new("web").unwrap(), "npm start"),
                    NewService::new("API", Key::new("api").unwrap(), "cargo run"),
                ],
                Origin::MainWindow,
            )
            .unwrap();
        let blog = library
            .add_project(
                "Blog",
                Key::new("blog").unwrap(),
                &path,
                vec![NewService::new("Site", Key::new("site").unwrap(), "npm start")],
                Origin::MainWindow,
            )
            .unwrap();

        vec![shop, blog]
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ctrl(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::CONTROL)
    }

    fn selected_service_id(app: &App) -> Option<Id> {
        app.selected_service().map(|service| service.id)
    }

    #[test]
    fn starts_on_the_first_project_and_service() {
        let projects = fixture();
        let app = App::new(projects.clone(), HashMap::new());

        assert_eq!(app.focus, Pane::Projects);
        assert_eq!(app.selected_project().map(|project| project.id), Some(projects[0].id));
        assert_eq!(selected_service_id(&app), Some(projects[0].services[0].id));
    }

    #[test]
    fn arrows_and_j_k_move_within_the_focused_list() {
        let projects = fixture();
        let web = projects[0].services[0].id;
        let api = projects[0].services[1].id;
        let mut app = App::new(projects, HashMap::new());

        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Down));
        assert_eq!(selected_service_id(&app), Some(api));
        app.handle_key(key(KeyCode::Up));
        assert_eq!(selected_service_id(&app), Some(web));
        app.handle_key(key(KeyCode::Char('j')));
        assert_eq!(selected_service_id(&app), Some(api));
        app.handle_key(key(KeyCode::Char('k')));
        assert_eq!(selected_service_id(&app), Some(web));
    }

    #[test]
    fn moving_stops_at_the_ends() {
        let projects = fixture();
        let web = projects[0].services[0].id;
        let api = projects[0].services[1].id;
        let mut app = App::new(projects, HashMap::new());

        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.handle_key(key(KeyCode::Up)), None);
        assert_eq!(selected_service_id(&app), Some(web));
        app.handle_key(key(KeyCode::Down));
        assert_eq!(app.handle_key(key(KeyCode::Down)), None);
        assert_eq!(selected_service_id(&app), Some(api));
    }

    #[test]
    fn choosing_a_project_selects_its_first_service() {
        let projects = fixture();
        let site = projects[1].services[0].id;
        let mut app = App::new(projects, HashMap::new());

        assert_eq!(app.handle_key(key(KeyCode::Down)), Some(Action::FollowLogs(Some(site))));
    }

    #[test]
    fn tab_and_back_tab_cycle_the_panes() {
        let mut app = App::new(fixture(), HashMap::new());

        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.focus, Pane::Services);
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.focus, Pane::Logs);
        app.handle_key(key(KeyCode::Tab));
        assert_eq!(app.focus, Pane::Projects);
        app.handle_key(key(KeyCode::BackTab));
        assert_eq!(app.focus, Pane::Logs);
        app.handle_key(key(KeyCode::BackTab));
        assert_eq!(app.focus, Pane::Services);
        app.handle_key(key(KeyCode::BackTab));
        assert_eq!(app.focus, Pane::Projects);
    }

    #[test]
    fn service_keys_act_on_the_selected_service() {
        let projects = fixture();
        let web = projects[0].services[0].id;
        let mut app = App::new(projects, HashMap::new());

        assert_eq!(app.handle_key(key(KeyCode::Char('s'))), Some(Action::Start(web)));
        assert_eq!(app.handle_key(key(KeyCode::Char('x'))), Some(Action::Stop(web)));
        assert_eq!(app.handle_key(key(KeyCode::Char('r'))), Some(Action::Restart(web)));
    }

    #[test]
    fn starting_a_project_needs_no_confirmation() {
        let projects = fixture();
        let shop = projects[0].id;
        let mut app = App::new(projects, HashMap::new());

        assert_eq!(app.handle_key(key(KeyCode::Char('S'))), Some(Action::StartAll(shop)));
    }

    #[test]
    fn stopping_a_project_asks_first() {
        let projects = fixture();
        let shop = projects[0].id;
        let mut app = App::new(projects, HashMap::new());

        assert_eq!(app.handle_key(key(KeyCode::Char('X'))), None);
        assert_eq!(app.confirming, Some(shop));
        assert_eq!(app.handle_key(key(KeyCode::Char('y'))), Some(Action::StopAll(shop)));
        assert_eq!(app.confirming, None);

        app.handle_key(key(KeyCode::Char('X')));
        assert_eq!(app.handle_key(key(KeyCode::Enter)), Some(Action::StopAll(shop)));
    }

    #[test]
    fn any_other_key_cancels_the_confirmation() {
        for code in [KeyCode::Char('n'), KeyCode::Esc, KeyCode::Char('q')] {
            let mut app = App::new(fixture(), HashMap::new());
            app.handle_key(key(KeyCode::Char('X')));

            assert_eq!(app.handle_key(key(code)), None);
            assert_eq!(app.confirming, None);
        }
    }

    #[test]
    fn q_and_ctrl_c_quit() {
        let mut app = App::new(fixture(), HashMap::new());

        assert_eq!(app.handle_key(key(KeyCode::Char('q'))), Some(Action::Quit));
        assert_eq!(app.handle_key(ctrl(KeyCode::Char('c'))), Some(Action::Quit));
        app.handle_key(key(KeyCode::Char('X')));
        assert_eq!(app.handle_key(ctrl(KeyCode::Char('c'))), Some(Action::Quit));
    }

    #[test]
    fn key_releases_are_ignored() {
        let mut app = App::new(fixture(), HashMap::new());
        let mut release = key(KeyCode::Char('s'));
        release.kind = KeyEventKind::Release;

        assert_eq!(app.handle_key(release), None);
    }

    #[test]
    fn keys_are_harmless_without_projects() {
        let mut app = App::new(Vec::new(), HashMap::new());

        for code in [
            KeyCode::Char('s'),
            KeyCode::Char('x'),
            KeyCode::Char('r'),
            KeyCode::Char('S'),
            KeyCode::Char('X'),
            KeyCode::Char('j'),
            KeyCode::Char('k'),
            KeyCode::Up,
            KeyCode::Down,
        ] {
            assert_eq!(app.handle_key(key(code)), None);
        }
        assert_eq!(app.confirming, None);
    }

    #[test]
    fn selection_follows_its_service_when_projects_change() {
        let projects = fixture();
        let api = projects[0].services[1].id;
        let mut changed = projects.clone();
        let mut worker = changed[0].services[0].clone();
        worker.id = Id::new();
        changed[0].services.insert(0, worker);
        let mut app = App::new(projects, HashMap::new());
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Down));

        assert_eq!(app.set_projects(changed), None);
        assert_eq!(selected_service_id(&app), Some(api));
    }

    #[test]
    fn selection_moves_when_its_service_is_removed() {
        let projects = fixture();
        let web = projects[0].services[0].id;
        let mut changed = projects.clone();
        changed[0].services.remove(1);
        let mut app = App::new(projects, HashMap::new());
        app.handle_key(key(KeyCode::Tab));
        app.handle_key(key(KeyCode::Down));

        assert_eq!(app.set_projects(changed), Some(Action::FollowLogs(Some(web))));
        assert_eq!(selected_service_id(&app), Some(web));
    }

    /// An App whose log shows lines 97 to 99 of 100, three at a time.
    fn app_with_log() -> App {
        let lines: Vec<OutputLine> =
            (0..100).map(|index| OutputLine::new(OutputChannel::Stdout, index.to_string())).collect();
        let mut app = App::new(fixture(), HashMap::new());
        app.log.replace(&lines);
        app
    }

    fn top_line(app: &mut App) -> String {
        app.log.visible(3)[0].to_string()
    }

    #[test]
    fn log_keys_scroll_from_any_pane() {
        for pane in [Pane::Projects, Pane::Services, Pane::Logs] {
            let mut app = app_with_log();
            app.focus = pane;

            app.handle_key(key(KeyCode::PageUp));
            app.handle_key(key(KeyCode::PageUp));
            assert_eq!(top_line(&mut app), "77");
            app.handle_key(key(KeyCode::PageDown));
            assert_eq!(top_line(&mut app), "87");
            app.handle_key(key(KeyCode::End));
            assert_eq!(top_line(&mut app), "97");
        }
    }

    #[test]
    fn arrows_scroll_the_focused_log() {
        let projects = fixture();
        let web = projects[0].services[0].id;
        let mut app = app_with_log();
        app.set_projects(projects);
        app.focus = Pane::Logs;

        app.handle_key(key(KeyCode::Up));
        app.handle_key(key(KeyCode::Right));

        assert_eq!(top_line(&mut app), "96");
        assert_eq!(app.log.column(), 8);
        assert_eq!(selected_service_id(&app), Some(web));
    }

    #[test]
    fn choosing_the_selected_project_again_keeps_its_service() {
        let projects = fixture();
        let api = projects[0].services[1].id;
        let mut app = App::new(projects, HashMap::new());
        app.select_service(1);

        assert_eq!(app.select_project(0), None);
        assert_eq!(selected_service_id(&app), Some(api));
    }
}
