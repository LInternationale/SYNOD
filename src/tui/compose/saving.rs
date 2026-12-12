//! Keep editing while the session prepares a local Git commit.
use super::Editor;
use crate::session::{
    protocol::{BackgroundWrite, Draft, Reply, Request},
    transport::{Client, PendingReply},
};
use std::{io, path::Path};

pub(in crate::tui) trait DraftSave: Sized {
    fn submit(root: &Path, draft: Draft) -> io::Result<Self>;
    fn receive(&mut self) -> io::Result<Option<Reply>>;
}

impl DraftSave for PendingReply {
    fn submit(root: &Path, draft: Draft) -> io::Result<Self> {
        Client::connect(root)?.submit(Request::Background(BackgroundWrite::Draft(draft)))
    }

    fn receive(&mut self) -> io::Result<Option<Reply>> {
        self.try_receive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::tui) enum AfterSave {
    Edit,
    Leave,
    ConfirmSend,
    Quit,
}

struct Saving<R> {
    reply: R,
    next: Option<Draft>,
    after: AfterSave,
}

enum Feedback {
    None,
    Committed,
    Synced,
    LocalOnly,
    QuitCancelled,
    Error(String),
}

pub(in crate::tui) struct Composer<'a, R = PendingReply> {
    pub(in crate::tui) letter: Editor<Draft>,
    root: &'a Path,
    saving: Option<Saving<R>>,
    feedback: Feedback,
}

impl<'a, R: DraftSave> Composer<'a, R> {
    pub(in crate::tui) fn open(root: &'a Path, snapshot: Draft) -> Self {
        Self {
            root,
            letter: Editor::open(snapshot),
            saving: None,
            feedback: Feedback::None,
        }
    }

    pub(in crate::tui) fn clean(&self) -> bool {
        self.letter.current == self.letter.saved
    }

    pub(in crate::tui) fn busy(&self) -> bool {
        self.saving.is_some()
    }

    pub(in crate::tui) fn message(&self) -> &str {
        if let Some(save) = &self.saving {
            return match save.after {
                AfterSave::Leave => "保存后返回 · 按任意键继续编辑",
                AfterSave::ConfirmSend => "保存后核对寄信内容 · 按任意键继续编辑",
                AfterSave::Quit => "保存后退出 · 再按 Ctrl+C 强制退出",
                AfterSave::Edit if save.next.is_some() => "下一版等待保存 · 可继续编辑",
                AfterSave::Edit => "正在保存草稿 · 可继续编辑",
            };
        }
        match &self.feedback {
            Feedback::None => "",
            Feedback::Error(reason) => reason,
            Feedback::QuitCancelled => "退出已取消 · F1 存草稿",
            _ if !self.clean() => "有新修改 · F1 存草稿",
            Feedback::Committed => "草稿已在本机提交",
            Feedback::Synced => "草稿已同步",
            Feedback::LocalOnly => "草稿已存于本机 · 等待同步",
        }
    }

    pub(in crate::tui) fn error(&mut self, e: io::Error) {
        self.feedback = Feedback::Error(e.to_string());
    }

    fn save_error(&mut self, e: io::Error) {
        self.feedback = Feedback::Error(format!("保存未确认 · {e}"));
    }

    pub(in crate::tui) fn defer(&mut self, after: AfterSave) -> bool {
        if let Some(save) = &mut self.saving {
            save.after = after;
            return true;
        }
        false
    }

    pub(in crate::tui) fn quitting(&self) -> bool {
        matches!(
            &self.saving,
            Some(Saving {
                after: AfterSave::Quit,
                ..
            })
        )
    }

    pub(in crate::tui) fn defer_quit(&mut self) -> bool {
        !self.quitting() && self.defer(AfterSave::Quit)
    }

    pub(in crate::tui) fn resume(&mut self) -> bool {
        self.saving.as_mut().is_some_and(|save| {
            std::mem::replace(&mut save.after, AfterSave::Edit) != AfterSave::Edit
        })
    }

    pub(in crate::tui) fn save(&mut self) {
        let snapshot = self.letter.current.clone();
        if let Some(save) = &mut self.saving {
            save.next = Some(snapshot);
        } else {
            self.start(snapshot, AfterSave::Edit);
        }
    }

    fn start(&mut self, snapshot: Draft, after: AfterSave) {
        match R::submit(self.root, snapshot) {
            Ok(reply) => {
                self.saving = Some(Saving {
                    reply,
                    next: None,
                    after,
                });
            }
            Err(e) => self.save_error(e),
        }
    }

    pub(in crate::tui) fn poll(&mut self) -> AfterSave {
        let Some(mut save) = self.saving.take() else {
            return AfterSave::Edit;
        };
        let (saved, feedback) = match save.reply.receive() {
            Ok(None) => {
                self.saving = Some(save);
                return AfterSave::Edit;
            }
            Ok(Some(Reply::DraftCommitted(d))) => (d, Feedback::Committed),
            Ok(Some(Reply::Saved(d, None))) => (d, Feedback::Synced),
            Ok(Some(Reply::Saved(d, Some(_)))) => (d, Feedback::LocalOnly),
            Ok(Some(_)) => {
                self.save_error(io::Error::other("Missing draft acknowledgement"));
                return AfterSave::Edit;
            }
            Err(e) => {
                self.save_error(e);
                return AfterSave::Edit;
            }
        };
        // A late receipt identifies the copy. It can never replace newer user input.
        let rebind = |draft: &mut Draft| {
            draft.reference.clone_from(&saved.reference);
            draft.cloud.clone_from(&saved.cloud);
        };
        rebind(&mut self.letter.current);
        if let Some(next) = &mut save.next {
            rebind(next);
        }
        self.letter.saved = saved;
        self.feedback = feedback;
        if let Some(next) = save.next
            && next != self.letter.saved
        {
            self.start(next, save.after);
            return AfterSave::Edit;
        }
        if save.after == AfterSave::Quit && !self.clean() {
            self.feedback = Feedback::QuitCancelled;
            return AfterSave::Edit;
        }
        save.after
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::letters::{Attachment, CloudDraft};

    struct Receipt {
        snapshot: Draft,
        result: Option<io::Result<Reply>>,
    }
    impl DraftSave for Receipt {
        fn submit(root: &Path, snapshot: Draft) -> io::Result<Self> {
            if root == Path::new("offline") {
                return Err(io::ErrorKind::ConnectionRefused.into());
            }
            Ok(Self {
                snapshot,
                result: None,
            })
        }
        fn receive(&mut self) -> io::Result<Option<Reply>> {
            self.result.take().transpose()
        }
    }

    type TestComposer = Composer<'static, Receipt>;

    fn saving() -> TestComposer {
        let mut c = TestComposer::open(Path::new("test"), Draft::default());
        assert!(c.message().is_empty());
        assert_eq!(c.poll(), AfterSave::Edit);
        assert!(!c.defer(AfterSave::Leave));
        c.letter.current.body = "First".into();
        c.save();
        assert!(c.busy());
        assert!(c.message().contains("正在保存"));
        assert_eq!(c.poll(), AfterSave::Edit);
        c
    }

    fn commit(c: &mut TestComposer, version: &str) -> AfterSave {
        let receipt = &mut c.saving.as_mut().unwrap().reply;
        let mut draft = receipt.snapshot.clone();
        draft.reference = "letter-local-3".into();
        draft.cloud = Some(CloudDraft {
            letter: "letter-test".into(),
            copy: "primary".into(),
            revision: version.repeat(40),
        });
        receipt.result = Some(Ok(Reply::DraftCommitted(draft)));
        c.poll()
    }

    #[test]
    fn acknowledgements_update_only_the_copy_identity_of_later_edits() {
        let mut c = saving();
        c.letter.current.body = "Second".into();
        c.save();
        c.letter.current.body = "Third".into();
        c.letter.current.attachments.push(Attachment {
            filename: "plot.csv".into(),
            bytes: vec![255],
        });
        c.save();
        assert!(c.message().contains("等待保存"));
        c.letter.current.to = "member-chen".into();
        c.letter.current.attachments.clear();
        assert_eq!(commit(&mut c, "a"), AfterSave::Edit);
        let second = &c.saving.as_ref().unwrap().reply.snapshot;
        assert_eq!(second.reference, "letter-local-3");
        assert_eq!(second.cloud, c.letter.saved.cloud);
        assert_eq!(c.letter.saved.body, "First");
        assert_eq!(second.body, "Third");
        assert_eq!(second.attachments[0].bytes, [255]);
        assert!(second.to.is_empty());
        assert_eq!(commit(&mut c, "b"), AfterSave::Edit);
        assert_eq!(c.letter.saved.body, "Third");
        assert_eq!(c.letter.current.to, "member-chen");
        assert!(c.letter.current.attachments.is_empty());
        assert_eq!(c.letter.current.cloud, c.letter.saved.cloud);
        assert!(!c.clean());
        assert!(c.message().contains("新修改"));
    }

    #[test]
    fn repeated_saves_collapse_and_navigation_can_be_cancelled() {
        let mut c = saving();
        c.save();
        assert!(c.defer(AfterSave::Leave));
        assert!(c.message().contains("返回"));
        assert!(c.resume());
        assert!(!c.resume());
        assert_eq!(commit(&mut c, "c"), AfterSave::Edit);
        assert!(c.clean());
        assert!(!c.busy());
        assert!(c.message().contains("本机提交"));
        assert!(!c.resume());
        for after in [AfterSave::Leave, AfterSave::ConfirmSend] {
            let mut c = saving();
            c.letter.current.body.push('2');
            c.save();
            assert!(c.defer(after));
            assert!(c.message().contains("继续编辑"));
            assert_eq!(commit(&mut c, "d"), AfterSave::Edit);
            assert_eq!(commit(&mut c, "e"), after);
            assert!(c.clean());
        }
    }

    #[test]
    fn quit_waits_for_the_last_explicit_request_and_can_be_overridden() {
        let mut c = saving();
        c.letter.current.body.push('2');
        c.save();
        assert!(c.defer(AfterSave::ConfirmSend));
        assert!(c.defer_quit());
        assert!(c.quitting());
        assert!(c.message().contains("强制退出"));
        assert_eq!(commit(&mut c, "a"), AfterSave::Edit);
        assert!(c.quitting());
        assert_eq!(commit(&mut c, "b"), AfterSave::Quit);
        assert_eq!(c.letter.saved.body, "First2");
        assert!(!c.defer_quit());

        let mut c = saving();
        assert!(c.defer_quit());
        assert!(!c.defer_quit());
        assert!(c.resume());
        assert!(!c.quitting());
        assert_eq!(commit(&mut c, "a"), AfterSave::Edit);
    }

    #[test]
    fn quitting_never_discards_later_edits_or_assumes_an_unknown_receipt() {
        let mut c = saving();
        c.letter.current.body.push('2');
        assert!(c.defer_quit());
        assert_eq!(commit(&mut c, "a"), AfterSave::Edit);
        assert!(c.message().contains("退出已取消"));
        assert_eq!(c.letter.current.body, "First2");
        assert_eq!(c.letter.saved.body, "First");
        assert!(!c.busy());

        let mut c = saving();
        assert!(c.defer_quit());
        c.saving.as_mut().unwrap().reply.result = Some(Err(io::ErrorKind::BrokenPipe.into()));
        assert_eq!(c.poll(), AfterSave::Edit);
        assert!(!c.quitting());
        assert!(c.message().contains("保存未确认"));

        let mut c = saving();
        assert!(c.defer_quit());
        c.saving.as_mut().unwrap().reply.result = Some(Ok(Reply::Saved(
            c.letter.current.clone(),
            Some("offline".into()),
        )));
        assert_eq!(c.poll(), AfterSave::Quit);
        assert!(c.clean());
    }

    #[test]
    fn distinguishes_local_copies_and_sync_confirmation() {
        for (error, label) in [(Some("offline".into()), "等待同步"), (None, "已同步")] {
            let mut c = saving();
            c.saving.as_mut().unwrap().reply.result =
                Some(Ok(Reply::Saved(c.letter.current.clone(), error)));
            assert_eq!(c.poll(), AfterSave::Edit);
            assert!(c.clean());
            assert!(c.message().contains(label));
        }
    }

    #[test]
    fn failure_keeps_current_edits_and_cancels_dependent_actions() {
        for result in [Err(io::ErrorKind::BrokenPipe.into()), Ok(Reply::Ready)] {
            let mut c = saving();
            c.letter.current.body.push('2');
            c.save();
            c.defer(AfterSave::ConfirmSend);
            c.saving.as_mut().unwrap().reply.result = Some(result);
            assert_eq!(c.poll(), AfterSave::Edit);
            assert!(!c.busy());
            assert!(c.letter.saved.body.is_empty());
            assert_eq!(c.letter.current.body, "First2");
            assert!(c.message().contains("保存未确认"));
        }
        let mut c = TestComposer::open(Path::new("offline"), Draft::default());
        c.save();
        assert!(!c.busy());
        assert!(c.message().contains("保存未确认"));
        c.error(io::Error::other("attachment unavailable"));
        assert_eq!(c.message(), "attachment unavailable");
    }
}
