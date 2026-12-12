//! Combined draft and publication list with board actions.
mod rows;
mod search;
#[cfg(unix)]
mod selector;
mod view;

use super::{BoardScreen, LetterView, preferences::ThemeColor};
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEventKind,
};
use ratatui::{
    Frame,
    layout::{Position, Rect},
};
use rows::Choice;
pub(super) use rows::Filter;
pub use rows::{BoardRows, DraftView};
use rows::{Kind, Row};
#[cfg(unix)]
pub(super) use selector::Selector;

/// A transition requested by the bulletin board.
#[derive(Debug, PartialEq, Eq)]
pub enum BoardAction<'a> {
    Compose,
    Preferences,
    Workspace,
    OpenDraft(&'a str),
    QuickReply(String),
    Read(String),
    Queued(String),
    Filter,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Control {
    #[default]
    List,
    Compose,
    Workspace,
    Filter,
    Preferences,
}

const BUTTONS: [(Control, &str); 4] = [
    (Control::Compose, "写信"),
    (Control::Workspace, "工作区"),
    (Control::Filter, "筛选"),
    (Control::Preferences, "偏好"),
];

impl Control {
    fn action(self) -> Option<BoardAction<'static>> {
        match self {
            Self::List => None,
            Self::Compose => Some(BoardAction::Compose),
            Self::Workspace => Some(BoardAction::Workspace),
            Self::Filter => Some(BoardAction::Filter),
            Self::Preferences => Some(BoardAction::Preferences),
        }
    }
}

struct Editing {
    input: search::Input,
    original: Option<String>,
    offset: usize,
}

enum Focus {
    Browse(Control),
    Search(Editing),
}

impl Default for Focus {
    fn default() -> Self {
        Self::Browse(Control::List)
    }
}

struct Results<'s, 'a> {
    terms: search::Terms,
    items: Vec<&'s Row<'a>>,
    views: Vec<LetterView<'s>>,
    selected: Option<usize>,
    layout: view::Layout,
}

impl<'s, 'a> Results<'s, 'a> {
    fn current(&self) -> Option<&'s Row<'a>> {
        self.selected.map(|i| self.items[i])
    }

    fn maximum(&self) -> usize {
        self.items
            .len()
            .saturating_sub(usize::from(self.layout.list.height.max(1)))
    }
}

/// Bulletin board with keyboard focus and mouse hit testing.
///
/// ```
/// use synod::tui::{LetterView, bulletin::{BoardAction, BoardRows, Bulletin}};
/// use crossterm::event::{Event, KeyCode};
/// use ratatui::layout::Rect;
/// let rows = BoardRows::new(&[], &[LetterView { id: "x", title: "Plot", body: "" }]);
/// let mut board = Bulletin::default();
/// let area = Rect::new(0, 0, 64, 12);
/// for ch in "/plot".chars() {
///     board.handle(Event::Key(KeyCode::Char(ch).into()), area, &rows);
/// }
/// assert_eq!(board.handle(Event::Key(KeyCode::Enter.into()), area, &rows),
///            Some(BoardAction::Read("x".into())));
/// ```
#[derive(Default)]
pub struct Bulletin {
    screen: BoardScreen,
    focus: Focus,
    query: String,
    offset: usize,
    first_button: usize,
}

impl Bulletin {
    pub(super) fn last_action(&self) -> bool {
        matches!(self.focus, Focus::Browse(Control::Preferences))
    }

    /// Return from the reader with the current query and selection.
    pub fn return_to_list(&mut self) {
        if let BoardScreen::Detail(id) = &self.screen {
            self.screen = BoardScreen::Board(id.clone());
        }
        self.focus = Focus::Browse(Control::List);
    }

    pub(super) fn query(&self) -> &str {
        match &self.focus {
            Focus::Search(edit) => edit.input.text(),
            Focus::Browse(_) => &self.query,
        }
    }

    fn search(&mut self) {
        if !matches!(self.focus, Focus::Search(_)) {
            self.focus = Focus::Search(Editing {
                input: search::Input::new(&self.query),
                original: match &self.screen {
                    BoardScreen::Board(id) => Some(id.clone()),
                    _ => None,
                },
                offset: self.offset,
            });
        }
    }

    fn browse(&mut self, target: Control) {
        if let Focus::Search(edit) = std::mem::replace(&mut self.focus, Focus::Browse(target)) {
            self.query = edit.input.text().trim().to_owned();
        }
    }

    fn escape(&mut self) {
        match std::mem::take(&mut self.focus) {
            Focus::Search(edit) => {
                self.screen = edit.original.map_or(BoardScreen::Empty, BoardScreen::Board);
                self.offset = edit.offset;
            }
            other if self.query.is_empty() => self.focus = other,
            _ => self.query.clear(),
        }
    }

    fn button_index(&self) -> Option<usize> {
        BUTTONS
            .iter()
            .position(|(button, _)| matches!(self.focus, Focus::Browse(c) if *button == c))
    }

    fn reconcile<'s, 'a>(&mut self, rows: &'s BoardRows<'a>, area: Rect) -> Results<'s, 'a> {
        let terms = search::Terms::new(self.query());
        let items = rows.matching(&terms);
        let views: Vec<_> = items.iter().map(|row| row.view()).collect();
        self.screen.refresh(&views);
        let selected = self.screen.position(&views);
        let field = matches!(self.focus, Focus::Search(_)) || !self.query.is_empty();
        let layout = view::Layout::new(
            area,
            field,
            items.len(),
            self.button_index(),
            &mut self.first_button,
        );
        let results = Results {
            terms,
            items,
            views,
            selected,
            layout,
        };
        let i = selected.unwrap_or_default();
        let last = usize::from(results.layout.list.height.saturating_sub(1));
        self.offset = self
            .offset
            .min(i)
            .max(i.saturating_sub(last))
            .min(results.maximum());
        results
    }

    pub fn render(&mut self, frame: &mut Frame<'_>, rows: &BoardRows<'_>) {
        self.render_with_theme(frame, rows, ThemeColor::default());
    }

    pub fn render_with_theme(
        &mut self,
        frame: &mut Frame<'_>,
        rows: &BoardRows<'_>,
        color: ThemeColor,
    ) {
        self.draw(frame, rows, color, true, frame.area().width);
    }

    pub(super) fn draw(
        &mut self,
        frame: &mut Frame<'_>,
        rows: &BoardRows<'_>,
        color: ThemeColor,
        active: bool,
        hint_width: u16,
    ) {
        let mut results = self.reconcile(rows, frame.area());
        results.layout.hint.width = results.layout.hint.width.min(hint_width);
        if matches!(self.screen, BoardScreen::Detail(_)) {
            self.screen
                .render_area(frame, frame.area(), &results.views, color, true);
        } else {
            self.draw_board(frame, rows, &results, color, active);
        }
    }

    fn open<'a>(&mut self, row: &Row<'a>) -> BoardAction<'a> {
        self.browse(Control::List);
        self.screen = if matches!(row.kind, Kind::Published(_)) {
            BoardScreen::Detail(row.key.clone())
        } else {
            BoardScreen::Board(row.key.clone())
        };
        match &row.kind {
            Kind::Draft(reference) | Kind::Failed(reference) => BoardAction::OpenDraft(reference),
            Kind::Sending { id, .. } => BoardAction::Queued((*id).into()),
            Kind::Published(mail) => BoardAction::Read(mail.id.into()),
        }
    }

    fn select(&mut self, results: &Results<'_, '_>, index: usize) {
        if let Some(row) = results
            .items
            .get(index.min(results.items.len().saturating_sub(1)))
        {
            self.browse(Control::List);
            self.screen = BoardScreen::Board(row.key.clone());
        }
    }

    fn step_focus(&mut self, code: KeyCode, layout: &view::Layout) {
        if let Some(index) = self.button_index()
            && matches!(code, KeyCode::Left | KeyCode::Right)
        {
            let next = if code == KeyCode::Left {
                index.saturating_sub(1)
            } else {
                (index + 1).min(BUTTONS.len() - 1)
            };
            self.browse(BUTTONS[next].0);
            return;
        }
        let current = match self.focus {
            Focus::Search(_) => None,
            Focus::Browse(control) => Some(control),
        };
        let mut controls = Vec::new();
        if matches!(self.focus, Focus::Search(_)) || !self.query.is_empty() {
            controls.push((None, layout.field));
        }
        controls.push((Some(Control::List), layout.list));
        controls.extend(
            BUTTONS
                .iter()
                .zip(&layout.buttons)
                .map(|((c, _), rect)| (Some(*c), *rect)),
        );
        let Some(index) = controls.iter().position(|(c, _)| *c == current) else {
            return;
        };
        let bounds: Vec<_> = controls.iter().map(|(_, rect)| *rect).enumerate().collect();
        if let Some(i) = super::focus_step(code, index, controls.len(), &bounds) {
            match controls[i].0 {
                Some(control) => self.browse(control),
                None => self.search(),
            }
        }
    }

    fn key<'a>(&mut self, key: KeyEvent, results: &Results<'_, 'a>) -> Option<BoardAction<'a>> {
        if let Some(i) = super::shortcut(key, BUTTONS.len(), false) {
            self.browse(BUTTONS[i].0);
            return BUTTONS[i].0.action();
        }
        let code = key.code;
        if code == KeyCode::Esc {
            self.escape();
            return None;
        }
        let plain = !key
            .modifiers
            .intersects(KeyModifiers::ALT | KeyModifiers::CONTROL);
        if let Focus::Search(edit) = &mut self.focus {
            match code {
                KeyCode::Enter => return Some(self.open(results.current()?)),
                KeyCode::Tab | KeyCode::Down => self.browse(Control::List),
                KeyCode::BackTab => self.step_focus(code, &results.layout),
                _ => edit.input.key(key),
            }
            return None;
        }
        if code == KeyCode::Char('/') && plain {
            self.search();
            return None;
        }
        if let Focus::Browse(control) = self.focus
            && control != Control::List
        {
            if code == KeyCode::Enter {
                return control.action();
            }
            self.step_focus(code, &results.layout);
            return None;
        }
        let index = results.selected.unwrap_or_default();
        let page = usize::from(results.layout.list.height.max(1));
        match code {
            KeyCode::Enter => return Some(self.open(results.current()?)),
            KeyCode::Char('r') if plain => {
                if let Kind::Published(mail) = &results.current()?.kind {
                    return Some(BoardAction::QuickReply(mail.id.into()));
                }
            }
            KeyCode::Home => self.select(results, 0),
            KeyCode::End => self.select(results, results.items.len()),
            KeyCode::PageUp => self.select(results, index.saturating_sub(page)),
            KeyCode::PageDown => self.select(results, index + page),
            KeyCode::Up if index > 0 => self.select(results, index - 1),
            KeyCode::Down if index + 1 < results.items.len() => self.select(results, index + 1),
            _ => self.step_focus(code, &results.layout),
        }
        None
    }

    pub fn handle<'a>(
        &mut self,
        event: Event,
        area: Rect,
        rows: &BoardRows<'a>,
    ) -> Option<BoardAction<'a>> {
        let results = self.reconcile(rows, area);
        if matches!(self.screen, BoardScreen::Detail(_)) {
            if let Event::Key(key) = event
                && key.kind == KeyEventKind::Press
            {
                self.screen.navigate(key.code, &results.views);
            }
            return None;
        }
        match event {
            Event::Key(key) if key.kind == KeyEventKind::Press => return self.key(key, &results),
            Event::Paste(text) => {
                if let Focus::Search(edit) = &mut self.focus {
                    edit.input.insert(&text);
                }
            }
            Event::Mouse(mouse) => {
                let point = Position::new(mouse.column, mouse.row);
                let layout = &results.layout;
                let i = results.selected.unwrap_or_default();
                match mouse.kind {
                    MouseEventKind::ScrollUp if layout.list.contains(point) => {
                        self.select(&results, i.saturating_sub(3))
                    }
                    MouseEventKind::ScrollDown if layout.list.contains(point) => {
                        self.select(&results, i + 3)
                    }
                    MouseEventKind::Down(MouseButton::Left) => {
                        if layout.field.contains(point) {
                            self.search();
                        } else if layout.list.contains(point) {
                            let index = self.offset + usize::from(point.y - layout.list.y);
                            return Some(self.open(results.items.get(index)?));
                        } else if let Some(index) =
                            layout.buttons.iter().position(|r| r.contains(point))
                        {
                            self.browse(BUTTONS[index].0);
                            return BUTTONS[index].0.action();
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        None
    }
}
