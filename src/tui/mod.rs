//! Bulletin board navigation and rendering.

use crossterm::event::KeyCode;
use ratatui::{
    Frame,
    widgets::{List, ListItem, Paragraph, Widget, Wrap},
};

/// Published letter data supplied by the session.
pub struct LetterView<'a> {
    pub id: &'a str,
    pub title: &'a str,
    pub body: &'a str,
}

/// Board selection or an open detail identified across refreshes.
///
/// ```
/// use synod::tui::{BoardScreen, LetterView};
/// use crossterm::event::KeyCode;
/// let letters = [LetterView { id: "one", title: "Delivery", body: "Ready" }];
/// let mut screen = BoardScreen::default();
/// screen.navigate(KeyCode::Enter, &letters);
/// assert!(matches!(screen, BoardScreen::Detail(ref id) if id == "one"));
/// ```
#[derive(Default)]
pub enum BoardScreen {
    #[default]
    Empty,
    Board(String),
    Detail(String),
}

impl BoardScreen {
    /// Reconcile selection before displaying a refreshed session view.
    pub fn refresh(&mut self, letters: &[LetterView<'_>]) {
        if self.position(letters).is_none() {
            *self = letters
                .first()
                .map_or(Self::Empty, |letter| Self::Board(letter.id.into()));
        }
    }

    fn position(&self, letters: &[LetterView<'_>]) -> Option<usize> {
        let id = match self {
            Self::Empty => return None,
            Self::Board(id) | Self::Detail(id) => id,
        };
        letters.iter().position(|letter| letter.id == id)
    }

    /// Apply a navigation key to the current session view.
    pub fn navigate(&mut self, key: KeyCode, letters: &[LetterView<'_>]) {
        self.refresh(letters);
        let Some(index) = self.position(letters) else {
            return;
        };
        match (&self, key) {
            (Self::Board(_), KeyCode::Enter) => *self = Self::Detail(letters[index].id.into()),
            (Self::Detail(_), KeyCode::Esc) => *self = Self::Board(letters[index].id.into()),
            (Self::Board(_), KeyCode::Up) => {
                *self = Self::Board(letters[index.saturating_sub(1)].id.into())
            }
            (Self::Board(_), KeyCode::Down) => {
                *self = Self::Board(letters[(index + 1).min(letters.len() - 1)].id.into())
            }
            _ => {}
        }
    }

    /// Draw the current screen into a Ratatui frame.
    pub fn render(&mut self, frame: &mut Frame<'_>, letters: &[LetterView<'_>]) {
        self.render_area(
            frame,
            frame.area(),
            letters,
            preferences::ThemeColor::default(),
            true,
        );
    }

    fn render_area(
        &mut self,
        frame: &mut Frame<'_>,
        area: ratatui::layout::Rect,
        letters: &[LetterView<'_>],
        color: preferences::ThemeColor,
        focused: bool,
    ) {
        self.refresh(letters);
        let selection = self.position(letters);
        if let (Self::Detail(_), Some(index)) = (&self, selection) {
            let letter = &letters[index];
            let header = page(letter.title, color);
            let body = header.inner(area);
            frame.render_widget(header, area);
            frame.render_widget(Paragraph::new(letter.body).wrap(Wrap { trim: false }), body);
            return;
        }
        let items = letters.iter().enumerate().map(|(index, letter)| {
            let item = ListItem::new(letter.title);
            if focused && Some(index) == selection {
                item.style(color.highlight())
            } else {
                item
            }
        });
        let mut state = ratatui::widgets::ListState::default().with_selected(selection);
        let header = page("公告板", color);
        let body = header.inner(area);
        frame.render_widget(header, area);
        frame.render_stateful_widget(List::new(items), body, &mut state);
    }
}

pub mod bulletin;
pub mod compose;
pub mod preferences;

#[cfg(unix)]
pub mod live;
#[cfg(unix)]
mod native_file;

#[cfg(unix)]
mod directory_setup;

/// Tab follows reading order. Arrows follow the rectangles actually displayed.
fn focus_step(
    code: KeyCode,
    index: usize,
    count: usize,
    controls: &[(usize, ratatui::layout::Rect)],
) -> Option<usize> {
    if count == 0 {
        return None;
    }
    match code {
        KeyCode::Tab => return Some((index + 1) % count),
        KeyCode::BackTab => return Some((index + count - 1) % count),
        KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down => {}
        _ => return None,
    }
    let horizontal = matches!(code, KeyCode::Left | KeyCode::Right);
    let forward = matches!(code, KeyCode::Down | KeyCode::Right);
    let axes = |r: ratatui::layout::Rect| {
        if horizontal {
            (r.x, r.right(), r.y, r.bottom())
        } else {
            (r.y, r.bottom(), r.x, r.right())
        }
    };
    let (_, current) = controls.iter().find(|(i, _)| *i == index)?;
    let (start, end, lo, hi) = axes(*current);
    controls
        .iter()
        .filter(|(i, r)| *i != index && !r.is_empty())
        .filter_map(|(i, r)| {
            let (a, b, l, h) = axes(*r);
            let gap = if forward {
                a.checked_sub(end)?
            } else {
                start.checked_sub(b)?
            };
            let side = l.saturating_sub(hi).max(lo.saturating_sub(h));
            let center = (u32::from(l) + u32::from(h)).abs_diff(u32::from(lo) + u32::from(hi));
            Some(((l >= hi || h <= lo, gap, side, center, *i), *i))
        })
        .min_by_key(|(score, _)| *score)
        .map(|(_, i)| i)
        .or(Some(index))
}

/// The title occupies the first row and the content spans the available width.
struct Page<'a> {
    title: &'a str,
    color: preferences::ThemeColor,
}
fn page(title: &str, color: preferences::ThemeColor) -> Page<'_> {
    Page { title, color }
}
impl Page<'_> {
    fn inner(&self, area: ratatui::layout::Rect) -> ratatui::layout::Rect {
        let h = area.height.min(2);
        ratatui::layout::Rect::new(area.x, area.y + h, area.width, area.height - h)
    }
}
impl Widget for Page<'_> {
    fn render(self, area: ratatui::layout::Rect, buf: &mut ratatui::buffer::Buffer) {
        if area.is_empty() {
            return;
        }
        let style = ratatui::style::Style::default().fg(self.color.rgb());
        buf.set_stringn(
            area.x,
            area.y,
            self.title,
            area.width as usize,
            style.add_modifier(ratatui::style::Modifier::BOLD),
        );
        if area.height > 1 {
            for x in area.left()..area.right() {
                buf[(x, area.y + 1)].set_symbol("─").set_style(style);
            }
        }
    }
}

mod input_field;

mod tree;

fn checkbox<'a>(
    checked: bool,
    label: impl Into<String>,
    focused: bool,
    color: preferences::ThemeColor,
) -> ratatui::text::Line<'a> {
    use ratatui::{
        style::Style,
        text::{Line, Span},
    };
    let mark = if checked {
        Span::styled("■", Style::default().fg(color.rgb()))
    } else {
        Span::raw("□")
    };
    Line::from(vec![
        mark,
        Span::styled(
            format!(" {}", label.into()),
            if focused {
                color.highlight()
            } else {
                Style::default()
            },
        ),
    ])
}

#[cfg(unix)]
mod letter_editor;
#[cfg(unix)]
mod reader;
#[cfg(unix)]
mod workspace;

fn shortcut(key: crossterm::event::KeyEvent, count: usize, _editing: bool) -> Option<usize> {
    let KeyCode::F(n) = key.code else { return None };
    let index = usize::from(n.checked_sub(1)?);
    (index < count).then_some(index)
}
fn action_height(_width: u16, count: usize) -> u16 {
    u16::from(count > 0)
}
fn action_cells(area: ratatui::layout::Rect, count: usize) -> Vec<ratatui::layout::Rect> {
    let width = area.width.min(12 * count as u16);
    (0..count)
        .map(|i| {
            let x = usize::from(width) * i / count;
            let end = usize::from(width) * (i + 1) / count;
            ratatui::layout::Rect::new(
                area.x + x as u16,
                area.y,
                (end - x) as u16,
                area.height.min(1),
            )
        })
        .collect()
}

/// Keep the shortcut number of every button when only a few fit.
fn action_window(
    area: ratatui::layout::Rect,
    focused: Option<usize>,
    first: &mut usize,
    buttons: &mut [ratatui::layout::Rect],
) {
    let Some(last) = buttons.len().checked_sub(1) else {
        return;
    };
    let visible = usize::from(area.width / 12).clamp(1, buttons.len());
    let current = focused.unwrap_or_default().min(last);
    *first = (*first)
        .min(current)
        .min(buttons.len() - visible)
        .max((current + 1).saturating_sub(visible));
    buttons.fill(ratatui::layout::Rect::default());
    buttons[*first..*first + visible].copy_from_slice(&action_cells(area, visible));
}

#[cfg(unix)]
mod settings_tabs;

fn scroll_gutter(
    frame: &mut Frame<'_>,
    area: ratatui::layout::Rect,
    offset: usize,
    maximum: usize,
    color: preferences::ThemeColor,
    focused: bool,
) {
    if maximum == 0 || area.is_empty() {
        return;
    }
    let height = usize::from(area.height);
    let thumb = (height * height / (height + maximum)).max(1);
    let top = offset.min(maximum) * (height - thumb) / maximum;

    for row in 0..height {
        let active = (top..top + thumb).contains(&row);
        frame.buffer_mut()[(area.right() - 1, area.y + row as u16)]
            .set_symbol(if active { "┃" } else { "│" })
            .set_fg(if focused {
                color.rgb()
            } else {
                ratatui::style::Color::White
            });
    }
}

#[cfg(all(test, unix))]
mod scroll_tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};
    #[test]
    fn a_shifted_toolbar_keeps_shortcut_ids_and_clears_hidden_cells() {
        use ratatui::layout::Rect;
        let bar = Rect::new(1, 9, 28, 1);
        let mut cells = [Rect::default(); 4];
        let mut first = 0;
        action_window(bar, None, &mut first, &mut cells);
        assert_eq!(cells[0], Rect::new(1, 9, 12, 1));
        action_window(bar, Some(3), &mut first, &mut cells);
        assert_eq!(first, 2);
        assert!(cells[0].is_empty());
        assert!(cells[1].is_empty());
        assert_eq!(cells[2], Rect::new(1, 9, 12, 1));
        assert_eq!(cells[3], Rect::new(13, 9, 12, 1));
        action_window(bar, Some(1), &mut first, &mut cells);
        assert_eq!(first, 1);
        action_window(bar, None, &mut first, &mut []);
        let mut single = [Rect::default()];
        action_window(bar, Some(1), &mut first, &mut single);
        assert_eq!(single[0], Rect::new(1, 9, 12, 1));
    }

    #[test]
    fn arrow_navigation_prefers_a_control_directly_below_the_current_one() {
        use ratatui::layout::Rect;
        assert_eq!(focus_step(KeyCode::Down, 0, 0, &[]), None);
        let controls = [
            (0, Rect::new(0, 0, 12, 1)),
            (1, Rect::new(13, 1, 12, 1)),
            (2, Rect::new(0, 2, 12, 1)),
        ];
        assert_eq!(
            focus_step(KeyCode::Down, 0, controls.len(), &controls),
            Some(2)
        );
    }

    #[test]
    fn thumb_reaches_both_ends_and_disappears_when_content_fits() {
        let mut terminal = Terminal::new(TestBackend::new(8, 5)).unwrap();
        let theme = preferences::ThemeColor([90, 120, 150]);
        for (offset, max, top, bottom) in [(0, 12, "┃", "│"), (12, 12, "│", "┃"), (0, 0, " ", " ")]
        {
            terminal
                .draw(|f| scroll_gutter(f, f.area(), offset, max, theme, true))
                .unwrap();
            let buffer = terminal.backend().buffer();
            assert_eq!(buffer[(7, 0)].symbol(), top);
            assert_eq!(buffer[(7, 4)].symbol(), bottom);
            if max > 0 {
                assert_eq!(buffer[(7, if offset == 0 { 0 } else { 4 })].fg, theme.rgb());
            }
        }
        terminal
            .draw(|f| scroll_gutter(f, f.area(), 0, 12, theme, false))
            .unwrap();
        assert_eq!(
            terminal.backend().buffer()[(7, 0)].fg,
            ratatui::style::Color::White
        );
    }
}
