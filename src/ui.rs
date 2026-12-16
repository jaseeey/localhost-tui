use localhost_core::ServiceState;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect, Size};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Cell, Clear, Paragraph, Row, Table, TableState, Wrap};

use crate::app::{App, Button, Pane, Question};
use crate::editor::CellId;
use crate::editor_view::draw_editor;

const MINIMUM_SIZE: Size = Size { width: 40, height: 10 };
const BUTTONS: [(&str, Button); 10] = [
    ("s start", Button::Start),
    ("x stop", Button::Stop),
    ("r restart", Button::Restart),
    ("S start all", Button::StartAll),
    ("X stop all", Button::StopAll),
    ("a add", Button::Add),
    ("e edit", Button::Edit),
    ("d delete", Button::Delete),
    ("v variables", Button::Environment),
    ("q quit", Button::Quit),
];
const BUTTON_GAP: u16 = 2;
const QUESTION_WIDTH: u16 = 64;
const NOTICE_LINE_LIMIT: u16 = 3;

/// Where a frame drew what can be clicked. List and log areas exclude their borders.
#[derive(Clone, Debug, Default)]
pub struct Regions {
    pub projects: Rect,
    pub services: Rect,
    pub logs: Rect,
    pub buttons: Vec<(Rect, Button)>,
    /// The first row shown of each list.
    pub project_offset: usize,
    pub service_offset: usize,
    /// The cells shown of the open form.
    pub cells: Vec<(Rect, CellId)>,
}

/// Draws the whole screen and records its clickable regions in the App.
pub fn draw(frame: &mut Frame, app: &mut App) {
    let Regions { project_offset, service_offset, .. } = app.regions;
    app.regions = Regions { project_offset, service_offset, ..Regions::default() };
    let area = frame.area();
    if area.width < MINIMUM_SIZE.width || area.height < MINIMUM_SIZE.height {
        frame.render_widget(Paragraph::new("Terminal too small").wrap(Wrap { trim: true }), area);
        return;
    }
    if app.editor.is_some() {
        draw_editor(frame, app, area);
        return;
    }
    let buttons = place_buttons(area.width);
    let footer_height = buttons.last().map_or(0, |(button, _, _)| button.bottom());
    let notice = notice(app);
    let notice_height = notice.as_ref().map_or(0, |line| text_height(line, area.width).min(NOTICE_LINE_LIMIT));
    let [lists, logs, notice_area, footer] = Layout::vertical([
        Constraint::Length((area.height / 3).max(4)),
        Constraint::Fill(1),
        Constraint::Length(notice_height),
        Constraint::Length(footer_height),
    ])
    .areas(area);
    let [projects, services] = Layout::horizontal([Constraint::Ratio(1, 3), Constraint::Ratio(2, 3)]).areas(lists);
    draw_projects(frame, app, projects);
    draw_services(frame, app, services);
    draw_logs(frame, app, logs);
    if let Some(notice) = notice {
        frame.render_widget(Paragraph::new(notice).wrap(Wrap { trim: true }), notice_area);
    }
    for (button, label, action) in buttons {
        let button = Rect { y: footer.y + button.y, ..button };
        draw_button(frame, app, button, label, action);
    }
    if let Some(question) = app.confirming {
        let question = describe_question(app, question);
        draw_question(frame, app, area, &question);
    }
}

/// Lays the footer's buttons out from row 0, on as many rows as `width` needs.
fn place_buttons(width: u16) -> Vec<(Rect, &'static str, Button)> {
    let (mut x, mut y) = (0, 0);
    BUTTONS
        .into_iter()
        .map(|(label, button)| {
            let length = label.len() as u16;
            if x + length > width {
                (x, y) = (0, y + 1);
            }
            let area = Rect::new(x, y, length, 1);
            x += length + BUTTON_GAP;
            (area, label, button)
        })
        .collect()
}

fn notice(app: &App) -> Option<Line<'static>> {
    match &app.message {
        Some(message) => Some(Line::from(message.replace('\n', " ")).red()),
        None if app.notice.is_some() => app.notice.clone().map(|notice| Line::from(notice).green()),
        None if !app.is_keep_alive_on => Some(Line::from("keep-alive off: quitting may stop services").yellow()),
        None => None,
    }
}

/// How many rows a text needs when wrapped at words, or one more.
pub fn text_height(line: &Line, width: u16) -> u16 {
    let rows = line.width().div_ceil(width.max(1).into());
    (if rows > 1 { rows + 1 } else { rows }) as u16
}

fn draw_projects(frame: &mut Frame, app: &mut App, area: Rect) {
    let rows: Vec<Row> = app.projects().iter().map(|project| Row::new([project.name.clone()])).collect();
    let table = Table::new(rows, [Constraint::Fill(1)]);
    let selected = app.project_index();
    let (inner, offset) =
        draw_list(frame, app, area, Pane::Projects, table, selected, app.regions.project_offset, "No projects yet");
    app.regions.projects = inner;
    app.regions.project_offset = offset;
}

fn draw_services(frame: &mut Frame, app: &mut App, area: Rect) {
    let services = app.selected_project().map(|project| project.services.as_slice()).unwrap_or_default();
    let rows: Vec<Row> = services
        .iter()
        .map(|service| {
            let status = app.status(service.id);
            let run_port = status.run.as_ref().filter(|_| status.state.is_active()).and_then(|run| run.port);
            let port = run_port.or(service.port).map(|port| format!(":{port}")).unwrap_or_default();
            let (state, color) = describe_state(status.state);
            Row::new([Cell::from(service.name.clone()), Cell::from(Span::styled(state, color)), Cell::from(port)])
        })
        .collect();
    let table = Table::new(rows, [Constraint::Fill(1), Constraint::Length(8), Constraint::Length(6)]);
    let selected = app.service_index();
    let (inner, offset) =
        draw_list(frame, app, area, Pane::Services, table, selected, app.regions.service_offset, "No services");
    app.regions.services = inner;
    app.regions.service_offset = offset;
}

/// Draws a list in its frame, scrolled so the selection shows. Returns its area inside the border and its first row.
#[allow(clippy::too_many_arguments)]
fn draw_list(
    frame: &mut Frame,
    app: &App,
    area: Rect,
    pane: Pane,
    table: Table,
    selected: Option<usize>,
    offset: usize,
    empty_text: &'static str,
) -> (Rect, usize) {
    let title = if pane == Pane::Projects { " Projects " } else { " Services " };
    let block = pane_block(app, pane, title.into());
    let inner = block.inner(area);
    if selected.is_none() {
        frame.render_widget(Paragraph::new(empty_text.dim()).block(block), area);
        return (inner, 0);
    }
    let highlight = if app.focus == pane { Modifier::REVERSED } else { Modifier::BOLD };
    let table = table.block(block).row_highlight_style(highlight).highlight_symbol("> ");
    let mut state = TableState::new().with_offset(offset).with_selected(selected);
    frame.render_stateful_widget(table, area, &mut state);
    (inner, state.offset())
}

fn draw_logs(frame: &mut Frame, app: &mut App, area: Rect) {
    let name = app.selected_service().map(|service| format!(": {}", service.name)).unwrap_or_default();
    let hint = if app.log.is_following() { "" } else { "(End follows) " };
    let block = pane_block(app, Pane::Logs, format!(" Logs{name} {hint}"));
    let inner = block.inner(area);
    let lines = app.log.visible(inner.height.into());
    frame.render_widget(Paragraph::new(lines).scroll((0, app.log.column())).block(block), area);
    app.regions.logs = inner;
}

fn pane_block(app: &App, pane: Pane, title: String) -> Block<'static> {
    let color = if app.focus == pane { Color::Cyan } else { Color::DarkGray };
    Block::bordered().border_style(color).title(title)
}

fn describe_state(state: ServiceState) -> (&'static str, Color) {
    match state {
        ServiceState::Stopped => ("stopped", Color::DarkGray),
        ServiceState::Starting => ("starting", Color::Yellow),
        ServiceState::Running => ("running", Color::Green),
        ServiceState::Stopping => ("stopping", Color::Yellow),
        ServiceState::Exited => ("exited", Color::DarkGray),
        ServiceState::Failed => ("failed", Color::Red),
    }
}

fn describe_question(app: &App, question: Question) -> String {
    let project = app.selected_project().map(|project| project.name.as_str()).unwrap_or_default();
    match question {
        Question::StopAll(_) => format!("Stop every service in {project}?"),
        Question::DeleteProject(_) => format!(
            "Delete {project} from localhost? Its services are stopped, and their settings, secrets and logs are \
             removed. The folder stays as it is."
        ),
        Question::DeleteService(id) => {
            let service = app.selected_service().map(|service| service.name.as_str()).unwrap_or_default();
            let dependents = app.selected_project().map(|project| project.dependents(id)).unwrap_or_default();
            let names = dependents.iter().map(|service| service.name.as_str()).collect::<Vec<_>>().join(", ");
            let warning = if names.is_empty() { names } else { format!(" These start after it: {names}.") };
            format!("Delete {service}? It is stopped, and its settings, secrets and logs are removed.{warning}")
        }
    }
}

/// Asks a yes or no question over the screen.
pub fn draw_question(frame: &mut Frame, app: &mut App, area: Rect, question: &str) {
    let question = Line::from(question.to_string());
    let width = (question.width() as u16 + 4).min(QUESTION_WIDTH).min(area.width);
    let height = text_height(&question, width.saturating_sub(4));
    let popup = area.centered(Constraint::Length(width), Constraint::Length(height + 4));
    frame.render_widget(Clear, popup);
    frame.render_widget(Block::bordered().border_style(Color::Yellow), popup);
    let [question_area, _, answers] =
        Layout::vertical([Constraint::Fill(1), Constraint::Max(1), Constraint::Length(1)])
            .areas(popup.inner(Margin::new(2, 1)));
    frame.render_widget(Paragraph::new(question).wrap(Wrap { trim: true }), question_area);
    let [yes, no] = Layout::horizontal([Constraint::Length(5), Constraint::Length(4)]).spacing(3).areas(answers);
    draw_button(frame, app, yes, "y Yes", Button::Confirm);
    draw_button(frame, app, no, "n No", Button::Cancel);
}

/// Draws a button whose label starts with its key.
pub fn draw_button(frame: &mut Frame, app: &mut App, area: Rect, label: &'static str, button: Button) {
    let (key, rest) = label.split_at(label.find(' ').unwrap_or_default());
    let line = Line::from(vec![Span::styled(key, Style::new().cyan().bold()), Span::raw(rest)]);
    frame.render_widget(line, area);
    app.regions.buttons.push((area, button));
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use localhost_core::{OutputChannel, OutputLine};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;
    use crate::fixtures;

    fn app() -> App {
        App::new(fixtures::projects(), HashMap::new())
    }

    fn screen(app: &mut App, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        terminal.backend().to_string()
    }

    #[test]
    fn shows_projects_services_states_and_ports() {
        let mut app = app();
        let web = app.selected_service().unwrap().id;
        app.set_status(fixtures::running(web, Some(3000)));

        let screen = screen(&mut app, 80, 24);

        for text in ["Projects", "shop", "blog", "Services", "web", "running", ":3000", "api", "stopped"] {
            assert!(screen.contains(text), "{text} is missing:\n{screen}");
        }
    }

    #[test]
    fn shows_the_port_a_run_moved_to() {
        let mut app = app();
        let web = app.selected_service().unwrap().id;
        app.set_status(fixtures::running(web, Some(3001)));

        let screen = screen(&mut app, 80, 24);

        assert!(screen.contains(":3001"));
        assert!(!screen.contains(":3000"));
    }

    #[test]
    fn titles_the_log_with_its_service() {
        assert!(screen(&mut app(), 80, 24).contains("Logs: web"));
    }

    #[test]
    fn shows_log_lines() {
        let mut app = app();
        app.log.append(&[OutputLine::new(OutputChannel::Stdout, "ready in 412 ms")]);

        assert!(screen(&mut app, 80, 24).contains("ready in 412 ms"));
    }

    #[test]
    fn warns_when_the_keep_alive_is_off() {
        let mut app = app();
        assert!(screen(&mut app, 80, 24).contains("keep-alive off"));

        app.is_keep_alive_on = true;
        assert!(!screen(&mut app, 80, 24).contains("keep-alive off"));
    }

    #[test]
    fn shows_the_message_of_a_failed_action() {
        let mut app = app();
        app.message = Some("Port 3000 is in use by node (PID 42).".into());

        assert!(screen(&mut app, 80, 24).contains("Port 3000 is in use"));
    }

    #[test]
    fn asks_before_stopping_a_project() {
        let mut app = app();
        app.press(Button::StopAll);

        let screen = screen(&mut app, 80, 24);

        for text in ["Stop every service in shop?", "Yes", "No"] {
            assert!(screen.contains(text), "{text} is missing:\n{screen}");
        }
    }

    #[test]
    fn keeps_the_selection_visible_in_a_long_list() {
        let projects = (0..50).map(|index| fixtures::project(&format!("project-{index}"), vec![])).collect();
        let mut app = App::new(projects, HashMap::new());
        app.select_project(49);

        assert!(screen(&mut app, 80, 24).contains("> project-49"));
    }

    #[test]
    fn explains_empty_lists() {
        let mut app = App::new(vec![], HashMap::new());

        let screen = screen(&mut app, 80, 24);

        assert!(screen.contains("No projects yet"));
        assert!(screen.contains("No services"));
    }

    #[test]
    fn survives_any_terminal_size() {
        let mut app = app();
        app.message = Some("A long message that has to wrap. ".repeat(10));
        app.press(Button::StopAll);
        for width in 1..=60 {
            for height in 1..=15 {
                screen(&mut app, width, height);
            }
        }

        assert!(screen(&mut app, 20, 5).contains("Terminal too small"));
    }
}
