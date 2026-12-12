//! A prior local receipt can identify a commit whose push never completed.
use super::{CloudDraft, FrozenSend, decode, git, load, safe};
use crate::adapters::git::commit_message::{self, Operation};
use std::{fs, io, path::Path};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Destination {
    FastForward,
    Fork,
}

fn invalid() -> io::Error {
    io::Error::other("Unverified draft parent; keeping the pending save")
}

fn available(dir: &Path, oid: &str) -> bool {
    git(dir, &["cat-file", "-t", oid]).is_ok_and(|kind| kind == b"commit\n")
}

fn import_parent(dir: &Path, oid: &str) -> io::Result<bool> {
    let parent = dir.parent().ok_or_else(invalid)?;
    for item in fs::read_dir(parent)? {
        let item = item?;
        let path = item.path();
        if path == dir
            || !item
                .file_name()
                .to_str()
                .and_then(|name| name.strip_prefix("save-"))
                .is_some_and(safe)
            || !item.file_type()?.is_dir()
            || !path
                .join(".git")
                .symlink_metadata()
                .is_ok_and(|m| m.is_dir())
            || !available(&path, oid)
        {
            continue;
        }
        let source = path.canonicalize()?;
        let local = source.to_str().ok_or_else(invalid)?;
        git(
            dir,
            &[
                "fetch",
                "--no-tags",
                "--no-write-fetch-head",
                "--",
                local,
                oid,
            ],
        )?;
        return Ok(true);
    }
    Ok(false)
}

fn allowed(change: &[u8], prefix: &str) -> bool {
    let Some(path) = std::str::from_utf8(change)
        .ok()
        .and_then(|s| s.strip_prefix(prefix))
    else {
        return false;
    };
    matches!(path, "envelope.json" | "body.md")
        || path.strip_prefix("attachments/").is_some_and(safe)
}

// A raw, NUL-delimited diff keeps even unusual filenames unambiguous.
fn draft_changes(raw: &[u8], letter: &str) -> bool {
    let Some(raw) = raw.strip_suffix(&[0]) else {
        return false;
    };
    let prefix = format!("letters/{letter}/");
    let mut parts = raw.split(|byte| *byte == 0);
    while let Some(change) = parts.next() {
        let regular = [b":100644 100644 ", b":000000 100644 ", b":100644 000000 "]
            .iter()
            .any(|pair| change.starts_with(*pair));
        if !regular || !parts.next().is_some_and(|path| allowed(path, &prefix)) {
            return false;
        }
    }
    true
}

fn verify_save(
    dir: &Path,
    send: &FrozenSend,
    copy: &CloudDraft,
    id: &str,
    parent: &str,
) -> io::Result<()> {
    let object = git(dir, &["cat-file", "commit", id])?;
    let start = object
        .windows(2)
        .position(|w| w == b"\n\n")
        .ok_or_else(invalid)?;
    let text = std::str::from_utf8(&object[start + 2..]).map_err(|_| invalid())?;
    let msg = commit_message::decode(text).map_err(|_| invalid())?;
    let Operation::DraftSaved(target) = msg.operation else {
        return Err(invalid());
    };
    if msg.team_id != send.team
        || msg.actor_id != send.actor
        || target.letter_id != copy.letter
        || (id == copy.revision && target.copy_id != copy.copy)
    {
        return Err(invalid());
    }
    let changes = git(
        dir,
        &[
            "diff",
            "--no-ext-diff",
            "--no-renames",
            "--raw",
            "-z",
            parent,
            id,
        ],
    )?;
    if !draft_changes(&changes, &copy.letter) {
        return Err(invalid());
    }
    load(
        dir,
        &send.actor,
        CloudDraft {
            letter: target.letter_id,
            copy: target.copy_id,
            revision: id.into(),
        },
    )?;
    Ok(())
}

fn parent_of<'a>(line: &'a str, expected: &str) -> io::Result<&'a str> {
    let mut fields = line.split_ascii_whitespace();
    let (Some(id), Some(parent), None) = (fields.next(), fields.next(), fields.next()) else {
        return Err(invalid());
    };
    if id != expected
        || parent.len() != expected.len()
        || !parent.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(invalid());
    }
    Ok(parent)
}

/// Called only after observing a different draft tip. A local object is not
/// evidence that its branch can advance until we check every unpublished save.
pub(super) fn resolve(
    dir: &Path,
    send: &FrozenSend,
    copy: &CloudDraft,
    main: &str,
    observed: Option<&str>,
) -> io::Result<Destination> {
    if !available(dir, &copy.revision) && !import_parent(dir, &copy.revision)? {
        // An already confirmed fork may still match. Preserve the remote base fallback.
        return Ok(Destination::Fork);
    }
    let mut args = vec!["rev-list", "--parents", &copy.revision, "--not", main];
    args.extend(observed);
    let chain = decode(git(dir, &args)?)?;
    if chain.is_empty() {
        return Ok(Destination::Fork);
    }
    let mut next = copy.revision.as_str();
    for line in chain.lines() {
        let parent = parent_of(line, next)?;
        verify_save(dir, send, copy, next, parent)?;
        next = parent;
    }
    Ok(if Some(next) == observed {
        Destination::FastForward
    } else {
        Destination::Fork
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_must_be_regular_files_within_one_letter() {
        let prefix = "letters/one/";
        for path in [
            "letters/one/body.md",
            "letters/one/envelope.json",
            "letters/one/attachments/asset-1",
        ] {
            assert!(allowed(path.as_bytes(), prefix));
        }
        for path in [
            "letters/two/body.md",
            "letters/one/events/extra",
            "letters/one/attachments/",
            "letters/one/attachments/../other",
            "letters/one/attachments/asset-1/more",
            "letters/one/body.md\n",
        ] {
            assert!(!allowed(path.as_bytes(), prefix));
        }
        assert!(!allowed(&[255], prefix));
        let raw = b":100644 100644 a b M\0letters/one/body.md\0:000000 100644 0 c A\0letters/one/attachments/a\0:100644 000000 d 0 D\0letters/one/attachments/b\0";
        assert!(draft_changes(raw, "one"));
        assert!(!draft_changes(raw, "two"));
        assert!(!draft_changes(b"", "one"));
        assert!(!draft_changes(b":100644 100644 a b M\0", "one"));
        assert!(!draft_changes(
            b":000000 120000 0 a A\0letters/one/body.md\0",
            "one"
        ));
        assert!(!draft_changes(
            b":000000 160000 0 a A\0letters/one/attachments/a\0",
            "one"
        ));
    }

    #[test]
    fn unanchored_roots_merges_and_discontinuous_chains_are_rejected() -> io::Result<()> {
        let id = "a".repeat(40);
        let base = "b".repeat(40);
        assert_eq!(parent_of(&format!("{id} {base}"), &id)?, base);
        for broken in [
            String::new(),
            id.clone(),
            format!("{id} {base} {base}"),
            format!("{base} {id}"),
            format!("{id} short"),
            format!("{id} {}", "x".repeat(40)),
        ] {
            assert!(parent_of(&broken, &id).is_err());
        }
        Ok(())
    }

    #[test]
    fn search_ignores_non_repositories_and_directories_outside_the_save_namespace() -> io::Result<()>
    {
        let root = std::env::temp_dir().join(format!("synod-lookup-{}", std::process::id()));
        fs::create_dir(&root)?;
        let dir = root.join("save-current");
        fs::create_dir(&dir)?;
        fs::create_dir(root.join("other"))?;
        fs::create_dir(root.join("save-"))?;
        fs::create_dir(root.join("save-empty"))?;
        fs::write(root.join("save-file"), "fixture")?;
        #[cfg(unix)]
        std::os::unix::fs::symlink(&dir, root.join("save-symlink"))?;
        assert!(!import_parent(&dir, &"a".repeat(40))?);
        fs::remove_dir_all(root)
    }
}
