//! Local, single-line bulletin projection. Source IDs never come from display text.
use super::{super::LetterView, search::Terms};
use crate::session::protocol::{DeliveryRow, DeliveryState, DraftRow, LetterRow};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
};

/// A draft copy from the session's active identity.
pub struct DraftView<'a> {
    pub reference: &'a str,
    pub title: &'a str,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::tui) struct Filter {
    to: bool,
    cc: bool,
    unread: bool,
}

#[derive(Clone, Copy)]
pub(in crate::tui) enum Choice {
    All,
    To,
    Cc,
    Unread,
}

impl Filter {
    pub(in crate::tui) fn checked(self, choice: Choice) -> bool {
        match choice {
            Choice::All => self == Self::default(),
            Choice::To => self.to,
            Choice::Cc => self.cc,
            Choice::Unread => self.unread,
        }
    }

    pub(in crate::tui) fn toggle(&mut self, choice: Choice) {
        match choice {
            Choice::All => *self = Self::default(),
            Choice::To => self.to = !self.to,
            Choice::Cc => self.cc = !self.cc,
            Choice::Unread => self.unread = !self.unread,
        }
    }

    pub(super) fn label(self) -> &'static str {
        match (self.to, self.cc, self.unread) {
            (false, false, false) => "全部信件",
            (true, false, false) => "发给我的",
            (false, true, false) => "抄送我的",
            (true, true, false) => "收件或抄送",
            (false, false, true) => "只看未读",
            (true, false, true) => "未读收件",
            (false, true, true) => "未读抄送",
            (true, true, true) => "未读收件或抄送",
        }
    }

    fn admits(self, row: &Row<'_>) -> bool {
        if self.checked(Choice::All) {
            return true;
        }
        let Kind::Published(mail) = &row.kind else {
            return false;
        };
        (!self.unread || mail.unread)
            && ((!self.to && !self.cc) || (self.to && mail.to_me) || (self.cc && mail.cc_me))
    }
}

pub(super) struct Published<'a> {
    pub id: &'a str,
    pub body: &'a str,
    pub from: Cow<'a, str>,
    pub to: Cow<'a, str>,
    pub from_me: bool,
    pub to_me: bool,
    pub cc_me: bool,
    pub unread: bool,
}

pub(super) enum Kind<'a> {
    Draft(&'a str),
    Failed(&'a str),
    Sending { id: &'a str, spinner: &'a str },
    Published(Published<'a>),
}

pub(super) struct Row<'a> {
    pub key: String,
    pub title: Cow<'a, str>,
    pub kind: Kind<'a>,
}

fn single_line(s: &str) -> Cow<'_, str> {
    if s.chars().any(char::is_control) {
        Cow::Owned(s.replace(char::is_control, " "))
    } else {
        Cow::Borrowed(s)
    }
}

impl<'a> Row<'a> {
    fn draft(reference: &'a str, title: &'a str) -> Self {
        Self {
            key: format!("draft:{reference}"),
            title: single_line(title),
            kind: Kind::Draft(reference),
        }
    }

    fn published(title: &'a str, mail: Published<'a>) -> Self {
        Self {
            key: format!("letter:{}", mail.id),
            title: single_line(title),
            kind: Kind::Published(mail),
        }
    }

    pub(super) fn view(&self) -> LetterView<'_> {
        LetterView {
            id: &self.key,
            title: &self.title,
            body: match &self.kind {
                Kind::Published(mail) => mail.body,
                _ => "",
            },
        }
    }

    pub(super) fn unread(&self) -> bool {
        matches!(&self.kind, Kind::Published(mail) if mail.unread)
    }

    pub(super) fn sender(&self) -> &str {
        match &self.kind {
            Kind::Published(mail) => &mail.from,
            _ => "",
        }
    }

    fn matches(&self, words: &[String]) -> bool {
        if words.is_empty() {
            return true;
        }
        let title = self.title.to_lowercase();
        let sender = self.sender().to_lowercase();
        words
            .iter()
            .all(|word| title.contains(word) || sender.contains(word))
    }
}

/// Session snapshot projected into display rows. Keys are isolated by source.
pub struct BoardRows<'a> {
    rows: Vec<Row<'a>>,
    pub(super) filter: Filter,
    pub(super) actor: Cow<'a, str>,
}

impl<'a> BoardRows<'a> {
    /// Place saved drafts before published letters in caller-supplied order.
    ///
    /// ```
    /// use synod::tui::bulletin::{BoardRows, DraftView, Bulletin, BoardAction};
    /// use crossterm::event::{Event, KeyCode};
    /// use ratatui::layout::Rect;
    /// let drafts = [DraftView { reference: "copy", title: "Outline" }];
    /// let rows = BoardRows::new(&drafts, &[]);
    /// let mut board = Bulletin::default();
    /// assert_eq!(board.handle(Event::Key(KeyCode::Enter.into()), Rect::new(0, 0, 60, 8), &rows),
    ///            Some(BoardAction::OpenDraft("copy")));
    /// ```
    pub fn new(drafts: &'a [DraftView<'a>], published: &[LetterView<'a>]) -> Self {
        let rows = drafts
            .iter()
            .map(|d| Row::draft(d.reference, d.title))
            .chain(published.iter().map(|l| {
                Row::published(
                    l.title,
                    Published {
                        id: l.id,
                        body: l.body,
                        from: "".into(),
                        to: "".into(),
                        from_me: false,
                        to_me: false,
                        cc_me: false,
                        unread: false,
                    },
                )
            }))
            .collect();
        Self {
            rows,
            filter: Filter::default(),
            actor: "".into(),
        }
    }

    pub(in crate::tui) fn local(
        actor: &'a str,
        roster: &[(&'a str, &'a str)],
        published: &'a [LetterRow],
        drafts: &'a [DraftRow],
        queue: &'a [DeliveryRow],
        spinner: &'a str,
        filter: Filter,
    ) -> Self {
        let names: HashMap<_, _> = roster.iter().copied().collect();
        let name = |id: &'a str| {
            single_line(
                names
                    .get(id)
                    .copied()
                    .filter(|s| !s.trim().is_empty())
                    .unwrap_or(id),
            )
        };
        let mut known: HashSet<_> = published.iter().map(|l| l.id.as_str()).collect();
        let mut busy = HashSet::new();
        let mut rows = Vec::new();
        for job in queue.iter().filter(|job| job.actor == actor) {
            busy.insert(job.reference.as_str());
            if !known.insert(&job.letter) {
                continue;
            }
            rows.push(Row {
                key: format!("letter:{}", job.letter),
                title: single_line(&job.title),
                kind: match job.state {
                    DeliveryState::Failed(..) => Kind::Failed(&job.reference),
                    _ => Kind::Sending {
                        id: &job.letter,
                        spinner,
                    },
                },
            });
        }
        rows.extend(
            drafts
                .iter()
                .filter(|d| !busy.contains(d.reference.as_str()))
                .map(|d| Row::draft(&d.reference, &d.title)),
        );
        rows.extend(published.iter().map(|l| {
            let active = !actor.is_empty();
            Row::published(
                &l.title,
                Published {
                    id: &l.id,
                    body: "",
                    from: name(&l.author),
                    to: name(&l.to),
                    from_me: l.author == actor,
                    to_me: active && l.to == actor,
                    cc_me: active && l.cc.iter().any(|id| id == actor),
                    unread: active && l.unread && l.author != actor,
                },
            )
        }));
        Self {
            rows,
            filter,
            actor: name(actor),
        }
    }

    pub(in crate::tui) fn sending(&self) -> bool {
        self.rows
            .iter()
            .any(|row| matches!(row.kind, Kind::Sending { .. }))
    }

    pub(super) fn matching(&self, terms: &Terms) -> Vec<&Row<'a>> {
        self.matching_in(self.filter, terms).collect()
    }

    pub(super) fn count(&self, filter: Filter, query: &str) -> usize {
        self.matching_in(filter, &Terms::new(query)).count()
    }

    fn matching_in(&self, filter: Filter, terms: &Terms) -> impl Iterator<Item = &Row<'a>> {
        self.rows
            .iter()
            .filter(move |row| filter.admits(row) && row.matches(terms.words()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn personal_scope_unions_addresses_then_intersects_unread() {
        let letter = |id: &str, author: &str, to: &str, cc: bool, unread| LetterRow {
            id: id.into(),
            title: id.into(),
            author: author.into(),
            to: to.into(),
            cc: if cc { vec!["me".into()] } else { vec![] },
            unread,
        };
        let letters = [
            letter("direct", "a", "me", false, true),
            letter("both", "b", "me", true, false),
            letter("copy", "b", "a", true, true),
            letter("other", "a", "b", false, false),
            letter("self", "me", "me", false, true),
        ];
        let drafts = [DraftRow {
            reference: "draft".into(),
            title: "direct".into(),
        }];
        let mut filter = Filter::default();
        let rows = BoardRows::local("me", &[], &letters, &drafts, &[], "*", filter);
        for (choice, count, label) in [
            (Choice::All, 6, "全部信件"),
            (Choice::To, 3, "发给我的"),
            (Choice::Cc, 4, "收件或抄送"),
            (Choice::To, 2, "抄送我的"),
            (Choice::Unread, 1, "未读抄送"),
            (Choice::To, 2, "未读收件或抄送"),
            (Choice::Cc, 1, "未读收件"),
            (Choice::To, 2, "只看未读"),
            (Choice::All, 6, "全部信件"),
        ] {
            filter.toggle(choice);
            assert_eq!(rows.count(filter, ""), count);
            assert_eq!(filter.label(), label);
        }
        filter.toggle(Choice::Cc);
        filter.toggle(Choice::Unread);
        assert!(filter.checked(Choice::Cc));
        assert!(filter.checked(Choice::Unread));
        assert!(!filter.checked(Choice::To));
        let inactive = BoardRows::local("", &[], &letters, &drafts, &[], "*", filter);
        assert_eq!(inactive.count(filter, ""), 0);
        let scoped = BoardRows::local("me", &[], &letters, &drafts, &[], "*", filter);
        assert!(scoped.matching(&Terms::new("direct")).is_empty());
        assert_eq!(scoped.matching(&Terms::new("COPY")).len(), 1);
        assert_eq!(rows.count(filter, "b COPY"), 1);
        assert_eq!(rows.count(filter, "both"), 0);
    }

    #[test]
    fn title_and_author_are_single_lines_and_matching_ignores_recipient_and_body() {
        let letters = [LetterRow {
            id: "one".into(),
            title: "Plot\nData".into(),
            author: "a".into(),
            to: "b".into(),
            cc: vec![],
            unread: false,
        }];
        let rows = BoardRows::local(
            "b",
            &[("a", "Émilie\tZ."), ("b", "Alicia")],
            &letters,
            &[],
            &[],
            "*",
            Filter::default(),
        );
        assert_eq!(
            rows.matching(&Terms::new("émilie DATA"))[0].title,
            "Plot Data"
        );
        assert!(rows.matching(&Terms::new("alicia")).is_empty());
        assert!(rows.matching(&Terms::new("hidden")).is_empty());
        assert!(rows.matching(&Terms::new("*")).is_empty());
        assert_eq!(rows.actor, "Alicia");
        assert!(!rows.sending());
        let fallback = BoardRows::local(
            "b",
            &[("a", "  ")],
            &letters,
            &[],
            &[],
            "*",
            Filter::default(),
        );
        assert_eq!(fallback.matching(&Terms::new("a")).len(), 1);
        assert_eq!(fallback.actor, "b");
    }
}
