//! Lay out the reader and reuse each visible checkbox's bounds for navigation.
use super::{Action, After, Reader, Target, TaskSession, Update};
use crate::tui::{self, letter_editor::names, preferences::ThemeColor};
use crossterm::event::{Event, KeyCode, KeyEventKind, MouseButton, MouseEventKind};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Position, Rect},
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Gauge, Paragraph, Wrap},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Focus {
    Subtasks,
    Check(Target),
    Body,
}

impl Default for Focus {
    fn default() -> Self {
        Self::Check(Target::Completion)
    }
}

#[derive(Default)]
pub(super) struct Cursor {
    focus: Focus,
    bounds: Vec<(Focus, Rect)>,
    scroll: u16,
    maximum: u16,
    height: u16,
    reveal: bool,
}

impl Cursor {
    fn scroll_by(&mut self, forward: bool, amount: u16) {
        self.focus = Focus::Body;
        self.scroll = if forward {
            self.scroll.saturating_add(amount).min(self.maximum)
        } else {
            self.scroll.saturating_sub(amount)
        };
    }

    fn step(&mut self, forward: bool) {
        if self.focus == Focus::Body && (forward || self.scroll > 0) {
            self.scroll_by(forward, 1);
            return;
        }
        let Some(index) = self.bounds.iter().position(|(f, _)| *f == self.focus) else {
            return;
        };
        let next = if forward {
            index + 1
        } else {
            index.saturating_sub(1)
        };
        if let Some((focus, _)) = self.bounds.get(next) {
            self.focus = *focus;
        }
    }
}

impl<T> Reader<T> {
    fn at_end(&self) -> bool {
        self.cursor.focus == Focus::Body && self.cursor.scroll == self.cursor.maximum
    }

    pub(in crate::tui) fn first(&mut self) {
        self.cursor.focus = Focus::Subtasks;
    }

    fn tab(&mut self, reverse: bool) {
        let order = std::iter::once(Focus::Subtasks)
            .chain(self.checks.keys().copied().map(Focus::Check))
            .chain(std::iter::once(Focus::Body))
            .collect::<Vec<_>>();
        let index = order
            .iter()
            .position(|&f| f == self.cursor.focus)
            .unwrap_or_default();
        let step = if reverse { order.len() - 1 } else { 1 };
        self.cursor.focus = order[(index + step) % order.len()];
        self.cursor.reveal = true;
    }

    pub(in crate::tui) fn handle(
        &mut self,
        event: Event,
        session: &mut impl TaskSession<Ticket = T>,
    ) -> Action {
        match event {
            Event::Key(k) if k.kind == KeyEventKind::Press => {
                if k.code == KeyCode::Esc {
                    return self.escape();
                }
                self.resume();
                match k.code {
                    KeyCode::Char(' ') => {
                        if let Focus::Check(target) = self.cursor.focus {
                            self.toggle(target);
                        }
                    }
                    KeyCode::Enter if !self.waiting() => match self.cursor.focus {
                        Focus::Check(target) => self.submit_check(target, session),
                        Focus::Subtasks => return Action::Pick,
                        Focus::Body => {}
                    },
                    KeyCode::PageUp | KeyCode::PageDown => {
                        self.cursor
                            .scroll_by(k.code == KeyCode::PageDown, self.cursor.height.max(1));
                    }
                    KeyCode::Down if self.at_end() => return Action::Footer,
                    KeyCode::Up | KeyCode::Down => self.cursor.step(k.code == KeyCode::Down),
                    KeyCode::Tab if self.cursor.focus == Focus::Body => return Action::Footer,
                    KeyCode::BackTab if self.cursor.focus == Focus::Subtasks => {
                        self.cursor.focus = Focus::Body;
                        return Action::Footer;
                    }
                    KeyCode::Tab | KeyCode::BackTab => self.tab(k.code == KeyCode::BackTab),
                    _ => {}
                }
            }
            Event::Mouse(m) => match m.kind {
                MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                    self.resume();
                    self.cursor
                        .scroll_by(m.kind == MouseEventKind::ScrollDown, 3);
                }
                MouseEventKind::Down(MouseButton::Left) => {
                    self.resume();
                    if let Some(&(focus, _)) = self
                        .cursor
                        .bounds
                        .iter()
                        .find(|(_, r)| r.contains(Position::new(m.column, m.row)))
                    {
                        self.cursor.focus = focus;
                        match focus {
                            Focus::Check(target) => self.toggle(target),
                            Focus::Subtasks if !self.waiting() => return Action::Pick,
                            _ => {}
                        }
                    }
                }
                _ => {}
            },
            Event::Resize(..) => self.cursor.reveal = true,
            _ => {}
        }
        Action::Stay
    }

    fn hint(&self, width: u16) -> &'static str {
        let options: &[&str] = match &self.update {
            Update::Waiting {
                after: After::Exit, ..
            } => &["esc · 取消退出", "esc · 取消"],
            Update::Waiting {
                after: After::Return,
                ..
            } => &["esc · 继续阅读", "esc · 取消"],
            _ => return self.control_hint(width),
        };
        fit(options, width)
    }

    fn control_hint(&self, width: u16) -> &'static str {
        let options: &[&str] = match self.cursor.focus {
            Focus::Body => &[
                "↑↓ · 滚动正文    PgUp/PgDn · 翻页",
                "↑↓ · 滚动正文",
                "↑↓ · 滚动",
            ],
            Focus::Subtasks if self.waiting() => &["PgUp/PgDn · 翻页"],
            Focus::Subtasks => &["enter · 设置子任务", "enter · 设置"],
            Focus::Check(_) if self.waiting() => {
                &["space · 暂选    PgUp/PgDn · 翻页", "space · 暂选"]
            }
            Focus::Check(target) => &[
                "space · 切换勾选    enter · 提交    PgUp/PgDn · 翻页",
                "space · 暂选    enter · 提交",
                if self.checks[&target].dirty() {
                    "enter · 提交"
                } else {
                    "space · 暂选"
                },
            ],
        };
        fit(options, width)
    }

    fn feedback(&self, width: u16) -> &str {
        let full = self.notice();
        if Span::raw(full).width() <= usize::from(width) {
            return full;
        }
        let short = match &self.update {
            Update::Waiting {
                after: After::Exit, ..
            } => "提交后退出",
            Update::Waiting {
                after: After::Return,
                ..
            } => "提交后返回",
            Update::Waiting { .. } => "提交中",
            Update::Unconfirmed(_) => "未确认",
            Update::Checking(..) if !self.staged() => "同步中",
            _ if self.staged() => "待提交",
            _ => "已同步",
        };
        fit(&[short], width)
    }

    pub(in crate::tui) fn draw(
        &mut self,
        f: &mut Frame<'_>,
        color: ThemeColor,
        active: bool,
        hint_width: u16,
        roster: &[(&str, &str)],
        titles: &[(&str, &str)],
    ) {
        let letter = &self.letter;
        let page = tui::page(&letter.title, color);
        let area = page.inner(f.area());
        f.render_widget(page, f.area());
        self.cursor.bounds.clear();
        if let Focus::Check(target) = self.cursor.focus
            && !self.checks.contains_key(&target)
        {
            self.cursor.focus = Focus::Body;
        }
        let focus = self.cursor.focus;
        let style = |id| {
            if active && focus == id {
                color.highlight()
            } else {
                Style::default()
            }
        };
        let address_rows = match area.height {
            0..=5 => 0,
            6..=7 => 1,
            _ => 3,
        };
        let [addresses, subtasks, progress, heading, viewport, mut footer] = Layout::vertical([
            Constraint::Length(address_rows),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .areas(area);
        let from = names(std::iter::once(&letter.author), roster);
        let to = names(std::iter::once(&letter.to), roster);
        let cc = names(letter.cc.iter(), roster);
        let address_text = if address_rows == 1 {
            format!("{from} → {to}    抄送  {cc}")
        } else {
            format!("发件人  {from}\n收件人  {to}\n抄送    {cc}")
        };
        f.render_widget(Paragraph::new(address_text), addresses);
        let deps = names(letter.dependencies.iter(), titles);
        f.render_widget(
            Line::from(vec![
                Span::styled("子任务  ", style(Focus::Subtasks)),
                Span::raw(deps),
            ]),
            subtasks,
        );
        self.cursor.bounds.push((Focus::Subtasks, subtasks));
        let [check, meter] =
            Layout::horizontal([Constraint::Length(10), Constraint::Min(0)]).areas(progress);
        let completion = Focus::Check(Target::Completion);
        f.render_widget(
            tui::checkbox(
                self.checks[&Target::Completion].shown,
                "完成",
                active && focus == completion,
                color,
            ),
            check,
        );
        self.cursor.bounds.push((completion, check));
        if !letter.dependencies.is_empty() || !letter.checklist.is_empty() {
            let [r, g, b] = color.0;
            let total = letter.progress_total.max(1);
            f.render_widget(
                Gauge::default()
                    .gauge_style(Style::default().fg(color.rgb()).bg(Color::Rgb(
                        r / 4,
                        g / 4,
                        b / 4,
                    )))
                    .ratio(letter.progress_done.min(total) as f64 / total as f64)
                    .label(format!(
                        "{}/{}",
                        letter.progress_done, letter.progress_total
                    )),
                meter,
            );
        }
        let label = Rect {
            width: heading.width.min(8),
            ..heading
        };
        f.render_widget(Line::styled("正文    ", style(Focus::Body)), label);
        f.render_widget(
            Line::styled(
                self.feedback(heading.width - label.width),
                Style::default().fg(color.rgb()),
            ),
            Rect {
                x: label.right(),
                width: heading.width - label.width,
                ..heading
            },
        );
        footer.width = footer.width.min(hint_width);
        f.render_widget(Line::raw(self.hint(footer.width)), footer);
        self.body(f, viewport, titles, color, active);
        self.cursor.bounds.push((Focus::Body, viewport));
        self.cursor.bounds.push((Focus::Body, label));
    }

    fn body(
        &mut self,
        f: &mut Frame<'_>,
        viewport: Rect,
        titles: &[(&str, &str)],
        color: ThemeColor,
        active: bool,
    ) {
        let body = Rect {
            width: viewport.width.saturating_sub(1),
            ..viewport
        };
        self.cursor.height = body.height;
        if body.is_empty() {
            return;
        }
        let letter = &self.letter;
        let mut lines = Vec::new();
        let mut rows = Vec::new();
        let mut items = letter.checklist.iter().peekable();
        for (line, raw) in letter.body.lines().enumerate() {
            if let Some(item) = items.next_if(|item| item.line == line) {
                let target = Target::Line(line);
                rows.push((Focus::Check(target), lines.len()));
                lines.push(tui::checkbox(
                    self.checks[&target].shown,
                    &item.label,
                    active && self.cursor.focus == Focus::Check(target),
                    color,
                ));
            } else {
                lines.push(Line::raw(raw));
            }
        }
        if let Some(assets) = &letter.attachment_names
            && !assets.is_empty()
        {
            lines.push(Line::styled(
                "─".repeat(usize::from(body.width)),
                Style::default().fg(color.rgb()),
            ));
            lines.push(Line::raw("附件"));
            lines.extend(assets.iter().map(|name| Line::raw(name.as_str())));
        }
        if !letter.references.is_empty() {
            lines.push(Line::default());
            lines.push(Line::raw("引用"));
            for id in &letter.references {
                lines.push(Line::raw(names(std::iter::once(id), titles)));
            }
        }
        let mut total = 0;
        let heights: Vec<_> = lines
            .iter()
            .map(|line| {
                let start = total;
                total += Paragraph::new(line.clone())
                    .wrap(Wrap { trim: false })
                    .line_count(body.width);
                (start, total)
            })
            .collect();
        let cursor = &mut self.cursor;
        if cursor.reveal
            && let Some((_, line)) = rows.iter().find(|(id, _)| *id == cursor.focus)
        {
            let (start, end) = heights[*line];
            let lower = end.saturating_sub(usize::from(body.height)).min(start);
            cursor.scroll = usize::from(cursor.scroll)
                .clamp(lower, start)
                .min(u16::MAX as usize) as u16;
        }
        cursor.reveal = false;
        cursor.maximum = total
            .saturating_sub(usize::from(body.height))
            .min(u16::MAX as usize) as u16;
        cursor.scroll = cursor.scroll.min(cursor.maximum);
        let scroll = usize::from(cursor.scroll);
        for (id, line) in rows {
            let (start, end) = heights[line];
            let top = start.max(scroll);
            let bottom = end.min(scroll + usize::from(body.height));
            if top < bottom {
                cursor.bounds.push((
                    id,
                    Rect::new(
                        body.x,
                        body.y + (top - scroll) as u16,
                        body.width,
                        (bottom - top) as u16,
                    ),
                ));
            }
        }
        f.render_widget(
            Paragraph::new(lines)
                .wrap(Wrap { trim: false })
                .scroll((cursor.scroll, 0)),
            body,
        );
        tui::scroll_gutter(
            f,
            viewport,
            scroll,
            usize::from(cursor.maximum),
            color,
            active && cursor.focus == Focus::Body,
        );
    }
}

fn fit(options: &[&'static str], width: u16) -> &'static str {
    options
        .iter()
        .copied()
        .find(|text| Span::raw(*text).width() <= usize::from(width))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::reader::tests::{Session, letter};
    use crossterm::event::{KeyModifiers, MouseEvent};
    use ratatui::{Terminal, backend::TestBackend, buffer::Buffer};

    type Page = Reader<usize>;

    fn draw(page: &mut Page, width: u16, height: u16, active: bool) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal
            .draw(|f| {
                page.draw(
                    f,
                    ThemeColor::default(),
                    active,
                    width.saturating_sub(6),
                    &[("a", "Alice"), ("b", "Bob"), ("c", "Chen")],
                    &[("ref", "Original")],
                )
            })
            .unwrap();
        terminal.backend().buffer().clone()
    }

    fn text(buf: &Buffer, y: u16) -> String {
        (0..buf.area.width)
            .map(|x| buf[(x, y)].symbol())
            .collect::<String>()
    }

    fn key(page: &mut Page, session: &mut Session, code: KeyCode) -> Action {
        page.handle(Event::Key(code.into()), session)
    }

    fn mouse(kind: MouseEventKind, column: u16, row: u16) -> Event {
        Event::Mouse(MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        })
    }

    fn click(x: u16, y: u16) -> Event {
        mouse(MouseEventKind::Down(MouseButton::Left), x, y)
    }

    #[test]
    fn waiting_keeps_body_positions_and_preserves_staging_on_the_same_line() {
        let mut s = Session::default();
        let mut r = Page::open(letter("- [ ] Budget\n- [x] Review\nMore"));
        let before = draw(&mut r, 70, 20, true);
        for (y, part) in [
            (0, "Review"),
            (2, "Alice"),
            (3, "Bob"),
            (4, "Chen"),
            (8, "Budget"),
            (9, "Review"),
            (13, "graph.png"),
            (16, "Original"),
        ] {
            assert!(text(&before, y).contains(part), "{part}");
        }
        let theme = ThemeColor::default().rgb();
        assert_eq!(before[(1, 6)].bg, theme);
        assert_eq!(before[(0, 9)].fg, theme);
        key(&mut r, &mut s, KeyCode::Down);
        key(&mut r, &mut s, KeyCode::Char(' '));
        key(&mut r, &mut s, KeyCode::Enter);
        key(&mut r, &mut s, KeyCode::Enter);
        assert_eq!(s.sent.len(), 1);
        let waiting = draw(&mut r, 70, 20, true);
        assert!(text(&waiting, 7).contains("提"));
        assert!(text(&waiting, 8).contains("Budget"));
        assert!(!text(&waiting, 19).contains("enter"));
        assert_eq!(waiting[(0, 8)].symbol(), "■");
        assert_eq!(waiting[(1, 8)].bg, theme);
        let suspended = draw(&mut r, 70, 20, false);
        assert_eq!(suspended[(1, 8)].bg, Color::Reset);
        assert_eq!(r.handle(click(2, 8), &mut s), Action::Stay);
        key(&mut r, &mut s, KeyCode::Esc);
        r.handle(Event::FocusGained, &mut s);
        assert!(r.notice().contains("返回"));
        key(&mut r, &mut s, KeyCode::Up);
        s.reply = Some(Ok(crate::session::protocol::Reply::Committed));
        assert_eq!(r.poll(&mut s), Action::Stay);
        let received = draw(&mut r, 70, 20, true);
        assert_eq!(received[(0, 8)].symbol(), "□");
        assert!(text(&received, 7).contains("另"));
    }

    #[test]
    fn wrapped_lines_use_visible_geometry_and_the_gutter_does_not_toggle() {
        let mut s = Session::default();
        let mut r = Page::open(letter(
            "- [ ] Check the error estimates and update the chart label\nEnd",
        ));
        let first = draw(&mut r, 24, 12, true);
        assert_eq!(first[(0, 8)].symbol(), "□");
        assert!(text(&first, 9).contains("estimates"));
        r.handle(click(2, 9), &mut s);
        assert!(r.checks[&Target::Line(0)].shown);
        r.handle(click(23, 9), &mut s);
        assert_eq!(r.cursor.focus, Focus::Body);
        assert!(r.checks[&Target::Line(0)].shown);
        r.handle(click(2, 7), &mut s);
        assert_eq!(key(&mut r, &mut s, KeyCode::Enter), Action::Stay);
        key(&mut r, &mut s, KeyCode::Char(' '));
        assert!(s.sent.is_empty());
        assert_eq!(r.handle(click(2, 5), &mut s), Action::Pick);
        assert_eq!(key(&mut r, &mut s, KeyCode::Enter), Action::Pick);
        key(&mut r, &mut s, KeyCode::Up);
        assert_eq!(r.cursor.focus, Focus::Subtasks);
        key(&mut r, &mut s, KeyCode::Tab);
        assert_eq!(r.cursor.focus, Focus::default());
        r.handle(click(1, 6), &mut s);
        key(&mut r, &mut s, KeyCode::Enter);
        assert_eq!(r.handle(click(2, 5), &mut s), Action::Stay);
        assert!(!text(&draw(&mut r, 24, 12, true), 11).contains("enter"));
        assert_eq!(s.sent.len(), 1);
    }

    #[test]
    fn tab_reveals_a_distant_item_and_paging_uses_the_viewport() {
        let mut s = Session::default();
        let mut r = Page::open(letter(&format!("{}- [ ] Distant", "text\n".repeat(14))));
        assert!(!r.at_end());
        draw(&mut r, 30, 13, true);
        key(&mut r, &mut s, KeyCode::Tab);
        let buf = draw(&mut r, 30, 13, true);
        assert!(text(&buf, 11).contains("Distant"));
        assert_eq!(r.cursor.scroll, 11);
        r.handle(Event::Resize(28, 11), &mut s);
        draw(&mut r, 28, 11, true);
        assert_eq!(r.cursor.scroll, 13);
        key(&mut r, &mut s, KeyCode::PageDown);
        assert_eq!(r.cursor.scroll, 15);
        key(&mut r, &mut s, KeyCode::PageUp);
        assert_eq!(r.cursor.scroll, 13);
        key(&mut r, &mut s, KeyCode::Up);
        assert_eq!(r.cursor.scroll, 12);
        r.handle(mouse(MouseEventKind::ScrollUp, 0, 8), &mut s);
        assert_eq!(r.cursor.scroll, 9);
        for _ in 0..5 {
            r.handle(mouse(MouseEventKind::ScrollDown, 0, 8), &mut s);
        }
        assert!(r.at_end());
        key(&mut r, &mut s, KeyCode::Down);
        assert!(r.at_end());
        key(&mut r, &mut s, KeyCode::BackTab);
        draw(&mut r, 25, 12, true);
        assert_eq!(r.cursor.focus, Focus::Check(Target::Line(14)));
        r.refresh(
            letter("No tasks"),
            &crate::application::letters::TaskChange::Completion(false),
        );
        let refreshed = draw(&mut r, 25, 12, true);
        assert_eq!(r.cursor.focus, Focus::Body);
        assert!(r.at_end());
        assert!(text(&refreshed, 10).contains("Original"));
    }

    #[test]
    fn tab_reaches_the_queue_before_the_final_page_and_preserves_the_offset() {
        let mut s = Session::default();
        let mut r = Page::open(letter(&"Body\n".repeat(30)));
        r.letter.dependencies = vec!["ref".into()];
        r.letter.attachment_names = Some(Vec::new());
        let one = draw(&mut r, 40, 14, true);
        assert!(text(&one, 5).contains("Original"));
        key(&mut r, &mut s, KeyCode::PageDown);
        let before = r.cursor.scroll;
        assert!(!r.at_end());
        assert_eq!(key(&mut r, &mut s, KeyCode::Tab), Action::Footer);
        draw(&mut r, 40, 14, false);
        assert_eq!(r.cursor.scroll, before);
        r.first();
        assert!(r.hint(40).contains("子任务"));
        assert_eq!(key(&mut r, &mut s, KeyCode::BackTab), Action::Footer);
        assert_eq!(r.cursor.focus, Focus::Body);
        assert_eq!(r.cursor.scroll, before);
        key(&mut r, &mut s, KeyCode::PageUp);
        key(&mut r, &mut s, KeyCode::Up);
        assert_eq!(r.cursor.focus, Focus::default());
        let release = crossterm::event::KeyEvent::new_with_kind(
            KeyCode::Char(' '),
            KeyModifiers::NONE,
            KeyEventKind::Release,
        );
        r.handle(Event::Key(release), &mut s);
        assert!(!r.staged());
    }

    #[test]
    fn narrow_feedback_distinguishes_pending_local_staged_and_verified_states() {
        use crate::session::protocol::Reply;
        let mut r = Page::open(letter("Body"));
        let mut s = Session::default();
        key(&mut r, &mut s, KeyCode::Char(' '));
        assert_eq!(r.feedback(8), "待提交");
        key(&mut r, &mut s, KeyCode::Enter);
        assert_eq!(r.feedback(8), "提交中");
        key(&mut r, &mut s, KeyCode::Esc);
        assert_eq!(r.feedback(12), "提交后返回");
        assert_eq!(r.hint(22), "esc · 继续阅读");
        r.interrupt();
        assert_eq!(r.feedback(12), "提交后退出");
        assert_eq!(r.hint(22), "esc · 取消退出");
        key(&mut r, &mut s, KeyCode::Esc);
        s.reply = Some(Ok(Reply::Committed));
        r.poll(&mut s);
        assert_eq!(r.feedback(8), "同步中");
        let mut newer = letter("Body");
        newer.completed = true;
        s.refreshed = Some(Ok(newer));
        r.poll(&mut s);
        assert_eq!(r.feedback(6), "已同步");
        key(&mut r, &mut s, KeyCode::Char(' '));
        key(&mut r, &mut s, KeyCode::Enter);
        s.reply = Some(Err(std::io::ErrorKind::BrokenPipe.into()));
        r.poll(&mut s);
        assert_eq!(r.feedback(8), "未确认");
    }

    #[test]
    fn compact_sizes_keep_the_header_and_fit_entire_hints() {
        let mut s = Session::default();
        let mut r = Page::open(letter("Body"));
        r.letter.attachment_names = None;
        r.letter.references.clear();
        key(&mut r, &mut s, KeyCode::Down);
        for (width, height) in [(0, 0), (3, 1), (11, 4), (1, 8), (10, 7), (32, 8), (20, 12)] {
            let buffer = draw(&mut r, width, height, true);
            if height == 8 && width > 10 {
                assert!(text(&buffer, 2).contains("Alice → Bob"));
                assert!(text(&buffer, 6).contains("Body"));
            }
        }
        assert_eq!(r.hint(7), "");
        assert_eq!(r.hint(14), "space · 暂选");
        key(&mut r, &mut s, KeyCode::Char(' '));
        assert_eq!(r.hint(14), "enter · 提交");
        r.handle(mouse(MouseEventKind::Moved, 0, 0), &mut s);
        r.handle(click(99, 100), &mut s);
        key(&mut r, &mut s, KeyCode::Char('q'));
        assert_eq!(key(&mut r, &mut s, KeyCode::Esc), Action::Leave);
    }
}
