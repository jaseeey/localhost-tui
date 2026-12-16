use std::collections::HashSet;

use localhost_core::{Id, ProfileInput, Project, VariableLayer, Variables};

use crate::app::Action;
use crate::editor::{Cell, CellId, Fields, Request, Row};
use crate::text_input::TextInput;
use crate::variables::VariableTable;

const PROFILE_NAMES: [&str; 4] = ["Development", "Testing", "Staging", "Production"];

/// Edits a Project's variables and its Environment Profiles, and which Profile is active.
pub struct EnvironmentForm {
    project_id: Id,
    project_name: String,
    pub variables: VariableTable,
    profiles: Vec<Profile>,
    active_id: Option<Id>,
}

struct Profile {
    /// Its saved id, or one of its own until it is saved.
    id: Id,
    is_new: bool,
    name: TextInput,
    variables: VariableTable,
}

impl EnvironmentForm {
    pub fn new(project: &Project) -> EnvironmentForm {
        let profiles = project.profiles.iter().map(|profile| Profile {
            id: profile.id,
            is_new: false,
            name: TextInput::new(&profile.name),
            variables: VariableTable::new(Some(VariableLayer::Profile(profile.id)), &profile.variables),
        });
        EnvironmentForm {
            project_id: project.id,
            project_name: project.name.clone(),
            variables: VariableTable::new(Some(VariableLayer::Project(project.id)), &project.variables),
            profiles: profiles.collect(),
            active_id: project.active_profile_id,
        }
    }

    pub fn tables(&mut self) -> impl Iterator<Item = &mut VariableTable> {
        std::iter::once(&mut self.variables).chain(self.profiles.iter_mut().map(|profile| &mut profile.variables))
    }

    fn add_profile(&mut self) {
        let is_free = |name: &&str| self.profiles.iter().all(|profile| profile.name.text() != *name);
        let name = PROFILE_NAMES.into_iter().find(is_free).unwrap_or_default();
        self.profiles.push(Profile {
            id: Id::new(),
            is_new: true,
            name: TextInput::new(name),
            variables: VariableTable::new(None, &Variables::default()),
        });
    }

    /// Checked before saving, which takes several steps and would stop halfway.
    fn check_profile_names(&self) -> Result<(), String> {
        let mut names = HashSet::new();
        for name in self.profiles.iter().map(|profile| profile.name.text().trim()) {
            if name.is_empty() {
                return Err("Every profile needs a name.".into());
            }
            if !names.insert(name) {
                return Err(format!("Two profiles are called “{name}”."));
            }
        }
        Ok(())
    }
}

impl Fields for EnvironmentForm {
    fn title(&self) -> String {
        format!("Environment of {}", self.project_name)
    }

    fn rows(&self) -> Vec<Row<'_>> {
        let mut rows = vec![Row::Heading("Project variables".into())];
        rows.push(Row::Note("Every service gets these. A service's own variables override them.".into()));
        rows.extend(self.variables.rows(""));
        rows.push(Row::Heading("Profiles".into()));
        rows.push(Row::Note("The active profile's variables override all the others.".into()));
        for profile in &self.profiles {
            let cells = vec![
                Cell::text(CellId::ProfileName(profile.id), &profile.name, "Testing"),
                Cell::check(CellId::IsActiveProfile(profile.id), self.active_id == Some(profile.id), "active"),
                Cell::button(CellId::RemoveProfile(profile.id), "remove profile"),
            ];
            rows.push(Row::Cells("Profile", cells));
            rows.extend(profile.variables.rows(""));
        }
        rows.push(Row::Cells("", vec![Cell::button(CellId::AddProfile, "+ Add profile")]));
        rows.push(Row::Note("Running services get changes when they restart.".into()));
        rows
    }

    fn input(&mut self, id: CellId) -> Option<&mut TextInput> {
        if let CellId::ProfileName(id) = id {
            return self.profiles.iter_mut().find(|profile| profile.id == id).map(|profile| &mut profile.name);
        }
        self.tables().find_map(|table| table.input(id))
    }

    fn edited(&mut self, id: CellId) {
        self.tables().for_each(|table| table.edited(id));
    }

    fn press(&mut self, id: CellId) -> Option<Action> {
        match id {
            CellId::AddProfile => self.add_profile(),
            CellId::RemoveProfile(id) => {
                self.profiles.retain(|profile| profile.id != id);
                self.active_id = self.active_id.filter(|active_id| *active_id != id);
            }
            CellId::IsActiveProfile(id) => self.active_id = (self.active_id != Some(id)).then_some(id),
            _ => return self.tables().find_map(|table| table.press(id)),
        }
        None
    }

    fn left(&mut self, _id: CellId) -> Option<Action> {
        None
    }

    fn request(&self) -> Result<Request, String> {
        self.check_profile_names()?;
        let variables = self.variables.inputs()?;
        let profiles = self.profiles.iter().map(|profile| {
            Ok(ProfileInput {
                profile_id: (!profile.is_new).then_some(profile.id),
                name: profile.name.text().trim().to_string(),
                variables: profile.variables.inputs()?,
            })
        });
        let profiles = profiles.collect::<Result<Vec<_>, String>>()?;
        let active = self.profiles.iter().position(|profile| Some(profile.id) == self.active_id);
        let active = active.map(|index| index as u32);
        Ok(Request::SaveEnvironment { project_id: self.project_id, variables, profiles, active })
    }
}
