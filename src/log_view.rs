use std::collections::VecDeque;

use localhost_core::{Ansi, AnsiColor, OutputChannel, OutputLine, TextStyle};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, StyledGrapheme};

pub const LINE_LIMIT: usize = 5_000;
const SELECTED: Style = Style::new().fg(Color::White).bg(Color::Blue);

/// A cell of the log: a line, counted from the first ever received so it stays put as old lines are dropped, and a
/// column, counted from the start of the line.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Cell {
    line: usize,
    column: usize,
}

/// The scrollable, colourised output of one Service, kept to the newest `LINE_LIMIT` lines.
#[derive(Default)]
pub struct LogView {
    lines: VecDeque<Line<'static>>,
    from_bottom: usize,
    column: u16,
    dropped: usize,
    height: usize,
    /// Where the mouse went down, and where it was dragged to. Nothing is selected until it is dragged.
    anchor: Option<Cell>,
    head: Option<Cell>,
}

impl LogView {
    /// Replaces the output and follows the newest line again.
    pub fn replace(&mut self, lines: &[OutputLine]) {
        *self = LogView::default();
        self.append(lines);
    }

    /// Adds lines at the bottom, keeping a scrolled or selected view on the same lines.
    pub fn append(&mut self, lines: &[OutputLine]) {
        self.lines.extend(lines.iter().map(styled));
        if !self.is_following() {
            self.from_bottom += lines.len();
        }
        while self.lines.len() > LINE_LIMIT {
            self.lines.pop_front();
            self.dropped += 1;
        }
    }

    pub fn scroll_up(&mut self, lines: usize) {
        self.from_bottom = self.from_bottom.saturating_add(lines).min(self.lines.len().saturating_sub(self.height));
    }

    pub fn scroll_down(&mut self, lines: usize) {
        self.from_bottom = self.from_bottom.saturating_sub(lines);
    }

    /// Makes the line at `top` the first one shown.
    pub fn scroll_to(&mut self, top: usize) {
        self.from_bottom = self.lines.len().saturating_sub(self.height).saturating_sub(top);
    }

    pub fn scroll_sideways(&mut self, columns: i32) {
        self.column = (i32::from(self.column) + columns).clamp(0, i32::from(u16::MAX)) as u16;
    }

    /// Goes back to the newest line, with nothing selected.
    pub fn follow(&mut self) {
        self.from_bottom = 0;
        self.clear_selection();
    }

    pub fn is_following(&self) -> bool {
        self.from_bottom == 0 && self.head.is_none()
    }

    /// Notes where a selection may start, at a row and column of the view, and clears the last one.
    pub fn press(&mut self, row: usize, column: usize) {
        self.head = None;
        self.anchor = self.cell_at(row, column);
    }

    /// Selects from where the mouse went down to a row and column of the view.
    pub fn drag_to(&mut self, row: usize, column: usize) {
        if self.anchor.is_some() {
            self.head = self.cell_at(row, column);
        }
    }

    pub fn is_selecting(&self) -> bool {
        self.head.is_some()
    }

    pub fn clear_selection(&mut self) {
        self.anchor = None;
        self.head = None;
    }

    /// The line and column shown at a place in the view; below the last line, the end of that line.
    fn cell_at(&self, row: usize, column: usize) -> Option<Cell> {
        let last = self.lines.len().checked_sub(1)?;
        let index = self.top() + row;
        let column = if index > last { usize::MAX } else { usize::from(self.column) + column };
        Some(Cell { line: self.dropped + index.min(last), column })
    }

    /// The selected text without its colours, one line per log line.
    pub fn selected_text(&self) -> Option<String> {
        let (start, end) = self.selection()?;
        let first = start.line.max(self.dropped);
        let lines = (first..=end.line).filter_map(|number| {
            let line = self.lines.get(number - self.dropped)?;
            let cells = graphemes_with_selection(line, number, (start, end));
            Some(cells.filter(|(_, is_selected)| *is_selected).map(|(grapheme, _)| grapheme.symbol).collect::<String>())
        });
        let text = lines.collect::<Vec<_>>().join("\n");
        (!text.is_empty()).then_some(text)
    }

    fn selection(&self) -> Option<(Cell, Cell)> {
        let (anchor, head) = (self.anchor?, self.head?);
        Some((anchor.min(head), anchor.max(head)))
    }

    pub fn column(&self) -> u16 {
        self.column
    }

    /// Returns up to `height` lines, oldest first, clamping the scroll position to what can be shown.
    pub fn visible(&mut self, height: usize) -> Vec<Line<'static>> {
        self.height = height;
        self.from_bottom = self.from_bottom.min(self.lines.len().saturating_sub(height));
        let top = self.top();
        let shown = self.lines.range(top..self.lines.len() - self.from_bottom);
        let Some(selection) = self.selection() else { return shown.cloned().collect() };
        shown.enumerate().map(|(row, line)| highlight(line, self.dropped + top + row, selection)).collect()
    }

    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// The index of the first line shown.
    pub fn top(&self) -> usize {
        self.lines.len().saturating_sub(self.from_bottom).saturating_sub(self.height)
    }
}

fn highlight(line: &Line<'static>, number: usize, selection: (Cell, Cell)) -> Line<'static> {
    let spans = graphemes_with_selection(line, number, selection).map(|(grapheme, is_selected)| {
        Span::styled(grapheme.symbol.to_string(), if is_selected { SELECTED } else { grapheme.style })
    });
    Line::from(spans.collect::<Vec<_>>())
}

/// Each character of the line called `number`, and whether the selection covers it.
fn graphemes_with_selection<'a>(
    line: &'a Line<'static>,
    number: usize,
    (start, end): (Cell, Cell),
) -> impl Iterator<Item = (StyledGrapheme<'a>, bool)> {
    let from = if number == start.line { start.column } else { 0 };
    let to = if number == end.line { end.column } else { usize::MAX };
    let is_in_lines = (start.line..=end.line).contains(&number);
    let mut column = 0;
    line.styled_graphemes(Style::default()).map(move |grapheme| {
        let first = column;
        column += Span::raw(grapheme.symbol).width();
        // A wide character is selected by either of its halves.
        let is_selected = is_in_lines && first <= to && column > from;
        (grapheme, is_selected)
    })
}

/// Converts one line of Service output into styled text, dimming what localhost itself wrote.
pub fn styled(line: &OutputLine) -> Line<'static> {
    let is_dimmed = line.channel == OutputChannel::Localhost;
    let spans: Vec<Span<'static>> = Ansi::parse(&line.text)
        .spans
        .into_iter()
        .map(|span| {
            let style = style_of(span.style);
            let style = if is_dimmed { style.add_modifier(Modifier::DIM) } else { style };
            Span::styled(span.text.replace('\t', "    "), style)
        })
        .collect();
    Line::from(spans)
}

fn style_of(text_style: TextStyle) -> Style {
    let mut style = Style::default();
    if let Some(foreground) = text_style.foreground {
        style = style.fg(color_of(foreground));
    }
    if let Some(background) = text_style.background {
        style = style.bg(color_of(background));
    }
    let modifiers = [
        (text_style.is_bold, Modifier::BOLD),
        (text_style.is_dim, Modifier::DIM),
        (text_style.is_italic, Modifier::ITALIC),
        (text_style.is_underlined, Modifier::UNDERLINED),
        (text_style.is_inverse, Modifier::REVERSED),
        (text_style.is_strikethrough, Modifier::CROSSED_OUT),
    ];
    for (is_set, modifier) in modifiers {
        if is_set {
            style = style.add_modifier(modifier);
        }
    }
    style
}

fn color_of(color: AnsiColor) -> Color {
    match color {
        AnsiColor::Indexed { index } => Color::Indexed(index),
        AnsiColor::Rgb { red, green, blue } => Color::Rgb(red, green, blue),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered(count: usize) -> Vec<OutputLine> {
        (0..count).map(|index| OutputLine::new(OutputChannel::Stdout, format!("line {index}"))).collect()
    }

    fn texts(lines: &[Line<'static>]) -> Vec<String> {
        lines.iter().map(|line| line.to_string()).collect()
    }

    fn range_text(from: usize, to: usize) -> Vec<String> {
        (from..=to).map(|index| format!("line {index}")).collect()
    }

    #[test]
    fn follows_the_newest_lines() {
        let mut log = LogView::default();
        log.replace(&numbered(10));

        assert_eq!(texts(&log.visible(3)), range_text(7, 9));

        log.append(&numbered(11)[10..]);

        assert_eq!(texts(&log.visible(3)), range_text(8, 10));
    }

    #[test]
    fn new_lines_do_not_move_a_scrolled_view() {
        let mut log = LogView::default();
        log.replace(&numbered(10));
        log.scroll_up(4);

        log.append(&numbered(100));

        assert_eq!(texts(&log.visible(3)), range_text(3, 5));
    }

    #[test]
    fn scrolling_stops_at_the_oldest_line() {
        let mut log = LogView::default();
        log.replace(&numbered(10));
        log.scroll_up(999);

        assert_eq!(texts(&log.visible(3)), range_text(0, 2));

        log.scroll_down(1);

        assert_eq!(texts(&log.visible(3)), range_text(1, 3));
    }

    #[test]
    fn scrolling_to_the_bottom_follows_again() {
        let mut log = LogView::default();
        log.replace(&numbered(10));
        log.scroll_up(4);
        log.scroll_down(4);

        assert!(log.is_following());
    }

    #[test]
    fn old_lines_are_dropped_at_the_limit() {
        let mut log = LogView::default();
        log.replace(&numbered(5_010));

        log.scroll_up(LINE_LIMIT * 2);

        assert_eq!(texts(&log.visible(3)), range_text(10, 12));
    }

    #[test]
    fn fewer_lines_than_the_height_are_all_shown() {
        let mut log = LogView::default();
        log.replace(&numbered(2));

        assert_eq!(texts(&log.visible(3)), range_text(0, 1));
    }

    #[test]
    fn keeps_ansi_colours_and_drops_other_escapes() {
        let line = OutputLine::new(OutputChannel::Stdout, "\x1b[31mred\x1b[0m\x1b[2K ok");

        let styled_line = styled(&line);

        assert_eq!(styled_line.to_string(), "red ok");
        assert_eq!(styled_line.spans[0].content, "red");
        assert_eq!(styled_line.spans[0].style.fg, Some(Color::Indexed(1)));
    }

    #[test]
    fn tabs_become_spaces() {
        let line = OutputLine::new(OutputChannel::Stdout, "a\tb");

        assert_eq!(styled(&line).to_string(), "a    b");
    }

    #[test]
    fn sideways_scroll_never_goes_below_zero() {
        let mut log = LogView::default();

        log.scroll_sideways(-8);

        assert_eq!(log.column(), 0);
    }

    /// A log of `line 0` to `line 9`, showing the last three.
    fn ten_lines() -> LogView {
        let mut log = LogView::default();
        log.replace(&numbered(10));
        log.visible(3);
        log
    }

    #[test]
    fn selects_part_of_a_line() {
        let mut log = ten_lines();
        log.press(0, 2);
        log.drag_to(0, 5);

        assert_eq!(log.selected_text().unwrap(), "ne 7");
    }

    #[test]
    fn selects_across_lines_in_either_direction() {
        for (from, to) in [((0, 5), (2, 3)), ((2, 3), (0, 5))] {
            let mut log = ten_lines();
            log.press(from.0, from.1);
            log.drag_to(to.0, to.1);

            assert_eq!(log.selected_text().unwrap(), "7\nline 8\nline");
        }
    }

    #[test]
    fn a_click_selects_nothing() {
        let mut log = ten_lines();
        log.press(0, 2);

        assert_eq!(log.selected_text(), None);
        assert!(log.is_following());
    }

    #[test]
    fn a_selection_grows_while_scrolling() {
        let mut log = ten_lines();
        log.press(2, 5);
        log.drag_to(0, 0);
        log.scroll_up(4);
        log.visible(3);
        log.drag_to(0, 0);

        assert_eq!(log.selected_text().unwrap(), range_text(3, 9).join("\n"));
    }

    #[test]
    fn new_lines_do_not_move_a_selection() {
        let mut log = ten_lines();
        log.press(0, 0);
        log.drag_to(1, 5);

        log.append(&numbered(100));

        assert_eq!(log.selected_text().unwrap(), "line 7\nline 8");
        assert_eq!(texts(&log.visible(3)), range_text(7, 9));
    }

    #[test]
    fn a_selection_survives_its_first_lines_being_dropped() {
        let mut log = ten_lines();
        log.press(0, 0);
        log.drag_to(2, 5);

        log.append(&numbered(LINE_LIMIT - 1));
        assert_eq!(log.selected_text().unwrap(), "line 9");

        log.append(&numbered(1));
        assert_eq!(log.selected_text(), None);
    }

    #[test]
    fn selects_by_what_is_shown_when_scrolled_sideways() {
        let mut log = ten_lines();
        log.scroll_sideways(5);
        log.press(0, 0);
        log.drag_to(0, 9);

        assert_eq!(log.selected_text().unwrap(), "7");
    }

    #[test]
    fn selects_wide_characters_whole_and_drops_colours() {
        let mut log = LogView::default();
        log.replace(&[OutputLine::new(OutputChannel::Stdout, "\x1b[32m日本\x1b[0m ok")]);
        log.visible(3);
        log.press(0, 1);
        log.drag_to(0, 5);

        assert_eq!(log.selected_text().unwrap(), "日本 o");
    }

    #[test]
    fn dragging_below_the_last_line_selects_to_its_end() {
        let mut log = LogView::default();
        log.replace(&numbered(2));
        log.visible(10);
        log.press(0, 0);
        log.drag_to(8, 0);

        assert_eq!(log.selected_text().unwrap(), "line 0\nline 1");
    }

    #[test]
    fn highlights_only_what_is_selected() {
        let mut log = ten_lines();
        log.press(0, 0);
        log.drag_to(0, 3);

        let line = &log.visible(3)[0];
        let highlighted: String =
            line.spans.iter().filter(|span| span.style == SELECTED).map(|span| span.content.as_ref()).collect();

        assert_eq!(line.to_string(), "line 7");
        assert_eq!(highlighted, "line");
    }

    #[test]
    fn an_empty_log_cannot_be_selected() {
        let mut log = LogView::default();
        log.visible(3);
        log.press(0, 0);
        log.drag_to(2, 2);

        assert_eq!(log.selected_text(), None);
    }
}
