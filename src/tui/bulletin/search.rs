//! Single-line, grapheme-aware search editing in terminal columns.
use super::super::preferences::ThemeColor;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
};

pub(super) struct Terms(Vec<String>);

impl Terms {
    pub(super) fn new(query: &str) -> Self {
        Self(query.split_whitespace().map(str::to_lowercase).collect())
    }

    pub(super) fn words(&self) -> &[String] {
        &self.0
    }
}

pub(super) struct Input {
    text: String,
    caret: usize,
}

impl Input {
    pub(super) fn new(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            caret: text.len(),
        }
    }

    pub(super) fn text(&self) -> &str {
        &self.text
    }

    fn boundaries(&self) -> Vec<usize> {
        let span = Span::raw(&self.text);
        let mut offsets = vec![0];
        let mut byte = 0;
        for glyph in span.styled_graphemes(Style::default()) {
            byte += glyph.symbol.len();
            offsets.push(byte);
        }
        offsets
    }

    pub(super) fn insert(&mut self, text: &str) {
        let clean = text.replace(char::is_control, " ");
        self.text.insert_str(self.caret, &clean);
        let end = self.caret + clean.len();
        // Inserting a joiner can merge the neighboring graphemes.
        let offsets = self.boundaries();
        self.caret = offsets[offsets.partition_point(|&n| n < end)];
    }

    pub(super) fn key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if key.code == KeyCode::Char('u') {
                self.text.clear();
                self.caret = 0;
            }
            return;
        }
        match key.code {
            KeyCode::Char(ch) if !ch.is_control() => self.insert(ch.encode_utf8(&mut [0; 4])),
            KeyCode::Home => self.caret = 0,
            KeyCode::End => self.caret = self.text.len(),
            KeyCode::Left | KeyCode::Backspace if self.caret > 0 => {
                let offsets = self.boundaries();
                let previous = offsets[offsets.partition_point(|&n| n < self.caret) - 1];
                if key.code == KeyCode::Backspace {
                    self.text.replace_range(previous..self.caret, "");
                }
                self.caret = previous;
            }
            KeyCode::Right | KeyCode::Delete if self.caret < self.text.len() => {
                let offsets = self.boundaries();
                let next = offsets[offsets.partition_point(|&n| n <= self.caret)];
                if key.code == KeyCode::Delete {
                    self.text.replace_range(self.caret..next, "");
                } else {
                    self.caret = next;
                }
            }
            _ => {}
        }
    }

    pub(super) fn render(&self, frame: &mut Frame<'_>, area: Rect, color: ThemeColor) {
        if area.is_empty() {
            return;
        }
        let accent = Style::default()
            .fg(color.rgb())
            .add_modifier(Modifier::BOLD);
        let prefix = if area.width >= 4 { "/ " } else { "" };
        let width = usize::from(area.width) - prefix.len() - 1;
        let before = Span::raw(&self.text[..self.caret]);
        let mut column = 0;
        let mut start = self.caret;
        for glyph in before
            .styled_graphemes(Style::default())
            .collect::<Vec<_>>()
            .iter()
            .rev()
        {
            let w = Span::raw(glyph.symbol).width();
            if column + w > width {
                break;
            }
            column += w;
            start -= glyph.symbol.len();
        }
        let after = if self.text.is_empty() {
            Span::styled(
                "搜索标题或发件人",
                Style::default().add_modifier(Modifier::DIM),
            )
        } else {
            Span::raw(&self.text[self.caret..])
        };
        frame.render_widget(
            Line::from(vec![
                Span::styled(prefix, accent),
                Span::raw(&self.text[start..self.caret]),
                Span::styled("▏", accent),
                after,
            ]),
            area,
        );
        frame.set_cursor_position((area.x + (prefix.len() + column) as u16, area.y));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn caret_moves_and_deletes_whole_graphemes() {
        let mut input = Input::new("e\u{301}中👩‍💻");
        for code in [
            KeyCode::Right,
            KeyCode::Delete,
            KeyCode::Left,
            KeyCode::Backspace,
        ] {
            input.key(code.into());
        }
        assert_eq!(input.text(), "e\u{301}👩‍💻");
        input.key(KeyCode::Home.into());
        input.key(KeyCode::Left.into());
        input.key(KeyCode::Backspace.into());
        input.key(KeyCode::Right.into());
        input.key(KeyCode::Delete.into());
        assert_eq!(input.text(), "e\u{301}");
        input.key(KeyCode::End.into());
        input.key(KeyCode::Backspace.into());
        assert_eq!(input.text(), "");
        input.insert("a\r\nb");
        input.key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL));
        input.key(KeyCode::Char('\u{7}').into());
        assert_eq!(input.text(), "a  b");
        input.key(KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL));
        assert!(input.text().is_empty());
        input.insert("👩💻");
        input.key(KeyCode::Left.into());
        input.insert("\u{200d}");
        input.key(KeyCode::Backspace.into());
        assert!(input.text().is_empty());
    }

    #[test]
    fn long_input_scrolls_by_columns_without_clipping_the_cursor() {
        let theme = ThemeColor([128, 155, 211]);
        let mut term = Terminal::new(TestBackend::new(9, 1)).unwrap();
        let mut input = Input::new("甲乙丙丁");
        term.draw(|f| input.render(f, f.area(), theme)).unwrap();
        let buffer = term.backend().buffer();
        assert_eq!(buffer[(2, 0)].symbol(), "乙");
        assert_eq!(buffer[(8, 0)].symbol(), "▏");
        assert_eq!(buffer[(8, 0)].fg, theme.rgb());
        assert_ne!(buffer[(8, 0)].fg, buffer[(2, 0)].fg);
        input.key(KeyCode::Home.into());
        input.key(KeyCode::Right.into());
        term.draw(|f| input.render(f, f.area(), theme)).unwrap();
        assert_eq!(term.backend().buffer()[(4, 0)].symbol(), "▏");
    }
}
