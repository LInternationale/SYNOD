//! Materialize a specific main commit from the team's verified local ref.
use super::operations::git;
use std::{io, path::Path};

pub(super) const MAIN: &str = "refs/synod/verified-main";
pub(super) type Run<'a> = dyn FnMut(&[&str]) -> io::Result<Vec<u8>> + 'a;

pub(super) fn source<'a>(cache: &'a Path, revision: &str) -> Option<&'a str> {
    if !cache.is_absolute() || !cache.symlink_metadata().ok()?.is_dir() {
        return None;
    }
    let saved = git(cache, &["rev-parse", "--verify", MAIN]).ok()?;
    if saved.strip_suffix(b"\n")? != revision.as_bytes() {
        return None;
    }
    cache.to_str()
}

// A missing object or a ref that moved during the transfer is a cache miss.
pub(super) fn transfer(source: &str, revision: &str, run: &mut Run<'_>) -> bool {
    run(&[
        "fetch",
        "--no-tags",
        "--no-write-fetch-head",
        "--",
        source,
        MAIN,
    ])
    .is_ok()
        && run(&["cat-file", "-t", revision]).is_ok_and(|kind| kind == b"commit\n")
}

pub(super) enum TaskBase<'a> {
    Verified(&'a str),
    Changed,
}

pub(super) fn task_base<'a>(
    revision: &'a str,
    local: Option<&str>,
    remote: &str,
    run: &mut Run<'_>,
) -> io::Result<TaskBase<'a>> {
    if !matches!(revision.len(), 40 | 64) || !revision.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(io::Error::other("Invalid task base revision"));
    }
    if let Some(source) = local
        && transfer(source, revision, run)
    {
        return Ok(TaskBase::Verified(revision));
    }
    run(&["fetch", "--no-tags", "--", remote, "refs/heads/main"])?;
    let current = run(&["rev-parse", "--verify", "FETCH_HEAD"])?;
    if current.strip_suffix(b"\n") == Some(revision.as_bytes()) {
        Ok(TaskBase::Verified(revision))
    } else {
        Ok(TaskBase::Changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_task_parent_needs_no_second_remote_fetch() -> io::Result<()> {
        for length in [40, 64] {
            let revision = "a".repeat(length);
            let mut calls = Vec::new();
            let base = task_base(&revision, Some("cache"), "team", &mut |args| {
                calls.push(args.join(" "));
                Ok(b"commit\n".to_vec())
            })?;
            assert!(matches!(base, TaskBase::Verified(id) if id == revision));
            assert_eq!(
                calls,
                [
                    format!("fetch --no-tags --no-write-fetch-head -- cache {MAIN}"),
                    format!("cat-file -t {revision}"),
                ]
            );
        }
        Ok(())
    }

    #[test]
    fn misses_recheck_main_and_never_use_a_different_parent() -> io::Result<()> {
        let revision = "1".repeat(40);
        for (local, fail) in [(None, false), (Some("cache"), true), (Some("cache"), false)] {
            for changed in [false, true] {
                let mut remote_calls = 0;
                let base = task_base(&revision, local, "team", &mut |args| match args {
                    ["fetch", .., "cache", MAIN] if fail => Err(io::ErrorKind::NotFound.into()),
                    ["fetch", .., "cache", MAIN] => Ok(Vec::new()),
                    ["cat-file", "-t", _] => Ok(b"tree\n".to_vec()),
                    ["fetch", "--no-tags", "--", "team", "refs/heads/main"] => {
                        remote_calls += 1;
                        Ok(Vec::new())
                    }
                    ["rev-parse", "--verify", "FETCH_HEAD"] => Ok(format!(
                        "{}\n",
                        if changed {
                            "2".repeat(40)
                        } else {
                            "1".repeat(40)
                        }
                    )
                    .into_bytes()),
                    _ => Err(io::Error::other("Unexpected command")),
                })?;
                assert_eq!(remote_calls, 1);
                assert_eq!(matches!(base, TaskBase::Changed), changed);
            }
        }
        Ok(())
    }

    #[test]
    fn reject_unknown_revisions_and_propagate_remote_errors() {
        let mut commands = 0;
        for invalid in ["-v", "", &"z".repeat(40), &"0".repeat(63)] {
            assert!(
                task_base(invalid, None, "team", &mut |_| {
                    commands += 1;
                    Ok(Vec::new())
                })
                .is_err()
            );
        }
        assert_eq!(commands, 0);
        for fail_at in [1, 2] {
            let mut calls = 0;
            let result = task_base(&"3".repeat(40), None, "team", &mut |_| {
                calls += 1;
                if calls == fail_at {
                    Err(io::ErrorKind::TimedOut.into())
                } else {
                    Ok(Vec::new())
                }
            })
            .err();
            assert_eq!(result.map(|e| e.kind()), Some(io::ErrorKind::TimedOut));
        }
    }
}
