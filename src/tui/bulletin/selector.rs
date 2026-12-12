//! Immediate bulletin filters, with a preview of the visible result count.
use super::{BoardRows, Choice, Filter, ThemeColor};
use crate::tui;
use crossterm::event::{Event, KeyCode, KeyEventKind, MouseButton, MouseEventKind};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Position, Rect},
    style::{Modifier, Style},
    text::Span,
    widgets::{Paragraph, Wrap},
};
use std::ops::ControlFlow;

const CHOICES: [(Choice, &str); 4] = [
    (Choice::All, "全部信件"),
    (Choice::To, "发给我的"),
    (Choice::Cc, "抄送我的"),
    (Choice::Unread, "只看未读"),
];

pub(in crate::tui) struct Selector<'a> {
    filter: &'a mut Filter,
    board: &'a BoardRows<'a>,
    query: &'a str,
    focus: usize,
    rows: Vec<(usize, Rect)>,
}

impl<'a> Selector<'a> {
    pub(in crate::tui) fn new(
        filter: &'a mut Filter,
        board: &'a BoardRows<'a>,
        query: &'a str,
    ) -> Self {
        Self {
            filter,
            board,
            query,
            focus: 0,
            rows: Vec::with_capacity(CHOICES.len()),
        }
    }

    pub(in crate::tui) fn last_choice(&self) -> bool {
        self.focus + 1 == CHOICES.len()
    }

    pub(in crate::tui) fn draw(
        &mut self,
        frame: &mut Frame<'_>,
        color: ThemeColor,
        active: bool,
        available: u16,
    ) {
        let count = self.board.count(*self.filter, self.query);
        let title = if self.query.is_empty() {
            format!("筛选    {count} 封")
        } else {
            format!("筛选    {count} 封匹配搜索")
        };
        let page = tui::page(&title, color);
        let inner = page.inner(frame.area());
        frame.render_widget(page, frame.area());
        let [list, hint] =
            Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(inner);
        let first = (self.focus + 1).saturating_sub(usize::from(list.height));
        self.rows.clear();
        for (i, &(choice, name)) in CHOICES
            .iter()
            .enumerate()
            .skip(first)
            .take(usize::from(list.height))
        {
            let row = Rect::new(list.x, list.y + (i - first) as u16, list.width, 1);
            let line = tui::checkbox(
                self.filter.checked(choice),
                name,
                active && i == self.focus,
                color,
            );
            frame.render_widget(line, row);
            self.rows.push((i, row));
        }
        if list.height > 5 {
            frame.render_widget(
                Paragraph::new("收件与抄送可多选. 只看未读会进一步缩小范围. ")
                    .wrap(Wrap { trim: false })
                    .style(Style::default().add_modifier(Modifier::DIM)),
                Rect {
                    y: list.y + 5,
                    height: list.height - 5,
                    ..list
                },
            );
        }
        let hints = [
            "space · 切换筛选    enter · 完成选择",
            "space · 切换  enter · 完成",
            "space · 切换",
        ];
        if let Some(text) = hints
            .into_iter()
            .find(|s| Span::raw(*s).width() <= usize::from(available))
        {
            frame.render_widget(Paragraph::new(text), hint);
        }
    }

    pub(in crate::tui) fn handle(&mut self, event: Event) -> ControlFlow<()> {
        match event {
            Event::Key(k) if k.kind == KeyEventKind::Press => match k.code {
                KeyCode::Esc | KeyCode::Enter => return ControlFlow::Break(()),
                KeyCode::Char(' ') => self.filter.toggle(CHOICES[self.focus].0),
                KeyCode::Up => self.focus = self.focus.saturating_sub(1),
                KeyCode::Down => self.focus = (self.focus + 1).min(CHOICES.len() - 1),
                KeyCode::Tab => self.focus = (self.focus + 1) % CHOICES.len(),
                KeyCode::BackTab => self.focus = (self.focus + CHOICES.len() - 1) % CHOICES.len(),
                _ => {}
            },
            Event::Mouse(m) if m.kind == MouseEventKind::Down(MouseButton::Left) => {
                let point = Position::new(m.column, m.row);
                if let Some(&(i, _)) = self.rows.iter().find(|(_, r)| r.contains(point)) {
                    self.focus = i;
                    self.filter.toggle(CHOICES[i].0);
                }
            }
            _ => {}
        }
        ControlFlow::Continue(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::LetterView;
    use crossterm::event::{KeyEvent, KeyModifiers, MouseEvent};
    use ratatui::{Terminal, backend::TestBackend, style::Color};

    fn mouse(row: u16, kind: MouseEventKind) -> Event {
        Event::Mouse(MouseEvent {
            kind,
            column: 2,
            row,
            modifiers: KeyModifiers::NONE,
        })
    }

    fn click(row: u16) -> Event {
        mouse(row, MouseEventKind::Down(MouseButton::Left))
    }

    #[test]
    fn preview_counts_the_search_and_toggles_only_visible_choices() {
        let rows = BoardRows::new(
            &[],
            &[
                LetterView {
                    id: "a",
                    title: "Plots",
                    body: "",
                },
                LetterView {
                    id: "b",
                    title: "Figures",
                    body: "",
                },
            ],
        );
        let mut filter = Filter::default();
        let mut selector = Selector::new(&mut filter, &rows, "plot");
        let theme = ThemeColor::default();
        let mut term = Terminal::new(TestBackend::new(48, 10)).unwrap();
        term.draw(|f| selector.draw(f, theme, true, 40)).unwrap();
        let buffer = term.backend().buffer();
        assert_eq!(buffer[(8, 0)].symbol(), "1");
        assert_eq!(buffer[(0, 2)].symbol(), "■");
        assert_eq!(buffer[(0, 2)].fg, theme.rgb());
        assert_eq!(buffer[(0, 3)].symbol(), "□");
        assert_eq!(buffer[(2, 2)].bg, theme.rgb());
        assert_eq!(buffer[(0, 9)].symbol(), "s");
        for event in [
            click(1),
            click(7),
            Event::Resize(10, 5),
            Event::Key(KeyCode::Up.into()),
        ] {
            assert!(selector.handle(event).is_continue());
        }
        assert!(selector.filter.checked(Choice::All));
        assert!(selector.handle(click(5)).is_continue());
        assert!(selector.last_choice());
        assert!(selector.filter.checked(Choice::Unread));
        let mut tiny = Terminal::new(TestBackend::new(24, 5)).unwrap();
        tiny.draw(|f| selector.draw(f, theme, false, 10)).unwrap();
        let buffer = tiny.backend().buffer();
        assert_eq!(buffer[(8, 0)].symbol(), "0");
        assert_eq!(buffer[(0, 2)].symbol(), "□");
        assert_eq!(buffer[(2, 3)].symbol(), "只");
        assert_eq!(buffer[(2, 3)].bg, Color::Reset);
        assert_eq!(buffer[(0, 4)].symbol(), " ");
        assert!(selector.handle(click(2)).is_continue());
        assert!(selector.filter.checked(Choice::Cc));
        assert!(!selector.last_choice());
        assert!(selector.handle(Event::Key(KeyCode::Esc.into())).is_break());
        assert!(filter.checked(Choice::Unread));
        assert!(filter.checked(Choice::Cc));
    }

    #[test]
    fn keyboard_edges_wrap_only_with_tab_and_ignore_releases() {
        let rows = BoardRows::new(&[], &[]);
        let mut filter = Filter::default();
        let mut selector = Selector::new(&mut filter, &rows, "");
        let mut term = Terminal::new(TestBackend::new(24, 6)).unwrap();
        term.draw(|f| selector.draw(f, ThemeColor::default(), true, 14))
            .unwrap();
        for code in [KeyCode::Left, KeyCode::Up, KeyCode::BackTab, KeyCode::Down] {
            assert!(selector.handle(Event::Key(code.into())).is_continue());
        }
        assert!(selector.last_choice());
        let mut release = KeyEvent::from(KeyCode::Char(' '));
        release.kind = KeyEventKind::Release;
        assert!(selector.handle(Event::Key(release)).is_continue());
        assert!(selector.filter.checked(Choice::All));
        for code in [KeyCode::Tab, KeyCode::Down, KeyCode::Char(' ')] {
            assert!(selector.handle(Event::Key(code.into())).is_continue());
        }
        assert!(selector.filter.checked(Choice::To));
        let movement = mouse(2, MouseEventKind::Moved);
        assert!(selector.handle(movement).is_continue());
        assert!(
            selector
                .handle(Event::Key(KeyCode::Enter.into()))
                .is_break()
        );
        assert!(filter.checked(Choice::To));
    }
}
