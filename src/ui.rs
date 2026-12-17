use localhost_core::ServiceState;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Margin, Rect, Size};
use ratatui::style::{Color, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, Padding, Paragraph, Row, Table, TableState, Wrap};

use crate::app::{App, Button, KeepAlive, Pane, Question};
use crate::editor::CellId;
use crate::editor_view::draw_editor;
use crate::scroll_bar::{ScrollBar, Scrolled};

const MINIMUM_SIZE: Size = Size { width: 40, height: 10 };
const SERVICE_BUTTONS: &[(&str, Button)] =
    &[("s start", Button::Start), ("x stop", Button::Stop), ("r restart", Button::Restart)];
const PROJECT_BUTTONS: &[(&str, Button)] =
    &[("S start all", Button::StartAll), ("X stop all", Button::StopAll), ("v variables", Button::Environment)];
const WRAP_BUTTONS: &[(&str, Button)] = &[("w wrap", Button::ToggleWrapping)];
const UNWRAP_BUTTONS: &[(&str, Button)] = &[("w unwrap", Button::ToggleWrapping)];
const EDIT_BUTTONS: &[(&str, Button)] =
    &[("a add", Button::Add), ("e edit", Button::Edit), ("d delete", Button::Delete)];
const QUIT_BUTTONS: &[(&str, Button)] = &[("q quit", Button::Quit)];
const SERVICES_TITLE: &str = " Services ";
const BUTTON_GAP: u16 = 2;
const GROUP_GAP: u16 = 4;
const SMALLEST_LIST: u16 = 5;
const QUESTION_WIDTH: u16 = 64;
const NOTICE_LINE_LIMIT: u16 = 3;
/// Shorter terminals need every row for the logs.
const ROOMY_HEIGHT: u16 = 16;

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
    pub scroll_bars: Vec<ScrollBar>,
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
    let buttons = place_buttons(app, area.width);
    let footer_height = buttons.last().map_or(0, |(button, _, _)| button.bottom());
    let problem = app.message.as_ref().map(|message| Line::from(message.replace('\n', " ")).red());
    let problem_height = problem.as_ref().map_or(0, |line| text_height(line, area.width).min(NOTICE_LINE_LIMIT));
    let [lists, logs, _, problem_area, footer] = Layout::vertical([
        Constraint::Length(list_height(app, area.height)),
        Constraint::Fill(1),
        Constraint::Length(u16::from(area.height >= ROOMY_HEIGHT)),
        Constraint::Length(problem_height),
        Constraint::Length(footer_height),
    ])
    .areas(area);
    let [projects, services] = Layout::horizontal([Constraint::Ratio(1, 3), Constraint::Ratio(2, 3)]).areas(lists);
    draw_projects(frame, app, projects);
    draw_services(frame, app, services);
    draw_logs(frame, app, logs);
    if let Some(problem) = problem {
        frame.render_widget(Paragraph::new(problem).wrap(Wrap { trim: true }), problem_area);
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

/// Tall enough for the Project with the most Services, so it stays the same when another is selected.
fn list_height(app: &App, height: u16) -> u16 {
    let longest = app.projects().iter().map(|project| project.services.len()).max().unwrap_or_default();
    let rows = longest.max(app.projects().len()) as u16;
    (rows + 2).clamp(SMALLEST_LIST, (height / 2).max(SMALLEST_LIST))
}

/// Lays out the buttons for the focused pane from row 0, on as many rows as `width` needs.
fn place_buttons(app: &App, width: u16) -> Vec<(Rect, &'static str, Button)> {
    let wrap_buttons = if app.log.is_wrapping() { UNWRAP_BUTTONS } else { WRAP_BUTTONS };
    let groups = match app.focus {
        Pane::Projects => vec![PROJECT_BUTTONS, EDIT_BUTTONS, QUIT_BUTTONS],
        Pane::Services => vec![SERVICE_BUTTONS, EDIT_BUTTONS, QUIT_BUTTONS],
        Pane::Logs => vec![SERVICE_BUTTONS, wrap_buttons, EDIT_BUTTONS, QUIT_BUTTONS],
    };
    let (mut x, mut y) = (0, 0);
    let mut placed = Vec::new();
    for group in groups {
        for (label, button) in group {
            let length = label.len() as u16;
            if x + length > width {
                (x, y) = (0, y + 1);
            }
            placed.push((Rect::new(x, y, length, 1), *label, *button));
            x += length + BUTTON_GAP;
        }
        x += GROUP_GAP - BUTTON_GAP;
    }
    placed
}

/// How many rows a text needs when wrapped at words.
pub fn text_height(line: &Line, width: u16) -> u16 {
    let width = usize::from(width.max(1));
    let text = line.to_string();
    let words = text.split_whitespace().map(|word| Span::raw(word).width());
    let (mut rows, mut column) = (1, 0);
    for word in words {
        if column > 0 && column + 1 + word > width {
            (rows, column) = (rows + 1, 0);
        }
        // A word too long for a row is split over several.
        rows += word.saturating_sub(1) / width;
        column += word + usize::from(column > 0);
    }
    rows as u16
}

fn draw_projects(frame: &mut Frame, app: &mut App, area: Rect) {
    let rows: Vec<Row> = app.projects().iter().map(|project| Row::new([project.name.clone()])).collect();
    let table = Table::new(rows, [Constraint::Fill(1)]);
    let list = List {
        pane: Pane::Projects,
        title: " Projects ",
        row_count: app.projects().len(),
        selected: app.project_index(),
        offset: app.regions.project_offset,
        empty_text: "No projects yet",
    };
    let (inner, offset) = draw_list(frame, app, area, table, list);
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
            Row::new([
                Line::styled("●", color),
                Line::raw(service.name.clone()),
                Line::styled(state, color),
                Line::raw(port).right_aligned(),
            ])
        })
        .collect();
    let table =
        Table::new(rows, [Constraint::Length(1), Constraint::Fill(1), Constraint::Length(8), Constraint::Length(6)]);
    let list = List {
        pane: Pane::Services,
        title: SERVICES_TITLE,
        row_count: services.len(),
        selected: app.service_index(),
        offset: app.regions.service_offset,
        empty_text: "No services",
    };
    let (inner, offset) = draw_list(frame, app, area, table, list);
    app.regions.services = inner;
    app.regions.service_offset = offset;
    draw_keep_alive(frame, app, area);
}

/// A list to draw, apart from its rows.
struct List {
    pane: Pane,
    title: &'static str,
    row_count: usize,
    selected: Option<usize>,
    /// The first row shown last time.
    offset: usize,
    empty_text: &'static str,
}

/// Draws a list in its frame, scrolled so the selection shows. Returns its area inside the border and its first row.
fn draw_list(frame: &mut Frame, app: &mut App, area: Rect, table: Table, list: List) -> (Rect, usize) {
    let List { pane, title, row_count, selected, offset, empty_text } = list;
    let block = pane_block(app, pane, title.into());
    let inner = block.inner(area);
    if selected.is_none() {
        frame.render_widget(Paragraph::new(empty_text.dim()).block(block), area);
        return (inner, 0);
    }
    let highlight = if app.focus == pane { Style::new().fg(Color::Black).bg(Color::Cyan) } else { Style::new().bold() };
    let table = table.block(block).row_highlight_style(highlight).highlight_symbol("› ");
    let mut state = TableState::new().with_offset(offset).with_selected(selected);
    frame.render_stateful_widget(table, area, &mut state);
    draw_scroll_bar(frame, app, Scrolled::Pane(pane), right_border(area, inner), row_count, state.offset());
    (inner, state.offset())
}

/// Draws the keep-alive's state and key on the top border of the Services, if there is room beside their title.
fn draw_keep_alive(frame: &mut Frame, app: &mut App, services: Rect) {
    let (state, color) = match app.keep_alive {
        KeepAlive::On => ("on", Color::Green),
        KeepAlive::Restarting => ("restarting", Color::Yellow),
        KeepAlive::Off => ("off", Color::Yellow),
        KeepAlive::Unavailable => ("unavailable", Color::DarkGray),
    };
    let label = Line::from(vec![" K".cyan().bold(), " keep-alive ".into(), Span::styled(format!("{state} "), color)]);
    let width = label.width() as u16;
    if SERVICES_TITLE.len() as u16 + width + 2 > services.width {
        return;
    }
    let area = Rect::new(services.right() - 1 - width, services.y, width, 1);
    frame.render_widget(label, area);
    app.regions.buttons.push((area, Button::KeepAlive));
}

fn draw_logs(frame: &mut Frame, app: &mut App, area: Rect) {
    let name = app.selected_service().map(|service| format!(": {}", service.name)).unwrap_or_default();
    let mut block = pane_block(app, Pane::Logs, format!(" Logs{name} "));
    if !app.log.is_following() {
        block = block.title(Line::from(" paused, End for latest ").yellow().right_aligned());
    }
    let inner = block.inner(area);
    app.log.fit(inner.width.into());
    let lines = app.log.visible(inner.height.into());
    frame.render_widget(Paragraph::new(lines).scroll((0, app.log.column())).block(block), area);
    let (row_count, top) = (app.log.row_count(), app.log.top());
    draw_scroll_bar(frame, app, Scrolled::Pane(Pane::Logs), right_border(area, inner), row_count, top);
    let bottom_border = Rect { y: area.bottom() - 1, height: 1, ..inner };
    let (widest, column) = (app.log.widest(), app.log.column().into());
    draw_scroll_bar(frame, app, Scrolled::LogColumns, bottom_border, widest, column);
    if let Some(notice) = &app.notice {
        let notice = Span::raw(format!(" {notice} ")).green();
        frame.render_widget(Line::from(notice).right_aligned(), bottom_border);
    }
    app.regions.logs = inner;
}

/// The right border of `area` and the padding before it, beside its `content`, where its scroll bar goes.
pub fn right_border(area: Rect, content: Rect) -> Rect {
    Rect { x: area.right() - 2, width: 2, ..content }
}

/// Draws a scroll bar along `area`, if not everything fits, and records where it is.
pub fn draw_scroll_bar(frame: &mut Frame, app: &mut App, scrolled: Scrolled, area: Rect, count: usize, first: usize) {
    let Some(scroll_bar) = ScrollBar::new(scrolled, area, count, first) else { return };
    let has_focus = scrolled.pane().is_none_or(|pane| pane == app.focus);
    scroll_bar.draw(frame, if has_focus { Color::Cyan } else { Color::Gray }.into());
    app.regions.scroll_bars.push(scroll_bar);
}

fn pane_block(app: &App, pane: Pane, title: String) -> Block<'static> {
    let color = if app.focus == pane { Color::Cyan } else { Color::DarkGray };
    let title = if app.focus == pane { title.cyan().bold() } else { title.into() };
    Block::bordered().border_type(BorderType::Rounded).border_style(color).padding(Padding::horizontal(1)).title(title)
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
        Question::TurnKeepAliveOff => {
            let consequence = "Your services stop unless the desktop app or an agent is open.";
            format!("Turn the keep-alive off, now and at login? {consequence}")
        }
    }
}

/// Asks a yes or no question over the screen.
pub fn draw_question(frame: &mut Frame, app: &mut App, area: Rect, question: &str) {
    let question = Line::from(question);
    let width = (question.width() as u16 + 4).min(QUESTION_WIDTH).min(area.width);
    let height = text_height(&question, width.saturating_sub(4));
    let popup = area.centered(Constraint::Length(width), Constraint::Length(height + 4));
    frame.render_widget(Clear, popup);
    frame.render_widget(Block::bordered().border_type(BorderType::Rounded).border_style(Color::Yellow), popup);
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
    fn shows_whether_the_keep_alive_is_on() {
        let mut app = app();
        for (keep_alive, label) in [
            (KeepAlive::On, "K keep-alive on "),
            (KeepAlive::Restarting, "K keep-alive restarting "),
            (KeepAlive::Off, "K keep-alive off "),
            (KeepAlive::Unavailable, "K keep-alive unavailable "),
        ] {
            app.keep_alive = keep_alive;
            let wide = screen(&mut app, 80, 24);
            assert!(wide.contains(label) && wide.contains(SERVICES_TITLE), "{wide}");
            let narrow = screen(&mut app, 40, 24);
            assert!(!narrow.contains("keep-alive") && narrow.contains(SERVICES_TITLE), "{narrow}");
        }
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

        assert!(screen(&mut app, 80, 24).contains("› project-49"));
    }

    /// The rows of the log's right border that its scroll bar covers, counted from the top of the log.
    fn log_scroll_bar(app: &mut App) -> Vec<u16> {
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        let logs = app.regions.logs;
        (0..logs.height).filter(|row| terminal.backend().buffer()[(79, logs.y + row)].symbol() == "█").collect()
    }

    #[test]
    fn the_log_scroll_bar_shrinks_as_the_log_grows_and_moves_as_it_scrolls() {
        let mut app = app();
        let line = OutputLine::new(OutputChannel::Stdout, "line");
        app.log.append(std::slice::from_ref(&line));
        assert!(log_scroll_bar(&mut app).is_empty());
        let height = app.regions.logs.height;

        app.log.append(&vec![line.clone(); usize::from(height) * 2 - 1]);
        assert_eq!(log_scroll_bar(&mut app), (height - height.div_ceil(2)..height).collect::<Vec<_>>());
        app.log.append(&vec![line; crate::log_view::LINE_LIMIT]);
        assert_eq!(log_scroll_bar(&mut app), [height - 1]);
        app.log.scroll_up(usize::MAX);
        assert_eq!(log_scroll_bar(&mut app), [0]);
    }

    #[test]
    fn the_log_has_a_sideways_scroll_bar_until_its_lines_are_wrapped() {
        let mut app = app();
        app.log.append(&[OutputLine::new(OutputChannel::Stdout, format!("{}end", "x".repeat(100)))]);
        let unwrapped = screen(&mut app, 80, 24);
        assert!(unwrapped.contains('█') && !unwrapped.contains("end"), "{unwrapped}");

        app.press(Button::ToggleWrapping);

        let wrapped = screen(&mut app, 80, 24);
        assert!(!wrapped.contains('█') && wrapped.contains("end"), "{wrapped}");
    }

    #[test]
    fn an_empty_row_separates_the_logs_from_the_buttons_if_there_is_room() {
        for (height, gap) in [(24, 1), (12, 0)] {
            let mut app = app();
            screen(&mut app, 80, height);

            let border = app.regions.logs.bottom();
            assert_eq!(app.regions.buttons.last().unwrap().0.y, border + 1 + gap);
        }
    }

    #[test]
    fn a_notice_shows_over_the_sideways_scroll_bar() {
        let mut app = app();
        app.log.append(&[OutputLine::new(OutputChannel::Stdout, "x".repeat(100))]);
        app.log.scroll_sideways(99);
        app.notice = Some("Saved web".into());

        assert!(screen(&mut app, 80, 24).contains(" Saved web "));
    }

    #[test]
    fn only_lists_that_scroll_have_a_scroll_bar() {
        assert!(!screen(&mut app(), 80, 24).contains('█'));

        let projects = (0..50).map(|index| fixtures::project(&format!("project-{index}"), vec![])).collect();
        assert!(screen(&mut App::new(projects, HashMap::new()), 80, 24).contains('█'));
    }

    #[test]
    fn a_form_too_tall_for_the_terminal_has_a_scroll_bar() {
        let mut app = app();
        app.focus = Pane::Services;
        app.press(Button::Edit);

        assert!(!screen(&mut app, 80, 40).contains('█'));
        assert!(screen(&mut app, 80, 12).contains('█'));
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
