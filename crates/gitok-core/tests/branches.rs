mod common;

use std::path::Path;

use common::{commit, git, repository, save, write};
use gitok_core::{BranchEntry, Merged, branches, delete_branch, merge, rename_branch};

/// Baris `name` seperti yang dibaca Gitok.
fn entry(repo: &Path, name: &str) -> BranchEntry {
    branches(repo)
        .unwrap()
        .into_iter()
        .find(|branch| branch.name == name)
        .unwrap_or_else(|| panic!("branch {name} tidak ada"))
}

fn names(repo: &Path) -> Vec<String> {
    branches(repo)
        .unwrap()
        .into_iter()
        .filter(|branch| !branch.is_remote)
        .map(|branch| branch.name)
        .collect()
}

#[test]
fn rename_changes_the_name_and_follows_the_branch_you_are_on() {
    let dir = repository(&[("a", b"a\n")]);
    let repo = dir.path();
    git(repo, &["switch", "-c", "lama"]);
    save(repo, "b.txt", "di lama\n");
    git(repo, &["switch", "main"]);
    let tip = git(repo, &["rev-parse", "lama"]);
    rename_branch(repo, &entry(repo, "lama"), "baru").unwrap();
    assert!(!names(repo).contains(&"lama".into()));
    assert_eq!(git(repo, &["rev-parse", "baru"]), tip);

    rename_branch(repo, &entry(repo, "main"), "utama").unwrap();
    assert_eq!(git(repo, &["symbolic-ref", "--short", "HEAD"]), "utama");
    assert!(
        branches(repo)
            .unwrap()
            .iter()
            .all(|branch| { !branch.is_current || branch.name == "utama" })
    );
}

#[test]
fn rename_refuses_a_name_that_exists_and_a_branch_that_is_gone() {
    let dir = repository(&[("a", b"a\n")]);
    let repo = dir.path();
    git(repo, &["switch", "-c", "fitur"]);
    git(repo, &["switch", "main"]);
    rename_branch(repo, &entry(repo, "main"), "fitur").unwrap_err();
    assert!(names(repo).contains(&"main".into()));

    let gone = BranchEntry {
        name: "hilang".into(),
        is_remote: false,
        is_current: false,
        worktree: None,
        updated: String::new(),
        subject: String::new(),
    };
    rename_branch(repo, &gone, "baru").unwrap_err();
    assert!(!names(repo).contains(&"baru".into()));
}

#[test]
fn a_branch_of_another_worktree_cannot_be_renamed_or_deleted() {
    let dir = repository(&[("a", b"a\n")]);
    let repo = dir.path();
    git(repo, &["switch", "-c", "di-sana"]);
    save(repo, "b.txt", "di sana\n");
    git(repo, &["switch", "main"]);
    let elsewhere = tempfile::TempDir::new().unwrap();
    git(
        repo,
        &[
            "worktree",
            "add",
            elsewhere.path().to_str().unwrap(),
            "di-sana",
        ],
    );
    let branch = entry(repo, "di-sana");
    assert!(branch.worktree.is_some());
    rename_branch(repo, &branch, "berpindah").unwrap_err();
    delete_branch(repo, &branch).unwrap_err();
    assert!(names(repo).contains(&"di-sana".into()));
    assert_eq!(
        git(elsewhere.path(), &["symbolic-ref", "--short", "HEAD"]),
        "di-sana"
    );
}

#[test]
fn delete_removes_a_merged_branch_and_keeps_the_rest() {
    let dir = repository(&[("a", b"a\n")]);
    let repo = dir.path();
    git(repo, &["switch", "-c", "topik"]);
    save(repo, "b.txt", "topik\n");
    git(repo, &["switch", "main"]);
    git(repo, &["merge", "--ff-only", "topik"]);
    delete_branch(repo, &entry(repo, "topik")).unwrap();
    assert!(!names(repo).contains(&"topik".into()));

    git(repo, &["switch", "-c", "sendiri"]);
    save(repo, "c.txt", "sendiri\n");
    git(repo, &["switch", "main"]);
    delete_branch(repo, &entry(repo, "sendiri")).unwrap_err();
    assert!(names(repo).contains(&"sendiri".into()));

    delete_branch(repo, &entry(repo, "main")).unwrap_err();
    assert_eq!(git(repo, &["symbolic-ref", "--short", "HEAD"]), "main");
}

#[test]
fn merge_fast_forwards_and_reports_when_nothing_is_new() {
    let dir = repository(&[("a", b"a\n")]);
    let repo = dir.path();
    git(repo, &["switch", "-c", "topik"]);
    save(repo, "b.txt", "topik\n");
    git(repo, &["switch", "main"]);
    let tip = git(repo, &["rev-parse", "topik"]);

    assert_eq!(
        merge(repo, &entry(repo, "topik"), "main").unwrap(),
        Merged::FastForward
    );
    assert_eq!(git(repo, &["rev-parse", "main"]), tip);
    assert_eq!(
        merge(repo, &entry(repo, "topik"), "main").unwrap(),
        Merged::Unchanged
    );
    assert_eq!(git(repo, &["rev-list", "--count", "main"]), "2");
}

#[test]
fn merge_makes_a_commit_when_both_sides_moved() {
    let dir = repository(&[("a", b"a\n")]);
    let repo = dir.path();
    git(repo, &["switch", "-c", "topik"]);
    save(repo, "b.txt", "topik\n");
    git(repo, &["switch", "main"]);
    save(repo, "c.txt", "main\n");
    let tip = git(repo, &["rev-parse", "topik"]);

    assert_eq!(
        merge(repo, &entry(repo, "topik"), "main").unwrap(),
        Merged::Committed
    );
    assert_eq!(
        git(repo, &["rev-parse", "HEAD^2"]),
        tip,
        "induk keduanya harus topik"
    );
    assert!(repo.join("b.txt").exists());
    assert!(repo.join("c.txt").exists());
}

#[test]
fn merge_stops_at_conflicts_until_a_commit_finishes_it() {
    let dir = repository(&[("a", b"awal\n")]);
    let repo = dir.path();
    git(repo, &["switch", "-c", "topik"]);
    write(repo, "a", "topik\n");
    git(repo, &["commit", "-qam", "topik"]);
    git(repo, &["switch", "main"]);
    write(repo, "a", "main\n");
    git(repo, &["commit", "-qam", "main"]);
    let tip = git(repo, &["rev-parse", "topik"]);

    let Merged::Conflicts { message } = merge(repo, &entry(repo, "topik"), "main").unwrap() else {
        panic!("harus berhenti di bentrok");
    };
    assert!(message.contains("topik"), "pesannya: {message}");
    // Operasi yang sama tidak boleh dimulai lagi selagi menunggu commit.
    merge(repo, &entry(repo, "topik"), "main").unwrap_err();

    write(repo, "a", "gabungan\n");
    git(repo, &["add", "a"]);
    commit(repo, &message).unwrap();
    assert_eq!(git(repo, &["rev-parse", "HEAD^2"]), tip);
    assert_eq!(git(repo, &["status", "--porcelain"]), "");
}

#[test]
fn merge_refuses_when_the_active_branch_has_changed() {
    let dir = repository(&[("a", b"a\n")]);
    let repo = dir.path();
    git(repo, &["switch", "-c", "topik"]);
    save(repo, "b.txt", "topik\n");
    git(repo, &["switch", "main"]);
    git(repo, &["switch", "-c", "lain"]);
    save(repo, "c.txt", "lain\n");

    let error = merge(repo, &entry(repo, "topik"), "main")
        .unwrap_err()
        .to_string();
    assert!(error.contains("lain"), "pesannya: {error}");
    assert_eq!(git(repo, &["symbolic-ref", "--short", "HEAD"]), "lain");
    assert!(!repo.join("b.txt").exists(), "tidak ada yang bergabung");
}
