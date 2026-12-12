//! Read one actor's advertised tips without a round trip per draft.
use super::{CloudDraft, validate};
use std::{collections::BTreeSet, io};

pub(super) fn parse(listing: &str, prefix: &str, oid_width: usize) -> io::Result<Vec<CloudDraft>> {
    listing
        .lines()
        .map(|line| {
            let (revision, reference) = line
                .split_once('\t')
                .ok_or_else(|| io::Error::other("Invalid remote reference"))?;
            let (letter, copy) = reference
                .strip_prefix(prefix)
                .and_then(|s| s.split_once('/'))
                .ok_or_else(|| io::Error::other("Unexpected draft reference"))?;
            let tip = CloudDraft {
                letter: letter.into(),
                copy: copy.into(),
                revision: revision.into(),
            };
            validate(&tip)?;
            if revision.len() != oid_width {
                return Err(io::Error::other("Inconsistent draft object ID width"));
            }
            Ok(tip)
        })
        .collect()
}

const BATCH: usize = 128;

pub(super) fn fetch_missing(
    tips: &[CloudDraft],
    remote: &str,
    mut git: impl FnMut(&[&str]) -> io::Result<Vec<u8>>,
) -> io::Result<()> {
    let revisions: BTreeSet<_> = tips.iter().map(|tip| tip.revision.as_str()).collect();
    let mut missing = Vec::new();
    for revision in revisions {
        match git(&["cat-file", "-t", revision]) {
            Ok(kind) => require_commit(&kind)?,
            Err(_) => missing.push(revision),
        }
    }
    // Use exactly the advertised objects, even if a branch advances mid-refresh.
    for chunk in missing.chunks(BATCH) {
        let mut args = vec!["fetch", "--no-tags", "--no-write-fetch-head", "--", remote];
        args.extend_from_slice(chunk);
        git(&args)?;
        for revision in chunk {
            require_commit(&git(&["cat-file", "-t", revision])?)?;
        }
    }
    Ok(())
}

fn require_commit(kind: &[u8]) -> io::Result<()> {
    if kind != b"commit\n" {
        return Err(io::Error::other("Expected a draft commit"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFIX: &str = "refs/heads/drafts/author/";

    #[test]
    fn only_accepts_complete_full_width_advertisements() -> io::Result<()> {
        assert!(parse("", PREFIX, 40)?.is_empty());
        for width in [40, 64] {
            let oid = "a".repeat(width);
            let listing = format!("{oid}\t{PREFIX}letter/primary\n{oid}\t{PREFIX}letter/copy-2\n");
            let tips = parse(&listing, PREFIX, width)?;
            assert_eq!(tips.len(), 2);
            assert_eq!(tips[1].copy, "copy-2");
            assert_eq!(tips[1].revision, oid);
            let mut checks = 0;
            fetch_missing(&tips, "remote", |args| {
                assert_eq!(args, ["cat-file", "-t", &oid]);
                checks += 1;
                Ok(b"commit\n".to_vec())
            })?;
            assert_eq!(checks, 1);
        }
        let oid = "a".repeat(40);
        for bad in [
            format!("{oid} {PREFIX}letter/primary"),
            format!("{oid}\trefs/heads/drafts/other/letter/primary"),
            format!("{oid}\t{PREFIX}letter/../../other"),
            format!("{oid}\t{PREFIX}/primary"),
            format!("{oid}\t{PREFIX}letter/"),
            format!("--upload-pack\t{PREFIX}letter/primary"),
            format!("{}\t{PREFIX}letter/primary", "z".repeat(40)),
            format!("{}\t{PREFIX}letter/primary", "a".repeat(64)),
        ] {
            assert!(parse(&bad, PREFIX, 40).is_err());
        }
        Ok(())
    }

    #[test]
    fn batches_only_missing_commits_and_checks_each_result() -> io::Result<()> {
        let listing: String = (1..=BATCH + 2)
            .map(|i| format!("{i:040x}\t{PREFIX}letter-{i}/primary\n"))
            .collect();
        let tips = parse(&listing, PREFIX, 40)?;
        let mut available = BTreeSet::from([tips[0].revision.clone()]);
        let mut batches = Vec::new();
        fetch_missing(&tips, "remote", |args| match args {
            ["cat-file", "-t", id] if available.contains(*id) => Ok(b"commit\n".to_vec()),
            ["cat-file", "-t", _] => Err(io::ErrorKind::NotFound.into()),
            [
                "fetch",
                "--no-tags",
                "--no-write-fetch-head",
                "--",
                "remote",
                ids @ ..,
            ] => {
                assert!(!ids.contains(&tips[0].revision.as_str()));
                batches.push(ids.len());
                available.extend(ids.iter().map(|id| id.to_string()));
                Ok(Vec::new())
            }
            _ => Err(io::Error::other("Unexpected Git invocation")),
        })?;
        assert_eq!(batches, [BATCH, 1]);
        assert_eq!(available.len(), tips.len());
        Ok(())
    }

    #[test]
    fn missing_or_non_commit_tips_do_not_produce_a_partial_list() -> io::Result<()> {
        let tips = parse(
            &format!("{}\t{PREFIX}letter/main", "f".repeat(40)),
            PREFIX,
            40,
        )?;
        assert!(fetch_missing(&tips, "remote", |_| Ok(b"blob\n".to_vec())).is_err());
        assert!(fetch_missing(&tips, "remote", |_| Err(io::ErrorKind::NotFound.into())).is_err());
        let result = fetch_missing(&tips, "remote", |args| match args[0] {
            "fetch" => Ok(Vec::new()),
            _ => Err(io::ErrorKind::NotFound.into()),
        });
        assert!(result.is_err());
        Ok(())
    }
}
