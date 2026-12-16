use std::collections::HashSet;

use localhost_core::{Id, LocalhostError, VariableInput, VariableLayer, VariableValue, Variables};
use ratatui::layout::Constraint;

use crate::app::Action;
use crate::editor::{Cell, CellId, Control, Row};
use crate::text_input::TextInput;

/// The variables of a Project, a Service or an Environment Profile, as they are being edited.
pub struct VariableTable {
    pub id: Id,
    /// Where its stored Secrets are read from; `None` while its owner is new.
    layer: Option<VariableLayer>,
    variables: Vec<Variable>,
}

struct Variable {
    id: Id,
    name: TextInput,
    value: TextInput,
    is_secret: bool,
    is_revealed: bool,
    /// The name a saved Secret is stored under, and whether its value was read or replaced here.
    stored_name: Option<String>,
    is_value_known: bool,
    /// What its value is being read for.
    reading: Option<Reading>,
}

#[derive(Clone, Copy)]
enum Reading {
    Reveal,
    MakePlain,
}

impl VariableTable {
    /// The saved variables, plain ones first.
    pub fn new(layer: Option<VariableLayer>, variables: &Variables) -> VariableTable {
        let plain = variables.values.iter().map(|(name, value)| Variable::plain(name, value));
        let secrets = variables.secret_names.iter().map(|name| Variable::stored_secret(name));
        VariableTable { id: Id::new(), layer, variables: plain.chain(secrets).collect() }
    }

    pub fn rows(&self, label: &'static str) -> Vec<Row<'_>> {
        let mut rows: Vec<Row> = self
            .variables
            .iter()
            .enumerate()
            .map(|(index, variable)| Row::Cells(if index == 0 { label } else { "" }, variable.cells()))
            .collect();
        let label = if rows.is_empty() { label } else { "" };
        rows.push(Row::Cells(label, vec![Cell::button(CellId::AddVariable(self.id), "+ Add variable")]));
        rows
    }

    pub fn input(&mut self, id: CellId) -> Option<&mut TextInput> {
        match id {
            CellId::VariableName(id) => self.variable(id).map(|variable| &mut variable.name),
            CellId::VariableValue(id) => self.variable(id).map(|variable| &mut variable.value),
            _ => None,
        }
    }

    /// Notes that a value was typed, which replaces a stored one.
    pub fn edited(&mut self, id: CellId) {
        if let CellId::VariableValue(id) = id
            && let Some(variable) = self.variable(id)
        {
            variable.is_value_known = true;
        }
    }

    pub fn press(&mut self, id: CellId) -> Option<Action> {
        match id {
            CellId::AddVariable(table_id) if table_id == self.id => self.variables.push(Variable::plain("", "")),
            CellId::RemoveVariable(id) => self.variables.retain(|variable| variable.id != id),
            CellId::IsSecret(id) => return self.variable(id)?.toggle_secret(),
            CellId::Reveal(id) => return self.variable(id)?.toggle_reveal(),
            _ => {}
        }
        None
    }

    fn variable(&mut self, id: Id) -> Option<&mut Variable> {
        self.variables.iter_mut().find(|variable| variable.id == id)
    }

    /// Where the value of the variable `id` is stored.
    pub fn stored_secret(&self, id: Id) -> Option<(VariableLayer, String)> {
        let variable = self.variables.iter().find(|variable| variable.id == id)?;
        Some((self.layer?, variable.stored_name.clone()?))
    }

    /// Takes in a stored value that was asked for, unless the variable was changed since.
    pub fn secret_read(&mut self, layer: VariableLayer, name: &str, value: &str) {
        if self.layer != Some(layer) {
            return;
        }
        let stored = self.variables.iter_mut().find(|variable| variable.stored_name.as_deref() == Some(name));
        let Some(variable) = stored else { return };
        let Some(reading) = variable.reading.take() else { return };
        if !variable.is_value_known {
            variable.value.set(value);
            variable.is_value_known = true;
        }
        match reading {
            Reading::Reveal => variable.is_revealed = true,
            Reading::MakePlain => variable.is_secret = false,
        }
    }

    /// What to save, leaving out empty rows.
    pub fn inputs(&self) -> Result<Vec<VariableInput>, String> {
        let inputs: Vec<VariableInput> =
            self.variables.iter().filter(|variable| !variable.is_empty()).map(Variable::input).collect();
        let mut names = HashSet::new();
        for input in &inputs {
            if !is_valid_name(&input.name) {
                return Err(LocalhostError::InvalidEnvironmentVariableName(input.name.clone()).message());
            }
            if !names.insert(&input.name) {
                return Err(LocalhostError::DuplicateVariableName(input.name.clone()).message());
            }
        }
        Ok(inputs)
    }

    pub fn has(&self, name: &str) -> bool {
        self.variables.iter().any(|variable| variable.name.text().trim() == name)
    }
}

/// Whether `name` is a portable shell name, the only kind localhost saves. Checked here too because an environment is
/// saved in several steps, which a bad name would stop halfway.
fn is_valid_name(name: &str) -> bool {
    !name.starts_with(|first: char| first.is_ascii_digit())
        && !name.is_empty()
        && name.chars().all(|character| character == '_' || character.is_ascii_alphanumeric())
}

impl Variable {
    fn plain(name: &str, value: &str) -> Variable {
        Variable {
            id: Id::new(),
            name: TextInput::new(name),
            value: TextInput::new(value),
            is_secret: false,
            is_revealed: false,
            stored_name: None,
            is_value_known: true,
            reading: None,
        }
    }

    fn stored_secret(name: &str) -> Variable {
        Variable {
            is_secret: true,
            stored_name: Some(name.to_string()),
            is_value_known: false,
            ..Variable::plain(name, "")
        }
    }

    fn cells(&self) -> Vec<Cell<'_>> {
        let placeholder = if self.is_value_known { "value" } else { "(saved)" };
        let value = Control::Text {
            input: &self.value,
            placeholder: placeholder.into(),
            is_masked: self.is_secret && !self.is_revealed,
        };
        let mut cells = vec![
            Cell::text(CellId::VariableName(self.id), &self.name, "NAME").width(Constraint::Fill(3)),
            Cell::new(CellId::VariableValue(self.id), value).width(Constraint::Fill(4)),
            Cell::check(CellId::IsSecret(self.id), self.is_secret, "secret"),
        ];
        let reveal = match (self.is_secret, self.is_revealed) {
            (false, _) => Control::Space,
            (true, false) => Control::Button("show"),
            (true, true) => Control::Button("hide"),
        };
        cells.push(Cell::new(CellId::Reveal(self.id), reveal).width(Constraint::Length(4)));
        cells.push(Cell::button(CellId::RemoveVariable(self.id), "remove"));
        cells
    }

    /// Making a stored Secret plain needs its value first.
    fn toggle_secret(&mut self) -> Option<Action> {
        if self.is_secret && !self.is_value_known {
            return self.read(Reading::MakePlain);
        }
        self.is_secret = !self.is_secret;
        self.is_revealed = false;
        None
    }

    fn toggle_reveal(&mut self) -> Option<Action> {
        if !self.is_value_known {
            return self.read(Reading::Reveal);
        }
        self.is_revealed = !self.is_revealed;
        None
    }

    fn read(&mut self, reading: Reading) -> Option<Action> {
        self.reading = Some(reading);
        Some(Action::ReadSecret(self.id))
    }

    /// A stored Secret is never empty, so clearing its name is a mistake to report and not a way to remove it.
    fn is_empty(&self) -> bool {
        self.is_value_known && self.name.text().trim().is_empty() && self.value.text().is_empty()
    }

    fn input(&self) -> VariableInput {
        let name = self.name.text().trim().to_string();
        let value = match &self.stored_name {
            Some(previous_name) if !self.is_value_known => {
                VariableValue::ExistingSecret { previous_name: previous_name.clone() }
            }
            _ if self.is_secret => VariableValue::Secret(self.value.text().to_string()),
            _ => VariableValue::Plain(self.value.text().to_string()),
        };
        VariableInput { name, value }
    }
}
