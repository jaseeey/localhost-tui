use std::collections::HashSet;
use std::path::Path;

use localhost_core::{Key, NewService, Project, ProjectChanges, ServiceSuggestion, suggested_project_key};

use crate::app::Action;
use crate::editor::{Cell, CellId, Fields, Request, Row};
use crate::text_input::TextInput;

/// Adds a Project, with the Services found in its folder, or edits one.
pub struct ProjectForm {
    projects: Vec<Project>,
    /// The Project being edited, as it is saved.
    editing: Option<Project>,
    folder: TextInput,
    name: TextInput,
    key: TextInput,
    /// Until they are edited, a new Project's name follows its folder, and its Key its name.
    is_name_edited: bool,
    is_key_edited: bool,
    scan: Scan,
}

/// The search of a new Project's folder for Services to add with it.
enum Scan {
    NotStarted,
    Running { folder: String },
    Done { folder: String, suggestions: Vec<Suggestion> },
}

struct Suggestion {
    service: ServiceSuggestion,
    is_on: bool,
}

impl ProjectForm {
    pub fn new(projects: &[Project], editing: Option<&Project>) -> ProjectForm {
        let text = |value: fn(&Project) -> &str| TextInput::new(editing.map(value).unwrap_or_default());
        ProjectForm {
            projects: projects.to_vec(),
            editing: editing.cloned(),
            folder: text(|project| &project.path),
            name: text(|project| &project.name),
            key: text(|project| project.key.as_str()),
            is_name_edited: editing.is_some(),
            is_key_edited: editing.is_some(),
            scan: Scan::NotStarted,
        }
    }

    /// The folder being scanned.
    pub fn scanning(&self) -> Option<&str> {
        match &self.scan {
            Scan::Running { folder } => Some(folder),
            _ => None,
        }
    }

    /// Takes in what the running scan found, or that it failed.
    pub fn scanned(&mut self, found: Option<Vec<ServiceSuggestion>>) {
        let Some(folder) = self.scanning().map(str::to_string) else { return };
        self.scan = match found {
            Some(mut found) => {
                found.sort_by_key(|service| !service.is_recommended);
                let suggestions =
                    found.into_iter().map(|service| Suggestion { is_on: service.is_recommended, service }).collect();
                Scan::Done { folder, suggestions }
            }
            None => Scan::NotStarted,
        };
    }

    fn start_scan(&mut self) -> Option<Action> {
        let folder = self.folder.text().trim().to_string();
        let is_scanned = match &self.scan {
            Scan::NotStarted => false,
            Scan::Running { folder: scanned } | Scan::Done { folder: scanned, .. } => *scanned == folder,
        };
        if self.editing.is_some() || folder.is_empty() || is_scanned {
            return None;
        }
        self.scan = Scan::Running { folder };
        Some(Action::ScanFolder)
    }

    fn follow_folder(&mut self) {
        if !self.is_name_edited {
            let folder = Path::new(self.folder.text().trim()).file_name();
            self.name.set(folder.map(|name| name.to_string_lossy()).unwrap_or_default());
            self.follow_name();
        }
    }

    fn follow_name(&mut self) {
        if !self.is_key_edited {
            let key = suggested_project_key(&self.projects, self.name.text(), None);
            self.key.set(key.as_str());
        }
    }

    fn suggestion_rows(&self) -> Vec<Row<'_>> {
        let suggestions = match &self.scan {
            Scan::NotStarted => return Vec::new(),
            Scan::Running { .. } => return vec![Row::Note("Looking for services in this folder…".into())],
            Scan::Done { suggestions, .. } => suggestions,
        };
        if suggestions.is_empty() {
            let note = "No services recognised in this folder. Add the project, then add its services yourself.";
            return vec![Row::Note(note.into())];
        }
        let mut rows = vec![Row::Gap, Row::Heading("Found in this folder", "tick the services to add, then save")];
        for (index, suggestion) in suggestions.iter().enumerate() {
            if index > 0 && suggestions[index - 1].service.is_recommended && !suggestion.service.is_recommended {
                rows.push(Row::Gap);
                rows.push(Row::Heading("Also found", "less likely to be services"));
            }
            let ServiceSuggestion { name, command_line, found_in, .. } = &suggestion.service;
            let label = format!("{name}: {command_line} ({found_in})");
            rows.push(Row::Cells("", vec![Cell::check(CellId::Suggestion(index), suggestion.is_on, label)]));
        }
        rows
    }

    /// The chosen Services, each with a Key of its own.
    fn new_services(&self) -> Vec<NewService> {
        let Scan::Done { suggestions, .. } = &self.scan else { return Vec::new() };
        let mut taken = HashSet::new();
        let chosen = suggestions.iter().filter(|suggestion| suggestion.is_on).map(|suggestion| &suggestion.service);
        chosen
            .map(|service| {
                let key = Key::suggested_unique(service.key.as_str(), "service", |key| taken.contains(key));
                taken.insert(key.as_str().to_string());
                NewService {
                    working_directory: service.working_directory.clone(),
                    port: service.port.map(i64::from),
                    port_can_change: service.port_can_change,
                    python_environment: service.python_environment.clone(),
                    ..NewService::new(&service.name, key, &service.command_line)
                }
            })
            .collect()
    }
}

impl Fields for ProjectForm {
    fn title(&self) -> String {
        match &self.editing {
            Some(project) => format!("Edit {}", project.name),
            None => "New project".into(),
        }
    }

    fn rows(&self) -> Vec<Row<'_>> {
        let mut rows = vec![
            Row::Cells("Folder", vec![Cell::text(CellId::Folder, &self.folder, "~/code/my-app")]),
            Row::Cells("Name", vec![Cell::text(CellId::Name, &self.name, "My App")]),
            Row::Cells("Key", vec![Cell::text(CellId::Key, &self.key, "my-app")]),
        ];
        rows.extend(self.suggestion_rows());
        rows
    }

    fn input(&mut self, id: CellId) -> Option<&mut TextInput> {
        match id {
            CellId::Folder => Some(&mut self.folder),
            CellId::Name => Some(&mut self.name),
            CellId::Key => Some(&mut self.key),
            _ => None,
        }
    }

    fn edited(&mut self, id: CellId) {
        match id {
            CellId::Folder => self.follow_folder(),
            CellId::Name => {
                self.is_name_edited = true;
                self.follow_name();
            }
            CellId::Key => self.is_key_edited = true,
            _ => {}
        }
    }

    fn press(&mut self, id: CellId) -> Option<Action> {
        if let (CellId::Suggestion(index), Scan::Done { suggestions, .. }) = (id, &mut self.scan) {
            let suggestion = suggestions.get_mut(index)?;
            suggestion.is_on = !suggestion.is_on;
        }
        None
    }

    fn left(&mut self, id: CellId) -> Option<Action> {
        if id == CellId::Folder { self.start_scan() } else { None }
    }

    /// Shows what is in the folder before it is added, when saving straight after typing it.
    fn before_saving(&mut self) -> Option<Action> {
        self.start_scan()
    }

    fn request(&self) -> Result<Request, String> {
        if self.scanning().is_some() {
            return Err("Still looking for services in this folder. Try again in a moment.".into());
        }
        let (name, key, folder) = (self.name.text(), self.key.text().trim(), self.folder.text().trim());
        let key = Key::new(key).map_err(|err| err.message())?;
        let Some(project) = &self.editing else {
            let services = self.new_services();
            return Ok(Request::AddProject { name: name.into(), key, folder: folder.into(), services });
        };
        let changes = ProjectChanges {
            name: Some(name.into()),
            key: Some(key),
            path: (folder != project.path).then(|| folder.into()),
            ..Default::default()
        };
        Ok(Request::EditProject { project_id: project.id, changes })
    }
}
