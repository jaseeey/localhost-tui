use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use crate::app::Pane;

/// What a scroll bar scrolls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scrolled {
    Pane(Pane),
    Form,
}

/// A scroll bar for content with more lines than its area has rows.
#[derive(Clone, Copy, Debug)]
pub struct ScrollBar {
    pub scrolled: Scrolled,
    pub area: Rect,
    /// The first line shown.
    pub top: usize,
    line_count: usize,
}

impl ScrollBar {
    /// A scroll bar one column wide, or nothing if every line fits.
    pub fn new(scrolled: Scrolled, area: Rect, line_count: usize, top: usize) -> Option<ScrollBar> {
        let is_needed = !area.is_empty() && line_count > usize::from(area.height);
        is_needed.then_some(ScrollBar { scrolled, area, top, line_count })
    }

    pub fn draw(&self, frame: &mut Frame, style: Style) {
        let thumb = self.thumb();
        let lines = vec![Line::raw("█"); thumb.height.into()];
        frame.render_widget(Paragraph::new(lines).style(style), thumb);
    }

    /// The first line to show when the bar is pressed at `row`: the same one on the thumb, or else the one that brings
    /// the thumb's middle there.
    pub fn top_when_pressed(&self, row: u16) -> usize {
        let thumb = self.thumb();
        if (thumb.top()..thumb.bottom()).contains(&row) {
            return self.top;
        }
        self.top_when_dragged(thumb.y + thumb.height / 2, row)
    }

    /// The part of the area that stands for the lines shown. It leaves at least a row free to move in, if there is one.
    fn thumb(&self) -> Rect {
        let height = usize::from(self.area.height);
        let length = divide_rounded(height * height, self.line_count).clamp(1, (height - 1).max(1));
        let start = divide_rounded(self.top * (height - length), self.last_top()).min(height - length);
        Rect { y: self.area.y + start as u16, height: length as u16, ..self.area }
    }

    /// The first line to show once the thumb is dragged between two rows. It may be dragged past either end.
    pub fn top_when_dragged(&self, from_row: u16, to_row: u16) -> usize {
        let free_rows = usize::from(self.area.height - self.thumb().height).max(1);
        let lines = divide_rounded(usize::from(from_row.abs_diff(to_row)) * self.last_top(), free_rows);
        if to_row < from_row { self.top.saturating_sub(lines) } else { (self.top + lines).min(self.last_top()) }
    }

    /// The first line shown when scrolled to the end.
    fn last_top(&self) -> usize {
        self.line_count - usize::from(self.area.height)
    }
}

fn divide_rounded(dividend: usize, divisor: usize) -> usize {
    (dividend + divisor / 2) / divisor
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(height: u16, line_count: usize, top: usize) -> ScrollBar {
        ScrollBar::new(Scrolled::Form, Rect::new(9, 5, 1, height), line_count, top).unwrap()
    }

    #[test]
    fn is_only_needed_when_lines_do_not_fit() {
        let area = Rect::new(0, 0, 1, 10);

        assert!(ScrollBar::new(Scrolled::Form, area, 10, 0).is_none());
        assert!(ScrollBar::new(Scrolled::Form, area, 11, 0).is_some());
        assert!(ScrollBar::new(Scrolled::Form, Rect::default(), 11, 0).is_none());
    }

    #[test]
    fn dragging_the_thumb_from_end_to_end_scrolls_through_everything() {
        for height in 2..30 {
            for line_count in [usize::from(height) + 1, 40, 5_000] {
                let start = bar(height, line_count, 0);
                let end = bar(height, line_count, start.last_top());
                assert_eq!(start.thumb().top(), start.area.top());
                assert_eq!(end.thumb().bottom(), end.area.bottom());

                assert_eq!(start.top_when_dragged(start.thumb().y, end.thumb().y), end.top);
                assert_eq!(end.top_when_dragged(end.thumb().y, start.thumb().y), 0);
            }
        }
    }

    #[test]
    fn dragging_past_an_end_stops_there() {
        let bar = bar(10, 100, 45);

        assert_eq!(bar.top_when_dragged(9, 0), 0);
        assert_eq!(bar.top_when_dragged(9, u16::MAX), 90);
    }

    #[test]
    fn pressing_the_thumb_stays_put_and_pressing_beside_it_moves_it_there() {
        let mut bar = bar(10, 50, 0);
        assert_eq!(bar.thumb().height, 2);
        assert_eq!(bar.top_when_pressed(6), 0);

        bar.top = bar.top_when_pressed(10);

        assert!((bar.thumb().top()..bar.thumb().bottom()).contains(&10));
    }

    #[test]
    fn a_single_row_is_harmless() {
        let bar = bar(1, 5, 2);

        assert_eq!(bar.thumb(), bar.area);
        assert_eq!(bar.top_when_pressed(5), 2);
        assert_eq!(bar.top_when_dragged(5, 6), 4);
    }
}
