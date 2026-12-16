use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style, Stylize};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Padding, Paragraph, Wrap};

use crate::app::{App, Button};
use crate::editor::{Cell, CellId, Control, Editor, Row};
use crate::scroll_bar::Scrolled;
use crate::ui::{draw_button, draw_question, draw_scroll_bar, right_border, text_height};

const LABEL_WIDTH: u16 = 13;
/// Shorter terminals need every row for the fields.
const ROOMY_HEIGHT: u16 = 20;
const CELL_GAP: u16 = 2;
const PROBLEM_LINE_LIMIT: u16 = 4;
const WIDEST_FORM: u16 = 100;
/// Underlined rather than shaded, to be readable on light and dark terminals.
const FIELD: Style = Style::new().add_modifier(Modifier::UNDERLINED);

/// A cell's place, counted in lines from the top of the whole form.
struct Placed<'a> {
    line: usize,
    height: u16,
    content: Content<'a>,
}

enum Content<'a> {
    Cells(&'static str, Vec<Cell<'a>>),
    Heading(Line<'static>),
    /// About the field above, so it lines up with the fields.
    Note(Line<'static>),
}

/// Draws the open form over the whole screen and records where its cells and buttons are.
pub fn draw_editor(frame: &mut Frame, app: &mut App, area: Rect) {
    let Some(mut editor) = app.editor.take() else { return };
    let form_area = area.centered_horizontally(Constraint::Max(WIDEST_FORM));
    let padding = if form_area.height < ROOMY_HEIGHT { Padding::horizontal(1) } else { Padding::new(2, 2, 1, 0) };
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Color::Cyan)
        .title(format!(" {} ", editor.form.fields().title()).cyan().bold())
        .padding(padding);
    let inner = block.inner(form_area);
    frame.render_widget(block, form_area);
    let problem = editor.error.as_ref().map(|error| Line::from(error.replace('\n', " ")).red());
    let problem_height = problem.as_ref().map_or(0, |line| text_height(line, inner.width).min(PROBLEM_LINE_LIMIT));
    let [fields, problem_area, footer] =
        Layout::vertical([Constraint::Fill(1), Constraint::Length(problem_height), Constraint::Length(1)]).areas(inner);
    app.regions.cells = draw_fields(frame, app, &mut editor, form_area, fields);
    if let Some(problem) = problem {
        frame.render_widget(Paragraph::new(problem).wrap(Wrap { trim: true }), problem_area);
    }
    if editor.is_saving {
        frame.render_widget("Saving…".dim(), footer);
    } else {
        let [save, cancel] =
            Layout::horizontal([Constraint::Length(11), Constraint::Length(10)]).spacing(3).areas(footer);
        draw_button(frame, app, save, "Ctrl+S save", Button::Save);
        draw_button(frame, app, cancel, "Esc cancel", Button::CloseEditor);
    }
    if editor.is_discarding {
        draw_question(frame, app, area, "Discard your changes?");
    }
    app.editor = Some(editor);
}

/// Draws the rows that fit `area`, scrolled so the focused cell shows if it moved. Returns where each cell is.
fn draw_fields(
    frame: &mut Frame,
    app: &mut App,
    editor: &mut Editor,
    form_area: Rect,
    area: Rect,
) -> Vec<(Rect, CellId)> {
    let rows = place(editor.form.fields().rows(), area.width);
    let line_count = rows.last().map_or(0, |row| row.line + usize::from(row.height));
    let height = usize::from(area.height);
    let mut scroll = editor.scroll.min(line_count.saturating_sub(height));
    if editor.should_show_focus
        && let Some(line) = focused_line(&rows, editor.focus)
    {
        // The first cell brings the heading above it into view.
        let is_first = rows.iter().filter(|row| row.line < line).all(|row| !matches!(row.content, Content::Cells(..)));
        scroll = if is_first { 0 } else { scroll.clamp((line + 1).saturating_sub(height), line) };
    }
    draw_scroll_bar(frame, app, Scrolled::Form, right_border(form_area, area), line_count, scroll);
    let has_cursor = !editor.is_saving && !editor.is_discarding;
    let mut cells = Vec::new();
    for row in rows {
        let Some(top) = row.line.checked_sub(scroll).filter(|top| top + usize::from(row.height) <= height) else {
            continue;
        };
        let row_area = Rect { y: area.y + top as u16, height: row.height, ..area };
        let [label_area, controls] =
            Layout::horizontal([Constraint::Length(LABEL_WIDTH), Constraint::Fill(1)]).spacing(1).areas(row_area);
        match row.content {
            Content::Heading(text) => frame.render_widget(text, row_area),
            Content::Note(text) => frame.render_widget(Paragraph::new(text).wrap(Wrap { trim: true }), controls),
            Content::Cells(label, row_cells) => {
                let has_focus = has_cursor && row_cells.iter().any(|cell| cell.id == editor.focus);
                let label = if has_focus { label.cyan().bold() } else { label.dim() };
                frame.render_widget(label, label_area);
                let widths = row_cells.iter().map(|cell| cell.width);
                let areas = Layout::horizontal(widths).spacing(CELL_GAP).split(controls);
                for (cell, cell_area) in row_cells.iter().zip(areas.iter()) {
                    let is_focused = has_cursor && cell.id == editor.focus;
                    draw_cell(frame, cell, *cell_area, is_focused);
                    if cell.can_focus() {
                        cells.push((*cell_area, cell.id));
                    }
                }
            }
        }
    }
    editor.scroll = scroll;
    editor.should_show_focus = false;
    cells
}

fn place(rows: Vec<Row<'_>>, width: u16) -> Vec<Placed<'_>> {
    let note_width = width.saturating_sub(LABEL_WIDTH + 1);
    let mut line = 0;
    let mut placed = Vec::new();
    for row in rows {
        let (content, height) = match row {
            Row::Gap => {
                line += 1;
                continue;
            }
            Row::Cells(label, cells) => (Content::Cells(label, cells), 1),
            Row::Heading(title, about) => {
                (Content::Heading(Line::from(vec![title.bold(), Span::raw("  "), about.dim()])), 1)
            }
            Row::Note(text) => {
                let text = Line::from(text).dim();
                let height = text_height(&text, note_width);
                (Content::Note(text), height)
            }
        };
        placed.push(Placed { line, height, content });
        line += usize::from(height);
    }
    placed
}

fn focused_line(rows: &[Placed], focus: CellId) -> Option<usize> {
    let has_focus = |row: &&Placed| match &row.content {
        Content::Cells(_, cells) => cells.iter().any(|cell| cell.id == focus),
        Content::Heading(_) | Content::Note(_) => false,
    };
    rows.iter().find(has_focus).map(|row| row.line)
}

fn draw_cell(frame: &mut Frame, cell: &Cell, area: Rect, is_focused: bool) {
    let highlight = if is_focused { Style::new().reversed() } else { Style::new() };
    match &cell.control {
        Control::Text { input, placeholder, is_masked } => {
            let (text, cursor) = input.visible(area.width.into(), is_focused, *is_masked);
            let text = if text.is_empty() { Span::from(placeholder.clone()).dim() } else { Span::raw(text) };
            frame.render_widget(Paragraph::new(text).style(FIELD), area);
            if is_focused && area.width > 0 {
                frame.set_cursor_position(Position::new(area.x + cursor as u16, area.y));
            }
        }
        Control::Check { is_on, is_enabled, label } => {
            let mark = if *is_on { "[x]" } else { "[ ]" };
            let label = if *is_enabled { Span::raw(label.clone()) } else { label.clone().dim() };
            frame.render_widget(Line::from(vec![Span::styled(mark, highlight), Span::raw(" "), label]), area);
        }
        Control::Space => {}
        Control::Button(label) => frame.render_widget(Span::styled(*label, highlight.fg(Color::Cyan)), area),
    }
}
