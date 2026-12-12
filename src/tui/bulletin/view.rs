//! Shared geometry for keyboard, pointer and the one-row bulletin renderer.
use super::{BUTTONS, BoardRows, Bulletin, Choice, Control, Focus, Kind, Results, Row, ThemeColor};
mod hits;
use super::search::Terms;
use crate::tui;
use hits::Field;
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};
use std::borrow::Cow;

pub(super) struct Layout {
    page: Rect,
    pub field: Rect,
    pub list: Rect,
    gutter: Rect,
    pub buttons: [Rect; BUTTONS.len()],
    pub hint: Rect,
}

impl Layout {
    pub(super) fn new(
        area: Rect,
        search: bool,
        count: usize,
        focused: Option<usize>,
        first_button: &mut usize,
    ) -> Self {
        let height = area.height.saturating_sub(2);
        let page = Rect { height, ..area };
        let content = tui::page("", ThemeColor::default()).inner(page);
        let field = Rect {
            height: content.height.min(u16::from(search)),
            ..content
        };
        let gutter = Rect {
            y: field.bottom(),
            height: content.height - field.height,
            ..content
        };
        let scrolling = count > usize::from(gutter.height);
        let list = Rect {
            width: gutter.width.saturating_sub(u16::from(scrolling)),
            ..gutter
        };
        let hint = Rect {
            y: area.bottom().saturating_sub(1),
            height: area.height.min(1),
            ..area
        };
        let bar = Rect {
            y: page.bottom(),
            height: u16::from(area.height >= 2),
            ..area
        };
        let visible = usize::from(bar.width / 12).clamp(1, BUTTONS.len());
        let current = focused.unwrap_or_default();
        *first_button = (*first_button)
            .min(current)
            .min(BUTTONS.len() - visible)
            .max((current + 1).saturating_sub(visible));
        let mut buttons = [Rect::default(); BUTTONS.len()];
        buttons[*first_button..*first_button + visible]
            .copy_from_slice(&tui::action_cells(bar, visible));
        Self {
            page,
            field,
            list,
            gutter,
            buttons,
            hint,
        }
    }
}

fn dim() -> Style {
    Style::default().add_modifier(Modifier::DIM)
}

fn width(text: &str) -> usize {
    Span::raw(text).width()
}

fn clipped(text: &str, limit: usize) -> Cow<'_, str> {
    if width(text) <= limit {
        return Cow::Borrowed(text);
    }
    if limit == 0 {
        return Cow::Borrowed("");
    }
    let span = Span::raw(text);
    let mut used = 0;
    let mut result = String::new();
    for glyph in span.styled_graphemes(Style::default()) {
        used += width(glyph.symbol);
        if used >= limit {
            break;
        }
        result.push_str(glyph.symbol);
    }
    result.push('…');
    Cow::Owned(result)
}

fn header(
    frame: &mut Frame<'_>,
    rows: &BoardRows<'_>,
    results: &Results<'_, '_>,
    color: ThemeColor,
) {
    let area = results.layout.page;
    frame.render_widget(tui::page("公告板", color), area);
    if area.height == 0 || area.width < 10 {
        return;
    }
    let available = usize::from(area.width) - 8;
    let count = results.items.len();
    let position = results
        .selected
        .map_or_else(|| "0 封".into(), |i| format!("{} / {count}", i + 1));
    let scope = rows.filter.label();
    let mut left = vec![Span::styled(
        clipped(scope, available),
        if rows.filter.checked(Choice::All) {
            dim()
        } else {
            Style::default().fg(color.rgb())
        },
    )];
    let unread = results.items.iter().filter(|row| row.unread()).count();
    let mut remaining = available.saturating_sub(width(scope) + 2);
    if width(&position) <= remaining {
        remaining -= width(&position);
        let badge = format!("   {unread} 未读");
        if unread > 0 && !rows.filter.checked(Choice::Unread) && width(&badge) <= remaining {
            remaining -= width(&badge);
            left.push(Span::styled(
                badge,
                Style::default()
                    .fg(color.rgb())
                    .add_modifier(Modifier::BOLD),
            ));
        }
        let mut right = Vec::new();
        if remaining >= 8 && !rows.actor.is_empty() {
            right.push(Span::styled(
                clipped(&rows.actor, (remaining - 3).min(20)),
                dim(),
            ));
            right.push(Span::raw("   "));
        }
        right.push(Span::styled(position, dim()));
        frame.render_widget(
            Line::from(right).right_aligned(),
            Rect { height: 1, ..area },
        );
    }
    frame.render_widget(
        Line::from(left),
        Rect::new(area.x + 8, area.y, area.width - 8, 1),
    );
}

fn metadata<'a>(row: &'a Row<'_>, columns: usize, sender: Field<'a>, style: Style) -> Line<'a> {
    let label = match &row.kind {
        Kind::Draft(_) => "草稿".into(),
        Kind::Failed(_) => "寄送失败".into(),
        Kind::Sending { .. } => "寄送中".into(),
        Kind::Published(m) if m.from.is_empty() => String::new(),
        Kind::Published(m) if columns >= 25 => {
            let note = if m.cc_me && !m.to_me {
                " · 抄送我"
            } else {
                ""
            };
            let from_width = (columns - 3) * 2 / 5;
            let mut from = sender.line(from_width, style);
            let to = clipped(&m.to, columns - from_width - 3 - width(note));
            let pad = " ".repeat(from_width - from.width());
            from.spans.insert(0, Span::raw(pad));
            from.push_span(Span::styled(format!(" → {to}{note}"), style));
            return from;
        }
        Kind::Published(_) if sender.matched() => {
            return sender.line(columns, style).right_aligned();
        }
        Kind::Published(m) if m.from_me => format!("发给 {}", m.to),
        Kind::Published(m) if m.cc_me && !m.to_me => format!("抄送自 {}", m.from),
        Kind::Published(m) => format!("来自 {}", m.from),
    };
    Line::styled(clipped(&label, columns).into_owned(), style).right_aligned()
}

fn render_row(
    frame: &mut Frame<'_>,
    area: Rect,
    row: &Row<'_>,
    selected: bool,
    color: ThemeColor,
    terms: &Terms,
) {
    let total = usize::from(area.width);
    let sender = Field::new(row.sender(), terms);
    let meta_width = match total {
        24..=37 if sender.matched() => total / 3,
        0..=37 => 0,
        38..=65 => (total / 3).min(20),
        _ => (total * 2 / 5).min(40),
    };
    let mark = match &row.kind {
        Kind::Draft(_) => "#",
        Kind::Failed(_) => "!",
        Kind::Sending { spinner, .. } => spinner,
        Kind::Published(m) if m.unread => "*",
        Kind::Published(_) => " ",
    };
    let accent = Style::default().fg(color.rgb());
    let emphasis = Style::default().add_modifier(Modifier::BOLD);
    let title_style = if selected {
        color.highlight().add_modifier(Modifier::BOLD)
    } else if row.unread() {
        emphasis
    } else {
        Style::default()
    };
    let meta_style = if selected || matches!(row.kind, Kind::Failed(_)) {
        accent
    } else {
        dim()
    };
    let meta = if meta_width > 0 {
        metadata(row, meta_width, sender, meta_style)
    } else {
        Line::default()
    };
    let subject_width = if meta.width() == 0 {
        total
    } else {
        total - meta_width - 2
    };
    let limit = subject_width.saturating_sub(2);
    let subject = if row.title.trim().is_empty() {
        Line::styled(clipped("无标题", limit), title_style)
    } else {
        Field::new(&row.title, terms).line(limit, title_style)
    };
    let mut line = vec![
        Span::styled(mark, if selected { title_style } else { accent }),
        Span::styled(" ", title_style),
    ];
    line.extend(subject.spans);
    if selected {
        line.push(Span::styled(" ", title_style));
    }
    frame.render_widget(Line::from(line), area);
    if meta.width() != 0 {
        let target = Rect {
            x: area.right() - meta_width as u16,
            width: meta_width as u16,
            ..area
        };
        frame.render_widget(meta, target);
    }
}

impl Bulletin {
    fn hint(&self, results: &Results<'_, '_>, rows: &BoardRows<'_>) -> &'static str {
        let options: &[&str] = match &self.focus {
            Focus::Search(_) if results.items.is_empty() => {
                &["输入 · 修改搜索    esc · 取消", "esc · 取消"]
            }
            Focus::Search(_) => &[
                "enter · 打开    ↓ · 选择结果    esc · 取消",
                "enter · 打开  esc · 取消",
                "esc · 取消",
            ],
            Focus::Browse(Control::List) => match results.current().map(|row| &row.kind) {
                None if !self.query.is_empty() => &[
                    "esc · 清除搜索    / · 修改搜索",
                    "esc · 清除搜索",
                    "esc · 清除",
                ],
                None if rows.filter.checked(Choice::All) => &["F1 · 写信    / · 搜索", "F1 · 写信"],
                None if rows.actor.is_empty() => &[
                    "F4 · 选择身份    F3 · 调整筛选",
                    "F4 · 选择身份",
                    "F4 · 偏好",
                ],
                None => &["F3 · 调整筛选    / · 搜索", "F3 · 调整筛选", "F3 · 筛选"],
                Some(Kind::Published(_)) if !self.query.is_empty() => &[
                    "enter · 查看信件    r · 快速回复    esc · 清除搜索",
                    "enter · 查看  r · 回复  esc · 清除",
                    "r · 回复  esc · 清除",
                    "esc · 清除",
                ],
                Some(_) if !self.query.is_empty() => &[
                    "enter · 打开    esc · 清除搜索",
                    "esc · 清除搜索",
                    "esc · 清除",
                ],
                Some(Kind::Draft(_)) => {
                    &["enter · 编辑草稿    / · 搜索", "enter · 编辑", "/ · 搜索"]
                }
                Some(Kind::Failed(_)) => {
                    &["enter · 修改并重试    / · 搜索", "enter · 修改", "/ · 搜索"]
                }
                Some(Kind::Sending { .. }) => &[
                    "enter · 查看寄送内容    / · 搜索",
                    "enter · 查看",
                    "/ · 搜索",
                ],
                Some(Kind::Published(_)) => &[
                    "enter · 查看信件    r · 快速回复    / · 搜索",
                    "enter · 查看  r · 回复  / · 搜索",
                    "r · 回复  / · 搜索",
                    "/ · 搜索",
                ],
            },
            _ if results.layout.page.width < 48 => {
                &["←→ · 切换操作    enter · 打开", "←→ · 切换", "tab · 切换"]
            }
            _ => &["enter · 打开    / · 搜索", "enter · 打开"],
        };
        let available = usize::from(results.layout.hint.width);
        options
            .iter()
            .copied()
            .find(|text| width(text) <= available)
            .unwrap_or("")
    }

    pub(super) fn draw_board(
        &self,
        frame: &mut Frame<'_>,
        rows: &BoardRows<'_>,
        results: &Results<'_, '_>,
        color: ThemeColor,
        active: bool,
    ) {
        let layout = &results.layout;
        header(frame, rows, results, color);
        match &self.focus {
            Focus::Search(edit) if active => edit.input.render(frame, layout.field, color),
            _ if !layout.field.is_empty() => {
                frame.render_widget(
                    Line::from(vec![
                        Span::styled("/ ", Style::default().fg(color.rgb())),
                        Span::styled(
                            clipped(
                                self.query(),
                                usize::from(layout.field.width.saturating_sub(2)),
                            ),
                            dim(),
                        ),
                    ]),
                    layout.field,
                );
            }
            _ => {}
        }
        let focus = active && matches!(self.focus, Focus::Browse(Control::List) | Focus::Search(_));
        if results.items.is_empty() {
            let (label, help) = if !self.query().trim().is_empty() {
                ("没有匹配的信件", "试试更短的标题或发件人姓名")
            } else if rows.filter.checked(Choice::All) {
                ("本机暂无信件", "按 F1 写信，或等待队伍同步")
            } else if rows.actor.is_empty() {
                ("尚未选择身份", "按 F4 在偏好中选择成员")
            } else {
                ("没有符合筛选条件的信件", "按 F3 调整筛选")
            };
            frame.render_widget(
                Paragraph::new(vec![
                    Line::styled(format!("  {label}"), Style::default().fg(color.rgb())),
                    Line::styled(format!("  {help}"), dim()),
                ]),
                layout.list,
            );
        }
        for (i, row) in results
            .items
            .iter()
            .enumerate()
            .skip(self.offset)
            .take(usize::from(layout.list.height))
        {
            let rect = Rect {
                y: layout.list.y + (i - self.offset) as u16,
                height: 1,
                ..layout.list
            };
            render_row(
                frame,
                rect,
                row,
                focus && Some(i) == results.selected,
                color,
                &results.terms,
            );
        }
        tui::scroll_gutter(
            frame,
            layout.gutter,
            self.offset,
            results.maximum(),
            color,
            focus,
        );
        for (i, ((control, label), rect)) in BUTTONS.iter().zip(&layout.buttons).enumerate() {
            if rect.is_empty() {
                continue;
            }
            let selected = active && matches!(self.focus, Focus::Browse(c) if c == *control);
            let style = if selected {
                color.highlight()
            } else {
                Style::default()
            };
            let hotkey = if selected {
                style
            } else {
                style.fg(color.rgb())
            };
            let text = Line::from(vec![
                Span::styled(format!("F{} ", i + 1), hotkey),
                Span::raw(if width(label) + 3 <= usize::from(rect.width) {
                    *label
                } else {
                    ""
                }),
            ]);
            frame.render_widget(Paragraph::new(text).centered().style(style), *rect);
        }
        frame.render_widget(
            Paragraph::new(self.hint(results, rows)).style(dim()),
            layout.hint,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::protocol::{DeliveryRow, DeliveryState, DeliveryStep, DraftRow, LetterRow};
    use crate::tui::bulletin::{BoardAction, Filter};
    use crossterm::event::{Event, KeyCode, KeyEvent};
    use ratatui::{Terminal, backend::TestBackend, style::Color};

    const ROSTER: [(&str, &str); 3] = [("a", "Alice"), ("b", "Bob"), ("c", "Chen")];

    fn delivery(id: &str, title: &str, state: DeliveryState) -> DeliveryRow {
        DeliveryRow {
            key: id.into(),
            actor: "a".into(),
            reference: format!("ref-{id}"),
            title: title.into(),
            letter: id.into(),
            state,
        }
    }

    fn letter(id: &str, title: &str, author: &str, to: &str) -> LetterRow {
        LetterRow {
            id: id.into(),
            title: title.into(),
            author: author.into(),
            to: to.into(),
            cc: vec![],
            unread: true,
        }
    }

    fn render(
        board: &mut Bulletin,
        rows: &BoardRows<'_>,
        columns: u16,
        active: bool,
    ) -> Vec<String> {
        let mut terminal = Terminal::new(TestBackend::new(columns, 12)).unwrap();
        terminal
            .draw(|frame| board.draw(frame, rows, ThemeColor::default(), active, columns))
            .unwrap();
        let buffer = terminal.backend().buffer();
        (0..12)
            .map(|y| {
                let mut line = String::new();
                let mut x = 0;
                while x < columns {
                    let symbol = buffer[(x, y)].symbol();
                    line.push_str(symbol);
                    x += width(symbol).max(1) as u16;
                }
                line.trim_end().into()
            })
            .collect()
    }

    #[test]
    fn responsive_rows_preserve_marks_and_distinguish_edit_from_preview() {
        let mail = [
            letter("diagram", "重画图 3", "c", "a"),
            LetterRow {
                cc: vec!["a".into()],
                ..letter("model", "交付模型结果 v2", "b", "c")
            },
            letter("sent", "Re: 重画图 3", "a", "c"),
        ];
        let mut other = delivery("other", "Other draft", DeliveryState::Waiting);
        other.actor = "b".into();
        let jobs = [
            delivery(
                "news",
                "补充实验结果",
                DeliveryState::Running(DeliveryStep::Push),
            ),
            delivery(
                "failed",
                "改进说明",
                DeliveryState::Failed(DeliveryStep::Pull, "offline".into()),
            ),
            delivery("sent", "Duplicate", DeliveryState::Waiting),
            other,
        ];
        let drafts = [
            DraftRow {
                reference: "ref-failed".into(),
                title: "Duplicate".into(),
            },
            DraftRow {
                reference: "ref-news".into(),
                title: "Duplicate".into(),
            },
            DraftRow {
                reference: "draft".into(),
                title: "核对论文中的图例和所有坐标轴的单位与数据来源".into(),
            },
        ];
        let rows = BoardRows::local("a", &ROSTER, &mail, &drafts, &jobs, "⠴", Filter::default());
        assert!(rows.sending());
        let mut board = Bulletin::default();
        let area = Rect::new(0, 0, 80, 12);
        let full = render(&mut board, &rows, 80, true);
        assert!(full[0].contains("2 未读"));
        assert!(full[0].ends_with("Alice   1 / 6"));
        assert!(full[2].starts_with("⠴ 补充实验结果"));
        assert!(full[3].starts_with("! 改进说明"));
        assert!(full[4].starts_with("# 核对"));
        assert!(full[5].starts_with("* 重画图 3"));
        assert!(full[5].ends_with("Chen → Alice"));
        assert!(full[6].ends_with("Bob → Chen · 抄送我"));
        assert!(full[7].starts_with("  Re:"));
        assert!(full[11].contains("寄送内容"));
        let compact = render(&mut board, &rows, 48, true);
        assert!(compact[4].contains('…'));
        assert!(compact[5].ends_with("来自 Chen"));
        assert!(compact[6].ends_with("抄送自 Bob"));
        assert!(compact[7].ends_with("发给 Chen"));
        let small = render(&mut board, &rows, 30, true);
        assert_eq!(small[5], "* 重画图 3");
        assert_eq!(clipped("中long", 0), "");
        let key = |code| Event::Key(KeyEvent::from(code));
        assert_eq!(board.handle(key(KeyCode::Char('r')), area, &rows), None);
        assert_eq!(
            board.handle(key(KeyCode::Enter), area, &rows),
            Some(BoardAction::Queued("news".into()))
        );
        board.handle(key(KeyCode::Down), area, &rows);
        assert!(render(&mut board, &rows, 80, true)[11].contains("重试"));
        assert_eq!(
            board.handle(key(KeyCode::Enter), area, &rows),
            Some(BoardAction::OpenDraft("ref-failed"))
        );
        board.handle(key(KeyCode::Down), area, &rows);
        assert_eq!(
            board.handle(key(KeyCode::Enter), area, &rows),
            Some(BoardAction::OpenDraft("draft"))
        );
        for ch in "/chen 3".chars() {
            board.handle(key(KeyCode::Char(ch)), area, &rows);
        }
        let search = render(&mut board, &rows, 80, true);
        assert!(search[0].ends_with("1 / 1"));
        assert!(search[3].contains("重画图 3"));
        assert_eq!(
            board.handle(key(KeyCode::Enter), area, &rows),
            Some(BoardAction::Read("diagram".into()))
        );
    }

    #[test]
    fn long_names_keep_address_columns_aligned_and_leave_room_for_status() {
        let names = [
            ("a", "Alpha Alpha Alpha Alpha Alpha Alpha"),
            ("b", "蓝色的白鲸与远方的灯塔"),
            ("c", "Chris"),
        ];
        let letters = [
            letter("a", "Review", "b", "a"),
            letter("b", "Notes", "c", "b"),
        ];
        let rows = BoardRows::local("a", &names, &letters, &[], &[], "", Filter::default());
        let mut board = Bulletin::default();
        let lines = render(&mut board, &rows, 80, true);
        assert!(lines[0].contains('…'));
        assert!(lines[0].ends_with("1 / 2"));
        assert!(lines[2].contains("… → Alpha"));
        assert!(lines[2].ends_with('…'));
        let arrow = |line: &str| width(line.split('→').next().unwrap());
        assert_eq!(arrow(&lines[2]), arrow(&lines[3]));
        let mut terminal = Terminal::new(TestBackend::new(40, 9)).unwrap();
        for available in [12, 6, 0] {
            terminal
                .draw(|f| board.draw(f, &rows, ThemeColor::default(), true, available))
                .unwrap();
            let buffer = terminal.backend().buffer();
            assert_eq!(
                buffer[(0, 8)].symbol(),
                if available == 12 { "/" } else { " " }
            );
            assert!((available..40).all(|x| buffer[(x, 8)].symbol() == " "));
        }
    }

    #[test]
    fn a_matching_author_is_visible_even_when_the_address_would_show_only_the_recipient() {
        let mail = [
            letter("one", "Alice report", "a", "a"),
            letter("two", "Other", "a", "c"),
        ];
        let rows = BoardRows::local("a", &ROSTER, &mail, &[], &[], "", Filter::default());
        let mut board = Bulletin::default();
        for ch in "/ALICE".chars() {
            board.handle(
                Event::Key(KeyCode::Char(ch).into()),
                Rect::new(0, 0, 80, 10),
                &rows,
            );
        }
        for columns in [23, 24, 30, 48, 80] {
            let mut terminal = Terminal::new(TestBackend::new(columns, 10)).unwrap();
            terminal.draw(|f| board.render(f, &rows)).unwrap();
            let buffer = terminal.backend().buffer();
            let marked = |row: u16| {
                (0..columns)
                    .map(|col| &buffer[(col, row)])
                    .filter(|cell| cell.modifier.contains(Modifier::UNDERLINED))
                    .map(|cell| cell.symbol())
                    .collect::<String>()
            };
            if columns < 24 {
                assert_eq!(marked(3), "Alice");
                assert_eq!(marked(4), "");
            } else {
                assert_eq!(marked(3), "AliceAlice");
                assert_eq!(marked(4), "Alice");
            }
            assert_eq!(buffer[(2, 3)].bg, ThemeColor::default().rgb());
            assert_eq!(buffer[(2, 4)].bg, Color::Reset);
        }
    }

    #[test]
    fn retained_queries_keep_the_focus_marker_on_one_control() {
        let rows = BoardRows::new(
            &[super::super::DraftView {
                reference: "x",
                title: "Plan",
            }],
            &[],
        );
        let mut board = Bulletin::default();
        let area = Rect::new(0, 0, 38, 8);
        let theme = ThemeColor::default();
        let mut terminal = Terminal::new(TestBackend::new(38, 8)).unwrap();
        let send = |board: &mut Bulletin, code: KeyCode| {
            board.handle(Event::Key(code.into()), area, &rows);
        };
        for ch in "/xyz".chars() {
            send(&mut board, KeyCode::Char(ch));
        }
        assert!(render(&mut board, &rows, 38, true)[11].contains("取消"));
        send(&mut board, KeyCode::Tab);
        assert!(render(&mut board, &rows, 38, true)[11].contains("清除"));
        send(&mut board, KeyCode::Esc);
        for ch in "/plan".chars() {
            send(&mut board, KeyCode::Char(ch));
        }
        send(&mut board, KeyCode::Tab);
        assert!(render(&mut board, &rows, 38, true)[11].contains("清除"));
        send(&mut board, KeyCode::Tab);
        terminal
            .draw(|f| board.draw(f, &rows, theme, true, 28))
            .unwrap();
        let buffer = terminal.backend().buffer();
        assert_eq!(buffer[(0, 3)].bg, Color::Reset);
        assert_eq!(buffer[(0, 6)].bg, theme.rgb());
        assert_eq!(buffer[(12, 6)].bg, Color::Reset);
        assert!(render(&mut board, &rows, 6, true)[10].contains("F1"));
    }

    #[test]
    fn unread_filter_suppresses_duplicate_badges_and_prioritizes_direct_address() {
        let mail = [LetterRow {
            cc: vec!["a".into()],
            ..letter("one", "First", "b", "a")
        }];
        let mut filter = Filter::default();
        filter.toggle(Choice::Unread);
        let rows = BoardRows::local("a", &ROSTER, &mail, &[], &[], "", filter);
        let mut board = Bulletin::default();
        let full = render(&mut board, &rows, 80, true);
        assert!(full[0].contains("只看未读"));
        assert!(!full[0].contains("1 未读"));
        assert!(full[2].ends_with("Bob → Alice"));
        let compact = render(&mut board, &rows, 48, true);
        assert!(compact[2].ends_with("来自 Bob"));
        assert!(!compact[2].contains("抄送"));
        let small = render(&mut board, &rows, 16, true);
        assert_eq!(small[2], "* First");
    }

    #[test]
    fn delivery_keeps_its_selection_after_publication() {
        let jobs = [delivery("a", "Queued", DeliveryState::Waiting)];
        let mut board = Bulletin::default();
        let pending = BoardRows::local("a", &ROSTER, &[], &[], &jobs, "⠋", Filter::default());
        let area = Rect::new(0, 0, 80, 12);
        assert_eq!(
            board.handle(Event::Key(KeyCode::Enter.into()), area, &pending),
            Some(BoardAction::Queued("a".into()))
        );
        let mail = [
            letter("b", "Other", "c", "a"),
            letter("a", "Published", "a", "c"),
        ];
        let next = BoardRows::local("a", &ROSTER, &mail, &[], &jobs, "⠋", Filter::default());
        assert!(!next.sending());
        assert_eq!(
            board.handle(Event::Key(KeyCode::Char('r').into()), area, &next),
            Some(BoardAction::QuickReply("a".into()))
        );
    }

    #[test]
    fn empty_states_and_suspended_focus_have_distinct_feedback() {
        let mut board = Bulletin::default();
        let empty = BoardRows::new(&[], &[]);
        assert!(render(&mut board, &empty, 58, true)[2].contains("本机暂无信件"));
        let mut scope = Filter::default();
        scope.toggle(Choice::Unread);
        for (actor, label) in [("a", "没有符合筛选条件"), ("", "尚未选择身份")] {
            let rows = BoardRows::local(actor, &ROSTER, &[], &[], &[], "", scope);
            let screen = render(&mut board, &rows, 58, true);
            assert!(screen[2].contains(label));
            assert!(screen[11].contains("调整筛选"));
        }
        let drafts = [DraftRow {
            reference: "one".into(),
            title: "   ".into(),
        }];
        let rows = BoardRows::local("a", &ROSTER, &[], &drafts, &[], "", Filter::default());
        board.search();
        let mut term = Terminal::new(TestBackend::new(42, 8)).unwrap();
        term.draw(|f| board.draw(f, &rows, ThemeColor::default(), false, 42))
            .unwrap();
        let buffer = term.backend().buffer();
        assert_eq!(buffer[(2, 2)].symbol(), " ");
        assert_eq!(buffer[(0, 3)].bg, Color::Reset);
        assert_eq!(buffer[(2, 3)].symbol(), "无");
    }
}
