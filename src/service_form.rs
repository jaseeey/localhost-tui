use localhost_core::{
    CommandSyntax, Id, Key, LocalhostError, NewService, Project, Service, ServiceChanges, VariableLayer, Variables,
    detect_python_environment,
};
use ratatui::layout::Constraint;

use crate::app::Action;
use crate::editor::{Cell, CellId, Control, Fields, Request, Row};
use crate::text_input::TextInput;
use crate::variables::VariableTable;

/// Adds a Service to a Project, or edits one.
pub struct ServiceForm {
    project: Project,
    service_id: Option<Id>,
    /// The name it is saved under, for the title.
    saved_name: Option<String>,
    name: TextInput,
    key: TextInput,
    /// Until its Key is edited, a new Service's follows its name.
    is_key_edited: bool,
    working_directory: TextInput,
    command_line: TextInput,
    run_before: TextInput,
    python_environment: TextInput,
    /// Until it is edited, a new Service takes the Python environment found for its command.
    is_python_environment_edited: bool,
    detected_environment: Option<String>,
    port: TextInput,
    port_can_change: bool,
    url: TextInput,
    dependencies: Vec<Dependency>,
    /// The Services that start after this one.
    dependents: Vec<String>,
    is_manual: bool,
    variables: VariableTable,
}

/// Another Service of the Project, which this one can start after unless that would make a cycle.
struct Dependency {
    service_id: Id,
    name: String,
    is_on: bool,
    cycle: Option<String>,
}

impl ServiceForm {
    pub fn new(project: &Project, service: Option<&Service>) -> ServiceForm {
        let service_id = service.map(|service| service.id);
        let text = |value: fn(&Service) -> Option<&str>| TextInput::new(service.and_then(value).unwrap_or_default());
        let variables = service.map_or_else(Variables::default, Service::variables);
        let dependents = service_id.map(|id| project.dependents(id)).unwrap_or_default();
        ServiceForm {
            project: project.clone(),
            service_id,
            saved_name: service.map(|service| service.name.clone()),
            name: text(|service| Some(&service.name)),
            key: text(|service| Some(service.key.as_str())),
            is_key_edited: service.is_some(),
            working_directory: TextInput::new(service.map_or(".", |service| &service.working_directory)),
            command_line: text(|service| Some(&service.command_line)),
            run_before: text(|service| service.run_before.as_deref()),
            python_environment: text(|service| service.python_environment.as_deref()),
            is_python_environment_edited: service.is_some(),
            detected_environment: None,
            port: TextInput::new(
                service.and_then(|service| service.port).map(|port| port.to_string()).unwrap_or_default(),
            ),
            port_can_change: service.is_none_or(|service| service.port_can_change),
            url: text(|service| service.url.as_deref()),
            dependencies: dependencies(project, service),
            dependents: dependents.iter().map(|service| service.name.clone()).collect(),
            is_manual: service.is_some_and(|service| service.is_excluded_from_start_all),
            variables: VariableTable::new(service_id.map(VariableLayer::Service), &variables),
        }
    }

    pub fn variables(&mut self) -> &mut VariableTable {
        &mut self.variables
    }

    /// Looks for a virtual environment next to the command, as the desktop app does. Reads the file system.
    pub fn detect_python_environment(&mut self) {
        self.detected_environment = detect_python_environment(
            &self.project.path,
            self.working_directory.text(),
            self.command_line.text(),
            CommandSyntax::HERE,
        );
        if !self.is_python_environment_edited {
            self.python_environment.set(self.detected_environment.clone().unwrap_or_default());
        }
    }

    fn port_rows(&self) -> Vec<Row<'_>> {
        let port = self.port.text().trim();
        let mut cells = vec![Cell::text(CellId::Port, &self.port, "none").width(Constraint::Length(8))];
        if port.is_empty() {
            return vec![Row::Cells("Port", cells)];
        }
        cells.push(Cell::check(
            CellId::PortCanChange,
            self.port_can_change,
            "can use the next free port if it's taken",
        ));
        let mut rows = vec![Row::Cells("Port", cells)];
        if self.variables.has("PORT") {
            rows.push(Row::Note("This port replaces the PORT variable below.".into()));
        }
        if self.port_can_change && !Service::command_line_uses_port(self.command_line.text()) {
            let note = "The command doesn't mention $PORT. If it ignores PORT, don't let the port change.";
            rows.push(Row::Note(note.into()));
        }
        rows
    }

    fn python_rows(&self) -> Vec<Row<'_>> {
        let cell = Cell::text(CellId::PythonEnvironment, &self.python_environment, "optional, such as .venv");
        let mut rows = vec![Row::Cells("Python env", vec![cell])];
        if let Some(detected) = &self.detected_environment {
            let is_used = self.python_environment.text().trim() == detected;
            let note = if is_used { "Found next to this command." } else { "was found next to this command." };
            rows.push(Row::Note(if is_used { note.into() } else { format!("{detected} {note}") }));
        }
        rows
    }

    fn dependency_rows(&self) -> Vec<Row<'_>> {
        let rows = self.dependencies.iter().enumerate().map(|(index, dependency)| {
            let label = match &dependency.cycle {
                Some(cycle) => format!("{} ({cycle})", dependency.name),
                None => dependency.name.clone(),
            };
            let control = Control::Check { is_on: dependency.is_on, is_enabled: dependency.cycle.is_none(), label };
            let cell = Cell::new(CellId::Dependency(dependency.service_id), control);
            Row::Cells(if index == 0 { "Starts after" } else { "" }, vec![cell])
        });
        rows.collect()
    }

    fn manual_rows(&self) -> Vec<Row<'_>> {
        let cell = Cell::check(CellId::IsManual, self.is_manual, "starting the whole project skips this service");
        let mut rows = vec![Row::Cells("Manual", vec![cell])];
        if self.is_manual && !self.dependents.is_empty() {
            rows.push(Row::Note(format!("It still starts when needed by {}.", self.dependents.join(", "))));
        }
        rows
    }

    fn chosen_dependencies(&self) -> Vec<Id> {
        self.dependencies.iter().filter(|dependency| dependency.is_on).map(|dependency| dependency.service_id).collect()
    }
}

fn dependencies(project: &Project, service: Option<&Service>) -> Vec<Dependency> {
    let service_id = service.map(|service| service.id);
    let others = project.services.iter().filter(|other| Some(other.id) != service_id);
    others
        .map(|other| Dependency {
            service_id: other.id,
            name: other.name.clone(),
            is_on: service.is_some_and(|service| service.dependencies.contains(&other.id)),
            cycle: service_id
                .and_then(|id| project.dependency_cycle(id, other.id))
                .map(|keys| LocalhostError::DependencyCycle(keys).message().trim_end_matches('.').to_string()),
        })
        .collect()
}

impl Fields for ServiceForm {
    fn title(&self) -> String {
        match &self.saved_name {
            Some(name) => format!("Edit {name} in {}", self.project.name),
            None => format!("New service in {}", self.project.name),
        }
    }

    fn rows(&self) -> Vec<Row<'_>> {
        let port = self.port.text().trim();
        let url = format!("optional, such as http://localhost:{}", if port.is_empty() { "3000" } else { port });
        let mut rows = vec![
            Row::Cells("Name", vec![Cell::text(CellId::Name, &self.name, "Web")]),
            Row::Cells("Key", vec![Cell::text(CellId::Key, &self.key, "web")]),
            Row::Cells(
                "Folder",
                vec![Cell::text(CellId::Folder, &self.working_directory, ". is the project's folder")],
            ),
            Row::Cells("Command", vec![Cell::text(CellId::Command, &self.command_line, "npm run dev -- --port $PORT")]),
            Row::Cells(
                "Run before",
                vec![Cell::text(CellId::RunBefore, &self.run_before, "optional, such as nvm use")],
            ),
        ];
        rows.extend(self.python_rows());
        rows.extend(self.port_rows());
        rows.push(Row::Cells("URL", vec![Cell::text(CellId::Url, &self.url, url)]));
        rows.extend(self.dependency_rows());
        rows.extend(self.manual_rows());
        rows.extend(self.variables.rows("Variables"));
        rows.push(Row::Note("If the service is running, changes apply when it restarts.".into()));
        rows
    }

    fn input(&mut self, id: CellId) -> Option<&mut TextInput> {
        match id {
            CellId::Name => Some(&mut self.name),
            CellId::Key => Some(&mut self.key),
            CellId::Folder => Some(&mut self.working_directory),
            CellId::Command => Some(&mut self.command_line),
            CellId::RunBefore => Some(&mut self.run_before),
            CellId::PythonEnvironment => Some(&mut self.python_environment),
            CellId::Port => Some(&mut self.port),
            CellId::Url => Some(&mut self.url),
            _ => self.variables.input(id),
        }
    }

    fn edited(&mut self, id: CellId) {
        match id {
            CellId::Name if !self.is_key_edited => {
                let key = self.project.suggested_service_key(self.name.text(), self.service_id);
                self.key.set(key.as_str());
            }
            CellId::Key => self.is_key_edited = true,
            CellId::PythonEnvironment => self.is_python_environment_edited = true,
            _ => self.variables.edited(id),
        }
    }

    fn press(&mut self, id: CellId) -> Option<Action> {
        match id {
            CellId::PortCanChange => self.port_can_change = !self.port_can_change,
            CellId::IsManual => self.is_manual = !self.is_manual,
            CellId::Dependency(id) => {
                let dependency = self.dependencies.iter_mut().find(|dependency| dependency.service_id == id)?;
                dependency.is_on = !dependency.is_on && dependency.cycle.is_none();
            }
            _ => return self.variables.press(id),
        }
        None
    }

    fn left(&mut self, id: CellId) -> Option<Action> {
        matches!(id, CellId::Command | CellId::Folder).then_some(Action::DetectPythonEnvironment)
    }

    fn request(&self) -> Result<Request, String> {
        let key = Key::new(self.key.text().trim()).map_err(|err| err.message())?;
        let port = parse_port(self.port.text())?;
        let variables = self.variables.inputs()?;
        let dependencies = self.chosen_dependencies();
        let text = |input: &TextInput| input.text().to_string();
        let Some(service_id) = self.service_id else {
            let service = NewService {
                name: text(&self.name),
                key,
                working_directory: text(&self.working_directory),
                command_line: text(&self.command_line),
                port,
                url: Some(text(&self.url)),
                port_can_change: self.port_can_change,
                is_excluded_from_start_all: self.is_manual,
                dependency_keys: Vec::new(),
                python_environment: Some(text(&self.python_environment)),
                run_before: Some(text(&self.run_before)),
            };
            return Ok(Request::AddService { project_id: self.project.id, service, variables, dependencies });
        };
        let changes = ServiceChanges {
            name: Some(text(&self.name)),
            key: Some(key),
            working_directory: Some(text(&self.working_directory)),
            command_line: Some(text(&self.command_line)),
            variables: Some(variables),
            dependencies: Some(dependencies),
            is_excluded_from_start_all: Some(self.is_manual),
            port: Some(port),
            url: Some(Some(text(&self.url))),
            port_can_change: Some(self.port_can_change),
            python_environment: Some(Some(text(&self.python_environment))),
            run_before: Some(Some(text(&self.run_before))),
        };
        Ok(Request::EditService { service_id, changes: Box::new(changes) })
    }
}

/// The Port as typed; localhost checks its range.
fn parse_port(text: &str) -> Result<Option<i64>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    text.parse().map(Some).map_err(|_| format!("“{text}” isn't a port number."))
}
