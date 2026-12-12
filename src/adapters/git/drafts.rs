//! Cloud draft branches in a team's data repository.
use super::operations::{FrozenSend, commit, commit_message, git, originals};
use crate::application::{
    letters::{Attachment, CloudDraft, Draft},
    setup::NewTeam,
};
use serde::Deserialize;
use std::{
    fs, io,
    path::{Path, PathBuf},
};

mod discovery;
mod preparation;
use preparation::tip;

fn safe(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
pub(super) fn validate(c: &CloudDraft) -> io::Result<()> {
    if !safe(&c.letter)
        || !safe(&c.copy)
        || !matches!(c.revision.len(), 40 | 64)
        || !c.revision.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(io::Error::other("Invalid cloud draft coordinates"));
    }
    Ok(())
}
fn decode(bytes: Vec<u8>) -> io::Result<String> {
    String::from_utf8(bytes).map_err(io::Error::other)
}
fn repository(root: &Path, team: &NewTeam) -> io::Result<PathBuf> {
    team.validate()?;
    let cache = root.join("teams").join(team.id()).join("repo.git");
    fs::create_dir_all(&cache)?;
    git(&cache, &["init", "--bare"])?;
    Ok(cache)
}
fn branch(actor: &str, letter: &str, copy: &str) -> String {
    format!("refs/heads/drafts/{actor}/{letter}/{copy}")
}
fn load(dir: &Path, actor: &str, c: CloudDraft) -> io::Result<Draft> {
    #[derive(Deserialize)]
    struct Asset {
        attachment_id: String,
        filename: String,
    }
    #[derive(Deserialize)]
    struct Envelope {
        letter_id: String,
        from: String,
        to: String,
        title: String,
        #[serde(default)]
        cc: Vec<String>,
        #[serde(default)]
        references: Vec<String>,
        #[serde(default)]
        initial_dependencies: Vec<String>,
        attachments: Vec<Asset>,
    }
    validate(&c)?;
    let prefix = format!("{}:letters/{}/", c.revision, c.letter);
    let read = |file: &str| git(dir, &["show", &format!("{prefix}{file}")]);
    let e: Envelope = serde_json::from_slice(&read("envelope.json")?)?;
    if e.letter_id != c.letter || e.from != actor {
        return Err(io::Error::other("Cloud draft identity mismatch"));
    }
    let mut attachments = Vec::new();
    for a in e.attachments {
        if !safe(&a.attachment_id) {
            return Err(io::Error::other("Invalid cloud attachment ID"));
        }
        attachments.push(Attachment {
            filename: a.filename,
            bytes: read(&format!("attachments/{}", a.attachment_id))?,
        })
    }
    Ok(Draft {
        reference: String::new(),
        cloud: Some(c),
        to: e.to,
        title: e.title,
        cc: e.cc.join(","),
        body: decode(read("body.md")?)?,
        references: e.references,
        dependencies: e.initial_dependencies,
        attachments,
    })
}

pub fn discover(
    root: &Path,
    team: &NewTeam,
    remote: &str,
    actor: &str,
) -> io::Result<(Vec<Draft>, std::collections::BTreeSet<(String, String)>)> {
    if !team.human(actor) && !team.assistant(actor) {
        return Err(io::Error::other("Unknown draft author"));
    }
    let dir = repository(root, team)?;
    git(
        &dir,
        &["fetch", "--no-tags", "--", remote, "refs/heads/main"],
    )?;
    discover_at(&dir, team, remote, actor, "FETCH_HEAD")
}

pub(crate) fn discover_verified(
    root: &Path,
    team: &NewTeam,
    remote: &str,
    actor: &str,
) -> io::Result<(Vec<Draft>, std::collections::BTreeSet<(String, String)>)> {
    if !team.human(actor) && !team.assistant(actor) {
        return Err(io::Error::other("Unknown draft author"));
    }
    discover_at(
        &repository(root, team)?,
        team,
        remote,
        actor,
        "refs/synod/verified-main",
    )
}

fn discover_at(
    dir: &Path,
    team: &NewTeam,
    remote: &str,
    actor: &str,
    revision: &str,
) -> io::Result<(Vec<Draft>, std::collections::BTreeSet<(String, String)>)> {
    let main = decode(git(dir, &["rev-parse", revision])?)?
        .trim()
        .to_owned();
    let manifest: NewTeam =
        serde_json::from_slice(&git(dir, &["show", &format!("{main}:team.json")])?)?;
    if manifest.id() != team.id() {
        return Err(io::Error::other("Remote team mismatch"));
    }
    let mut sealed = std::collections::BTreeSet::new();
    let published = decode(
        git(
            &dir,
            &["ls-tree", "-d", "--name-only", &format!("{main}:letters")],
        )
        .or_else(|e| {
            if git(&dir, &["ls-tree", &main, "letters"])?.is_empty() {
                Ok(vec![])
            } else {
                Err(e)
            }
        })?,
    )?;
    let published: std::collections::BTreeSet<_> = published.lines().collect();
    let prefix = format!("refs/heads/drafts/{actor}/");
    let refs = decode(git(
        &dir,
        &["ls-remote", "--refs", "--", remote, &format!("{prefix}*")],
    )?)?;
    let tips = discovery::parse(&refs, &prefix, main.len())?;
    discovery::fetch_missing(&tips, remote, |args| git(dir, args))?;
    let mut drafts = Vec::new();
    for tip in tips {
        let letter = &tip.letter;
        if published.contains(letter.as_str()) {
            let prefix = format!("letters/{letter}/");
            let difference = git(
                &dir,
                &[
                    "diff",
                    "--name-only",
                    "-z",
                    &main,
                    &tip.revision,
                    "--",
                    &format!("{prefix}envelope.json"),
                    &format!("{prefix}body.md"),
                    &format!("{prefix}attachments"),
                ],
            )?;
            if difference.is_empty() {
                sealed.insert((tip.letter, tip.copy));
                continue;
            }
        }
        drafts.push(load(dir, actor, tip)?);
    }
    Ok((drafts, sealed))
}

pub fn save(root: &Path, team: &NewTeam, remote: &str, s: &FrozenSend) -> io::Result<CloudDraft> {
    save_observed(root, team, remote, s, &mut |_| Ok(()))
}
pub(crate) fn save_observed(
    root: &Path,
    team: &NewTeam,
    remote: &str,
    s: &FrozenSend,
    ready: &mut dyn FnMut(CloudDraft) -> io::Result<()>,
) -> io::Result<CloudDraft> {
    prepare_or_publish(root, team, remote, s, Some(ready))
}
pub(super) fn prepare_for_send(
    root: &Path,
    team: &NewTeam,
    remote: &str,
    s: &FrozenSend,
) -> io::Result<(std::path::PathBuf, CloudDraft)> {
    let draft = prepare_or_publish(root, team, remote, s, None)?;
    Ok((candidate_directory(root, team, s), draft))
}
fn candidate_directory(root: &Path, team: &NewTeam, s: &FrozenSend) -> std::path::PathBuf {
    root.join("teams")
        .join(team.id())
        .join("worktrees")
        .join(format!("save-{}", s.key))
}
fn prepare_or_publish(
    root: &Path,
    team: &NewTeam,
    remote: &str,
    s: &FrozenSend,
    mut publish: Option<&mut dyn FnMut(CloudDraft) -> io::Result<()>>,
) -> io::Result<CloudDraft> {
    team.validate()?;
    if team.id() != s.team || !safe(&s.key) || (!team.human(&s.actor) && !team.assistant(&s.actor))
    {
        return Err(io::Error::other("Invalid draft save identity"));
    }
    if let Some(c) = &s.draft.cloud {
        validate(c)?
    }
    let letter = s.letter();
    let original = s.draft.cloud.as_ref();
    let primary = original.map_or("primary", |c| c.copy.as_str());
    let fork = format!("copy-{}", s.key);
    let dir = candidate_directory(root, team, s);
    fs::create_dir_all(&dir)?;
    git(&dir, &["init"])?;
    git(&dir, &["config", "user.name", &s.actor])?;
    git(&dir, &["config", "user.email", "synod@localhost"])?;
    let cache = root.join("teams").join(team.id()).join("repo.git");
    let heads = preparation::prepare(&dir, &cache, remote, &branch(&s.actor, &letter, primary))?;
    let main = heads.main;
    let manifest: NewTeam =
        serde_json::from_slice(&git(&dir, &["show", &format!("{main}:team.json")])?)?;
    if manifest.id() != team.id() {
        return Err(io::Error::other("Remote team mismatch"));
    }
    let files = originals(s)?;
    for copy in [primary, fork.as_str()] {
        let reference = branch(&s.actor, &letter, copy);
        let fork_tip;
        let (observed, expected) = if copy == primary {
            (
                heads.draft.as_deref(),
                original.map(|c| c.revision.as_str()),
            )
        } else {
            fork_tip = preparation::fetch_fork(&dir, remote, &reference)?;
            (fork_tip.as_deref(), None)
        };
        let msg = commit_message(
            "draft.saved",
            s,
            &format!("letter_id = \"{letter}\"\ncopy_id = \"{copy}\""),
        )?;
        if let Some(oid) = observed {
            let c = CloudDraft {
                letter: letter.clone(),
                copy: copy.into(),
                revision: oid.into(),
            };
            let mut existing = load(&dir, &s.actor, c.clone())?;
            existing.reference = s.draft.reference.clone();
            existing.cloud = s.draft.cloud.clone();
            if existing == s.draft {
                return Ok(c);
            }
        }
        if observed != expected {
            continue;
        }
        let base = original.map(|c| c.revision.as_str()).unwrap_or(&main);
        if git(&dir, &["cat-file", "-e", base]).is_err() {
            git(&dir, &["fetch", "--no-tags", "--", remote, base])?;
        }
        git(&dir, &["switch", "--discard-changes", "--detach", base])?;
        let parent = dir.join("letters");
        if parent.symlink_metadata().is_ok_and(|m| !m.is_dir()) {
            return Err(io::Error::other("Invalid letters directory"));
        }
        let path = parent.join(&letter);
        if let Ok(m) = path.symlink_metadata() {
            if !m.is_dir() {
                return Err(io::Error::other("Invalid draft directory"));
            }
            fs::remove_dir_all(&path)?;
        }
        fs::create_dir_all(path.join("attachments"))?;
        for (name, bytes) in &files {
            fs::write(path.join(name), bytes)?
        }
        git(
            &dir,
            &[
                "add",
                "--all",
                "--force",
                "--",
                &format!("letters/{letter}"),
            ],
        )?;
        if !git(&dir, &["diff", "--cached", "--name-only", "HEAD"])?.is_empty() {
            commit(&dir, &msg)?;
        }
        let oid = decode(git(&dir, &["rev-parse", "HEAD"])?)?
            .trim()
            .to_owned();
        let candidate = CloudDraft {
            letter: letter.clone(),
            copy: copy.into(),
            revision: oid.clone(),
        };
        if let Some(ready) = publish.as_mut() {
            ready(candidate)?
        } else {
            return Ok(candidate);
        }
        match git(&dir, &["push", "--", remote, &format!("HEAD:{reference}")]) {
            Ok(_) => {
                if tip(&dir, remote, &reference)?.as_deref() == Some(&oid) {
                    return Ok(CloudDraft {
                        letter,
                        copy: copy.into(),
                        revision: oid,
                    });
                }
                return Err(io::Error::other("Draft confirmation changed; retry"));
            }
            Err(e) if tip(&dir, remote, &reference)?.as_deref() == observed => return Err(e),
            Err(_) => continue,
        }
    }
    Err(io::Error::other("Conflicting cloud draft revisions"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapters::git::operations::{InitialCommit, publish_initial, published_snapshot};

    const ACTOR: &str = "member-alice";
    const TIME: &str = "2026-11-26T08:00:00Z";

    fn fixture(label: &str) -> io::Result<(PathBuf, NewTeam, String)> {
        let root = std::env::temp_dir().join(format!("synod-{label}-{}", std::process::id()));
        fs::create_dir(&root)?;
        let team = serde_json::from_str(include_str!("../../../tests/fixtures/v1/team/team.json"))?;
        let bare = root.join("remote.git");
        fs::create_dir(&bare)?;
        git(&bare, &["init", "--bare"])?;
        let remote = bare.to_str().expect("fixture path").to_owned();
        publish_initial(
            &root,
            &remote,
            &team,
            &InitialCommit {
                actor: ACTOR.into(),
                timestamp: TIME.into(),
                operation: "setup".into(),
            },
        )?;
        Ok((root, team, remote))
    }

    fn edit(key: &str, team: &NewTeam, cloud: Option<CloudDraft>) -> FrozenSend {
        FrozenSend {
            key: key.into(),
            actor: ACTOR.into(),
            timestamp: TIME.into(),
            team: team.id().into(),
            draft: Draft {
                title: "Revision".into(),
                body: key.into(),
                cloud,
                ..Draft::default()
            },
        }
    }

    #[test]
    fn a_concurrent_push_after_the_receipt_preserves_both_versions() -> io::Result<()> {
        let (root, team, remote) = fixture("draft-race")?;
        let first = save(&root, &team, &remote, &edit("1-1", &team, None))?;
        let change = edit("2-1", &team, Some(first.clone()));
        let other = edit("3-1", &team, Some(first));
        let mut ready = Vec::new();
        let fork = save_observed(&root, &team, &remote, &change, &mut |candidate| {
            if candidate.copy == "primary" {
                save(&root.join("other"), &team, &remote, &other)?;
            }
            ready.push(candidate.copy);
            Ok(())
        })?;
        assert_eq!(ready, ["primary", "copy-2-1"]);
        assert_eq!(fork.copy, "copy-2-1");
        assert_eq!(save(&root, &team, &remote, &change)?, fork);
        let (drafts, _) = discover(&root, &team, &remote, ACTOR)?;
        let mut bodies: Vec<_> = drafts.iter().map(|d| d.body.as_str()).collect();
        bodies.sort_unstable();
        assert_eq!(bodies, ["2-1", "3-1"]);
        fs::remove_dir_all(root)
    }

    #[test]
    fn rejected_push_with_unchanged_destination_does_not_fork() -> io::Result<()> {
        let (root, team, remote) = fixture("draft-refusal")?;
        let op = edit("1-1", &team, None);
        // An existing parent ref prevents creating a child in this temporary repository.
        let prefix = format!("refs/heads/drafts/{ACTOR}/{}", op.letter());
        git(
            Path::new(&remote),
            &["update-ref", &prefix, "refs/heads/main"],
        )?;
        let mut copies = Vec::new();
        let result = save_observed(&root, &team, &remote, &op, &mut |candidate| {
            copies.push(candidate.copy);
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(copies, ["primary"]);
        fs::remove_dir_all(root)
    }

    #[test]
    fn advertised_copy_cannot_substitute_other_letters_authors_or_attachment_paths()
    -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("synod-invalid-copy-{}", std::process::id()));
        fs::create_dir(&root)?;
        git(&root, &["init"])?;
        let path = root.join("letters/one");
        fs::create_dir_all(&path)?;
        for (letter, actor, expected) in [
            ("other", ACTOR, "Cloud draft identity mismatch"),
            ("one", "member-bob", "Cloud draft identity mismatch"),
            ("one", ACTOR, "Invalid cloud attachment ID"),
        ] {
            let envelope = serde_json::json!({
                "letter_id": letter, "from": actor, "to": "member-bob", "title": "Copy",
                "attachments": [{"attachment_id": "../invalid", "filename": "image.png"}]
            });
            fs::write(path.join("envelope.json"), serde_json::to_vec(&envelope)?)?;
            git(&root, &["add", "--", "letters"])?;
            git(
                &root,
                &[
                    "-c",
                    "user.name=fixture",
                    "-c",
                    "user.email=test@localhost",
                    "commit",
                    "-m",
                    "test: reject invalid draft metadata",
                ],
            )?;
            let revision = decode(git(&root, &["rev-parse", "HEAD"])?)?.trim().into();
            let copy = CloudDraft {
                letter: "one".into(),
                copy: "primary".into(),
                revision,
            };
            assert_eq!(
                load(&root, ACTOR, copy).err().map(|e| e.to_string()),
                Some(expected.into())
            );
        }
        fs::remove_dir_all(root)
    }

    #[test]
    fn save_and_discovery_enforce_the_same_team_and_author() -> io::Result<()> {
        let (root, team, remote) = fixture("draft-identity")?;
        let wrong: NewTeam = serde_json::from_str(
            &include_str!("../../../tests/fixtures/v1/team/team.json")
                .replace(team.id(), "team-other"),
        )?;
        let op = edit("1-1", &team, None);
        assert!(save(&root, &wrong, &remote, &op).is_err());
        assert!(save(&root, &wrong, &remote, &edit("1-1", &wrong, None)).is_err());
        assert!(save(&root, &team, &remote, &edit("../bad", &team, None)).is_err());
        assert!(discover(&root, &wrong, &remote, ACTOR).is_err());
        assert!(discover_verified(&root, &team, &remote, "unknown").is_err());
        let mut change = edit("2-1", &team, None);
        change.actor = "unknown".into();
        assert!(save(&root, &team, &remote, &change).is_err());
        change.actor = "assistant-alice".into();
        published_snapshot(&root, &team, &remote)?;
        save(&root, &team, &remote, &change)?;
        assert_eq!(discover(&root, &team, &remote, &change.actor)?.0.len(), 1);
        assert_eq!(
            discover_verified(&root, &team, &remote, &change.actor)?
                .0
                .len(),
            1
        );
        assert!(
            discover_verified(&root, &team, &remote, ACTOR)?
                .0
                .is_empty()
        );
        fs::remove_dir_all(root)
    }
}
