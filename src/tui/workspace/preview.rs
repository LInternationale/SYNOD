//! A scrollable review of the exact plan supplied by the session.
use crate::{
    adapters::git::workspace_sync::Preview,
    tui::{self, preferences::ThemeColor},
};
use crossterm::event::{Event, KeyCode, KeyEventKind, MouseButton, MouseEventKind};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Position, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};
use std::{collections::BTreeSet, ops::ControlFlow};

pub(in crate::tui) struct Approved(Preview);

impl Approved {
    pub(super) fn into_preview(self) -> Preview {
        self.0
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Choice {
    Cancel,
    Apply,
}

pub(in crate::tui) struct Changes {
    plan: Preview,
    choice: Choice,
    actions: [Rect; 2],
    offset: usize,
    maximum: usize,
    page: usize,
}

impl Changes {
    pub(super) fn new(plan: Preview) -> Self {
        Self {
            plan,
            choice: Choice::Cancel,
            actions: [Rect::default(); 2],
            offset: 0,
            maximum: 0,
            page: 1,
        }
    }

    fn blocked(&self) -> bool {
        !self.plan.conflicts.is_empty()
    }

    pub(in crate::tui) fn at_end(&self) -> bool {
        self.offset == self.maximum && (self.blocked() || self.choice == Choice::Apply)
    }

    pub(in crate::tui) fn draw(
        &mut self,
        f: &mut Frame<'_>,
        color: ThemeColor,
        space: &str,
        active: bool,
        hint_width: u16,
    ) {
        let title = format!("获取更新 · {}", space.replace(char::is_control, " "));
        let outer = tui::page(&title, color);
        let inner = outer.inner(f.area());
        f.render_widget(outer, f.area());
        let blocked = self.blocked();
        let [summary, list, bar, mut footer] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(u16::from(!blocked)),
            Constraint::Length(1),
        ])
        .areas(inner);
        let count = self.plan.paths.len();
        let note = if blocked {
            format!("! {} 处冲突 · 请先处理本地修改", self.plan.conflicts.len())
        } else {
            format!("{count} 个文件有变化 · 应用后将更新本机目录")
        };
        let accent = Style::default().fg(color.rgb());
        f.render_widget(Line::styled(note, accent), summary);
        let content = Rect {
            width: list.width.saturating_sub(1),
            ..list
        };
        let conflicts: BTreeSet<_> = self.plan.conflicts.iter().collect();
        let width = usize::from(content.width);
        let mut lines = Vec::new();
        for name in &self.plan.paths {
            let conflict = conflicts.contains(name);
            let style = if conflict {
                accent.add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            let path = name.replace(char::is_control, " ");
            let mut line = if conflict {
                "! ".to_owned()
            } else {
                "  ".to_owned()
            };
            let mut used = 2;
            for glyph in Span::raw(path.as_str()).styled_graphemes(style) {
                let columns = Span::raw(glyph.symbol).width();
                if used > 2 && used + columns > width {
                    lines.push(Line::styled(line, style));
                    line = "  ".to_owned();
                    used = 2;
                }
                used += columns;
                line.push_str(glyph.symbol);
            }
            lines.push(Line::styled(line, style));
        }
        self.page = usize::from(content.height).max(1);
        self.maximum = lines.len().saturating_sub(self.page);
        self.offset = self.offset.min(self.maximum);
        let visible = lines
            .into_iter()
            .skip(self.offset)
            .take(self.page)
            .collect::<Vec<_>>();
        f.render_widget(Paragraph::new(visible), content);
        tui::scroll_gutter(f, list, self.offset, self.maximum, color, active);
        if !blocked {
            self.actions = Layout::horizontal([Constraint::Ratio(1, 2); 2]).areas(bar);
            for ((label, choice), rect) in
                [("F1 取消", Choice::Cancel), ("F2 应用更新", Choice::Apply)]
                    .into_iter()
                    .zip(self.actions)
            {
                let style = if active && self.choice == choice {
                    color.highlight()
                } else {
                    Style::default()
                };
                f.render_widget(Paragraph::new(label).centered().style(style), rect);
            }
        }
        let hints: &[&str] = if blocked {
            &[
                "↑↓ · 滚动    PgUp/PgDn · 翻页    esc · 返回",
                "↑↓ · 滚动    esc · 返回",
                "esc · 返回",
            ]
        } else {
            &[
                "↑↓ · 滚动    PgUp/PgDn · 翻页    ←→ · 选择    enter · 确定",
                "↑↓ · 滚动    enter · 确定",
                "↑↓ · 滚动",
            ]
        };
        footer.width = footer.width.min(hint_width);
        let hint = hints
            .iter()
            .find(|hint| Span::raw(**hint).width() <= usize::from(footer.width));
        if let Some(hint) = hint {
            f.render_widget(Line::raw(*hint), footer);
        }
    }

    fn scroll(&mut self, forward: bool, step: usize) {
        self.offset = if forward {
            self.offset.saturating_add(step).min(self.maximum)
        } else {
            self.offset.saturating_sub(step)
        };
    }

    pub(in crate::tui) fn handle(mut self, event: Event) -> ControlFlow<Option<Approved>, Self> {
        let blocked = self.blocked();
        let decision = match event {
            Event::Key(k) if k.kind == KeyEventKind::Press => match k.code {
                KeyCode::Esc | KeyCode::F(1) => Some(Choice::Cancel),
                KeyCode::Enter if !blocked => Some(self.choice),
                KeyCode::F(2) if !blocked => Some(Choice::Apply),
                key => {
                    match key {
                        KeyCode::Left => self.choice = Choice::Cancel,
                        KeyCode::Right if !blocked => self.choice = Choice::Apply,
                        KeyCode::Tab | KeyCode::BackTab if !blocked => {
                            self.choice = match self.choice {
                                Choice::Apply => Choice::Cancel,
                                Choice::Cancel => Choice::Apply,
                            }
                        }
                        KeyCode::Up | KeyCode::Down => self.scroll(key == KeyCode::Down, 1),
                        KeyCode::PageUp | KeyCode::PageDown => {
                            self.scroll(key == KeyCode::PageDown, self.page)
                        }
                        KeyCode::Home => self.offset = 0,
                        KeyCode::End => self.offset = self.maximum,
                        _ => {}
                    }
                    None
                }
            },
            Event::Mouse(m) if m.kind == MouseEventKind::Down(MouseButton::Left) && !blocked => {
                self.actions
                    .iter()
                    .position(|r| r.contains(Position::new(m.column, m.row)))
                    .map(|i| {
                        if i == 0 {
                            Choice::Cancel
                        } else {
                            Choice::Apply
                        }
                    })
            }
            Event::Mouse(m)
                if matches!(
                    m.kind,
                    MouseEventKind::ScrollUp | MouseEventKind::ScrollDown
                ) =>
            {
                self.scroll(m.kind == MouseEventKind::ScrollDown, 3);
                None
            }
            _ => None,
        };
        match decision {
            Some(Choice::Cancel) => ControlFlow::Break(None),
            Some(Choice::Apply) => ControlFlow::Break(Some(Approved(self.plan))),
            None => ControlFlow::Continue(self),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::git::workspace_sync::Mode;
    use crossterm::event::{KeyModifiers, MouseEvent};
    use ratatui::{Terminal, backend::TestBackend, buffer::Buffer};

    fn changes() -> Changes {
        Changes::new(Preview {
            revision: "verified".into(),
            paths: (0..20).map(|i| format!("entry-{i:02}")).collect(),
            conflicts: Vec::new(),
            dirty: false,
            mode: Mode::Manual,
        })
    }

    fn draw(changes: &mut Changes, width: u16, height: u16, active: bool) -> Buffer {
        let mut t = Terminal::new(TestBackend::new(width, height)).unwrap();
        t.draw(|f| {
            changes.draw(
                f,
                ThemeColor::default(),
                "code",
                active,
                width.saturating_sub(4),
            )
        })
        .unwrap();
        t.backend().buffer().clone()
    }

    fn line(buffer: &Buffer, row: u16) -> String {
        (0..buffer.area.width)
            .map(|x| buffer[(x, row)].symbol())
            .collect::<String>()
    }

    fn mouse(kind: MouseEventKind, column: u16, row: u16) -> Event {
        Event::Mouse(MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        })
    }

    fn press(changes: Changes, key: KeyCode) -> Changes {
        changes
            .handle(Event::Key(key.into()))
            .continue_value()
            .expect("still reviewing")
    }

    #[test]
    fn all_paths_are_reachable_by_page_line_and_wheel_without_selecting_apply() {
        let mut changes = changes();
        let first = draw(&mut changes, 34, 10, true);
        assert!(line(&first, 0).contains("code"));
        assert!(line(&first, 3).contains("entry-00"));
        assert_eq!(first[(33, 3)].symbol(), "┃");
        assert_eq!(changes.page, 5);
        assert!(!changes.at_end());
        for (key, offset) in [
            (KeyCode::PageDown, 5),
            (KeyCode::Down, 6),
            (KeyCode::Up, 5),
            (KeyCode::PageUp, 0),
            (KeyCode::End, 15),
            (KeyCode::Down, 15),
        ] {
            changes = press(changes, key);
            assert_eq!(changes.offset, offset);
        }
        let last = draw(&mut changes, 34, 10, true);
        assert!(line(&last, 7).contains("entry-19"));
        for (kind, offset) in [
            (MouseEventKind::ScrollUp, 12),
            (MouseEventKind::ScrollDown, 15),
        ] {
            changes = changes.handle(mouse(kind, 3, 4)).continue_value().unwrap();
            assert_eq!(changes.offset, offset);
        }
        changes = press(changes, KeyCode::Home);
        assert_eq!(changes.offset, 0);
        assert!(matches!(
            changes.handle(Event::Key(KeyCode::Enter.into())),
            ControlFlow::Break(None)
        ));
    }

    #[test]
    fn click_and_keyboard_choices_match_and_resize_clears_stale_hits() {
        let click = |x, y| mouse(MouseEventKind::Down(MouseButton::Left), x, y);
        let mut view = changes();
        let first = draw(&mut view, 35, 12, true);
        let release = crossterm::event::KeyEvent::new_with_kind(
            KeyCode::F(2),
            KeyModifiers::NONE,
            KeyEventKind::Release,
        );
        view = view
            .handle(Event::Key(release))
            .continue_value()
            .expect("release preserves review");
        assert!(line(&first, 10).contains("F1"));
        assert!(line(&first, 10).contains("F2"));
        assert_eq!(first[(0, 10)].bg, ThemeColor::default().rgb());
        view = press(view, KeyCode::Tab);
        view = press(view, KeyCode::BackTab);
        view = press(view, KeyCode::Right);
        view = press(view, KeyCode::Left);
        view = press(view, KeyCode::Right);
        view = press(view, KeyCode::End);
        assert!(view.at_end());
        let inactive = draw(&mut view, 32, 9, false);
        assert_ne!(inactive[(30, 7)].bg, ThemeColor::default().rgb());
        view = view.handle(click(34, 10)).continue_value().unwrap();
        let original = view.plan.clone();
        let approved = view
            .handle(click(24, 7))
            .break_value()
            .flatten()
            .expect("right action");
        assert_eq!(approved.into_preview(), original);
        let mut cancel = changes();
        draw(&mut cancel, 32, 9, true);
        assert!(matches!(
            cancel.handle(click(2, 7)),
            ControlFlow::Break(None)
        ));
        let approved = press(changes(), KeyCode::Right).handle(Event::Key(KeyCode::Enter.into()));
        assert!(matches!(approved, ControlFlow::Break(Some(_))));
        assert!(matches!(
            changes().handle(Event::Key(KeyCode::F(1).into())),
            ControlFlow::Break(None)
        ));
    }

    #[test]
    fn conflicts_never_expose_an_apply_path_or_a_clickable_button() {
        let mut view = changes();
        view.plan.conflicts.push("entry-00".into());
        let buf = draw(&mut view, 44, 12, true);
        assert!(line(&buf, 3).starts_with("! entry-00"));
        assert_eq!(buf[(0, 3)].fg, ThemeColor::default().rgb());
        assert!(!line(&buf, 10).contains("F2"));
        for key in [
            KeyCode::Right,
            KeyCode::Tab,
            KeyCode::Enter,
            KeyCode::F(2),
            KeyCode::Char('x'),
            KeyCode::End,
        ] {
            view = press(view, key);
        }
        assert!(view.at_end());
        view = view
            .handle(mouse(MouseEventKind::Down(MouseButton::Left), 30, 10))
            .continue_value()
            .unwrap();
        assert!(matches!(
            view.handle(Event::Key(KeyCode::Esc.into())),
            ControlFlow::Break(None)
        ));
    }

    #[test]
    fn long_paths_wrap_at_graphemes_and_control_bytes_never_enter_the_buffer() {
        let mut view = changes();
        view.plan.paths = vec!["folder/图表/👩‍💻/table\nfinal.csv".into()];
        for (w, h) in [(0, 0), (1, 2), (3, 5), (18, 14)] {
            let buf = draw(&mut view, w, h, true);
            if w == 18 {
                let symbols = (3..12).map(|row| line(&buf, row)).collect::<String>();
                assert!(symbols.contains("folder/"));
                assert!(symbols.contains("👩‍💻"));
                assert!(symbols.contains(".csv"));
                assert!(!symbols.contains(char::is_control));
            }
        }
    }
}
