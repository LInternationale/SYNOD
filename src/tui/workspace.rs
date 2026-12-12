//! One workspace request at a time. The target belongs to the request, not the cursor.
mod preview;

use crate::session::{
    protocol::{BackgroundWrite, Reply, Request, SyncAction, WorkAction, WorkResult},
    transport::{Client, PendingReply},
};
use crossterm::event::{Event, KeyCode, KeyEventKind, MouseEventKind};
use ratatui::{
    layout::{Position, Rect},
    text::Span,
};
use std::{borrow::Cow, io, path::Path};

pub(super) fn move_in_tree(
    event: &Event,
    tree: Rect,
    focused: bool,
    count: usize,
    current: usize,
) -> Option<usize> {
    let last = count.checked_sub(1)?;
    let page = usize::from(tree.height.max(1));
    let index = match event {
        Event::Key(k) if focused && k.kind == KeyEventKind::Press => match k.code {
            KeyCode::Home => 0,
            KeyCode::End => last,
            KeyCode::PageUp => current.saturating_sub(page),
            KeyCode::PageDown => current.saturating_add(page),
            _ => return None,
        },
        Event::Mouse(m) if tree.contains(Position::new(m.column, m.row)) => match m.kind {
            MouseEventKind::ScrollDown => current.saturating_add(3),
            MouseEventKind::ScrollUp => current.saturating_sub(3),
            _ => return None,
        },
        _ => return None,
    };
    Some(index.min(last))
}

pub(super) fn fit_hint(hint: &str, width: u16) -> &str {
    let width = usize::from(width);
    let mut visible = hint;
    while Span::raw(visible).width() > width {
        let Some((prefix, _)) = visible.rsplit_once("    ") else {
            return "";
        };
        visible = prefix;
    }
    visible
}

pub(super) trait Ticket: Sized {
    fn start(state: &Path, request: Request) -> io::Result<Self>;
    fn receive(&mut self) -> io::Result<Option<Reply>>;
}

impl Ticket for PendingReply {
    fn start(state: &Path, request: Request) -> io::Result<Self> {
        Client::connect(state)?.submit(request)
    }

    fn receive(&mut self) -> io::Result<Option<Reply>> {
        self.try_receive()
    }
}

pub(super) enum Operation {
    Save,
    Submit,
    SaveAndSubmit,
    Defer,
    Preview,
    Apply(preview::Approved),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Save,
    Submit,
    SaveAndSubmit,
    Defer,
    Preview,
    Apply,
}

impl Operation {
    fn request(self, space: String) -> (Step, Request) {
        let (step, action) = match self {
            Self::Save => {
                return (
                    Step::Save,
                    Request::Background(BackgroundWrite::Workspace(space)),
                );
            }
            Self::Submit => (Step::Submit, WorkAction::Submit),
            Self::SaveAndSubmit => (Step::SaveAndSubmit, WorkAction::SaveAndSubmit),
            Self::Defer => (Step::Defer, WorkAction::Defer),
            Self::Preview => {
                return (
                    Step::Preview,
                    Request::SpaceSync {
                        space,
                        action: SyncAction::RefreshPreview,
                    },
                );
            }
            Self::Apply(plan) => {
                return (
                    Step::Apply,
                    Request::SpaceSync {
                        space,
                        action: SyncAction::Apply(plan.into_preview()),
                    },
                );
            }
        };
        (step, Request::WorkspaceAction { space, action })
    }
}

pub(super) enum Question {
    SaveBeforeSubmit,
    Conflict,
    Changes(preview::Changes),
}

pub(super) enum Outcome {
    Stay,
    Refresh,
    Ask(String, Question),
    Leave,
    Quit,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum After {
    Browse,
    Leave,
    Quit,
}

struct Waiting<T> {
    space: String,
    step: Step,
    ticket: T,
    after: After,
}

enum State<T> {
    Ready(String),
    Busy(Waiting<T>),
}

pub(super) struct Workspace<'a, T = PendingReply> {
    root: &'a Path,
    state: State<T>,
}

impl<'a, T: Ticket> Workspace<'a, T> {
    pub(super) fn new(root: &'a Path) -> Self {
        Self {
            root,
            state: State::Ready(String::new()),
        }
    }

    pub(super) fn busy(&self) -> bool {
        matches!(self.state, State::Busy(_))
    }

    pub(super) fn message(&mut self, text: impl Into<String>) {
        if let State::Ready(message) = &mut self.state {
            *message = text.into().replace(char::is_control, " ");
        }
    }

    pub(super) fn feedback(&self) -> Cow<'_, str> {
        match &self.state {
            State::Ready(message) => Cow::Borrowed(message),
            State::Busy(job) => {
                let label = match job.after {
                    After::Quit => "完成后退出 · 再按 Ctrl+C 强制退出",
                    After::Leave => "完成后返回",
                    After::Browse => match job.step {
                        Step::Save => "正在保存工作",
                        Step::Submit => "正在提交工作",
                        Step::SaveAndSubmit => "正在保存并提交",
                        Step::Defer => "正在推迟提交",
                        Step::Preview => "正在检查更新",
                        Step::Apply => "正在应用更新",
                    },
                };
                Cow::Owned(format!(
                    "{label} · {}",
                    job.space.replace(char::is_control, " ")
                ))
            }
        }
    }

    pub(super) fn hint(&self) -> Option<&'static str> {
        let State::Busy(job) = &self.state else {
            return None;
        };
        Some(match job.after {
            After::Leave => "esc · 继续浏览",
            After::Quit => "esc · 取消退出",
            After::Browse if job.step == Step::Preview => "esc · 返回    ↑↓ · 浏览",
            After::Browse => "esc · 完成后返回    ↑↓ · 浏览",
        })
    }

    pub(super) fn start(&mut self, space: String, operation: Operation) {
        if self.busy() {
            return;
        }
        let (step, request) = operation.request(space.clone());
        match T::start(self.root, request) {
            Ok(ticket) => {
                self.state = State::Busy(Waiting {
                    space,
                    step,
                    ticket,
                    after: After::Browse,
                })
            }
            Err(e) => self.error(&space, e),
        }
    }

    fn error(&mut self, space: &str, e: io::Error) {
        self.message(format!("操作未确认 · {space} · {e}"));
    }

    pub(super) fn resume(&mut self) {
        if let State::Busy(job) = &mut self.state {
            job.after = After::Browse;
        }
    }

    pub(super) fn escape(&mut self) -> bool {
        let State::Busy(job) = &mut self.state else {
            return true;
        };
        if job.step == Step::Preview {
            return true;
        }
        job.after = if job.after == After::Browse {
            After::Leave
        } else {
            After::Browse
        };
        false
    }

    pub(super) fn defer_quit(&mut self) -> bool {
        if let State::Busy(job) = &mut self.state
            && job.step != Step::Preview
            && job.after != After::Quit
        {
            job.after = After::Quit;
            true
        } else {
            false
        }
    }

    pub(super) fn poll(&mut self) -> Outcome {
        let previous = std::mem::replace(&mut self.state, State::Ready(String::new()));
        let State::Busy(mut job) = previous else {
            self.state = previous;
            return Outcome::Stay;
        };
        let reply = match job.ticket.receive() {
            Ok(Some(reply)) => reply,
            Ok(None) => {
                self.state = State::Busy(job);
                return Outcome::Stay;
            }
            Err(e) => {
                self.error(&job.space, e);
                return Outcome::Refresh;
            }
        };
        let Waiting {
            space, step, after, ..
        } = job;
        let note = match (step, reply) {
            (Step::Save, Reply::Committed) => "已在个人分支提交",
            (Step::Save, Reply::Work(WorkResult::Saved)) => "已保存工作",
            (Step::Submit | Step::SaveAndSubmit, Reply::Work(WorkResult::Published)) => {
                "已提交到共享工作区"
            }
            (Step::Submit, Reply::Work(WorkResult::Dirty)) => {
                if after == After::Browse {
                    return Outcome::Ask(space, Question::SaveBeforeSubmit);
                }
                "已取消本次提交"
            }
            (Step::Submit | Step::SaveAndSubmit, Reply::Work(WorkResult::Conflict)) => {
                return Outcome::Ask(space, Question::Conflict);
            }
            (Step::Defer, Reply::Work(WorkResult::Deferred)) => "已推迟提交",
            (Step::Preview, Reply::SpaceSync(plan)) => {
                if !plan.paths.is_empty() || !plan.conflicts.is_empty() {
                    return Outcome::Ask(space, Question::Changes(preview::Changes::new(plan)));
                }
                "已是最新版本"
            }
            (Step::Apply, Reply::SpaceSync(plan)) => {
                if !plan.conflicts.is_empty() || !plan.paths.is_empty() {
                    self.message(format!("更新未完成 · {space} · 请重新预览"));
                    return Outcome::Refresh;
                }
                "已应用更新"
            }
            _ => {
                self.error(&space, io::Error::other("Unexpected workspace receipt"));
                return Outcome::Refresh;
            }
        };
        self.message(format!("{note} · {space}"));
        match after {
            After::Browse => Outcome::Refresh,
            After::Leave => Outcome::Leave,
            After::Quit => Outcome::Quit,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::git::workspace_sync::{Mode, Preview};
    use crossterm::event::{KeyModifiers, MouseEvent};

    struct Fake {
        request: Request,
        reply: Option<io::Result<Reply>>,
    }

    impl Ticket for Fake {
        fn start(state: &Path, request: Request) -> io::Result<Self> {
            if state == Path::new("offline") {
                return Err(io::ErrorKind::NotConnected.into());
            }
            Ok(Self {
                request,
                reply: None,
            })
        }

        fn receive(&mut self) -> io::Result<Option<Reply>> {
            self.reply.take().transpose()
        }
    }

    type Page = Workspace<'static, Fake>;

    fn page() -> Page {
        Page::new(Path::new("state"))
    }

    fn pending_request(page: &Page) -> io::Result<serde_json::Value> {
        match &page.state {
            State::Busy(job) => Ok(serde_json::to_value(&job.ticket.request)?),
            State::Ready(_) => Ok(serde_json::Value::Null),
        }
    }

    fn answer(page: &mut Page, reply: io::Result<Reply>) -> Outcome {
        if let State::Busy(job) = &mut page.state {
            job.ticket.reply = Some(reply);
        }
        page.poll()
    }

    fn plan() -> Preview {
        Preview {
            revision: "main-1".into(),
            paths: vec!["chart.pdf".into()],
            conflicts: vec![],
            dirty: true,
            mode: Mode::Manual,
        }
    }

    #[test]
    fn saving_keeps_the_first_target_and_waits_for_a_local_receipt() -> io::Result<()> {
        let mut p = page();
        assert!(!p.busy());
        assert!(p.hint().is_none());
        assert!(matches!(p.poll(), Outcome::Stay));
        assert!(p.escape());
        assert!(!p.defer_quit());
        p.resume();
        p.start("paper".into(), Operation::Save);
        p.start("code".into(), Operation::Submit);
        p.message("ignored");
        assert!(p.feedback().contains("保存工作 · paper"));
        assert!(matches!(p.poll(), Outcome::Stay));
        assert_eq!(
            pending_request(&p)?,
            serde_json::json!({"Background": {"Workspace": "paper"}})
        );
        assert!(p.hint().is_some());
        assert!(!p.escape());
        assert!(p.hint().unwrap_or_default().contains("继续"));
        assert!(p.feedback().contains("返回"));
        assert!(!p.escape());
        assert!(p.defer_quit());
        assert!(p.hint().unwrap_or_default().contains("取消退出"));
        assert!(p.feedback().contains("强制退出"));
        assert!(!p.defer_quit());
        p.resume();
        assert!(matches!(
            answer(&mut p, Ok(Reply::Committed)),
            Outcome::Refresh
        ));
        assert!(p.feedback().contains("个人分支提交 · paper"));
        assert!(!p.busy());
        assert!(pending_request(&p)?.is_null());
        p.start("code".into(), Operation::Save);
        assert!(p.defer_quit());
        assert!(matches!(
            answer(&mut p, Ok(Reply::Work(WorkResult::Saved))),
            Outcome::Quit
        ));
        Ok(())
    }

    #[test]
    fn dirty_and_conflict_decisions_are_bound_to_the_original_space() -> io::Result<()> {
        let mut p = page();
        p.start("code".into(), Operation::Submit);
        assert!(p.feedback().contains("提交工作"));
        let Outcome::Ask(space, Question::SaveBeforeSubmit) =
            answer(&mut p, Ok(Reply::Work(WorkResult::Dirty)))
        else {
            return Err(io::Error::other("Missing dirty-workspace decision"));
        };
        assert_eq!(space, "code");
        p.start(space, Operation::SaveAndSubmit);
        assert!(p.feedback().contains("保存并提交"));
        p.escape();
        let Outcome::Ask(space, Question::Conflict) =
            answer(&mut p, Ok(Reply::Work(WorkResult::Conflict)))
        else {
            return Err(io::Error::other("Expected a conflict review"));
        };
        assert_eq!(space, "code");
        p.start(space, Operation::Defer);
        assert!(p.feedback().contains("推迟提交"));
        assert!(matches!(
            answer(&mut p, Ok(Reply::Work(WorkResult::Deferred))),
            Outcome::Refresh
        ));
        p.start("paper".into(), Operation::Submit);
        p.escape();
        assert!(matches!(
            answer(&mut p, Ok(Reply::Work(WorkResult::Dirty))),
            Outcome::Leave
        ));
        p.start("paper".into(), Operation::Submit);
        assert!(matches!(
            answer(&mut p, Ok(Reply::Work(WorkResult::Published))),
            Outcome::Refresh
        ));
        assert!(p.feedback().contains("共享工作区 · paper"));
        Ok(())
    }

    #[test]
    fn update_requires_the_exact_confirmed_plan_and_checks_the_remaining_paths() -> io::Result<()> {
        let mut p = page();
        p.start("paper".into(), Operation::Preview);
        assert!(p.escape());
        assert!(!p.defer_quit());
        assert!(p.hint().is_some());
        assert!(p.feedback().contains("检查更新"));
        let mut empty = plan();
        empty.paths.clear();
        assert!(matches!(
            answer(&mut p, Ok(Reply::SpaceSync(empty.clone()))),
            Outcome::Refresh
        ));
        assert!(p.feedback().contains("最新版本"));
        let mut conflict = plan();
        conflict.conflicts = conflict.paths.clone();
        for reply in [plan(), conflict, empty.clone()] {
            p.start("paper".into(), Operation::Preview);
            let Outcome::Ask(space, Question::Changes(changes)) =
                answer(&mut p, Ok(Reply::SpaceSync(plan())))
            else {
                return Err(io::Error::other("Expected changed paths"));
            };
            assert_eq!(space, "paper");
            let approved = changes
                .handle(Event::Key(KeyCode::F(2).into()))
                .break_value()
                .flatten()
                .expect("confirmed plan");
            p.start(space, Operation::Apply(approved));
            assert!(p.feedback().contains("应用更新"));
            assert_eq!(
                pending_request(&p)?,
                serde_json::json!({
                    "SpaceSync": {"space": "paper", "action": {"Apply": plan()}}
                })
            );
            let success = reply.paths.is_empty();
            assert!(matches!(
                answer(&mut p, Ok(Reply::SpaceSync(reply))),
                Outcome::Refresh
            ));
            assert_eq!(p.feedback().contains("已应用更新"), success);
            assert_eq!(p.feedback().contains("重新预览"), !success);
        }
        p.start("code".into(), Operation::Preview);
        empty.conflicts.push("a".into());
        assert!(matches!(
            answer(&mut p, Ok(Reply::SpaceSync(empty))),
            Outcome::Ask(_, Question::Changes(_))
        ));
        Ok(())
    }

    #[test]
    fn failures_keep_the_page_and_never_claim_success_after_an_unrelated_reply() {
        let mut disconnected = Page::new(Path::new("offline"));
        disconnected.start("code".into(), Operation::Submit);
        assert!(!disconnected.busy());
        assert!(matches!(
            answer(&mut disconnected, Ok(Reply::Committed)),
            Outcome::Stay
        ));
        assert!(disconnected.feedback().contains("未确认"));
        let mut p = page();
        for reply in [Err(io::Error::other("link\nlost")), Ok(Reply::Committed)] {
            p.start("code".into(), Operation::Submit);
            p.defer_quit();
            assert!(matches!(answer(&mut p, reply), Outcome::Refresh));
            assert!(!p.feedback().contains(char::is_control));
            assert!(p.feedback().contains("未确认"));
        }
    }

    #[test]
    fn paging_is_scoped_to_the_visible_tree_and_clamped() {
        let tree = Rect::new(1, 3, 8, 4);
        let key = |code: KeyCode| Event::Key(code.into());
        let mouse = |kind, column| {
            Event::Mouse(MouseEvent {
                kind,
                column,
                row: 4,
                modifiers: KeyModifiers::NONE,
            })
        };
        for (code, expected) in [
            (KeyCode::Home, 0),
            (KeyCode::End, 9),
            (KeyCode::PageDown, 9),
            (KeyCode::PageUp, 2),
        ] {
            assert_eq!(move_in_tree(&key(code), tree, true, 10, 6), Some(expected));
        }
        assert_eq!(
            move_in_tree(&key(KeyCode::PageUp), Rect::default(), true, 1, 0),
            Some(0)
        );
        assert_eq!(move_in_tree(&key(KeyCode::Home), tree, false, 10, 6), None);
        let release = crossterm::event::KeyEvent::new_with_kind(
            KeyCode::End,
            KeyModifiers::NONE,
            KeyEventKind::Release,
        );
        assert_eq!(move_in_tree(&Event::Key(release), tree, true, 10, 6), None);
        assert_eq!(move_in_tree(&key(KeyCode::End), tree, true, 0, 0), None);
        assert_eq!(move_in_tree(&key(KeyCode::Enter), tree, true, 10, 0), None);
        assert_eq!(
            move_in_tree(&mouse(MouseEventKind::ScrollDown, 2), tree, false, 5, 3),
            Some(4)
        );
        assert_eq!(
            move_in_tree(&mouse(MouseEventKind::ScrollUp, 2), tree, true, 5, 1),
            Some(0)
        );
        assert_eq!(
            move_in_tree(&mouse(MouseEventKind::ScrollDown, 0), tree, true, 5, 1),
            None
        );
        assert_eq!(
            move_in_tree(&mouse(MouseEventKind::Moved, 1), tree, true, 5, 1),
            None
        );
        assert_eq!(fit_hint("abc    def    ghi", 10), "abc    def");
        assert_eq!(fit_hint("↑↓ · 浏览", 1), "");
    }
}
