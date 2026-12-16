use std::collections::VecDeque;

use localhost_core::{Ansi, AnsiColor, OutputChannel, OutputLine, TextStyle};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

pub const LINE_LIMIT: usize = 5_000;

/// The scrollable, colourised output of one Service, kept to the newest `LINE_LIMIT` lines.
#[derive(Default)]
pub struct LogView {
    lines: VecDeque<Line<'static>>,
    from_bottom: usize,
    column: u16,
}

impl LogView {
    /// Replaces the output and follows the newest line again.
    pub fn replace(&mut self, lines: &[OutputLine]) {
        *self = LogView::default();
        self.append(lines);
    }

    /// Adds lines at the bottom, keeping a scrolled view on the same lines.
    pub fn append(&mut self, lines: &[OutputLine]) {
        self.lines.extend(lines.iter().map(styled));
        if !self.is_following() {
            self.from_bottom += lines.len();
        }
        while self.lines.len() > LINE_LIMIT {
            self.lines.pop_front();
        }
    }

    pub fn scroll_up(&mut self, lines: usize) {
        self.from_bottom = self.from_bottom.saturating_add(lines);
    }

    pub fn scroll_down(&mut self, lines: usize) {
        self.from_bottom = self.from_bottom.saturating_sub(lines);
    }

    pub fn scroll_sideways(&mut self, columns: i32) {
        self.column = (i32::from(self.column) + columns).clamp(0, i32::from(u16::MAX)) as u16;
    }

    pub fn follow(&mut self) {
        self.from_bottom = 0;
    }

    pub fn is_following(&self) -> bool {
        self.from_bottom == 0
    }

    pub fn column(&self) -> u16 {
        self.column
    }

    /// Returns up to `height` lines, oldest first, clamping the scroll position to what can be shown.
    pub fn visible(&mut self, height: usize) -> Vec<Line<'static>> {
        self.from_bottom = self.from_bottom.min(self.lines.len().saturating_sub(height));
        let end = self.lines.len() - self.from_bottom;
        let start = end.saturating_sub(height);
        self.lines.range(start..end).cloned().collect()
    }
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
}
