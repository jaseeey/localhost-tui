use localhost_core::{
    Id, Key, NewService, ProfileInput, Project, ProjectChanges, Service, ServiceChanges, VariableInput,
};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::layout::{Constraint, Position, Rect};

use crate::app::Action;
use crate::environment_form::EnvironmentForm;
use crate::project_form::ProjectForm;
use crate::service_form::ServiceForm;
use crate::text_input::{Edit, TextInput};
use crate::variables::VariableTable;

/// The full-screen form that adds or edits a Project, a Service or an environment.
pub struct Editor {
    pub form: Form,
    pub focus: CellId,
    pub error: Option<String>,
    pub is_saving: bool,
    /// Whether it asks before throwing changes away.
    pub is_discarding: bool,
    /// The first line shown, and whether the next frame has to scroll to the focused cell.
    pub scroll: usize,
    pub should_show_focus: bool,
    is_changed: bool,
}

pub enum Form {
    Service(Box<ServiceForm>),
    Project(Box<ProjectForm>),
    Environment(Box<EnvironmentForm>),
}

/// What every form offers the Editor. Its rows describe the form as it is now, and are made again for each frame.
pub trait Fields {
    fn title(&self) -> String;
    fn rows(&self) -> Vec<Row<'_>>;
    fn input(&mut self, id: CellId) -> Option<&mut TextInput>;
    /// Reacts to text typed in a cell.
    fn edited(&mut self, id: CellId);
    /// Presses a check or a button.
    fn press(&mut self, id: CellId) -> Option<Action>;
    /// Reacts to the focus leaving a cell.
    fn left(&mut self, id: CellId) -> Option<Action>;
    /// Something to do first when the user saves.
    fn before_saving(&mut self) -> Option<Action> {
        None
    }
    fn request(&self) -> Result<Request, String>;
}

/// What can have the focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellId {
    Name,
    Key,
    Folder,
    Command,
    RunBefore,
    PythonEnvironment,
    Port,
    PortCanChange,
    Url,
    Dependency(Id),
    IsManual,
    Suggestion(usize),
    ProfileName(Id),
    IsActiveProfile(Id),
    RemoveProfile(Id),
    AddProfile,
    VariableName(Id),
    VariableValue(Id),
    IsSecret(Id),
    Reveal(Id),
    RemoveVariable(Id),
    AddVariable(Id),
}

pub enum Row<'a> {
    Cells(&'static str, Vec<Cell<'a>>),
    /// A title and a few words about what follows.
    Heading(&'static str, &'static str),
    Note(String),
    Gap,
}

pub struct Cell<'a> {
    pub id: CellId,
    pub control: Control<'a>,
    pub width: Constraint,
}

pub enum Control<'a> {
    Text {
        input: &'a TextInput,
        placeholder: String,
        is_masked: bool,
    },
    Check {
        is_on: bool,
        is_enabled: bool,
        label: String,
    },
    Button(&'static str),
    /// Keeps the cells after it in line with the rows around. It can't have the focus.
    Space,
}

/// A change to save, made from a form.
#[derive(Debug)]
pub enum Request {
    AddService { project_id: Id, service: NewService, variables: Vec<VariableInput>, dependencies: Vec<Id> },
    EditService { service_id: Id, changes: Box<ServiceChanges> },
    AddProject { name: String, key: Key, folder: String, services: Vec<NewService> },
    EditProject { project_id: Id, changes: ProjectChanges },
    SaveEnvironment { project_id: Id, variables: Vec<VariableInput>, profiles: Vec<ProfileInput>, active: Option<u32> },
}

impl Editor {
    pub fn new_service(project: &Project) -> Editor {
        Editor::new(Form::Service(Box::new(ServiceForm::new(project, None))), CellId::Name)
    }

    pub fn edit_service(project: &Project, service: &Service) -> Editor {
        Editor::new(Form::Service(Box::new(ServiceForm::new(project, Some(service)))), CellId::Name)
    }

    pub fn new_project(projects: &[Project]) -> Editor {
        Editor::new(Form::Project(Box::new(ProjectForm::new(projects, None))), CellId::Folder)
    }

    pub fn edit_project(projects: &[Project], project: &Project) -> Editor {
        Editor::new(Form::Project(Box::new(ProjectForm::new(projects, Some(project)))), CellId::Folder)
    }

    pub fn environment(project: &Project) -> Editor {
        let form = EnvironmentForm::new(project);
        let focus = CellId::AddVariable(form.variables.id);
        let mut editor = Editor::new(Form::Environment(Box::new(form)), focus);
        editor.focus = editor.cell_ids()[0];
        editor
    }

    fn new(form: Form, focus: CellId) -> Editor {
        Editor {
            form,
            focus,
            error: None,
            is_saving: false,
            is_discarding: false,
            scroll: 0,
            should_show_focus: true,
            is_changed: false,
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Option<Action> {
        let is_ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let is_ctrl_c = is_ctrl && key.code == KeyCode::Char('c');
        if is_ctrl_c && (self.is_saving || self.is_discarding) {
            return Some(Action::Quit);
        }
        if self.is_saving {
            return None;
        }
        if self.is_discarding {
            return self.answer(key.code == KeyCode::Char('y'));
        }
        self.should_show_focus = true;
        match key.code {
            KeyCode::Esc => self.cancel(),
            _ if is_ctrl_c => self.cancel(),
            KeyCode::Char('s') if is_ctrl => self.save(),
            KeyCode::Tab => self.step(1),
            KeyCode::BackTab => self.step(-1),
            KeyCode::Down => self.step_row(1),
            KeyCode::Up => self.step_row(-1),
            _ => self.use_cell(key),
        }
    }

    /// Answers whether to throw the changes away.
    pub fn answer(&mut self, should_discard: bool) -> Option<Action> {
        self.is_discarding = false;
        should_discard.then_some(Action::CloseEditor)
    }

    /// Closes the form, asking first if something was changed.
    pub fn cancel(&mut self) -> Option<Action> {
        if self.is_saving {
            return None;
        }
        self.is_discarding = self.is_changed;
        (!self.is_changed).then_some(Action::CloseEditor)
    }

    pub fn save(&mut self) -> Option<Action> {
        if self.is_saving {
            return None;
        }
        self.error = None;
        if let Some(action) = self.form.fields_mut().before_saving() {
            return Some(action);
        }
        self.is_saving = true;
        Some(Action::Save)
    }

    /// Shows why saving, or something else it asked for, failed.
    pub fn fail(&mut self, problem: String) {
        self.is_saving = false;
        self.error = Some(problem);
    }

    fn step(&mut self, step: isize) -> Option<Action> {
        let ids = self.cell_ids();
        let index = ids.iter().position(|id| *id == self.focus).unwrap_or_default();
        let next = (index as isize + step).rem_euclid(ids.len() as isize) as usize;
        self.focus_on(ids[next])
    }

    /// Moves to the first cell of the next or previous row that has any.
    fn step_row(&mut self, step: isize) -> Option<Action> {
        let rows: Vec<Vec<CellId>> = self.rows_of_ids();
        let index = rows.iter().position(|ids| ids.contains(&self.focus)).unwrap_or_default();
        let next = index.checked_add_signed(step).filter(|index| *index < rows.len())?;
        self.focus_on(rows[next][0])
    }

    fn cell_ids(&self) -> Vec<CellId> {
        self.rows_of_ids().concat()
    }

    fn rows_of_ids(&self) -> Vec<Vec<CellId>> {
        let rows = self.form.fields().rows();
        rows.iter()
            .filter_map(|row| match row {
                Row::Cells(_, cells) => {
                    Some(cells.iter().filter(|cell| cell.can_focus()).map(|cell| cell.id).collect())
                }
                Row::Heading(..) | Row::Note(_) | Row::Gap => None,
            })
            .collect()
    }

    fn focus_on(&mut self, id: CellId) -> Option<Action> {
        let previous = std::mem::replace(&mut self.focus, id);
        self.should_show_focus = true;
        if previous == id { None } else { self.form.fields_mut().left(previous) }
    }

    /// Types in the focused cell or, if it isn't text, presses it.
    fn use_cell(&mut self, key: KeyEvent) -> Option<Action> {
        let Some(input) = self.form.fields_mut().input(self.focus) else {
            return match key.code {
                KeyCode::Enter | KeyCode::Char(' ') => self.press(),
                KeyCode::Right => self.step(1),
                KeyCode::Left => self.step(-1),
                _ => None,
            };
        };
        if key.code == KeyCode::Enter {
            return self.step(1);
        }
        let edit = input.handle_key(key);
        self.note_edit(edit);
        None
    }

    fn press(&mut self) -> Option<Action> {
        let ids = self.cell_ids();
        let index = ids.iter().position(|id| *id == self.focus)?;
        self.is_changed |= !matches!(self.focus, CellId::Reveal(_));
        let action = self.form.fields_mut().press(self.focus);
        let does_replace_cells = matches!(
            self.focus,
            CellId::AddVariable(_) | CellId::RemoveVariable(_) | CellId::AddProfile | CellId::RemoveProfile(_)
        );
        if does_replace_cells {
            // What was added took the button's place, and what followed a removed row took its.
            let ids = self.cell_ids();
            self.focus = ids[index.min(ids.len() - 1)];
        }
        action
    }

    pub fn paste(&mut self, text: &str) {
        if self.is_saving || self.is_discarding {
            return;
        }
        if let Some(input) = self.form.fields_mut().input(self.focus) {
            let edit = input.paste(text);
            self.should_show_focus = true;
            self.note_edit(edit);
        }
    }

    fn note_edit(&mut self, edit: Edit) {
        if edit == Edit::Changed {
            self.is_changed = true;
            self.form.fields_mut().edited(self.focus);
        }
    }

    /// Clicks a cell drawn in `area`: focuses it, then presses it or puts the cursor where the mouse is.
    pub fn click(&mut self, id: CellId, area: Rect, position: Position) -> Option<Action> {
        if self.is_saving || self.is_discarding {
            return None;
        }
        let is_focused = self.focus == id;
        let is_masked = self.is_masked(id);
        let action = self.focus_on(id);
        match self.form.fields_mut().input(id) {
            Some(input) => {
                input.click((position.x - area.x).into(), area.width.into(), is_focused, is_masked);
                action
            }
            None => self.press().or(action),
        }
    }

    fn is_masked(&self, id: CellId) -> bool {
        self.form.fields().rows().iter().any(|row| match row {
            Row::Cells(_, cells) => {
                cells.iter().any(|cell| cell.id == id && matches!(cell.control, Control::Text { is_masked: true, .. }))
            }
            Row::Heading(..) | Row::Note(_) | Row::Gap => false,
        })
    }
}

impl Form {
    pub fn fields(&self) -> &dyn Fields {
        match self {
            Form::Service(form) => form.as_ref(),
            Form::Project(form) => form.as_ref(),
            Form::Environment(form) => form.as_ref(),
        }
    }

    /// Every table of variables in the form.
    pub fn tables(&mut self) -> Vec<&mut VariableTable> {
        match self {
            Form::Service(form) => vec![form.variables()],
            Form::Project(_) => Vec::new(),
            Form::Environment(form) => form.tables().collect(),
        }
    }

    fn fields_mut(&mut self) -> &mut dyn Fields {
        match self {
            Form::Service(form) => form.as_mut(),
            Form::Project(form) => form.as_mut(),
            Form::Environment(form) => form.as_mut(),
        }
    }
}

impl<'a> Cell<'a> {
    pub fn new(id: CellId, control: Control<'a>) -> Cell<'a> {
        let width = match &control {
            Control::Text { .. } => Constraint::Fill(1),
            Control::Check { label, .. } => Constraint::Length(label.chars().count() as u16 + 4),
            Control::Button(label) => Constraint::Length(label.chars().count() as u16),
            Control::Space => Constraint::Fill(1),
        };
        Cell { id, control, width }
    }

    pub fn text(id: CellId, input: &'a TextInput, placeholder: impl Into<String>) -> Cell<'a> {
        Cell::new(id, Control::Text { input, placeholder: placeholder.into(), is_masked: false })
    }

    pub fn check(id: CellId, is_on: bool, label: impl Into<String>) -> Cell<'a> {
        Cell::new(id, Control::Check { is_on, is_enabled: true, label: label.into() })
    }

    pub fn button(id: CellId, label: &'static str) -> Cell<'a> {
        Cell::new(id, Control::Button(label))
    }

    pub fn can_focus(&self) -> bool {
        !matches!(self.control, Control::Space)
    }

    pub fn width(self, width: Constraint) -> Cell<'a> {
        Cell { width, ..self }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use localhost_core::{NewService, VariableValue};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

    use super::*;
    use crate::app::{App, Pane};
    use crate::{fixtures, ui};

    const SAVE: (KeyCode, KeyModifiers) = (KeyCode::Char('s'), KeyModifiers::CONTROL);

    fn press(app: &mut App, code: KeyCode) -> Option<Action> {
        app.handle_key(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn type_text(app: &mut App, text: &str) {
        for character in text.chars() {
            press(app, KeyCode::Char(character));
        }
    }

    fn focus(app: &mut App, id: CellId) {
        app.editor.as_mut().unwrap().focus_on(id);
    }

    fn fill(app: &mut App, id: CellId, text: &str) {
        focus(app, id);
        app.handle_key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        type_text(app, text);
    }

    fn request(app: &App) -> Result<Request, String> {
        app.editor.as_ref().unwrap().form.fields().request()
    }

    fn screen(app: &mut App, width: u16, height: u16) -> Terminal<TestBackend> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| ui::draw(frame, app)).unwrap();
        terminal
    }

    fn click(app: &mut App, id: CellId) -> Option<Action> {
        screen(app, 100, 40);
        let area = app.regions.cells.iter().find(|(_, cell)| *cell == id).unwrap().0;
        let kind = MouseEventKind::Down(MouseButton::Left);
        app.handle_mouse(MouseEvent { kind, column: area.x, row: area.y, modifiers: KeyModifiers::NONE })
    }

    /// `shop`, where `web` starts after `api`, with the Services focused.
    fn shop() -> App {
        let mut web = fixtures::service("web");
        web.dependency_keys = vec![fixtures::service("api").key];
        web.port = Some(3000);
        let project = fixtures::project("shop", vec![web, fixtures::service("api"), fixtures::service("worker")]);
        let mut app = App::new(vec![project], HashMap::new());
        app.focus = Pane::Services;
        app
    }

    fn service_ids(app: &App) -> Vec<Id> {
        app.selected_project().unwrap().services.iter().map(|service| service.id).collect()
    }

    #[test]
    fn adds_a_service_with_every_option() {
        let mut app = shop();
        let api = service_ids(&app)[1];
        press(&mut app, KeyCode::Char('a'));
        type_text(&mut app, "Job Queue");
        fill(&mut app, CellId::Folder, "jobs");
        fill(&mut app, CellId::Command, "run --port $PORT");
        fill(&mut app, CellId::RunBefore, "nvm use");
        fill(&mut app, CellId::PythonEnvironment, ".venv");
        fill(&mut app, CellId::Port, "4000");
        fill(&mut app, CellId::Url, "http://localhost:4000/admin");
        for id in [CellId::PortCanChange, CellId::Dependency(api), CellId::IsManual] {
            focus(&mut app, id);
            press(&mut app, KeyCode::Char(' '));
        }

        assert_eq!(app.handle_key(KeyEvent::new(SAVE.0, SAVE.1)), Some(Action::Save));
        let Request::AddService { service, dependencies, variables, .. } = request(&app).unwrap() else { panic!() };

        assert_eq!(dependencies, [api]);
        assert!(variables.is_empty());
        let expected = NewService {
            name: "Job Queue".into(),
            key: Key::new("job-queue").unwrap(),
            working_directory: "jobs".into(),
            command_line: "run --port $PORT".into(),
            port: Some(4000),
            url: Some("http://localhost:4000/admin".into()),
            port_can_change: false,
            is_excluded_from_start_all: true,
            dependency_keys: vec![],
            python_environment: Some(".venv".into()),
            run_before: Some("nvm use".into()),
        };
        assert_eq!(service, expected);
    }

    #[test]
    fn a_new_services_key_follows_its_name_until_edited() {
        let mut app = shop();
        press(&mut app, KeyCode::Char('a'));
        type_text(&mut app, "web");
        let key = |app: &App| match request(app).unwrap() {
            Request::AddService { service, .. } => service.key.to_string(),
            request => panic!("{request:?}"),
        };
        assert_eq!(key(&app), "web-2");

        fill(&mut app, CellId::Key, "site");
        fill(&mut app, CellId::Name, "Shop window");

        assert_eq!(key(&app), "site");
    }

    #[test]
    fn editing_starts_from_what_is_saved() {
        let mut app = shop();
        let ids = service_ids(&app);
        press(&mut app, KeyCode::Char('e'));

        let Request::EditService { service_id, changes } = request(&app).unwrap() else { panic!() };

        assert_eq!(service_id, ids[0]);
        assert_eq!(changes.name.as_deref(), Some("web"));
        assert_eq!(changes.command_line.as_deref(), Some("true"));
        assert_eq!(changes.port, Some(Some(3000)));
        assert_eq!(changes.dependencies, Some(vec![ids[1]]));
    }

    #[test]
    fn a_dependency_that_makes_a_cycle_cannot_be_ticked() {
        let mut app = shop();
        let ids = service_ids(&app);
        app.select_service(1);
        press(&mut app, KeyCode::Char('e'));

        click(&mut app, CellId::Dependency(ids[0]));
        click(&mut app, CellId::Dependency(ids[2]));

        let Request::EditService { changes, .. } = request(&app).unwrap() else { panic!() };
        assert_eq!(changes.dependencies, Some(vec![ids[2]]));
        assert!(screen(&mut app, 100, 40).backend().to_string().contains("cycle"));
    }

    #[test]
    fn reports_a_port_that_is_not_a_number() {
        let mut app = shop();
        press(&mut app, KeyCode::Char('e'));
        fill(&mut app, CellId::Port, "http");

        assert!(request(&app).unwrap_err().contains("http"));
    }

    #[test]
    fn cancelling_asks_only_when_something_changed() {
        let mut app = shop();
        press(&mut app, KeyCode::Char('e'));
        press(&mut app, KeyCode::Tab);
        press(&mut app, KeyCode::Esc);
        assert!(app.editor.is_none());

        press(&mut app, KeyCode::Char('e'));
        type_text(&mut app, "x");
        press(&mut app, KeyCode::Esc);
        assert!(screen(&mut app, 100, 40).backend().to_string().contains("Discard your changes?"));
        press(&mut app, KeyCode::Char('n'));
        assert!(app.editor.is_some());
        press(&mut app, KeyCode::Esc);
        press(&mut app, KeyCode::Char('y'));
        assert!(app.editor.is_none());
    }

    #[test]
    fn letters_are_typed_and_never_act_on_services() {
        let mut app = shop();
        press(&mut app, KeyCode::Char('a'));

        for character in "qsxrSXaedv".chars() {
            assert_eq!(press(&mut app, KeyCode::Char(character)), None);
        }

        let Request::AddService { service, .. } = request(&app).unwrap() else { panic!() };
        assert_eq!(service.name, "qsxrSXaedv");
    }

    #[test]
    fn nothing_can_be_changed_while_saving() {
        let mut app = shop();
        press(&mut app, KeyCode::Char('e'));
        app.handle_key(KeyEvent::new(SAVE.0, SAVE.1));

        type_text(&mut app, "x");
        press(&mut app, KeyCode::Esc);
        assert_eq!(app.handle_key(KeyEvent::new(SAVE.0, SAVE.1)), None);

        assert!(app.editor.is_some());
        let Request::EditService { changes, .. } = request(&app).unwrap() else { panic!() };
        assert_eq!(changes.name.as_deref(), Some("web"));
    }

    #[test]
    fn pasting_types_in_the_focused_field_and_does_nothing_elsewhere() {
        let mut app = shop();
        app.paste("q");
        press(&mut app, KeyCode::Char('a'));

        type_text(&mut app, "web two");
        focus(&mut app, CellId::Command);
        app.paste("npm run dev\n");

        let Request::AddService { service, .. } = request(&app).unwrap() else { panic!() };
        assert_eq!(service.command_line, "npm run dev");
    }

    #[test]
    fn variables_can_be_added_edited_and_removed() {
        let mut app = shop();
        press(&mut app, KeyCode::Char('e'));
        let add = *app.editor.as_ref().unwrap().cell_ids().last().unwrap();

        click(&mut app, add);
        type_text(&mut app, "API_URL");
        press(&mut app, KeyCode::Tab);
        type_text(&mut app, "http://x");
        click(&mut app, add);
        type_text(&mut app, "TOKEN");
        press(&mut app, KeyCode::Tab);
        type_text(&mut app, "hunter2");
        press(&mut app, KeyCode::Tab);
        press(&mut app, KeyCode::Char(' '));

        assert!(!screen(&mut app, 100, 40).backend().to_string().contains("hunter2"));
        let inputs = |app: &App| match request(app).unwrap() {
            Request::EditService { changes, .. } => changes.variables.unwrap(),
            request => panic!("{request:?}"),
        };
        assert_eq!(
            inputs(&app),
            [VariableInput::plain("API_URL", "http://x"), VariableInput::secret("TOKEN", "hunter2")]
        );

        let remove =
            *app.editor.as_ref().unwrap().cell_ids().iter().find(|id| matches!(id, CellId::RemoveVariable(_))).unwrap();
        click(&mut app, remove);
        assert_eq!(inputs(&app), [VariableInput::secret("TOKEN", "hunter2")]);
    }

    /// A Project form whose folder holds `web` and, less surely, `lint`.
    fn scanned_project() -> App {
        let folder = tempfile::tempdir().unwrap();
        let package = r#"{"scripts":{"dev":"vite","lint":"eslint ."},"devDependencies":{"vite":"5"}}"#;
        std::fs::write(folder.path().join("package.json"), package).unwrap();
        let found = localhost_core::ProjectScanner::default().scan_folder(folder.path().to_str().unwrap());
        assert!(!found.is_empty());
        let mut app = App::new(vec![], HashMap::new());
        press(&mut app, KeyCode::Char('a'));
        type_text(&mut app, "/code/My Shop");
        assert_eq!(press(&mut app, KeyCode::Tab), Some(Action::ScanFolder));
        let Form::Project(form) = &mut app.editor.as_mut().unwrap().form else { panic!() };
        assert_eq!(form.scanning(), Some("/code/My Shop"));
        form.scanned(Some(found));
        app
    }

    #[test]
    fn a_new_project_takes_its_name_from_its_folder_and_the_ticked_services() {
        let mut app = scanned_project();
        let Request::AddProject { name, key, folder, services } = request(&app).unwrap() else { panic!() };
        assert_eq!((name.as_str(), key.as_str(), folder.as_str()), ("My Shop", "my-shop", "/code/My Shop"));
        assert_eq!(services.len(), 1);

        click(&mut app, CellId::Suggestion(0));

        let Request::AddProject { services, .. } = request(&app).unwrap() else { panic!() };
        assert!(services.is_empty());
    }

    #[test]
    fn saving_straight_after_typing_a_folder_looks_in_it_first() {
        let mut app = App::new(vec![], HashMap::new());
        press(&mut app, KeyCode::Char('a'));
        type_text(&mut app, "/code/shop");

        assert_eq!(app.handle_key(KeyEvent::new(SAVE.0, SAVE.1)), Some(Action::ScanFolder));
        assert!(!app.editor.as_ref().unwrap().is_saving);
    }

    #[test]
    fn edits_the_environment_with_one_active_profile() {
        let mut app = shop();
        press(&mut app, KeyCode::Char('v'));
        click(&mut app, CellId::AddProfile);
        click(&mut app, CellId::AddProfile);
        let actives = |app: &App| {
            let ids = app.editor.as_ref().unwrap().cell_ids();
            ids.into_iter().filter(|id| matches!(id, CellId::IsActiveProfile(_))).collect::<Vec<_>>()
        };
        for id in actives(&app) {
            click(&mut app, id);
        }

        let Request::SaveEnvironment { profiles, active, .. } = request(&app).unwrap() else { panic!() };
        assert_eq!(
            profiles.iter().map(|profile| profile.name.as_str()).collect::<Vec<_>>(),
            ["Development", "Testing"]
        );
        assert_eq!(active, Some(1));

        let CellId::IsActiveProfile(second) = actives(&app)[1] else { panic!() };
        fill(&mut app, CellId::ProfileName(second), "Development");
        assert!(request(&app).unwrap_err().contains("Development"));
        click(&mut app, CellId::RemoveProfile(second));
        let Request::SaveEnvironment { profiles, active, .. } = request(&app).unwrap() else { panic!() };
        assert_eq!((profiles.len(), active), (1, None));
    }

    #[test]
    fn a_stored_secret_is_kept_unless_replaced() {
        let layer = localhost_core::VariableLayer::Service(Id::new());
        let mut saved = localhost_core::Variables::default();
        saved.secret_names.push("TOKEN".into());
        let mut table = VariableTable::new(Some(layer), &saved);
        assert_eq!(table.inputs().unwrap(), [VariableInput::existing_secret("TOKEN")]);
        let ids: Vec<CellId> = table
            .rows("")
            .iter()
            .flat_map(|row| match row {
                Row::Cells(_, cells) => cells.iter().map(|cell| cell.id).collect(),
                _ => vec![],
            })
            .collect();

        table.input(ids[0]).unwrap().set("");
        assert!(table.inputs().is_err(), "a cleared name must not delete the secret");
        table.input(ids[0]).unwrap().set("KEY");
        assert_eq!(table.inputs().unwrap(), [VariableInput::renamed_secret("KEY", "TOKEN")]);

        assert!(matches!(table.press(ids[2]), Some(Action::ReadSecret(_))));
        table.secret_read(localhost_core::VariableLayer::Service(Id::new()), "TOKEN", "wrong owner");
        assert!(matches!(table.inputs().unwrap()[0].value, VariableValue::ExistingSecret { .. }));
        table.secret_read(layer, "TOKEN", "hunter2");
        assert_eq!(table.inputs().unwrap(), [VariableInput::plain("KEY", "hunter2")]);
    }

    #[test]
    fn the_focused_field_is_always_shown() {
        let mut app = shop();
        press(&mut app, KeyCode::Char('e'));
        let count = app.editor.as_ref().unwrap().cell_ids().len();

        for _ in 0..count * 2 {
            press(&mut app, KeyCode::Tab);
            screen(&mut app, 60, 12);
            let focus = app.editor.as_ref().unwrap().focus;
            assert!(app.regions.cells.iter().any(|(_, id)| *id == focus), "{focus:?} is out of sight");
        }
    }

    #[test]
    fn forms_survive_any_terminal_size() {
        for key in ['a', 'e', 'v'] {
            let mut app = shop();
            press(&mut app, KeyCode::Char(key));
            type_text(&mut app, "日本 long text that scrolls");
            app.editor.as_mut().unwrap().fail("A long problem that has to wrap. ".repeat(10));
            app.editor.as_mut().unwrap().is_discarding = true;
            for width in (1..=100).step_by(3) {
                for height in 1..=20 {
                    screen(&mut app, width, height);
                }
            }
        }
    }
}
