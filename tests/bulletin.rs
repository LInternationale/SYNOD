use crossterm::event::{Event, KeyCode, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{Terminal, backend::TestBackend, layout::Rect};
use synod::tui::{
    LetterView,
    bulletin::{BoardAction, BoardRows, Bulletin, DraftView},
};

#[test]
fn draft_precedes_publication_and_buttons_share_actions() -> Result<(), std::convert::Infallible> {
    let drafts = [DraftView {
        reference: "drafts/a/x/primary",
        title: "Private",
    }];
    let letters = [LetterView {
        id: "x",
        title: "Published",
        body: "Body",
    }];
    let rows = BoardRows::new(&drafts, &letters);
    let area = Rect::new(0, 0, 60, 8);
    let mut board = Bulletin::default();
    let mut terminal = Terminal::new(TestBackend::new(60, 8))?;
    let key = |code: KeyCode| Event::Key(code.into());
    let click = |column, row| {
        Event::Mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column,
            row,
            modifiers: KeyModifiers::NONE,
        })
    };
    terminal.draw(|f| board.render(f, &rows))?;
    let buffer = terminal.backend().buffer();
    let line = |row| {
        (0..60)
            .map(|x| buffer[(x, row)].symbol())
            .collect::<String>()
    };
    assert!(line(2).starts_with("# Private"));
    assert!(line(3).contains("Published"));
    assert_eq!(
        board.handle(key(KeyCode::Enter), area, &rows),
        Some(BoardAction::OpenDraft(drafts[0].reference))
    );
    for (x, expected) in [
        (5, BoardAction::Compose),
        (15, BoardAction::Workspace),
        (25, BoardAction::Filter),
        (42, BoardAction::Preferences),
    ] {
        board.handle(key(KeyCode::Tab), area, &rows);
        terminal.draw(|f| board.render(f, &rows))?;
        assert_eq!(
            board.handle(key(KeyCode::Enter), area, &rows).as_ref(),
            Some(&expected)
        );
        assert_eq!(
            board.handle(click(x, 6), area, &rows).as_ref(),
            Some(&expected)
        );
    }
    board.handle(key(KeyCode::Tab), area, &rows);
    board.handle(click(2, 2), area, &rows);
    board.handle(key(KeyCode::Down), area, &rows);
    board.handle(key(KeyCode::Enter), area, &rows);
    terminal.draw(|f| board.render(f, &rows))?;
    assert_eq!(board.handle(click(50, 7), area, &rows), None);
    board.handle(key(KeyCode::Esc), area, &rows);
    assert_eq!(
        board.handle(key(KeyCode::Enter), area, &BoardRows::new(&[], &[])),
        None
    );
    board.handle(key(KeyCode::Tab), area, &rows);
    assert_eq!(board.handle(key(KeyCode::Down), area, &rows), None);
    assert_eq!(board.handle(click(61, 9), area, &rows), None);
    assert_eq!(board.handle(Event::Resize(80, 24), area, &rows), None);
    Ok(())
}

#[test]
fn quick_reply_targets_the_selected_published_letter() {
    let letters = [LetterView {
        id: "letter-18",
        title: "Figure",
        body: "Body",
    }];
    let rows = BoardRows::new(&[], &letters);
    let mut board = Bulletin::default();
    let area = Rect::new(0, 0, 60, 8);
    assert_eq!(
        board.handle(Event::Key(KeyCode::Char('r').into()), area, &rows),
        Some(BoardAction::QuickReply("letter-18".into()))
    );
}

#[test]
fn arrows_reach_actions_from_both_ends_of_the_list() {
    let rows = BoardRows::new(&[], &[]);
    let area = Rect::new(0, 0, 60, 8);
    let mut board = Bulletin::default();
    for direction in [KeyCode::Left, KeyCode::Up, KeyCode::Right] {
        board.handle(Event::Key(direction.into()), area, &rows);
        assert_eq!(
            board.handle(Event::Key(KeyCode::Enter.into()), area, &rows),
            None
        );
    }
    for (direction, expected) in [
        (KeyCode::Down, BoardAction::Filter),
        (KeyCode::Left, BoardAction::Workspace),
        (KeyCode::Left, BoardAction::Compose),
        (KeyCode::Right, BoardAction::Workspace),
        (KeyCode::Right, BoardAction::Filter),
        (KeyCode::Right, BoardAction::Preferences),
    ] {
        board.handle(Event::Key(direction.into()), area, &rows);
        assert_eq!(
            board.handle(Event::Key(KeyCode::Enter.into()), area, &rows),
            Some(expected)
        );
    }
}

#[test]
fn footer_focus_clears_list_highlight_and_function_keys_open_actions() {
    let letters = [LetterView {
        id: "mail",
        title: "First",
        body: "",
    }];
    let rows = BoardRows::new(&[], &letters);
    let area = Rect::new(0, 0, 60, 8);
    let mut board = Bulletin::default();
    let mut terminal = Terminal::new(TestBackend::new(60, 8)).unwrap();
    terminal.draw(|f| board.render(f, &rows)).unwrap();
    let highlighted = terminal.backend().buffer()[(0, 2)].bg;
    board.handle(Event::Key(KeyCode::Tab.into()), area, &rows);
    terminal.draw(|f| board.render(f, &rows)).unwrap();
    assert_ne!(terminal.backend().buffer()[(0, 2)].bg, highlighted);
    assert_eq!(terminal.backend().buffer()[(0, 6)].bg, highlighted);
    assert_eq!(
        board.handle(Event::Key(KeyCode::F(2).into()), area, &rows),
        Some(BoardAction::Workspace)
    );
}

fn press(code: KeyCode) -> Event {
    Event::Key(code.into())
}

fn mouse(kind: MouseEventKind, column: u16, row: u16) -> Event {
    Event::Mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    })
}

fn click(column: u16, row: u16) -> Event {
    mouse(MouseEventKind::Down(MouseButton::Left), column, row)
}

fn keys(board: &mut Bulletin, area: Rect, rows: &BoardRows<'_>, input: &str) {
    for ch in input.chars() {
        assert_eq!(board.handle(press(KeyCode::Char(ch)), area, rows), None);
    }
}

fn text(terminal: &Terminal<TestBackend>, row: u16) -> String {
    let buffer = terminal.backend().buffer();
    let mut result = String::new();
    let mut column = 0;
    while column < buffer.area.width {
        let symbol = buffer[(column, row)].symbol();
        column += ratatui::text::Span::raw(symbol).width().max(1) as u16;
        result.push_str(symbol);
    }
    result.trim_end().into()
}

#[test]
fn search_uses_titles_and_keeps_the_query_when_returning_from_a_letter() {
    let letters = [
        LetterView {
            id: "one",
            title: "Summary",
            body: "Private word",
        },
        LetterView {
            id: "two",
            title: "Figure 3",
            body: "Plot",
        },
        LetterView {
            id: "three",
            title: "Re: Figure 3",
            body: "Reply",
        },
    ];
    let rows = BoardRows::new(&[], &letters);
    let area = Rect::new(0, 0, 70, 10);
    let mut board = Bulletin::default();
    let mut term = Terminal::new(TestBackend::new(70, 10)).unwrap();
    keys(&mut board, area, &rows, "/rE:  3");
    term.draw(|f| board.render(f, &rows)).unwrap();
    assert!(text(&term, 2).starts_with("/ rE:  3▏"));
    assert!(text(&term, 3).contains("Re: Figure 3"));
    assert!(text(&term, 4).is_empty());
    assert_eq!(
        board.handle(press(KeyCode::Enter), area, &rows),
        Some(BoardAction::Read("three".into()))
    );
    term.draw(|f| board.render(f, &rows)).unwrap();
    assert_eq!(text(&term, 2), "Reply");
    board.return_to_list();
    term.draw(|f| board.render(f, &rows)).unwrap();
    assert_eq!(text(&term, 2), "/ rE:  3");
    assert_eq!(
        board.handle(press(KeyCode::Char('r')), area, &rows),
        Some(BoardAction::QuickReply("three".into()))
    );
    board.handle(click(5, 2), area, &rows);
    keys(&mut board, area, &rows, "nothing");
    assert_eq!(board.handle(press(KeyCode::Enter), area, &rows), None);
    board.handle(press(KeyCode::Esc), area, &rows);
    term.draw(|f| board.render(f, &rows)).unwrap();
    assert_eq!(text(&term, 2), "/ rE:  3");
    board.handle(press(KeyCode::Esc), area, &rows);
    term.draw(|f| board.render(f, &rows)).unwrap();
    assert!(text(&term, 0).ends_with("3 / 3"));
    assert!(text(&term, 2).contains("Summary"));
    keys(&mut board, area, &rows, "/Private");
    term.draw(|f| board.render(f, &rows)).unwrap();
    assert!(text(&term, 3).contains("没有匹配"));
    assert_eq!(board.handle(press(KeyCode::Enter), area, &rows), None);
    board.handle(press(KeyCode::Tab), area, &rows);
    assert_eq!(board.handle(press(KeyCode::Char('r')), area, &rows), None);
    assert_eq!(board.handle(press(KeyCode::Enter), area, &rows), None);
    term.draw(|f| board.render(f, &rows)).unwrap();
    assert!(text(&term, 9).contains("清除搜索"));
    board.handle(press(KeyCode::Esc), area, &rows);
    assert_eq!(
        board.handle(press(KeyCode::F(3)), area, &rows),
        Some(BoardAction::Filter)
    );
}

#[test]
fn clicking_a_filtered_copy_uses_its_full_reference_even_with_equal_titles() {
    let drafts = [
        DraftView {
            reference: "primary",
            title: "unrelated",
        },
        DraftView {
            reference: "copy-1",
            title: "Shared",
        },
        DraftView {
            reference: "copy-2",
            title: "Shared",
        },
    ];
    let letters = [LetterView {
        id: "copy-2",
        title: "Shared",
        body: "",
    }];
    let rows = BoardRows::new(&drafts, &letters);
    let area = Rect::new(3, 4, 64, 11);
    let mut board = Bulletin::default();
    keys(&mut board, area, &rows, "/share");
    assert_eq!(
        board.handle(click(4, 8), area, &rows),
        Some(BoardAction::OpenDraft("copy-2"))
    );
    assert_eq!(board.handle(press(KeyCode::Char('r')), area, &rows), None);
    assert_eq!(board.handle(click(4, 5), area, &rows), None);
    assert_eq!(board.handle(click(4, 10), area, &rows), None);
    assert_eq!(
        board.handle(click(4, 9), area, &rows),
        Some(BoardAction::Read("copy-2".into()))
    );
    board.handle(press(KeyCode::Esc), area, &rows);
    board.handle(press(KeyCode::BackTab), area, &rows);
    board.handle(press(KeyCode::BackTab), area, &rows);
    assert_eq!(
        board.handle(press(KeyCode::Enter), area, &rows),
        Some(BoardAction::Preferences)
    );
}

#[test]
fn paging_wheel_clicks_and_resize_share_the_visible_rows() {
    let titles: Vec<_> = (0..20).map(|i| format!("Letter {i:02}")).collect();
    let letters: Vec<_> = titles
        .iter()
        .map(|title| LetterView {
            id: title,
            title,
            body: "",
        })
        .collect();
    let rows = BoardRows::new(&[], &letters);
    let mut board = Bulletin::default();
    let area = Rect::new(0, 0, 48, 8);
    let mut term = Terminal::new(TestBackend::new(48, 8)).unwrap();
    board.handle(press(KeyCode::End), area, &rows);
    term.draw(|f| board.render(f, &rows)).unwrap();
    assert!(text(&term, 2).contains("Letter 16"));
    assert!(text(&term, 5).ends_with("┃"));
    assert!(text(&term, 5).contains("Letter 19"));
    for (x, y) in [(47, 5), (0, 1), (47, 0), (2, 7)] {
        assert_eq!(board.handle(click(x, y), area, &rows), None);
    }
    assert_eq!(
        board.handle(click(10, 2), area, &rows),
        Some(BoardAction::Read("Letter 16".into()))
    );
    board.return_to_list();
    board.handle(press(KeyCode::PageUp), area, &rows);
    board.handle(mouse(MouseEventKind::ScrollUp, 0, 2), area, &rows);
    board.handle(mouse(MouseEventKind::ScrollDown, 0, 0), area, &rows);
    assert_eq!(
        board.handle(press(KeyCode::Char('r')), area, &rows),
        Some(BoardAction::QuickReply("Letter 09".into()))
    );
    board.handle(mouse(MouseEventKind::ScrollDown, 0, 2), area, &rows);
    board.handle(press(KeyCode::PageDown), area, &rows);
    let mut larger = Terminal::new(TestBackend::new(76, 15)).unwrap();
    larger.draw(|f| board.render(f, &rows)).unwrap();
    assert!(text(&larger, 0).ends_with("17 / 20"));
    keys(&mut board, area, &rows, "/nothing");
    board.handle(press(KeyCode::Esc), area, &rows);
    assert_eq!(
        board.handle(press(KeyCode::Char('r')), area, &rows),
        Some(BoardAction::QuickReply("Letter 16".into()))
    );
    board.handle(press(KeyCode::Home), area, &rows);
    board.handle(mouse(MouseEventKind::ScrollUp, 1, 3), area, &rows);
    term.draw(|f| board.render(f, &rows)).unwrap();
    assert!(text(&term, 2).ends_with("┃"));
    assert!(text(&term, 2).contains("Letter 00"));
    assert!(text(&term, 6).contains("F4 偏好"));
}

#[test]
fn an_edit_in_progress_survives_delivery_refresh_and_reordering() {
    let mut letters = [
        LetterView {
            id: "a",
            title: "Plan X",
            body: "",
        },
        LetterView {
            id: "b",
            title: "Plan B",
            body: "",
        },
    ];
    let rows = BoardRows::new(&[], &letters);
    let mut board = Bulletin::default();
    let area = Rect::new(0, 0, 46, 9);
    board.handle(press(KeyCode::Down), area, &rows);
    keys(&mut board, area, &rows, "/plan");
    letters.reverse();
    let refreshed = BoardRows::new(&[], &letters);
    board.handle(press(KeyCode::Down), area, &refreshed);
    assert_eq!(
        board.handle(press(KeyCode::Char('r')), area, &refreshed),
        Some(BoardAction::QuickReply("b".into()))
    );
    board.handle(press(KeyCode::Up), area, &refreshed);
    board.handle(Event::Paste(" X".into()), area, &refreshed);
    assert_eq!(
        board.handle(press(KeyCode::Enter), area, &refreshed),
        Some(BoardAction::Read("a".into()))
    );
}

#[test]
fn tiny_boards_keep_all_drawing_and_cursors_in_bounds() {
    let rows = BoardRows::new(
        &[],
        &[LetterView {
            id: "a",
            title: "多列标题",
            body: "",
        }],
    );
    let mut board = Bulletin::default();
    for (w, h) in [
        (0, 0),
        (1, 1),
        (40, 3),
        (3, 4),
        (1, 6),
        (4, 7),
        (9, 8),
        (15, 10),
    ] {
        let area = Rect::new(0, 0, w, h);
        let mut term = Terminal::new(TestBackend::new(w, h)).unwrap();
        term.draw(|f| board.render(f, &rows)).unwrap();
        keys(&mut board, area, &rows, "/中");
        term.draw(|f| board.render(f, &rows)).unwrap();
        board.handle(press(KeyCode::Esc), area, &rows);
        assert_eq!(board.handle(click(w, h), area, &rows), None);
    }
}

#[test]
fn narrow_action_row_tracks_focus_and_preserves_original_shortcuts() {
    let mut board = Bulletin::default();
    let rows = BoardRows::new(&[], &[]);
    let area = Rect::new(0, 0, 30, 8);
    let mut terminal = Terminal::new(TestBackend::new(30, 8)).unwrap();
    let mut actions = |board: &mut Bulletin| {
        terminal.draw(|f| board.render(f, &rows)).unwrap();
        text(&terminal, 6)
    };
    assert!(actions(&mut board).contains("F2 工作区"));
    assert!(!actions(&mut board).contains("F3"));
    for code in [KeyCode::Tab, KeyCode::Tab, KeyCode::Right] {
        board.handle(press(code), area, &rows);
    }
    assert!(actions(&mut board).contains("F3 筛选"));
    assert_eq!(board.handle(click(24, 6), area, &rows), None);
    assert_eq!(
        board.handle(click(18, 6), area, &rows),
        Some(BoardAction::Filter)
    );
    board.handle(press(KeyCode::Tab), area, &rows);
    board.handle(press(KeyCode::Right), area, &rows);
    assert!(actions(&mut board).contains("F4 偏好"));
    assert_eq!(
        board.handle(press(KeyCode::Enter), area, &rows),
        Some(BoardAction::Preferences)
    );
    assert_eq!(
        board.handle(click(4, 6), area, &rows),
        Some(BoardAction::Filter)
    );
    board.handle(press(KeyCode::BackTab), area, &rows);
    assert!(actions(&mut board).contains("F2 工作区"));
    assert_eq!(
        board.handle(click(4, 6), area, &rows),
        Some(BoardAction::Workspace)
    );
    board.handle(press(KeyCode::Left), area, &rows);
    board.handle(press(KeyCode::Left), area, &rows);
    assert!(actions(&mut board).contains("F1 写信"));
    assert_eq!(
        board.handle(press(KeyCode::F(4)), area, &rows),
        Some(BoardAction::Preferences)
    );
    let tiny = Rect::new(0, 0, 6, 8);
    let mut terminal = Terminal::new(TestBackend::new(6, 8)).unwrap();
    terminal.draw(|f| board.render(f, &rows)).unwrap();
    assert_eq!(text(&terminal, 6).trim(), "F4");
    assert_eq!(
        board.handle(click(5, 6), tiny, &rows),
        Some(BoardAction::Preferences)
    );
    assert_eq!(
        board.handle(click(5, 6), Rect::new(0, 0, 60, 8), &rows),
        Some(BoardAction::Compose)
    );
}

#[test]
fn paste_is_only_input_in_the_search_field_and_never_opens_a_result() {
    let mut board = Bulletin::default();
    let drafts = [
        DraftView {
            reference: "d-1",
            title: "Notes",
        },
        DraftView {
            reference: "d-2",
            title: "Plot data",
        },
    ];
    let rows = BoardRows::new(&drafts, &[]);
    let area = Rect::new(0, 0, 52, 10);
    let mut terminal = Terminal::new(TestBackend::new(52, 10)).unwrap();
    let paste = Event::Paste("Plot\r\ndata\n".into());
    for event in [
        paste.clone(),
        press(KeyCode::Esc),
        press(KeyCode::Down),
        mouse(MouseEventKind::ScrollUp, 8, 0),
    ] {
        assert_eq!(board.handle(event, area, &rows), None);
    }
    assert_eq!(
        board.handle(press(KeyCode::Enter), area, &rows),
        Some(BoardAction::OpenDraft("d-2"))
    );
    board.handle(press(KeyCode::Up), area, &rows);
    keys(&mut board, area, &rows, "/");
    terminal.draw(|f| board.render(f, &rows)).unwrap();
    assert!(text(&terminal, 2).contains("搜索标题或发件人"));
    board.handle(click(5, 2), area, &rows);
    assert_eq!(board.handle(paste, area, &rows), None);
    terminal.draw(|f| board.render(f, &rows)).unwrap();
    assert_eq!(text(&terminal, 2), "/ Plot  data ▏");
    assert!(text(&terminal, 3).starts_with("# Plot data"));
    board.handle(press(KeyCode::Tab), area, &rows);
    terminal.draw(|f| board.render(f, &rows)).unwrap();
    assert!(text(&terminal, 9).contains("清除搜索"));
    assert_eq!(
        board.handle(press(KeyCode::Enter), area, &rows),
        Some(BoardAction::OpenDraft("d-2"))
    );
    board.return_to_list();
    board.handle(press(KeyCode::Esc), area, &rows);
    board.handle(press(KeyCode::Up), area, &rows);
    assert_eq!(
        board.handle(press(KeyCode::Enter), area, &rows),
        Some(BoardAction::OpenDraft("d-1"))
    );
}

#[test]
fn ignored_modifiers_and_key_releases_do_not_change_the_current_page() {
    use crossterm::event::{KeyEvent, KeyEventKind};
    let mut board = Bulletin::default();
    let rows = BoardRows::new(
        &[],
        &[LetterView {
            id: "z",
            title: "Memo",
            body: "Notes",
        }],
    );
    let area = Rect::new(0, 0, 40, 8);
    let release = |code| {
        let mut k = KeyEvent::from(code);
        k.kind = KeyEventKind::Release;
        Event::Key(k)
    };
    for e in [
        Event::Key(KeyEvent::new(KeyCode::Char('/'), KeyModifiers::ALT)),
        Event::Key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL)),
        release(KeyCode::Char('/')),
        release(KeyCode::Enter),
        press(KeyCode::F(5)),
    ] {
        assert_eq!(board.handle(e, area, &rows), None);
    }
    assert_eq!(
        board.handle(press(KeyCode::Char('r')), area, &rows),
        Some(BoardAction::QuickReply("z".into()))
    );
    assert_eq!(
        board.handle(press(KeyCode::Enter), area, &rows),
        Some(BoardAction::Read("z".into()))
    );
    board.handle(release(KeyCode::Esc), area, &rows);
    assert_eq!(board.handle(press(KeyCode::Char('r')), area, &rows), None);
    board.handle(press(KeyCode::Esc), area, &rows);
    let empty = BoardRows::new(&[], &[]);
    for code in [
        KeyCode::Home,
        KeyCode::End,
        KeyCode::PageDown,
        KeyCode::Enter,
    ] {
        assert_eq!(board.handle(press(code), area, &empty), None);
    }
}

#[test]
fn matching_title_fragments_keep_the_original_mouse_targets() {
    let rows = BoardRows::new(
        &[],
        &[
            LetterView {
                id: "a",
                title: "一封标题很长很长的信件 · 结果",
                body: "",
            },
            LetterView {
                id: "b",
                title: "另一封标题同样很长的信 · 结果",
                body: "",
            },
        ],
    );
    let area = Rect::new(0, 0, 20, 9);
    let mut board = Bulletin::default();
    keys(&mut board, area, &rows, "/结果");
    let mut term = Terminal::new(TestBackend::new(20, 9)).unwrap();
    term.draw(|f| board.render(f, &rows)).unwrap();
    for y in [3, 4] {
        assert!(text(&term, y).starts_with("  …"));
        assert!(text(&term, y).ends_with("结果"));
        let cell = (2..20)
            .map(|x| &term.backend().buffer()[(x, y)])
            .find(|c| c.symbol() == "结")
            .unwrap();
        assert!(cell.modifier.contains(ratatui::style::Modifier::UNDERLINED));
    }
    assert_eq!(
        board.handle(click(15, 4), area, &rows),
        Some(BoardAction::Read("b".into()))
    );
    board.return_to_list();
    assert_eq!(
        board.handle(press(KeyCode::Char('r')), area, &rows),
        Some(BoardAction::QuickReply("b".into()))
    );
}
