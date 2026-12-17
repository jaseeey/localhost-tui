use std::cell::Cell;
use std::ops::Range;

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::text::Span;

const MASK_CHAR: char = '•';

/// What a key press did to the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Ignored,
    Moved,
    Changed,
}

/// One line of text being edited, with a cursor.
#[derive(Clone, Debug, Default)]
pub struct TextInput {
    text: String,
    /// In characters, like `first`.
    cursor: usize,
    /// The first character shown while focused, kept between frames so the text only moves when the cursor leaves it.
    first: Cell<usize>,
}

impl TextInput {
    pub fn new(text: impl Into<String>) -> TextInput {
        let mut input = TextInput::default();
        input.set(text);
        input
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.cursor = self.char_count();
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Edit {
        let is_plain = !key.modifiers.intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        match key.code {
            KeyCode::Char('u') if key.modifiers == KeyModifiers::CONTROL => self.delete_to_start(),
            KeyCode::Char(c) if is_plain => {
                self.insert_text(&c.to_string());
                Edit::Changed
            }
            KeyCode::Backspace if is_plain => self.delete_before_cursor(),
            KeyCode::Delete if is_plain => self.delete_at_cursor(),
            KeyCode::Left if is_plain => self.move_to(self.cursor.saturating_sub(1)),
            KeyCode::Right if is_plain => self.move_to((self.cursor + 1).min(self.char_count())),
            KeyCode::Home if is_plain => self.move_to(0),
            KeyCode::End if is_plain => self.move_to(self.char_count()),
            _ => Edit::Ignored,
        }
    }

    fn delete_to_start(&mut self) -> Edit {
        if self.cursor == 0 {
            return Edit::Ignored;
        }
        self.remove_chars(0..self.cursor);
        self.cursor = 0;
        Edit::Changed
    }

    fn delete_before_cursor(&mut self) -> Edit {
        if self.cursor == 0 {
            return Edit::Ignored;
        }
        self.cursor -= 1;
        self.delete_at_cursor()
    }

    fn delete_at_cursor(&mut self) -> Edit {
        if self.cursor == self.char_count() {
            return Edit::Ignored;
        }
        self.remove_chars(self.cursor..self.cursor + 1);
        Edit::Changed
    }

    fn remove_chars(&mut self, chars: Range<usize>) {
        let start = self.byte_offset(chars.start);
        let end = self.byte_offset(chars.end);
        self.text.replace_range(start..end, "");
    }

    fn move_to(&mut self, cursor: usize) -> Edit {
        self.cursor = cursor;
        Edit::Moved
    }

    pub fn paste(&mut self, text: &str) -> Edit {
        let sanitized = Self::sanitize_paste(text);
        if sanitized.is_empty() {
            return Edit::Ignored;
        }
        self.insert_text(&sanitized);
        Edit::Changed
    }

    fn sanitize_paste(text: &str) -> String {
        let mut sanitized = String::new();
        let mut chars = text.trim_end_matches(['\r', '\n']).chars().peekable();
        while let Some(c) = chars.next() {
            if matches!(c, '\r' | '\n') {
                sanitized.push(' ');
                while chars.next_if(|&next| matches!(next, '\r' | '\n')).is_some() {}
            } else if c == '\t' {
                sanitized.push(' ');
            } else if !c.is_control() {
                sanitized.push(c);
            }
        }
        sanitized
    }

    fn insert_text(&mut self, text: &str) {
        let offset = self.byte_offset(self.cursor);
        self.text.insert_str(offset, text);
        self.cursor += text.chars().count();
    }

    /// The text that fits `width` columns, and the cursor's column in it.
    pub fn visible(&self, width: usize, is_focused: bool, is_masked: bool) -> (String, usize) {
        let chars = self.display_chars(is_masked);
        let start = self.first_visible_char(&chars, width, is_focused);
        let end = Self::visible_end(&chars, start, width);
        let shown: String = chars[start..end].iter().collect();
        let cursor_column = if is_focused { Self::columns_between(&chars[start..self.cursor]) } else { 0 };
        (shown, cursor_column)
    }

    /// Puts the cursor on the character shown at `column`.
    pub fn click(&mut self, column: usize, width: usize, is_focused: bool, is_masked: bool) {
        let chars = self.display_chars(is_masked);
        let start = self.first_visible_char(&chars, width, is_focused);
        let end = Self::visible_end(&chars, start, width);
        self.cursor = start + Self::cursor_for_column(&chars[start..end], column);
    }

    fn display_chars(&self, is_masked: bool) -> Vec<char> {
        self.text.chars().map(|c| if is_masked { MASK_CHAR } else { c }).collect()
    }

    /// Scrolls no further than it takes to show the cursor.
    fn first_visible_char(&self, chars: &[char], width: usize, is_focused: bool) -> usize {
        let mut first = if is_focused { self.first.get().min(self.cursor) } else { 0 };
        if is_focused {
            let mut columns = Self::columns_between(&chars[first..self.cursor]);
            while first < self.cursor && columns >= width {
                columns -= Self::column_width(chars[first]);
                first += 1;
            }
        }
        self.first.set(first);
        first
    }

    fn columns_between(chars: &[char]) -> usize {
        chars.iter().map(|&c| Self::column_width(c)).sum()
    }

    fn visible_end(chars: &[char], start: usize, width: usize) -> usize {
        let mut columns = 0;
        let mut end = start;
        for &c in &chars[start..] {
            columns += Self::column_width(c);
            if width == 0 || columns > width {
                break;
            }
            end += 1;
        }
        end
    }

    fn cursor_for_column(shown: &[char], column: usize) -> usize {
        let mut columns = 0;
        for (index, &c) in shown.iter().enumerate() {
            columns += Self::column_width(c);
            if column < columns {
                return index;
            }
        }
        shown.len()
    }

    fn byte_offset(&self, char_index: usize) -> usize {
        self.text.char_indices().nth(char_index).map_or(self.text.len(), |(offset, _)| offset)
    }

    fn char_count(&self) -> usize {
        self.text.chars().count()
    }

    fn column_width(c: char) -> usize {
        Span::raw(c.to_string()).width()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn press_with(code: KeyCode, modifiers: KeyModifiers) -> KeyEvent {
        KeyEvent::new(code, modifiers)
    }

    #[test]
    fn handle_key_inserts_char_at_cursor() {
        let mut input = TextInput::new("ac");

        input.handle_key(press(KeyCode::Left));
        let edit = input.handle_key(press(KeyCode::Char('b')));

        assert_eq!(edit, Edit::Changed);
        assert_eq!(input.text(), "abc");
        assert_eq!(input.cursor, 2);
    }

    #[test]
    fn backspace_deletes_before_cursor_and_ignores_start() {
        let mut input = TextInput::new("ab");

        let edit = input.handle_key(press(KeyCode::Backspace));
        input.handle_key(press(KeyCode::Home));
        let at_start = input.handle_key(press(KeyCode::Backspace));

        assert_eq!(edit, Edit::Changed);
        assert_eq!(at_start, Edit::Ignored);
        assert_eq!(input.text(), "a");
    }

    #[test]
    fn delete_removes_at_cursor_and_ignores_end() {
        let mut input = TextInput::new("ab");

        let at_end = input.handle_key(press(KeyCode::Delete));
        input.handle_key(press(KeyCode::Home));
        let edit = input.handle_key(press(KeyCode::Delete));

        assert_eq!(at_end, Edit::Ignored);
        assert_eq!(edit, Edit::Changed);
        assert_eq!(input.text(), "b");
    }

    #[test]
    fn editing_handles_multi_byte_chars() {
        let mut input = TextInput::new("日本é");

        input.handle_key(press(KeyCode::Backspace));
        input.handle_key(press(KeyCode::Home));
        input.handle_key(press(KeyCode::Right));
        input.handle_key(press(KeyCode::Delete));
        input.handle_key(press(KeyCode::Char('é')));

        assert_eq!(input.text(), "日é");
        assert_eq!(input.cursor, 2);
    }

    #[test]
    fn ctrl_u_deletes_before_cursor() {
        let mut input = TextInput::new("abc");

        input.handle_key(press(KeyCode::Left));
        let edit = input.handle_key(press_with(KeyCode::Char('u'), KeyModifiers::CONTROL));
        let at_start = input.handle_key(press_with(KeyCode::Char('u'), KeyModifiers::CONTROL));

        assert_eq!(edit, Edit::Changed);
        assert_eq!(at_start, Edit::Ignored);
        assert_eq!(input.text(), "c");
        assert_eq!(input.cursor, 0);
    }

    #[test]
    fn left_right_home_end_move_even_at_edges() {
        let mut input = TextInput::new("ab");

        let at_end = input.handle_key(press(KeyCode::End));
        let past_end = input.handle_key(press(KeyCode::Right));
        let at_start = input.handle_key(press(KeyCode::Home));
        let past_start = input.handle_key(press(KeyCode::Left));

        assert_eq!([at_end, past_end, at_start, past_start], [Edit::Moved; 4]);
        assert_eq!(input.cursor, 0);
    }

    #[test]
    fn unhandled_keys_are_ignored() {
        let mut input = TextInput::new("ab");

        let edits = [
            input.handle_key(press_with(KeyCode::Char('a'), KeyModifiers::CONTROL)),
            input.handle_key(press_with(KeyCode::Char('x'), KeyModifiers::ALT)),
            input.handle_key(press_with(KeyCode::Backspace, KeyModifiers::CONTROL)),
            input.handle_key(press(KeyCode::Tab)),
            input.handle_key(press(KeyCode::Enter)),
        ];

        assert_eq!(edits, [Edit::Ignored; 5]);
        assert_eq!(input.text(), "ab");
    }

    #[test]
    fn paste_flattens_line_breaks_and_tabs() {
        let mut input = TextInput::new("");

        let edit = input.paste("a\r\nb\tc\n");

        assert_eq!(edit, Edit::Changed);
        assert_eq!(input.text(), "a b c");
    }

    #[test]
    fn paste_inserts_at_cursor() {
        let mut input = TextInput::new("ad");

        input.handle_key(press(KeyCode::Left));
        input.paste("bc");

        assert_eq!(input.text(), "abcd");
        assert_eq!(input.cursor, 3);
    }

    #[test]
    fn paste_ignores_text_with_nothing_to_insert() {
        let mut input = TextInput::new("ab");

        let edit = input.paste("\x01\n");

        assert_eq!(edit, Edit::Ignored);
        assert_eq!(input.text(), "ab");
    }

    #[test]
    fn visible_scrolls_to_keep_cursor_in_view() {
        let input = TextInput::new("abcdefghijklmnopqrstuvwxyz");

        let visible = input.visible(5, true, false);

        assert_eq!(visible, ("wxyz".to_string(), 4));
    }

    #[test]
    fn visible_shows_start_when_unfocused() {
        let input = TextInput::new("abcdefghijklmnopqrstuvwxyz");

        let visible = input.visible(5, false, false);

        assert_eq!(visible, ("abcde".to_string(), 0));
    }

    #[test]
    fn visible_masks_every_char() {
        let input = TextInput::new("secret");

        assert_eq!(input.visible(10, false, true), ("••••••".to_string(), 0));
        assert_eq!(input.visible(3, true, true), ("••".to_string(), 2));
    }

    #[test]
    fn visible_leaves_out_wide_char_that_does_not_fit() {
        let unfocused = TextInput::new("ab日");
        let focused = TextInput::new("日本");

        assert_eq!(unfocused.visible(3, false, false), ("ab".to_string(), 0));
        assert_eq!(focused.visible(3, true, false), ("本".to_string(), 2));
    }

    #[test]
    fn click_places_cursor_on_clicked_char() {
        let mut input = TextInput::new("abc");

        input.click(1, 10, false, false);
        assert_eq!(input.cursor, 1);

        input.click(9, 10, false, false);
        assert_eq!(input.cursor, 3);
    }

    #[test]
    fn click_maps_columns_in_scrolled_text() {
        let mut input = TextInput::new("abcdefghijklmnopqrstuvwxyz");

        input.click(0, 5, true, false);
        assert_eq!(input.cursor, 22);

        input.set("abcdefghijklmnopqrstuvwxyz");
        input.click(3, 5, true, false);
        assert_eq!(input.cursor, 25);

        input.set("abcdefghijklmnopqrstuvwxyz");
        input.click(4, 5, true, false);
        assert_eq!(input.cursor, 26);
    }

    #[test]
    fn the_text_stays_put_while_the_cursor_moves_within_it() {
        let mut input = TextInput::new("abcdefghijklmnopqrstuvwxyz");
        input.visible(5, true, false);

        input.handle_key(press(KeyCode::Left));
        assert_eq!(input.visible(5, true, false), ("wxyz".to_string(), 3));
        input.click(1, 5, true, false);
        assert_eq!(input.visible(5, true, false), ("wxyz".to_string(), 1));
        input.handle_key(press(KeyCode::Home));
        assert_eq!(input.visible(5, true, false), ("abcde".to_string(), 0));
    }

    #[test]
    fn click_maps_columns_in_masked_text() {
        let mut input = TextInput::new("secret");

        input.click(2, 10, false, true);

        assert_eq!(input.cursor, 2);
    }

    #[test]
    fn click_on_either_half_of_wide_char_places_cursor_before_it() {
        let mut input = TextInput::new("a日b");

        input.click(1, 10, false, false);
        assert_eq!(input.cursor, 1);

        input.click(2, 10, false, false);
        assert_eq!(input.cursor, 1);

        input.click(3, 10, false, false);
        assert_eq!(input.cursor, 2);
    }

    #[test]
    fn zero_width_shows_nothing_and_keeps_cursor() {
        let mut input = TextInput::new("abc");

        assert_eq!(input.visible(0, true, false), (String::new(), 0));
        assert_eq!(input.visible(0, false, true), (String::new(), 0));

        input.click(2, 0, true, false);
        assert_eq!(input.cursor, 3);
    }

    #[test]
    fn width_one_has_room_only_for_cursor_cell() {
        let mut input = TextInput::new("abc");

        assert_eq!(input.visible(1, true, false), (String::new(), 0));
        assert_eq!(input.visible(1, false, false), ("a".to_string(), 0));

        input.click(0, 1, false, false);
        assert_eq!(input.cursor, 0);

        input.click(5, 1, false, false);
        assert_eq!(input.cursor, 1);
    }
}
