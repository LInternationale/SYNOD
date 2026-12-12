//! Published letters remain readable while the session prepares a task commit.
mod view;

use crate::{
    application::letters::{ChecklistChange, PublishedLetter, TaskChange},
    session::protocol::Reply,
};
use std::{collections::BTreeMap, io};
use view::Cursor;

pub(super) trait TaskSession {
    type Ticket;
    fn submit(&mut self, id: &str, change: &TaskChange) -> io::Result<Self::Ticket>;
    fn receive(&mut self, ticket: &mut Self::Ticket) -> io::Result<Option<Reply>>;
    fn refreshed(&mut self, id: &str) -> io::Result<Option<PublishedLetter>>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Stay,
    Leave,
    Quit,
    Pick,
    Footer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Target {
    Completion,
    Line(usize),
}

struct Check {
    submitted: bool,
    shown: bool,
}

impl Check {
    fn new(value: bool) -> Self {
        Self {
            submitted: value,
            shown: value,
        }
    }

    fn dirty(&self) -> bool {
        self.shown != self.submitted
    }
}

fn checks(letter: &PublishedLetter) -> BTreeMap<Target, Check> {
    std::iter::once((Target::Completion, Check::new(letter.completed)))
        .chain(
            letter
                .checklist
                .iter()
                .map(|item| (Target::Line(item.line), Check::new(item.checked))),
        )
        .collect()
}

fn reflected(change: &TaskChange, letter: &PublishedLetter) -> bool {
    match change {
        TaskChange::Completion(value) => letter.completed == *value,
        TaskChange::Checklist(change) => letter
            .checklist
            .iter()
            .any(|item| item.line == change.line && item.checked == change.checked),
        TaskChange::Subtasks { selected, .. } => letter.dependencies == *selected,
    }
}

fn checkbox(change: &TaskChange) -> Option<(Target, bool)> {
    match change {
        TaskChange::Completion(value) => Some((Target::Completion, *value)),
        TaskChange::Checklist(item) => Some((Target::Line(item.line), item.checked)),
        TaskChange::Subtasks { .. } => None,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum After {
    Read,
    Return,
    Exit,
}

enum Receipt {
    Local,
    AlreadyApplied,
}

enum Update<T> {
    Ready,
    Waiting {
        ticket: T,
        change: TaskChange,
        after: After,
    },
    Checking(TaskChange, Receipt),
    Synced,
    Unconfirmed(String),
}

pub(super) struct Reader<T> {
    pub(super) letter: PublishedLetter,
    checks: BTreeMap<Target, Check>,
    update: Update<T>,
    cursor: Cursor,
}

impl<T> Reader<T> {
    pub(super) fn open(letter: PublishedLetter) -> Self {
        Self {
            checks: checks(&letter),
            letter,
            update: Update::Ready,
            cursor: Cursor::default(),
        }
    }

    pub(super) fn waiting(&self) -> bool {
        matches!(self.update, Update::Waiting { .. })
    }

    fn staged(&self) -> bool {
        let pending = match &self.update {
            Update::Waiting { change, .. } => checkbox(change),
            _ => None,
        };
        self.checks.iter().any(|(target, check)| match pending {
            Some((sent, value)) if sent == *target => check.shown != value,
            _ => check.dirty(),
        })
    }

    fn notice(&self) -> &str {
        match &self.update {
            Update::Waiting { after, .. } => match after {
                After::Read if self.staged() => "正在提交 · 另有勾选未提交",
                After::Read => "正在提交 · 可继续勾选",
                After::Return => "提交后返回 · Esc 继续阅读",
                After::Exit => "提交后退出 · 再按 Ctrl+C 强制退出",
            },
            Update::Unconfirmed(message) => message,
            Update::Checking(_, _) if self.staged() => "另有勾选未提交 · 等待同步",
            Update::Checking(_, Receipt::Local) => "已在本机提交 · 等待同步",
            Update::Checking(_, Receipt::AlreadyApplied) => "正在核对任务状态",
            _ if self.staged() => "有未提交的勾选",
            Update::Ready => "",
            Update::Synced => "任务已同步",
        }
    }

    pub(super) fn interrupt(&mut self) -> Action {
        match &mut self.update {
            Update::Waiting { after, .. } if *after != After::Exit => {
                *after = After::Exit;
                Action::Stay
            }
            _ => Action::Quit,
        }
    }

    fn escape(&mut self) -> Action {
        if let Update::Waiting { after, .. } = &mut self.update {
            *after = if *after == After::Read {
                After::Return
            } else {
                After::Read
            };
            Action::Stay
        } else {
            Action::Leave
        }
    }

    pub(super) fn resume(&mut self) {
        if let Update::Waiting { after, .. } = &mut self.update {
            *after = After::Read;
        }
    }

    fn toggle(&mut self, target: Target) {
        if let Some(check) = self.checks.get_mut(&target) {
            check.shown = !check.shown;
            if matches!(self.update, Update::Synced | Update::Unconfirmed(_)) {
                self.update = Update::Ready;
            }
        }
    }

    fn submit_check(&mut self, target: Target, session: &mut impl TaskSession<Ticket = T>) {
        let Some(check) = self.checks.get(&target).filter(|check| check.dirty()) else {
            return;
        };
        let change = match target {
            Target::Completion => TaskChange::Completion(check.shown),
            Target::Line(line) => TaskChange::Checklist(ChecklistChange {
                line,
                checked: check.shown,
            }),
        };
        self.submit(change, session);
    }

    pub(super) fn subtasks(
        &mut self,
        selected: Vec<String>,
        session: &mut impl TaskSession<Ticket = T>,
    ) {
        if selected != self.letter.dependencies {
            self.submit(
                TaskChange::Subtasks {
                    selected,
                    observed: self.letter.dependencies.clone(),
                },
                session,
            );
        }
    }

    fn submit(&mut self, change: TaskChange, session: &mut impl TaskSession<Ticket = T>) {
        if self.waiting() {
            return;
        }
        self.update = match session.submit(&self.letter.id, &change) {
            Ok(ticket) => Update::Waiting {
                ticket,
                change,
                after: After::Read,
            },
            Err(e) => unconfirmed(e),
        };
    }

    // A receipt advances only the submitted value, never a later toggle.
    fn acknowledge(&mut self, change: &TaskChange) {
        if let Some((target, checked)) = checkbox(change)
            && let Some(check) = self.checks.get_mut(&target)
        {
            check.submitted = checked;
        } else if let TaskChange::Subtasks { selected, .. } = change {
            self.letter.dependencies.clone_from(selected);
        }
    }

    fn refresh(&mut self, mut letter: PublishedLetter, change: &TaskChange) {
        if letter.id != self.letter.id {
            self.update = Update::Unconfirmed("未找到对应的信件".into());
            return;
        }
        let mut next = checks(&letter);
        for (target, check) in &mut next {
            if let Some(previous) = self.checks.get(target).filter(|check| check.dirty()) {
                check.shown = previous.shown;
            }
        }
        self.checks = next;
        if letter.attachment_names.is_none() {
            letter.attachment_names = self.letter.attachment_names.take();
        }
        self.update = if reflected(change, &letter) {
            Update::Synced
        } else {
            Update::Unconfirmed("提交未确认 · 已显示最新状态".into())
        };
        self.letter = letter;
    }

    pub(super) fn poll(&mut self, session: &mut impl TaskSession<Ticket = T>) -> Action {
        match std::mem::replace(&mut self.update, Update::Ready) {
            Update::Waiting {
                mut ticket,
                change,
                after,
            } => match session.receive(&mut ticket) {
                Ok(None) => {
                    self.update = Update::Waiting {
                        ticket,
                        change,
                        after,
                    }
                }
                Ok(Some(reply @ (Reply::Committed | Reply::Ready))) => {
                    self.acknowledge(&change);
                    let receipt = if matches!(reply, Reply::Committed) {
                        Receipt::Local
                    } else {
                        Receipt::AlreadyApplied
                    };
                    self.update = Update::Checking(change, receipt);
                    return match after {
                        After::Read => Action::Stay,
                        After::Return => Action::Leave,
                        After::Exit => Action::Quit,
                    };
                }
                Ok(Some(_)) => self.update = unconfirmed(io::Error::other("Missing task receipt")),
                Err(e) => self.update = unconfirmed(e),
            },
            Update::Checking(change, receipt) => match session.refreshed(&self.letter.id) {
                Ok(Some(letter)) => self.refresh(letter, &change),
                Ok(None) => self.update = Update::Checking(change, receipt),
                Err(e) => self.update = unconfirmed(e),
            },
            other => self.update = other,
        }
        Action::Stay
    }
}

fn unconfirmed<T>(e: io::Error) -> Update<T> {
    let message = e.to_string().replace(char::is_control, " ");
    Update::Unconfirmed(format!("提交未确认 · {message}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::letters::checklist;

    #[derive(Default)]
    pub(super) struct Session {
        pub(super) sent: Vec<TaskChange>,
        pub(super) reply: Option<io::Result<Reply>>,
        pub(super) refreshed: Option<io::Result<PublishedLetter>>,
        unavailable: bool,
    }

    impl TaskSession for Session {
        type Ticket = usize;
        fn submit(&mut self, id: &str, change: &TaskChange) -> io::Result<usize> {
            assert_eq!(id, "issue");
            if self.unavailable {
                return Err(io::ErrorKind::NotConnected.into());
            }
            self.sent.push(change.clone());
            Ok(self.sent.len())
        }

        fn receive(&mut self, ticket: &mut usize) -> io::Result<Option<Reply>> {
            assert_eq!(*ticket, self.sent.len());
            self.reply.take().transpose()
        }

        fn refreshed(&mut self, id: &str) -> io::Result<Option<PublishedLetter>> {
            assert_eq!(id, "issue");
            self.refreshed.take().transpose()
        }
    }

    pub(super) fn letter(body: &str) -> PublishedLetter {
        PublishedLetter {
            id: "issue".into(),
            title: "Review".into(),
            author: "a".into(),
            to: "b".into(),
            cc: vec!["c".into()],
            references: vec!["ref".into()],
            dependencies: vec![],
            progress: 0,
            progress_done: 0,
            progress_total: 1 + checklist(body).len(),
            completed: false,
            checklist: checklist(body),
            unread: false,
            events: vec![],
            body: body.into(),
            attachment_names: Some(vec!["graph.png".into()]),
        }
    }

    fn waiting() -> (Reader<usize>, Session) {
        let mut r = Reader::open(letter("- [ ] Review"));
        let mut s = Session::default();
        r.toggle(Target::Completion);
        r.submit_check(Target::Completion, &mut s);
        (r, s)
    }

    #[test]
    fn only_the_submitted_choice_advances_and_later_toggles_survive() {
        let (mut r, mut s) = waiting();
        let main = Target::Completion;
        let first = Target::Line(0);
        assert!(r.waiting());
        r.submit_check(main, &mut s);
        assert!(!r.staged());
        r.toggle(main);
        assert!(r.notice().contains("另有勾选未提交"));
        r.toggle(main);
        assert!(!r.staged());
        r.toggle(main);
        r.toggle(first);
        r.submit_check(first, &mut s);
        assert_eq!(r.poll(&mut s), Action::Stay);
        assert_eq!(s.sent.len(), 1);
        assert!(matches!(s.sent[0], TaskChange::Completion(true)));
        s.reply = Some(Ok(Reply::Committed));
        assert_eq!(r.poll(&mut s), Action::Stay);
        assert!(!r.waiting());
        assert!(!r.checks[&main].shown);
        assert!(r.checks[&first].shown);
        assert!(r.checks.values().all(Check::dirty));
        assert_eq!(r.poll(&mut s), Action::Stay);
        assert!(r.notice().contains("另有勾选未提交"));

        let mut newer = letter("- [ ] Review\n- [x] Other");
        newer.completed = true;
        newer.attachment_names = None;
        s.refreshed = Some(Ok(newer));
        r.poll(&mut s);
        assert_eq!(r.notice(), "有未提交的勾选");
        assert_eq!(r.letter.attachment_names.unwrap_or_default(), ["graph.png"]);
        assert!(!r.checks[&main].shown);
        assert!(r.checks[&first].shown);
        assert!(r.checks[&Target::Line(1)].shown);
    }

    #[test]
    fn stale_input_does_not_apply_to_a_different_checklist_line() {
        let mut r = Reader::<usize>::open(letter("- [ ] First\n- [ ] Second"));
        let stale = Target::Line(2);
        r.toggle(stale);
        r.acknowledge(&TaskChange::Checklist(ChecklistChange {
            line: 2,
            checked: true,
        }));
        assert!(!r.staged());
        assert!(!reflected(
            &TaskChange::Checklist(ChecklistChange {
                line: 3,
                checked: false
            }),
            &r.letter,
        ));
        r.toggle(Target::Line(0));
        let mut s = Session::default();
        r.submit_check(Target::Line(0), &mut s);
        r.toggle(Target::Line(1));
        assert!(r.staged());
        assert_eq!(s.sent.len(), 1);
    }

    #[test]
    fn no_op_receipts_and_global_status_cannot_confirm_a_different_update() {
        let mut r = Reader::open(letter("A\n- [ ] B"));
        let mut s = Session::default();
        let line = Target::Line(1);
        r.submit_check(line, &mut s);
        assert!(s.sent.is_empty());
        r.toggle(line);
        r.submit_check(line, &mut s);
        assert!(matches!(
            s.sent[0],
            TaskChange::Checklist(ChecklistChange {
                line: 1,
                checked: true
            })
        ));
        s.reply = Some(Ok(Reply::Ready));
        r.poll(&mut s);
        assert!(r.notice().contains("核对"));
        s.refreshed = Some(Ok(letter("A\n- [ ] B")));
        r.poll(&mut s);
        assert!(r.notice().contains("未确认"));
        assert!(!r.checks[&line].shown);
        r.toggle(line);
        r.submit_check(line, &mut s);
        s.reply = Some(Ok(Reply::Committed));
        r.poll(&mut s);
        s.refreshed = Some(Ok(letter("A\n- [x] B")));
        r.poll(&mut s);
        assert_eq!(r.notice(), "任务已同步");
        assert_eq!(r.escape(), Action::Leave);
        assert_eq!(r.interrupt(), Action::Quit);
    }

    #[test]
    fn dependencies_keep_the_observed_set_and_ignore_unchanged_selections() {
        let mut r = Reader::open(letter(""));
        let mut s = Session::default();
        r.subtasks(vec![], &mut s);
        assert!(s.sent.is_empty());
        r.subtasks(vec!["other".into()], &mut s);
        s.reply = Some(Ok(Reply::Committed));
        r.poll(&mut s);
        assert_eq!(r.letter.dependencies, ["other"]);
        let mut synced = letter("");
        synced.dependencies = vec!["other".into()];
        s.refreshed = Some(Ok(synced));
        r.poll(&mut s);
        assert_eq!(r.notice(), "任务已同步");
        r.subtasks(vec![], &mut s);
        assert!(
            matches!(&s.sent[1], TaskChange::Subtasks { selected, observed }
            if selected.is_empty() && observed == &["other"])
        );
        s.reply = Some(Ok(Reply::Committed));
        r.poll(&mut s);
        let mut wrong = letter("");
        wrong.id = "another".into();
        s.refreshed = Some(Ok(wrong));
        r.poll(&mut s);
        assert_eq!(r.letter.id, "issue");
        assert!(r.notice().contains("未找到"));
    }

    #[test]
    fn deferred_actions_can_be_cancelled_or_completed_at_the_local_receipt() {
        for action in [Action::Leave, Action::Quit] {
            let (mut r, mut s) = waiting();
            assert_eq!(r.escape(), Action::Stay);
            assert!(r.notice().contains("返回"));
            assert_eq!(r.escape(), Action::Stay);
            assert!(r.notice().contains("可继续勾选"));
            assert_eq!(r.interrupt(), Action::Stay);
            assert!(r.notice().contains("退出"));
            assert_eq!(r.interrupt(), Action::Quit);
            if action == Action::Leave {
                r.resume();
                r.escape();
            }
            s.reply = Some(Ok(Reply::Committed));
            assert_eq!(r.poll(&mut s), action);
            assert_eq!(r.escape(), Action::Leave);
        }
    }

    #[test]
    fn failures_cancel_navigation_keep_choices_and_sanitize_diagnostics() {
        for reply in [Err(io::Error::other("lost\nreply\x1b")), Ok(Reply::Queued)] {
            let (mut r, mut s) = waiting();
            r.interrupt();
            s.reply = Some(reply);
            assert_eq!(r.poll(&mut s), Action::Stay);
            assert!(r.notice().contains("未确认"));
            assert!(!r.notice().contains(char::is_control));
            assert!(r.checks[&Target::Completion].dirty());
            s.unavailable = true;
            r.submit_check(Target::Completion, &mut s);
            assert!(r.notice().contains("未确认"));
            assert!(!r.waiting());
            s.unavailable = false;
            r.submit_check(Target::Completion, &mut s);
            s.reply = Some(Ok(Reply::Committed));
            r.poll(&mut s);
            s.refreshed = Some(Err(io::ErrorKind::BrokenPipe.into()));
            r.poll(&mut s);
            assert!(r.notice().contains("未确认"));
            assert_eq!(r.poll(&mut s), Action::Stay);
        }
    }
}
