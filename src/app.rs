use std::collections::HashMap;

use localhost_core::{Id, Project, Service, ServiceStatus};
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Position;

use crate::editor::{Editor, Form};
use crate::log_view::LogView;
use crate::scroll_bar::{ScrollBar, Scrolled};
use crate::ui::Regions;

const PAGE_LINES: usize = 10;
const WHEEL_LINES: usize = 3;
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
    CopySelection,
    DeleteService(Id),
    DeleteProject(Id),
    TurnKeepAlive(bool),
    /// What the open form asks for.
    Save,
    ScanFolder,
    DetectPythonEnvironment,
    ReadSecret(Id),
    CloseEditor,
    Quit,
}

/// Something to confirm before it is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    StopAll(Id),
    DeleteService(Id),
    DeleteProject(Id),
    TurnKeepAliveOff,
}

/// Whether the service that keeps Services running without a window is on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeepAlive {
    On,
    /// It is on, but stopped and is about to try again.
    Restarting,
    Off,
    /// There is no systemd to run it.
    #[default]
    Unavailable,
}

/// A control, pressed by a key or a mouse click.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Start,
    Stop,
    Restart,
    StartAll,
    StopAll,
    Add,
    Edit,
    Delete,
    Environment,
    ToggleWrapping,
    KeepAlive,
    Save,
    CloseEditor,
    Quit,
    Confirm,
    Cancel,
}

/// The interface state: the Projects, the selection, the focused pane, and any question or form on top.
pub struct App {
    pub focus: Pane,
    /// What went wrong last.
    pub message: Option<String>,
    /// What went well last, shown until the next key or click.
    pub notice: Option<String>,
    pub keep_alive: KeepAlive,
    pub confirming: Option<Question>,
    pub editor: Option<Editor>,
    pub log: LogView,
    /// Where the last frame drew what can be clicked.
    pub regions: Regions,
    /// Where the mouse is while its button, pressed on the log, is held.
    dragging: Option<Position>,
    /// The scroll bar being dragged as it was when pressed, and where it was pressed.
    scrolling: Option<(ScrollBar, Position)>,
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
            notice: None,
            keep_alive: KeepAlive::default(),
            confirming: None,
            editor: None,
            log: LogView::default(),
            regions: Regions::default(),
            dragging: None,
            scrolling: None,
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
        self.confirming = self.confirming.filter(|question| match question {
            Question::StopAll(id) | Question::DeleteProject(id) => project_ids.contains(id),
            Question::DeleteService(id) => self.projects.iter().any(|project| project.service(*id).is_some()),
            Question::TurnKeepAliveOff => true,
        });
        (self.selected_service_id != previous_service_id).then_some(Action::FollowLogs(self.selected_service_id))
    }

    /// Handles a key press, returning the Action it asks for.
    pub fn handle_key(&mut self, key: KeyEvent) -> Option<Action> {
        if key.kind == KeyEventKind::Release {
            return None;
        }
        self.notice = None;
        if let Some(editor) = &mut self.editor {
            let action = editor.handle_key(key);
            return self.finish_editing(action);
        }
        if let Some(question) = self.confirming {
            return self.press(confirmation_button(key, question));
        }
        match key_button(key) {
            Some(button) => self.press(button),
            None => self.navigate(key),
        }
    }

    /// Closes the form if that is what it asks for.
    fn finish_editing(&mut self, action: Option<Action>) -> Option<Action> {
        if action == Some(Action::CloseEditor) {
            self.editor = None;
            return None;
        }
        action
    }

    /// Types pasted text in the open form. Elsewhere it would run as keys, so it is ignored.
    pub fn paste(&mut self, text: &str) {
        if let Some(editor) = &mut self.editor {
            editor.paste(text);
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
            KeyCode::Up | KeyCode::Char('k') if self.focus != Pane::Logs => self.move_selection(self.focus, -1),
            KeyCode::Down | KeyCode::Char('j') if self.focus != Pane::Logs => self.move_selection(self.focus, 1),
            _ => {
                self.scroll_log(key.code);
                None
            }
        }
    }

    /// Handles a click or a turn of the wheel, on what the last frame drew there.
    pub fn handle_mouse(&mut self, event: MouseEvent) -> Option<Action> {
        let position = Position::new(event.column, event.row);
        match event.kind {
            MouseEventKind::Down(MouseButton::Left) => self.click(position),
            MouseEventKind::Drag(MouseButton::Left) if self.scrolling.is_some() => self.drag_scroll_bar(position),
            MouseEventKind::Drag(MouseButton::Left) => {
                *self.dragging.as_mut()? = position;
                self.extend_selection();
                None
            }
            MouseEventKind::Up(MouseButton::Left) => {
                self.scrolling = None;
                self.dragging.take()?;
                self.log.selected_text().map(|_| Action::CopySelection)
            }
            MouseEventKind::ScrollLeft => self.turn_wheel_sideways(position, -1),
            MouseEventKind::ScrollRight => self.turn_wheel_sideways(position, 1),
            MouseEventKind::ScrollUp if event.modifiers.contains(KeyModifiers::SHIFT) => {
                self.turn_wheel_sideways(position, -1)
            }
            MouseEventKind::ScrollDown if event.modifiers.contains(KeyModifiers::SHIFT) => {
                self.turn_wheel_sideways(position, 1)
            }
            MouseEventKind::ScrollUp => self.turn_wheel(position, -1),
            MouseEventKind::ScrollDown => self.turn_wheel(position, 1),
            _ => None,
        }
    }

    fn click(&mut self, position: Position) -> Option<Action> {
        self.notice = None;
        self.dragging = None;
        self.scrolling = None;
        let button = self.regions.buttons.iter().find(|(area, _)| area.contains(position)).map(|(_, button)| *button);
        if self.confirming.is_some() || self.editor.as_ref().is_some_and(|editor| editor.is_discarding) {
            return self.press(button.filter(|button| matches!(button, Button::Confirm | Button::Cancel))?);
        }
        if let Some(button) = button {
            return self.press(button);
        }
        if let Some(scroll_bar) = self.regions.scroll_bars.iter().find(|bar| bar.area.contains(position)) {
            return self.press_scroll_bar(*scroll_bar, position);
        }
        if let Some(editor) = &mut self.editor {
            let (area, id) = *self.regions.cells.iter().find(|(area, _)| area.contains(position))?;
            return editor.click(id, area, position);
        }
        let pane = self.pane_at(position)?;
        self.focus = pane;
        match pane {
            Pane::Projects => {
                let row = position.y - self.regions.projects.y;
                self.select_project(self.regions.project_offset + usize::from(row))
            }
            Pane::Services => {
                let row = position.y - self.regions.services.y;
                self.select_service(self.regions.service_offset + usize::from(row))
            }
            Pane::Logs => {
                let (row, column) = self.place_in_log(position);
                self.log.press(row, column);
                self.dragging = Some(position);
                None
            }
        }
    }

    fn press_scroll_bar(&mut self, mut scroll_bar: ScrollBar, position: Position) -> Option<Action> {
        if let Some(pane) = scroll_bar.scrolled.pane() {
            self.focus = pane;
        }
        scroll_bar.first = scroll_bar.first_when_pressed(position);
        self.scrolling = Some((scroll_bar, position));
        self.scroll_to(scroll_bar, scroll_bar.first)
    }

    fn drag_scroll_bar(&mut self, position: Position) -> Option<Action> {
        let (scroll_bar, pressed_at) = self.scrolling?;
        self.scroll_to(scroll_bar, scroll_bar.first_when_dragged(pressed_at, position))
    }

    /// Scrolls to a line or column. A list moves its selection as little as it takes to keep it in view.
    fn scroll_to(&mut self, scroll_bar: ScrollBar, first: usize) -> Option<Action> {
        let last = first + scroll_bar.length() - 1;
        match scroll_bar.scrolled {
            Scrolled::Form => self.editor.as_mut()?.scroll = first,
            Scrolled::LogColumns => self.log.scroll_to_column(first),
            Scrolled::Pane(Pane::Logs) => self.log.scroll_to(first),
            Scrolled::Pane(Pane::Projects) => {
                self.regions.project_offset = first;
                return self.select_project(self.project_index()?.clamp(first, last));
            }
            Scrolled::Pane(Pane::Services) => {
                self.regions.service_offset = first;
                return self.select_service(self.service_index()?.clamp(first, last));
            }
        }
        None
    }

    /// Selects up to the mouse, or to the nearest edge of the log when the mouse is outside it.
    fn extend_selection(&mut self) {
        if let Some(position) = self.dragging {
            let (row, column) = self.place_in_log(position);
            self.log.drag_to(row, column);
        }
    }

    fn place_in_log(&self, position: Position) -> (usize, usize) {
        let logs = self.regions.logs;
        let row = position.y.clamp(logs.y, logs.bottom().saturating_sub(1).max(logs.y)) - logs.y;
        let column = position.x.clamp(logs.x, logs.right().saturating_sub(1).max(logs.x)) - logs.x;
        (row.into(), column.into())
    }

    /// Whether the mouse is held above or below the log, which scrolls it until the mouse comes back.
    pub fn is_auto_scrolling(&self) -> bool {
        let logs = self.regions.logs;
        self.dragging.is_some_and(|position| position.y < logs.y || position.y >= logs.bottom())
    }

    /// Scrolls one line towards the mouse and selects it.
    pub fn auto_scroll(&mut self) {
        if let Some(position) = self.dragging.filter(|_| self.is_auto_scrolling()) {
            self.scroll_log_by(1, if position.y < self.regions.logs.y { -1 } else { 1 });
        }
    }

    fn scroll_log_by(&mut self, lines: usize, direction: isize) {
        if direction < 0 {
            self.log.scroll_up(lines);
        } else {
            self.log.scroll_down(lines);
        }
        if self.log.is_selecting() {
            self.extend_selection();
        }
    }

    fn turn_wheel(&mut self, position: Position, direction: isize) -> Option<Action> {
        if self.confirming.is_some() {
            return None;
        }
        if let Some(editor) = &mut self.editor {
            editor.scroll = editor.scroll.saturating_add_signed(direction * WHEEL_LINES as isize);
            return None;
        }
        match self.pane_at(position)? {
            Pane::Logs => self.scroll_log_by(WHEEL_LINES, direction),
            list => return self.move_selection(list, direction),
        }
        None
    }

    fn turn_wheel_sideways(&mut self, position: Position, direction: i32) -> Option<Action> {
        let is_covered = self.confirming.is_some() || self.editor.is_some();
        if !is_covered && self.pane_at(position) == Some(Pane::Logs) {
            self.log.scroll_sideways(direction * SIDEWAYS_COLUMNS);
            if self.log.is_selecting() {
                self.extend_selection();
            }
        }
        None
    }

    fn pane_at(&self, position: Position) -> Option<Pane> {
        let areas = [
            (self.regions.projects, Pane::Projects),
            (self.regions.services, Pane::Services),
            (self.regions.logs, Pane::Logs),
        ];
        areas.into_iter().find(|(area, _)| area.contains(position)).map(|(_, pane)| pane)
    }

    fn move_selection(&mut self, list: Pane, step: isize) -> Option<Action> {
        match list {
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
            KeyCode::Esc => self.log.clear_selection(),
            KeyCode::Up | KeyCode::Char('k') => self.log.scroll_up(1),
            KeyCode::Down | KeyCode::Char('j') => self.log.scroll_down(1),
            KeyCode::Left if self.focus == Pane::Logs => self.log.scroll_sideways(-SIDEWAYS_COLUMNS),
            KeyCode::Right if self.focus == Pane::Logs => self.log.scroll_sideways(SIDEWAYS_COLUMNS),
            _ => {}
        }
    }

    pub(crate) fn select_project(&mut self, index: usize) -> Option<Action> {
        let project = self.projects.get(index)?;
        if self.selected_project_id == Some(project.id) {
            return None;
        }
        self.selected_project_id = Some(project.id);
        let service_id = first_service_id(Some(project));
        self.change_service(service_id)
    }

    pub(crate) fn select_service(&mut self, index: usize) -> Option<Action> {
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
                self.confirming = self.selected_project_id.map(Question::StopAll);
                None
            }
            Button::Add => self.open(self.new_editor()),
            Button::Edit => self.open(self.selection_editor()?),
            Button::Delete => {
                self.confirming = match self.focus {
                    Pane::Projects => self.selected_project_id.map(Question::DeleteProject),
                    Pane::Services | Pane::Logs => self.selected_service_id.map(Question::DeleteService),
                };
                None
            }
            Button::Environment => self.open(Editor::environment(self.selected_project()?)),
            Button::ToggleWrapping => {
                self.log.toggle_wrapping();
                None
            }
            Button::KeepAlive => self.toggle_keep_alive(),
            Button::Save => self.editor.as_mut()?.save(),
            Button::CloseEditor => {
                let action = self.editor.as_mut()?.cancel();
                self.finish_editing(action)
            }
            Button::Quit => Some(Action::Quit),
            Button::Confirm => self.answer(true),
            Button::Cancel => self.answer(false),
        }
    }

    /// A form to add what the focused list holds, or the first Project.
    fn new_editor(&self) -> Editor {
        match self.selected_project() {
            Some(project) if self.focus != Pane::Projects => Editor::new_service(project),
            _ => Editor::new_project(&self.projects),
        }
    }

    /// A form for what is selected in the focused list.
    fn selection_editor(&self) -> Option<Editor> {
        let project = self.selected_project()?;
        match self.focus {
            Pane::Projects => Some(Editor::edit_project(&self.projects, project)),
            Pane::Services | Pane::Logs => Some(Editor::edit_service(project, self.selected_service()?)),
        }
    }

    fn open(&mut self, editor: Editor) -> Option<Action> {
        self.message = None;
        self.dragging = None;
        let is_service = matches!(editor.form, Form::Service(_));
        self.editor = Some(editor);
        is_service.then_some(Action::DetectPythonEnvironment)
    }

    /// Asks before turning the keep-alive off, since that can stop Services.
    fn toggle_keep_alive(&mut self) -> Option<Action> {
        self.message = None;
        match self.keep_alive {
            KeepAlive::Off => return Some(Action::TurnKeepAlive(true)),
            KeepAlive::On | KeepAlive::Restarting => self.confirming = Some(Question::TurnKeepAliveOff),
            KeepAlive::Unavailable => {
                self.message = Some("The keep-alive needs systemd, which can't be reached here.".into());
            }
        }
        None
    }

    fn answer(&mut self, is_yes: bool) -> Option<Action> {
        if let Some(editor) = &mut self.editor {
            let action = editor.answer(is_yes);
            return self.finish_editing(action);
        }
        let question = self.confirming.take().filter(|_| is_yes)?;
        self.message = None;
        Some(match question {
            Question::StopAll(id) => Action::StopAll(id),
            Question::DeleteService(id) => Action::DeleteService(id),
            Question::DeleteProject(id) => Action::DeleteProject(id),
            Question::TurnKeepAliveOff => Action::TurnKeepAlive(false),
        })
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

    /// Selects a Project, and a Service of it if there is one to select.
    pub fn select(&mut self, project_id: Id, service_id: Option<Id>) -> Option<Action> {
        let project = self.projects.iter().find(|project| project.id == project_id)?;
        let is_selected = self.selected_project_id == Some(project_id);
        let service_id =
            service_id.or(if is_selected { self.selected_service_id } else { first_service_id(Some(project)) });
        self.selected_project_id = Some(project_id);
        self.change_service(service_id)
    }

    pub fn projects(&self) -> &[Project] {
        &self.projects
    }

    pub fn project_index(&self) -> Option<usize> {
        self.projects.iter().position(|project| Some(project.id) == self.selected_project_id)
    }

    pub fn service_index(&self) -> Option<usize> {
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

/// Deleting can't be undone, so only `y` confirms it.
fn confirmation_button(key: KeyEvent, question: Question) -> Button {
    match key.code {
        KeyCode::Char('c') if is_ctrl(key) => Button::Quit,
        KeyCode::Char('y') => Button::Confirm,
        KeyCode::Enter if matches!(question, Question::StopAll(_) | Question::TurnKeepAliveOff) => Button::Confirm,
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
        KeyCode::Char('a') => Some(Button::Add),
        KeyCode::Char('e') => Some(Button::Edit),
        KeyCode::Char('d') => Some(Button::Delete),
        KeyCode::Char('v') => Some(Button::Environment),
        KeyCode::Char('w') => Some(Button::ToggleWrapping),
        KeyCode::Char('K') => Some(Button::KeepAlive),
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
    use localhost_core::{OutputChannel, OutputLine};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::{fixtures, ui};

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
        let projects = fixtures::projects();
        let app = App::new(projects.clone(), HashMap::new());

        assert_eq!(app.focus, Pane::Projects);
        assert_eq!(app.selected_project().map(|project| project.id), Some(projects[0].id));
        assert_eq!(selected_service_id(&app), Some(projects[0].services[0].id));
    }

    #[test]
    fn arrows_and_j_k_move_within_the_focused_list() {
        let projects = fixtures::projects();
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
        let projects = fixtures::projects();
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
        let projects = fixtures::projects();
        let site = projects[1].services[0].id;
        let mut app = App::new(projects, HashMap::new());

        assert_eq!(app.handle_key(key(KeyCode::Down)), Some(Action::FollowLogs(Some(site))));
    }

    #[test]
    fn tab_and_back_tab_cycle_the_panes() {
        let mut app = App::new(fixtures::projects(), HashMap::new());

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
        let projects = fixtures::projects();
        let web = projects[0].services[0].id;
        let mut app = App::new(projects, HashMap::new());

        assert_eq!(app.handle_key(key(KeyCode::Char('s'))), Some(Action::Start(web)));
        assert_eq!(app.handle_key(key(KeyCode::Char('x'))), Some(Action::Stop(web)));
        assert_eq!(app.handle_key(key(KeyCode::Char('r'))), Some(Action::Restart(web)));
    }

    #[test]
    fn starting_a_project_needs_no_confirmation() {
        let projects = fixtures::projects();
        let shop = projects[0].id;
        let mut app = App::new(projects, HashMap::new());

        assert_eq!(app.handle_key(key(KeyCode::Char('S'))), Some(Action::StartAll(shop)));
    }

    #[test]
    fn stopping_a_project_asks_first() {
        let projects = fixtures::projects();
        let shop = projects[0].id;
        let mut app = App::new(projects, HashMap::new());

        assert_eq!(app.handle_key(key(KeyCode::Char('X'))), None);
        assert_eq!(app.confirming, Some(Question::StopAll(shop)));
        assert_eq!(app.handle_key(key(KeyCode::Char('y'))), Some(Action::StopAll(shop)));
        assert_eq!(app.confirming, None);

        app.handle_key(key(KeyCode::Char('X')));
        assert_eq!(app.handle_key(key(KeyCode::Enter)), Some(Action::StopAll(shop)));
    }

    #[test]
    fn k_turns_the_keep_alive_on_at_once_and_off_after_asking() {
        let mut app = App::new(fixtures::projects(), HashMap::new());
        app.keep_alive = KeepAlive::Off;
        assert_eq!(app.handle_key(key(KeyCode::Char('K'))), Some(Action::TurnKeepAlive(true)));

        for keep_alive in [KeepAlive::On, KeepAlive::Restarting] {
            app.keep_alive = keep_alive;
            assert_eq!(app.handle_key(key(KeyCode::Char('K'))), None);
            assert_eq!(app.confirming, Some(Question::TurnKeepAliveOff));
            assert_eq!(app.handle_key(key(KeyCode::Char('y'))), Some(Action::TurnKeepAlive(false)));
        }
    }

    #[test]
    fn says_why_the_keep_alive_cannot_be_turned_on() {
        let mut app = App::new(fixtures::projects(), HashMap::new());

        assert_eq!(app.handle_key(key(KeyCode::Char('K'))), None);
        assert!(app.message.unwrap().contains("systemd"));
    }

    #[test]
    fn any_other_key_cancels_the_confirmation() {
        for code in [KeyCode::Char('n'), KeyCode::Esc, KeyCode::Char('q')] {
            let mut app = App::new(fixtures::projects(), HashMap::new());
            app.handle_key(key(KeyCode::Char('X')));

            assert_eq!(app.handle_key(key(code)), None);
            assert_eq!(app.confirming, None);
        }
    }

    #[test]
    fn q_and_ctrl_c_quit() {
        let mut app = App::new(fixtures::projects(), HashMap::new());

        assert_eq!(app.handle_key(key(KeyCode::Char('q'))), Some(Action::Quit));
        assert_eq!(app.handle_key(ctrl(KeyCode::Char('c'))), Some(Action::Quit));
        app.handle_key(key(KeyCode::Char('X')));
        assert_eq!(app.handle_key(ctrl(KeyCode::Char('c'))), Some(Action::Quit));
    }

    #[test]
    fn key_releases_are_ignored() {
        let mut app = App::new(fixtures::projects(), HashMap::new());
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
        let projects = fixtures::projects();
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
        let projects = fixtures::projects();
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
        let mut app = App::new(fixtures::projects(), HashMap::new());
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
        let projects = fixtures::projects();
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
        let projects = fixtures::projects();
        let api = projects[0].services[1].id;
        let mut app = App::new(projects, HashMap::new());
        app.select_service(1);

        assert_eq!(app.select_project(0), None);
        assert_eq!(selected_service_id(&app), Some(api));
    }

    const SIZE: (u16, u16) = (80, 24);

    fn draw(app: &mut App) -> Terminal<TestBackend> {
        let mut terminal = Terminal::new(TestBackend::new(SIZE.0, SIZE.1)).unwrap();
        terminal.draw(|frame| ui::draw(frame, app)).unwrap();
        terminal
    }

    /// Draws the App, then sends it `kind` where `text` first appears.
    fn mouse_on(app: &mut App, text: &str, kind: MouseEventKind) -> Option<Action> {
        let terminal = draw(app);
        let buffer = terminal.backend().buffer();
        let found = (0..SIZE.1).find_map(|row| {
            let line: String = (0..SIZE.0).map(|column| buffer[(column, row)].symbol()).collect();
            let start = line.find(text)?;
            Some((line[..start].chars().count() as u16, row))
        });
        let (column, row) = found.unwrap_or_else(|| panic!("{text} is not on screen"));
        app.handle_mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE })
    }

    fn click_on(app: &mut App, text: &str) -> Option<Action> {
        mouse_on(app, text, MouseEventKind::Down(MouseButton::Left))
    }

    #[test]
    fn clicking_a_project_selects_and_focuses_it() {
        let projects = fixtures::projects();
        let (blog, site) = (projects[1].id, projects[1].services[0].id);
        let mut app = App::new(projects, HashMap::new());
        app.focus = Pane::Logs;

        assert_eq!(click_on(&mut app, "blog"), Some(Action::FollowLogs(Some(site))));
        assert_eq!(app.selected_project().unwrap().id, blog);
        assert_eq!(app.focus, Pane::Projects);
    }

    #[test]
    fn clicking_a_service_selects_and_focuses_it() {
        let projects = fixtures::projects();
        let api = projects[0].services[1].id;
        let mut app = App::new(projects, HashMap::new());

        assert_eq!(click_on(&mut app, "api"), Some(Action::FollowLogs(Some(api))));
        assert_eq!(selected_service_id(&app), Some(api));
        assert_eq!(app.focus, Pane::Services);
    }

    #[test]
    fn clicking_the_logs_focuses_them() {
        let mut app = app_with_log();

        assert_eq!(click_on(&mut app, "99"), None);
        assert_eq!(app.focus, Pane::Logs);
    }

    #[test]
    fn clicking_in_a_scrolled_list_selects_the_row_shown() {
        let projects = (0..50).map(|index| fixtures::project(&format!("project-{index}"), vec![])).collect();
        let mut app = App::new(projects, HashMap::new());
        app.select_project(49);

        click_on(&mut app, "project-46");

        assert_eq!(app.selected_project().unwrap().name, "project-46");
    }

    #[test]
    fn clicking_below_the_last_row_keeps_the_selection() {
        let projects = fixtures::projects();
        let web = projects[0].services[0].id;
        let mut app = App::new(projects, HashMap::new());
        draw(&mut app);
        let services = app.regions.services;
        let kind = MouseEventKind::Down(MouseButton::Left);
        let (column, row) = (services.x, services.bottom() - 1);

        assert_eq!(app.handle_mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE }), None);
        assert_eq!(selected_service_id(&app), Some(web));
    }

    #[test]
    fn every_footer_button_does_what_its_key_does() {
        let projects = fixtures::projects();
        let project_labels = ["S start all", "X stop all", "v variables", "a add", "e edit", "d delete", "q quit"];
        let service_labels = ["s start", "x stop", "r restart", "a add", "e edit", "d delete", "q quit"];
        let labels = project_labels.map(|label| (Pane::Projects, label)).into_iter();
        let labels = labels.chain(service_labels.map(|label| (Pane::Services, label)));
        for (pane, label) in labels.chain([(Pane::Logs, "w wrap")]) {
            let mut clicked = App::new(projects.clone(), HashMap::new());
            let mut typed = App::new(projects.clone(), HashMap::new());
            (clicked.focus, typed.focus) = (pane, pane);

            let expected = typed.handle_key(key(KeyCode::Char(label.chars().next().unwrap())));

            assert_eq!(click_on(&mut clicked, label), expected, "{label}");
            assert_eq!(clicked.confirming, typed.confirming, "{label}");
            assert_eq!(clicked.editor.is_some(), typed.editor.is_some(), "{label}");
            assert_eq!(clicked.log.is_wrapping(), typed.log.is_wrapping(), "{label}");
        }
    }

    #[test]
    fn the_confirmation_can_be_clicked() {
        let projects = fixtures::projects();
        let shop = projects[0].id;
        let mut app = App::new(projects, HashMap::new());

        app.press(Button::StopAll);
        assert_eq!(click_on(&mut app, "n No"), None);
        assert_eq!(app.confirming, None);

        app.press(Button::StopAll);
        assert_eq!(click_on(&mut app, "y Yes"), Some(Action::StopAll(shop)));
    }

    #[test]
    fn clicks_behind_the_confirmation_do_nothing() {
        let projects = fixtures::projects();
        let shop = projects[0].id;
        let mut app = App::new(projects, HashMap::new());
        app.press(Button::StopAll);

        assert_eq!(click_on(&mut app, "blog"), None);
        assert_eq!(click_on(&mut app, "q quit"), None);
        assert_eq!(app.selected_project().unwrap().id, shop);
        assert_eq!(app.confirming, Some(Question::StopAll(shop)));
    }

    #[test]
    fn the_wheel_acts_on_the_pane_under_the_pointer() {
        let projects = fixtures::projects();
        let api = projects[0].services[1].id;
        let mut app = app_with_log();
        app.set_projects(projects);

        mouse_on(&mut app, "web", MouseEventKind::ScrollDown);
        assert_eq!(selected_service_id(&app), Some(api));

        mouse_on(&mut app, "99", MouseEventKind::ScrollUp);
        assert_eq!(top_line(&mut app), "94");
        assert_eq!(app.focus, Pane::Projects);
    }

    #[test]
    fn clicks_are_harmless_without_projects() {
        let mut app = App::new(vec![], HashMap::new());
        draw(&mut app);
        let quit = app.regions.buttons.iter().find(|(_, button)| *button == Button::Quit).unwrap().0;
        for row in 0..SIZE.1 {
            for column in 0..SIZE.0 {
                let kind = MouseEventKind::Down(MouseButton::Left);
                let action = app.handle_mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE });
                let expected = quit.contains(Position::new(column, row)).then_some(Action::Quit);
                assert_eq!(action, expected, "at {column}, {row}");
            }
        }
    }

    fn mouse_at(app: &mut App, kind: MouseEventKind, column: u16, row: u16) -> Option<Action> {
        app.handle_mouse(MouseEvent { kind, column, row, modifiers: KeyModifiers::NONE })
    }

    const DRAG: MouseEventKind = MouseEventKind::Drag(MouseButton::Left);
    const RELEASE: MouseEventKind = MouseEventKind::Up(MouseButton::Left);

    #[test]
    fn dragging_over_the_log_selects_and_releasing_copies() {
        let mut app = app_with_log();
        assert_eq!(click_on(&mut app, "95"), None);
        let logs = app.regions.logs;

        mouse_at(&mut app, DRAG, logs.x + 1, logs.bottom() - 2);

        assert_eq!(app.log.selected_text().unwrap(), "95\n96\n97\n98");
        assert_eq!(mouse_at(&mut app, RELEASE, logs.x + 1, logs.bottom() - 2), Some(Action::CopySelection));
        mouse_at(&mut app, DRAG, logs.x, logs.y);
        assert_eq!(app.log.selected_text().unwrap(), "95\n96\n97\n98");
    }

    /// Presses the mouse on the top or bottom row of a scroll bar and drags it to the other end.
    fn drag_scroll_bar(app: &mut App, scrolled: Scrolled, is_down: bool) -> Option<Action> {
        draw(app);
        let bar = app.regions.scroll_bars.iter().find(|bar| bar.scrolled == scrolled).unwrap().area;
        let (from, to) = if is_down { (bar.top(), bar.bottom() - 1) } else { (bar.bottom() - 1, bar.top()) };
        mouse_at(app, MouseEventKind::Down(MouseButton::Left), bar.x, from);
        let action = mouse_at(app, DRAG, 0, to);
        assert_eq!(mouse_at(app, RELEASE, 0, to), None);
        mouse_at(app, DRAG, 0, from);
        draw(app);
        action
    }

    #[test]
    fn dragging_the_log_scroll_bar_scrolls_and_selects_nothing() {
        let mut app = app_with_log();

        drag_scroll_bar(&mut app, Scrolled::Pane(Pane::Logs), false);
        assert_eq!(app.log.top(), 0);
        assert_eq!(app.focus, Pane::Logs);
        assert!(!app.log.is_selecting());

        drag_scroll_bar(&mut app, Scrolled::Pane(Pane::Logs), true);
        assert!(app.log.is_following());
    }

    #[test]
    fn the_log_scrolls_sideways_by_its_scroll_bar_and_the_wheel() {
        let mut app = App::new(fixtures::projects(), HashMap::new());
        app.log.append(&[OutputLine::new(OutputChannel::Stdout, "x".repeat(200))]);
        draw(&mut app);
        let logs = app.regions.logs;
        let last_column = 200 - logs.width;

        mouse_at(&mut app, MouseEventKind::Down(MouseButton::Left), logs.x, logs.bottom());
        mouse_at(&mut app, DRAG, logs.right(), logs.y);
        assert_eq!((app.log.column(), app.focus), (last_column, Pane::Logs));
        mouse_at(&mut app, RELEASE, logs.right(), logs.y);

        mouse_at(&mut app, MouseEventKind::ScrollLeft, logs.x, logs.y);
        assert_eq!(app.log.column(), last_column - 8);
        let (kind, modifiers) = (MouseEventKind::ScrollUp, KeyModifiers::SHIFT);
        app.handle_mouse(MouseEvent { kind, column: logs.x, row: logs.y, modifiers });
        assert_eq!(app.log.column(), last_column - 16);
        mouse_at(&mut app, MouseEventKind::ScrollRight, logs.x, logs.y);
        assert_eq!(app.log.column(), last_column - 8);
    }

    #[test]
    fn dragging_a_list_scroll_bar_keeps_the_selection_in_view() {
        let projects = (0..50).map(|index| fixtures::project(&format!("project-{index}"), vec![])).collect();
        let mut app = App::new(projects, HashMap::new());

        drag_scroll_bar(&mut app, Scrolled::Pane(Pane::Projects), true);
        let height = usize::from(app.regions.projects.height);
        assert_eq!((app.regions.project_offset, app.project_index()), (50 - height, Some(50 - height)));

        drag_scroll_bar(&mut app, Scrolled::Pane(Pane::Projects), false);
        assert_eq!((app.regions.project_offset, app.project_index()), (0, Some(height - 1)));
    }

    #[test]
    fn dragging_the_service_scroll_bar_follows_the_service_it_selects() {
        let services = (0..50).map(|index| fixtures::service(&format!("service-{index}"))).collect();
        let mut app = App::new(vec![fixtures::project("shop", services)], HashMap::new());

        let action = drag_scroll_bar(&mut app, Scrolled::Pane(Pane::Services), true);

        assert_eq!(action, Some(Action::FollowLogs(selected_service_id(&app))));
        assert_eq!(app.service_index(), Some(app.regions.service_offset));
    }

    #[test]
    fn dragging_a_form_scroll_bar_scrolls_it() {
        let mut app = App::new(fixtures::projects(), HashMap::new());
        app.focus = Pane::Services;
        app.press(Button::Edit);
        let mut terminal = Terminal::new(TestBackend::new(80, 12)).unwrap();
        terminal.draw(|frame| crate::ui::draw(frame, &mut app)).unwrap();
        let bar = app.regions.scroll_bars[0].area;

        mouse_at(&mut app, MouseEventKind::Down(MouseButton::Left), bar.x, bar.top());
        mouse_at(&mut app, DRAG, bar.x, bar.bottom());
        terminal.draw(|frame| crate::ui::draw(frame, &mut app)).unwrap();

        assert!(terminal.backend().to_string().contains("+ Add variable"));
    }

    #[test]
    fn clicking_the_log_copies_nothing_and_clears_the_selection() {
        let mut app = app_with_log();
        click_on(&mut app, "95");
        let logs = app.regions.logs;
        mouse_at(&mut app, DRAG, logs.x + 1, logs.y);
        mouse_at(&mut app, RELEASE, logs.x + 1, logs.y);

        click_on(&mut app, "97");

        assert_eq!(mouse_at(&mut app, RELEASE, logs.x, logs.y), None);
        assert_eq!(app.log.selected_text(), None);
    }

    #[test]
    fn holding_the_mouse_above_the_log_keeps_selecting_older_lines() {
        let mut app = app_with_log();
        click_on(&mut app, "99");
        let logs = app.regions.logs;
        mouse_at(&mut app, DRAG, logs.x, logs.y);
        assert!(!app.is_auto_scrolling());

        mouse_at(&mut app, DRAG, logs.x, logs.y - 1);
        assert!(app.is_auto_scrolling());
        for _ in 0..200 {
            app.auto_scroll();
            draw(&mut app);
        }

        let text = app.log.selected_text().unwrap();
        assert!(text.starts_with("0\n1\n2\n"), "{text}");
        assert_eq!(text.lines().count(), 100);
        mouse_at(&mut app, RELEASE, logs.x, logs.y - 1);
        assert!(!app.is_auto_scrolling());
    }

    #[test]
    fn the_wheel_extends_a_selection_being_dragged() {
        let mut app = app_with_log();
        click_on(&mut app, "99");
        let logs = app.regions.logs;
        mouse_at(&mut app, DRAG, logs.x, logs.y);
        let lines_before = app.log.selected_text().unwrap().lines().count();

        mouse_at(&mut app, MouseEventKind::ScrollUp, logs.x, logs.y);

        assert_eq!(app.log.selected_text().unwrap().lines().count(), lines_before + 3);
    }

    #[test]
    fn escape_clears_the_selection() {
        let mut app = app_with_log();
        click_on(&mut app, "95");
        let logs = app.regions.logs;
        mouse_at(&mut app, DRAG, logs.x + 1, logs.y);
        mouse_at(&mut app, RELEASE, logs.x + 1, logs.y);

        app.handle_key(key(KeyCode::Esc));

        assert_eq!(app.log.selected_text(), None);
    }

    #[test]
    fn dragging_outside_the_log_selects_nothing() {
        let mut app = app_with_log();
        click_on(&mut app, "web");
        let logs = app.regions.logs;

        mouse_at(&mut app, DRAG, logs.x + 1, logs.y + 1);

        assert_eq!(app.log.selected_text(), None);
        assert!(!app.is_auto_scrolling());
    }

    #[test]
    fn deleting_asks_and_only_y_confirms() {
        let projects = fixtures::projects();
        let (shop, web) = (projects[0].id, projects[0].services[0].id);
        for (pane, action) in
            [(Pane::Projects, Action::DeleteProject(shop)), (Pane::Services, Action::DeleteService(web))]
        {
            let mut app = App::new(projects.clone(), HashMap::new());
            app.focus = pane;

            assert_eq!(app.handle_key(key(KeyCode::Char('d'))), None);
            assert_eq!(app.handle_key(key(KeyCode::Enter)), None);
            assert_eq!(app.confirming, None);

            assert_eq!(click_on(&mut app, "d delete"), None);
            assert_eq!(app.handle_key(key(KeyCode::Char('y'))), Some(action));
        }
    }

    #[test]
    fn a_question_about_something_deleted_elsewhere_goes_away() {
        let projects = fixtures::projects();
        let mut changed = projects.clone();
        changed[0].services.remove(0);
        let mut app = App::new(projects, HashMap::new());
        app.focus = Pane::Services;
        app.handle_key(key(KeyCode::Char('d')));

        app.set_projects(changed);

        assert_eq!(app.confirming, None);
    }

    #[test]
    fn editing_is_harmless_without_projects() {
        for pane in [Pane::Projects, Pane::Services, Pane::Logs] {
            let mut app = App::new(vec![], HashMap::new());
            app.focus = pane;
            for code in ['e', 'd', 'v'] {
                assert_eq!(app.handle_key(key(KeyCode::Char(code))), None);
                assert!(app.editor.is_none());
            }
            app.handle_key(key(KeyCode::Char('a')));
            assert!(draw(&mut app).backend().to_string().contains("New project"));
        }
    }
}
