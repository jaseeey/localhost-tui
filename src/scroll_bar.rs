use ratatui::Frame;
use ratatui::layout::{Position, Rect};
use ratatui::style::Style;
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use crate::app::Pane;

/// A cell and a half wide, as cells are about twice as tall as wide and a horizontal bar is one cell tall.
const VERTICAL_THUMB: &str = "▐█";

/// What a scroll bar scrolls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scrolled {
    /// The lines of a pane.
    Pane(Pane),
    /// The log, sideways.
    LogColumns,
    Form,
}

impl Scrolled {
    pub fn pane(self) -> Option<Pane> {
        match self {
            Scrolled::Pane(pane) => Some(pane),
            Scrolled::LogColumns => Some(Pane::Logs),
            Scrolled::Form => None,
        }
    }
}

/// A scroll bar for content with more lines, or columns, than fit beside it.
#[derive(Clone, Copy, Debug)]
pub struct ScrollBar {
    pub scrolled: Scrolled,
    pub area: Rect,
    /// The first line or column shown.
    pub first: usize,
    count: usize,
}

impl ScrollBar {
    /// A scroll bar along `area`, or nothing if everything fits.
    pub fn new(scrolled: Scrolled, area: Rect, count: usize, first: usize) -> Option<ScrollBar> {
        let scroll_bar = ScrollBar { scrolled, area, first, count };
        (!area.is_empty() && count > scroll_bar.length()).then_some(scroll_bar)
    }

    pub fn draw(&self, frame: &mut Frame, style: Style) {
        let (start, length) = self.thumb();
        let (thumb, lines) = if self.is_horizontal() {
            let area = Rect { x: self.area.x + start as u16, width: length as u16, ..self.area };
            (area, vec![Line::raw("█".repeat(length))])
        } else {
            let area = Rect { y: self.area.y + start as u16, height: length as u16, ..self.area };
            (area, vec![Line::raw(VERTICAL_THUMB); length])
        };
        frame.render_widget(Paragraph::new(lines).style(style), thumb);
    }

    /// What to show first when the bar is pressed: the same as now on the thumb, or else what brings the thumb's middle
    /// there.
    pub fn first_when_pressed(&self, position: Position) -> usize {
        let (start, length) = self.thumb();
        let pressed = self.distance_along(position);
        if (start..start + length).contains(&pressed) {
            return self.first;
        }
        self.first_when_moved((start + length / 2) as isize, pressed as isize)
    }

    /// What to show first once the thumb is dragged between two places. It may be dragged past either end.
    pub fn first_when_dragged(&self, from: Position, to: Position) -> usize {
        let along = |position: Position| if self.is_horizontal() { position.x } else { position.y } as isize;
        self.first_when_moved(along(from), along(to))
    }

    fn first_when_moved(&self, from: isize, to: isize) -> usize {
        let free_length = (self.length() - self.thumb().1).max(1);
        let distance = divide_rounded(from.abs_diff(to) * self.last_first(), free_length);
        if to < from { self.first.saturating_sub(distance) } else { (self.first + distance).min(self.last_first()) }
    }

    /// Where the part of the bar that stands for what is shown starts, and its length. It leaves at least a cell free to
    /// move in, if there is one.
    fn thumb(&self) -> (usize, usize) {
        let bar_length = self.length();
        let length = divide_rounded(bar_length * bar_length, self.count).clamp(1, (bar_length - 1).max(1));
        let start = divide_rounded(self.first * (bar_length - length), self.last_first()).min(bar_length - length);
        (start, length)
    }

    /// What is shown first when scrolled to the end.
    fn last_first(&self) -> usize {
        self.count - self.length()
    }

    pub fn length(&self) -> usize {
        usize::from(if self.is_horizontal() { self.area.width } else { self.area.height })
    }

    fn distance_along(&self, position: Position) -> usize {
        usize::from(if self.is_horizontal() { position.x - self.area.x } else { position.y - self.area.y })
    }

    fn is_horizontal(&self) -> bool {
        self.scrolled == Scrolled::LogColumns
    }
}

fn divide_rounded(dividend: usize, divisor: usize) -> usize {
    (dividend + divisor / 2) / divisor
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A vertical and a horizontal bar of the same length, starting at 5.
    fn bars(length: u16, count: usize, first: usize) -> [ScrollBar; 2] {
        [(Scrolled::Form, Rect::new(5, 5, 1, length)), (Scrolled::LogColumns, Rect::new(5, 5, length, 1))]
            .map(|(scrolled, area)| ScrollBar::new(scrolled, area, count, first).unwrap())
    }

    fn at(place: usize) -> Position {
        Position::new(place as u16, place as u16)
    }

    #[test]
    fn is_only_needed_when_something_does_not_fit() {
        let area = Rect::new(0, 0, 1, 10);

        assert!(ScrollBar::new(Scrolled::Form, area, 10, 0).is_none());
        assert!(ScrollBar::new(Scrolled::Form, area, 11, 0).is_some());
        assert!(ScrollBar::new(Scrolled::LogColumns, Rect::new(0, 0, 10, 1), 10, 0).is_none());
        assert!(ScrollBar::new(Scrolled::Form, Rect::default(), 11, 0).is_none());
    }

    #[test]
    fn dragging_the_thumb_from_end_to_end_scrolls_through_everything() {
        for length in 2..30 {
            for count in [usize::from(length) + 1, 40, 5_000] {
                for start in bars(length, count, 0) {
                    let end = ScrollBar { first: start.last_first(), ..start };
                    assert_eq!(start.thumb().0, 0);
                    assert_eq!(end.thumb().0 + end.thumb().1, usize::from(length));

                    assert_eq!(start.first_when_dragged(at(0), at(end.thumb().0)), end.first);
                    assert_eq!(end.first_when_dragged(at(end.thumb().0), at(0)), 0);
                }
            }
        }
    }

    #[test]
    fn dragging_past_an_end_stops_there() {
        for bar in bars(10, 100, 45) {
            assert_eq!(bar.first_when_dragged(at(9), at(0)), 0);
            assert_eq!(bar.first_when_dragged(at(9), at(u16::MAX.into())), 90);
        }
    }

    #[test]
    fn pressing_the_thumb_stays_put_and_pressing_beside_it_moves_it_there() {
        for mut bar in bars(10, 50, 0) {
            assert_eq!(bar.thumb(), (0, 2));
            assert_eq!(bar.first_when_pressed(at(6)), 0);

            bar.first = bar.first_when_pressed(at(10));

            let (start, length) = bar.thumb();
            assert!((start..start + length).contains(&5));
        }
    }

    #[test]
    fn a_single_cell_is_harmless() {
        for bar in bars(1, 5, 2) {
            assert_eq!(bar.thumb(), (0, 1));
            assert_eq!(bar.first_when_pressed(at(5)), 2);
            assert_eq!(bar.first_when_dragged(at(5), at(6)), 4);
        }
    }
}
