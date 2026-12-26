mod common;

use std::{fs, path::Path, process::Command};

use common::{git, repository, status, write};
use gitok_core::Revision;

fn read(repo: &Path) -> Revision {
    Revision::read(repo, &status(repo).branch).unwrap()
}

#[test]
fn amend_preserves_the_body_author_draft_files_and_unstaged_edits() {
    let dir = repository(&[("a", b"base\n")]);
    let repo = dir.path();
    git(
        repo,
        &["commit", "--allow-empty", "-qm", "Title\n\n  body\n\nnotes"],
    );
    let author = git(repo, &["log", "-1", "--format=%an <%ae> %at"]);
    git(repo, &["config", "user.name", "Other"]);
    let first = read(repo);
    assert_eq!(first.message(), "Title\n\n  body\n\nnotes");
    assert!(first.changes().is_empty());
    assert!(first.amend(repo, "  \n").is_err());
    first.amend(repo, "Better\n\n  body\n\nnotes").unwrap();
    assert_eq!(git(repo, &["log", "-1", "--format=%an <%ae> %at"]), author);
    write(repo, "a", "staged\n");
    git(repo, &["add", "a"]);
    write(repo, "a", "local\n");
    write(repo, "new", "new\n");
    let next = read(repo);
    assert_eq!(next.message(), "Better\n\n  body\n\nnotes");
    assert_eq!(next.changes().len(), 1);
    assert_eq!(next.staged()[0].path, Path::new("a"));
    next.amend(repo, next.message()).unwrap();
    assert_eq!(git(repo, &["show", "HEAD:a"]), "staged");
    assert_eq!(git(repo, &["rev-list", "--count", "HEAD"]), "2");
    assert_eq!(fs::read_to_string(repo.join("a")).unwrap(), "local\n");
    assert!(repo.join("new").exists());
}

#[test]
fn undo_keeps_the_exact_index_worktree_and_original_commit() {
    let dir = repository(&[("a", b"base\n")]);
    let repo = dir.path();
    let base = git(repo, &["rev-parse", "HEAD"]);
    write(repo, "a", "committed\n");
    git(repo, &["commit", "-qam", "second"]);
    write(repo, "a", "staged\n");
    write(repo, "b", "also staged\n");
    git(repo, &["add", "-A"]);
    write(repo, "a", "local\n");
    write(repo, "new", "untracked");
    let index = git(repo, &["write-tree"]);
    let preview = read(repo);
    assert_eq!(preview.changes().len(), 2);
    preview.undo(repo).unwrap();
    assert_eq!(git(repo, &["rev-parse", "HEAD"]), base);
    assert_eq!(git(repo, &["rev-parse", "ORIG_HEAD"]), preview.oid());
    assert_eq!(git(repo, &["write-tree"]), index);
    assert_eq!(fs::read_to_string(repo.join("a")).unwrap(), "local\n");
    assert_eq!(fs::read_to_string(repo.join("new")).unwrap(), "untracked");
    assert!(preview.undo(repo).is_err());
}

#[test]
fn root_can_be_amended_then_undone_on_a_branch() {
    let dir = repository(&[("a", b"base")]);
    let repo = dir.path();
    let first = read(repo);
    assert_eq!(first.changes().len(), 1);
    first.amend(repo, "initial").unwrap();
    git(repo, &["switch", "--detach"]);
    assert!(read(repo).undo(repo).is_err());
    git(repo, &["switch", "main"]);
    let amended = read(repo);
    amended.undo(repo).unwrap();
    let state = status(repo);
    assert!(state.branch.oid.is_none());
    assert_eq!(state.branch.label(), "main");
    assert_eq!(state.staged.len(), 1);
    assert_eq!(git(repo, &["rev-parse", "ORIG_HEAD"]), amended.oid());
    assert!(Revision::read(repo, &state.branch).is_err());
}

#[test]
fn changed_index_branch_or_publication_invalidates_approval() {
    let dir = repository(&[("a", b"base")]);
    let repo = dir.path();
    let old = read(repo);
    let refuse = || {
        assert!(old.amend(repo, "wrong").is_err());
        assert!(old.undo(repo).is_err());
        assert_eq!(git(repo, &["rev-parse", "HEAD"]), old.oid());
    };
    git(repo, &["switch", "-c", "other"]);
    refuse();
    git(repo, &["switch", "main"]);
    write(repo, "a", "staged");
    git(repo, &["add", "a"]);
    refuse();
    git(repo, &["restore", "--staged", "a"]);
    git(repo, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    refuse();
    assert!(read(repo).published());
}

#[test]
fn a_merge_uses_its_first_parent_and_detects_remote_descendants() {
    let dir = repository(&[("a", b"a")]);
    let repo = dir.path();
    git(repo, &["switch", "-c", "topic"]);
    write(repo, "b", "b");
    git(repo, &["add", "b"]);
    git(repo, &["commit", "-qm", "topic"]);
    git(repo, &["switch", "main"]);
    git(repo, &["merge", "--no-ff", "--no-edit", "topic"]);
    let merge = read(repo);
    assert_eq!(merge.parents().len(), 2);
    assert_eq!(merge.changes()[0].path, Path::new("b"));
    git(repo, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    read(repo).undo(repo).unwrap();
    assert_eq!(git(repo, &["rev-parse", "HEAD"]), merge.parents()[0]);
    assert!(read(repo).published());
    assert_eq!(
        git(repo, &["rev-parse", "refs/remotes/origin/main"]),
        merge.oid()
    );
}

#[test]
fn shallow_boundary_is_never_treated_as_an_initial_commit() {
    let dir = repository(&[("a", b"a")]);
    git(dir.path(), &["commit", "--allow-empty", "-qm", "top"]);
    let copy = tempfile::tempdir().unwrap();
    assert!(
        Command::new("git")
            .args(["clone", "-q", "--depth=1", "--no-local"])
            .arg(dir.path())
            .arg(copy.path())
            .status()
            .unwrap()
            .success()
    );
    let repo = copy.path();
    assert!(Revision::read(repo, &status(repo).branch).is_err());
}

#[test]
fn a_new_operation_or_index_lock_blocks_both_actions() {
    let dir = repository(&[("a", b"a")]);
    let repo = dir.path();
    let preview = read(repo);
    for marker in ["MERGE_HEAD", "index.lock"] {
        let path = repo.join(".git").join(marker);
        fs::write(&path, preview.oid()).unwrap();
        assert!(preview.undo(repo).is_err());
        assert!(preview.amend(repo, "wrong").is_err());
        assert_eq!(git(repo, &["rev-parse", "HEAD"]), preview.oid());
        fs::remove_file(path).unwrap();
    }
}

#[test]
fn rejecting_hook_keeps_the_old_commit_and_staging() {
    let dir = repository(&[("a", b"a")]);
    let repo = dir.path();
    write(repo, "a", "staged");
    git(repo, &["add", "a"]);
    let preview = read(repo);
    common::hook(
        &repo.join(".git/hooks/commit-msg"),
        "echo rejected >&2; exit 1",
    );
    assert!(
        preview
            .amend(repo, "attempt")
            .unwrap_err()
            .to_string()
            .contains("rejected")
    );
    assert_eq!(git(repo, &["rev-parse", "HEAD"]), preview.oid());
    assert_eq!(git(repo, &["show", ":a"]), "staged");
}

#[test]
fn undo_while_detached_leaves_the_branch_alone() {
    let dir = repository(&[("a", b"a")]);
    let repo = dir.path();
    git(repo, &["commit", "--allow-empty", "-qm", "top"]);
    git(repo, &["switch", "--detach"]);
    let preview = read(repo);
    preview.undo(repo).unwrap();
    assert_eq!(git(repo, &["rev-parse", "main"]), preview.oid());
    assert_eq!(git(repo, &["rev-parse", "HEAD"]), preview.parents()[0]);
}
