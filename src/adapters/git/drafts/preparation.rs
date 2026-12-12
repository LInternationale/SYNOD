//! Resolve the save base and destination together, before creating the candidate.
use super::{decode, git};
use std::{collections::BTreeMap, io, path::Path};

const MAIN: &str = "refs/heads/main";
const VERIFIED: &str = "refs/synod/verified-main";

struct ObjectId(String);

fn parse(listing: &str, requested: &[&str]) -> io::Result<BTreeMap<String, ObjectId>> {
    let mut refs = BTreeMap::new();
    let mut width = None;
    for line in listing.lines() {
        let (oid, name) = line
            .split_once('\t')
            .ok_or_else(|| io::Error::other("Invalid draft advertisement"))?;
        if !requested.contains(&name) || refs.contains_key(name) {
            return Err(io::Error::other("Unexpected draft advertisement"));
        }
        if !matches!(oid.len(), 40 | 64)
            || !oid.bytes().all(|b| b.is_ascii_hexdigit())
            || *width.get_or_insert(oid.len()) != oid.len()
        {
            return Err(io::Error::other("Invalid advertised object ID"));
        }
        refs.insert(name.into(), ObjectId(oid.into()));
    }
    Ok(refs)
}

fn list(dir: &Path, remote: &str, names: &[&str]) -> io::Result<BTreeMap<String, ObjectId>> {
    let mut args = vec!["ls-remote", "--refs", "--", remote];
    args.extend_from_slice(names);
    parse(&decode(git(dir, &args)?)?, names)
}

pub(super) fn tip(dir: &Path, remote: &str, reference: &str) -> io::Result<Option<String>> {
    Ok(list(dir, remote, &[reference])?
        .remove(reference)
        .map(|id| id.0))
}

pub(super) fn fetch_fork(dir: &Path, remote: &str, reference: &str) -> io::Result<Option<String>> {
    let Some(id) = list(dir, remote, &[reference])?.remove(reference) else {
        return Ok(None);
    };
    git(
        dir,
        &[
            "fetch",
            "--no-tags",
            "--no-write-fetch-head",
            "--",
            remote,
            &id.0,
        ],
    )?;
    require_commit(&mut |args| git(dir, args), &id)?;
    Ok(Some(id.0))
}

struct Advertised {
    main: ObjectId,
    draft: Option<ObjectId>,
}

pub(super) struct Prepared {
    pub main: String,
    pub draft: Option<String>,
}

type Run<'a> = dyn FnMut(&[&str]) -> io::Result<Vec<u8>> + 'a;

fn require_commit(run: &mut Run<'_>, id: &ObjectId) -> io::Result<()> {
    if run(&["cat-file", "-t", &id.0])? != b"commit\n" {
        return Err(io::Error::other("Expected a commit for draft preparation"));
    }
    Ok(())
}

impl Advertised {
    fn new(mut refs: BTreeMap<String, ObjectId>, reference: &str) -> io::Result<Self> {
        let main = refs
            .remove(MAIN)
            .ok_or_else(|| io::Error::other("Remote main is missing"))?;
        Ok(Self {
            main,
            draft: refs.remove(reference),
        })
    }

    fn local_source<'a>(&self, cache: &'a Path) -> Option<&'a str> {
        if self.draft.is_some() || !cache.is_absolute() || !cache.symlink_metadata().ok()?.is_dir()
        {
            return None;
        }
        let saved = git(cache, &["rev-parse", "--verify", VERIFIED]).ok()?;
        if saved.strip_suffix(b"\n")? != self.main.0.as_bytes() {
            return None;
        }
        cache.to_str()
    }

    fn materialize(
        self,
        remote: &str,
        cache: Option<&str>,
        run: &mut Run<'_>,
    ) -> io::Result<Prepared> {
        // A local transport failure or a moving ref is just a cache miss.
        if let (None, Some(source)) = (&self.draft, cache)
            && run(&[
                "fetch",
                "--no-tags",
                "--no-write-fetch-head",
                "--",
                source,
                VERIFIED,
            ])
            .is_ok()
            && require_commit(run, &self.main).is_ok()
        {
            return Ok(Prepared {
                main: self.main.0,
                draft: None,
            });
        }
        let mut args = vec![
            "fetch",
            "--no-tags",
            "--no-write-fetch-head",
            "--",
            remote,
            &self.main.0,
        ];
        if let Some(draft) = &self.draft {
            args.push(&draft.0);
        }
        run(&args)?;
        require_commit(run, &self.main)?;
        if let Some(draft) = &self.draft {
            require_commit(run, draft)?;
        }
        Ok(Prepared {
            main: self.main.0,
            draft: self.draft.map(|id| id.0),
        })
    }
}

pub(super) fn prepare(
    dir: &Path,
    cache: &Path,
    remote: &str,
    reference: &str,
) -> io::Result<Prepared> {
    let refs = list(dir, remote, &[MAIN, reference])?;
    let heads = Advertised::new(refs, reference)?;
    let source = heads.local_source(cache);
    heads.materialize(remote, source, &mut |args| git(dir, args))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TARGET: &str = "refs/heads/drafts/a/letter/primary";
    const FETCH: [&str; 4] = ["fetch", "--no-tags", "--no-write-fetch-head", "--"];

    fn heads(listing: &str) -> io::Result<Advertised> {
        Advertised::new(parse(listing, &[MAIN, TARGET])?, TARGET)
    }

    #[test]
    fn advertisements_are_exact_unique_and_have_one_hash_width() -> io::Result<()> {
        let oid = "a".repeat(40);
        let longer = "b".repeat(64);
        for bad in [
            String::new(),
            format!("{oid}\t{TARGET}"),
            format!("{oid} {MAIN}"),
            format!("{oid}\t{MAIN}\n{oid}\t{MAIN}"),
            format!("{oid}\t{MAIN}\n{oid}\trefs/heads/nested/{TARGET}"),
            format!("{oid}\t{MAIN}\n{longer}\t{TARGET}"),
            format!("--upload-pack\t{MAIN}"),
            format!("{}\t{MAIN}", "x".repeat(40)),
        ] {
            assert!(heads(&bad).is_err());
        }
        assert!(parse(&format!("{oid}\t{MAIN}"), &[TARGET]).is_err());
        assert!(parse("", &[TARGET])?.is_empty());
        assert_eq!(heads(&format!("{longer}\t{MAIN}"))?.main.0, longer);
        let both = heads(&format!("{oid}\t{TARGET}\n{oid}\t{MAIN}\n"))?;
        assert_eq!(both.draft.map(|id| id.0), Some(oid));
        Ok(())
    }

    #[test]
    fn existing_copy_and_main_are_requested_together_and_checked_individually() -> io::Result<()> {
        let main = "a".repeat(40);
        let draft = "b".repeat(40);
        let listing = format!("{main}\t{MAIN}\n{draft}\t{TARGET}");
        let mut calls = Vec::new();
        let result = heads(&listing)?.materialize("remote", Some("cache"), &mut |args| {
            calls.push(args.join(" "));
            Ok(b"commit\n".to_vec())
        })?;
        assert_eq!(
            calls,
            [
                format!("{} remote {main} {draft}", FETCH.join(" ")),
                format!("cat-file -t {main}"),
                format!("cat-file -t {draft}"),
            ]
        );
        assert_eq!(result.main, main);
        assert_eq!(result.draft.as_deref(), Some(draft.as_str()));
        let invalid = heads(&listing)?.materialize("remote", None, &mut |args| {
            if args == ["cat-file", "-t", &draft] {
                Ok(b"blob\n".to_vec())
            } else {
                Ok(b"commit\n".to_vec())
            }
        });
        assert!(invalid.is_err());
        Ok(())
    }

    #[test]
    fn a_missing_target_can_use_only_the_verified_main_ref() -> io::Result<()> {
        let main = "a".repeat(40);
        let listing = format!("{main}\t{MAIN}");
        let mut calls = Vec::new();
        let result = heads(&listing)?.materialize("remote", Some("cache"), &mut |args| {
            calls.push(args.join(" "));
            Ok(b"commit\n".to_vec())
        })?;
        assert_eq!(
            calls,
            [
                format!("{} cache {VERIFIED}", FETCH.join(" ")),
                format!("cat-file -t {main}"),
            ]
        );
        assert_eq!(result.main, main);
        assert!(result.draft.is_none());
        Ok(())
    }

    #[test]
    fn failed_local_fetch_or_changed_ref_retries_once_with_the_advertised_id() -> io::Result<()> {
        let main = "a".repeat(40);
        let listing = format!("{main}\t{MAIN}");
        for fail_at in [1, 2] {
            let mut calls = Vec::new();
            let result = heads(&listing)?.materialize("remote", Some("cache"), &mut |args| {
                calls.push(args.join(" "));
                if calls.len() == fail_at {
                    Err(io::ErrorKind::NotFound.into())
                } else {
                    Ok(b"commit\n".to_vec())
                }
            })?;
            assert_eq!(calls[fail_at], format!("{} remote {main}", FETCH.join(" ")));
            assert_eq!(calls.len(), fail_at + 2);
            assert_eq!(result.main, main);
        }
        let failure = heads(&listing)?
            .materialize("remote", None, &mut |_| Err(io::ErrorKind::TimedOut.into()));
        assert_eq!(
            failure.err().map(|e| e.kind()),
            Some(io::ErrorKind::TimedOut)
        );
        assert!(
            heads(&listing)?
                .materialize("remote", None, &mut |_| Ok(b"tree\n".to_vec()))
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn a_relative_path_or_ordinary_file_cannot_be_a_cache_transport() -> io::Result<()> {
        let main = "1".repeat(40);
        let refs = heads(&format!("{main}\t{MAIN}"))?;
        assert_eq!(refs.local_source(Path::new("origin")), None);
        assert_eq!(refs.local_source(&std::env::current_exe()?), None);
        Ok(())
    }
}
