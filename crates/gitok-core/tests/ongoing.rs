//! Merge, rebase, cherry-pick, dan revert yang dimulai dari terminal.

mod common;

use std::{fs, path::Path, process::Command};

use common::{commit, git, pull, repository, save, status, write};
use gitok_core::{
    Cancel, GitError, Ongoing, RepoStatus, apply_stash, create_branch, stage, stash, stashes,
    switch,
};
use tempfile::TempDir;

/// Untuk perintah yang memang berhenti dengan kode gagal.
fn stops(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "core.editor=true"])
        .args(args)
        .output()
        .unwrap();
    assert!(!output.status.success(), "git {args:?} did not stop");
}

/// Branch `main` dan `other` yang mengubah `a.txt` dengan cara berbeda. `other`
/// punya satu commit lagi sesudahnya.
fn diverged() -> TempDir {
    let temp = repository(&[("a.txt", b"initial\n")]);
    let dir = temp.path();
    git(dir, &["switch", "-qc", "other"]);
    save(dir, "a.txt", "from other\n");
    save(dir, "b.txt", "from other\n");
    git(dir, &["switch", "-q", "main"]);
    save(dir, "a.txt", "from main\n");
    temp
}

fn resolve(dir: &Path) {
    let conflicts = status(dir).conflicts;
    assert_eq!(conflicts.len(), 1);
    write(dir, "a.txt", "merged\n");
    stage(dir, &conflicts).unwrap();
}

fn reason<T: std::fmt::Debug>(result: Result<T, GitError>) -> String {
    result.unwrap_err().to_string()
}

fn head(dir: &Path) -> String {
    git(dir, &["rev-parse", "HEAD"])
}

/// Semua yang akan membatalkan atau mengacaukan operasi itu harus ditolak
/// dengan langkah yang benar, tanpa mengubah apa pun.
fn nothing_interrupts(dir: &Path, step: &str) {
    let look = |status: &RepoStatus| (status.clone(), head(dir));
    let before = look(&status(dir));
    let branches = gitok_core::branches(dir).unwrap();
    let other = branches.iter().find(|branch| branch.name == "clean");
    for reason in [
        reason(switch(dir, other.unwrap())),
        reason(gitok_core::checkout_commit(
            dir,
            &before.0.branch,
            &before.1,
        )),
        reason(create_branch(dir, "new")),
        reason(stash(dir, "stash")),
        reason(pull(dir)),
    ] {
        let conflicts = "Some files are still in conflict. Resolve them first.";
        assert!(reason.contains(step) || reason == conflicts, "{reason}");
    }
    assert_eq!(look(&status(dir)), before);
}

#[test]
fn a_merge_ends_with_a_commit() {
    let temp = diverged();
    let dir = temp.path();
    git(dir, &["branch", "clean"]);
    stops(dir, &["merge", "other"]);
    assert_eq!(status(dir).ongoing, Some(Ongoing::Merge));
    nothing_interrupts(dir, "To finish it, commit.");
    resolve(dir);
    nothing_interrupts(dir, "To finish it, commit.");
    commit(dir, "merge").unwrap();
    assert_eq!(status(dir).ongoing, None);
}

#[test]
fn a_rebase_is_continued_in_the_terminal() {
    let temp = diverged();
    let dir = temp.path();
    git(dir, &["branch", "clean"]);
    git(dir, &["switch", "-q", "other"]);
    stops(dir, &["rebase", "main"]);
    assert_eq!(status(dir).ongoing, Some(Ongoing::Rebase));
    nothing_interrupts(dir, "git rebase --continue");

    // Bentroknya sudah selesai, tetapi rebase-nya belum.
    resolve(dir);
    let resolved = status(dir);
    assert!(resolved.conflicts.is_empty() && !resolved.is_clean());
    assert_eq!(resolved.ongoing, Some(Ongoing::Rebase));
    nothing_interrupts(dir, "git rebase --continue");
    let before = head(dir);
    let refused = reason(commit(dir, "during rebase"));
    assert!(refused.contains("git rebase --continue"), "{refused}");
    assert_eq!(head(dir), before);

    git(dir, &["-c", "core.editor=true", "rebase", "--continue"]);
    let done = status(dir);
    assert_eq!((done.ongoing, done.branch.label()), (None, "other".into()));
}

#[test]
fn a_cherry_pick_can_be_unfinished_after_its_commit() {
    let temp = diverged();
    let dir = temp.path();
    git(dir, &["branch", "clean"]);
    stops(dir, &["cherry-pick", "main..other"]);
    let stopped = Some(Ongoing::CherryPick { is_paused: false });
    assert_eq!(status(dir).ongoing, stopped);
    nothing_interrupts(dir, "To finish it, commit.");
    resolve(dir);
    commit(dir, "selected").unwrap();

    // Masih ada satu commit lagi, walau tidak ada yang tampak berubah.
    let paused = status(dir);
    assert_eq!(paused.change_count(), 0);
    assert_eq!(
        paused.ongoing,
        Some(Ongoing::CherryPick { is_paused: true })
    );
    assert!(!paused.is_clean());
    nothing_interrupts(dir, "run git cherry-pick --continue");
    git(dir, &["cherry-pick", "--continue"]);
    assert_eq!(status(dir).ongoing, None);
    assert!(dir.join("b.txt").exists());
}

#[test]
fn a_revert_ends_with_a_commit() {
    let temp = diverged();
    let dir = temp.path();
    git(dir, &["branch", "clean"]);
    save(dir, "a.txt", "newer\n");
    stops(dir, &["revert", "--no-edit", "HEAD~1"]);
    assert_eq!(
        status(dir).ongoing,
        Some(Ongoing::Revert { is_paused: false })
    );
    nothing_interrupts(dir, "To finish it, commit.");
    resolve(dir);
    commit(dir, "cancelled").unwrap();
    assert_eq!(status(dir).ongoing, None);

    save(dir, "c.txt", "one\n");
    save(dir, "a.txt", "latest\n");
    stops(dir, &["revert", "--no-edit", "HEAD~2", "HEAD~1"]);
    resolve(dir);
    commit(dir, "cancelled again").unwrap();
    assert_eq!(
        status(dir).ongoing,
        Some(Ongoing::Revert { is_paused: true })
    );
}

#[test]
fn patches_are_not_mistaken_for_a_rebase() {
    let temp = diverged();
    let dir = temp.path();
    git(dir, &["branch", "clean"]);
    let patches = TempDir::new().unwrap();
    let folder = patches.path().to_str().unwrap();
    git(dir, &["format-patch", "-q", "-o", folder, "main..other"]);
    let mut files = fs::read_dir(patches.path())
        .unwrap()
        .map(|entry| entry.unwrap().path().to_str().unwrap().to_owned())
        .collect::<Vec<_>>();
    files.sort();
    stops(dir, &["am", "-3", &files[0], &files[1]]);
    assert_eq!(status(dir).ongoing, Some(Ongoing::Patches));
    nothing_interrupts(dir, "git am --continue");
}

/// Git menyimpan penunjuknya di dalam database, bukan sebagai file.
#[test]
fn repositories_with_reftable_are_understood() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path();
    let created = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["init", "-qb", "main", "--ref-format=reftable"])
        .status();
    if !created.unwrap().success() {
        eprintln!("skipped: this Git version does not support reftable");
        return;
    }
    common::configure(dir);
    save(dir, "a.txt", "initial\n");
    git(dir, &["switch", "-qc", "other"]);
    save(dir, "a.txt", "from other\n");
    git(dir, &["switch", "-q", "main"]);
    save(dir, "a.txt", "from main\n");
    assert_eq!(status(dir).ongoing, None);
    stops(dir, &["cherry-pick", "other"]);
    assert_eq!(
        status(dir).ongoing,
        Some(Ongoing::CherryPick { is_paused: false })
    );
    resolve(dir);
    commit(dir, "selected").unwrap();
    assert_eq!(status(dir).ongoing, None);
}

/// Yang dilihat pengguna sudah tidak benar lagi saat tombolnya ditekan.
#[test]
fn a_commit_never_ends_something_that_was_not_shown() {
    let temp = diverged();
    let dir = temp.path();
    let shown = status(dir).ongoing;
    git(dir, &["merge", "-q", "--no-commit", "-s", "ours", "other"]);
    let before = head(dir);
    let commit_as_shown = |shown| gitok_core::commit(dir, "ordinary", shown, &Cancel::default());
    let refused = reason(commit_as_shown(shown));
    assert!(
        refused.contains("has changed since it was shown"),
        "{refused}"
    );
    assert!(refused.contains("A merge is not finished"), "{refused}");
    assert_eq!(head(dir), before);

    // Sebaliknya: merge yang ditampilkan ternyata sudah dibatalkan.
    let shown = status(dir).ongoing;
    git(dir, &["merge", "--abort"]);
    write(dir, "a.txt", "edit\n");
    git(dir, &["add", "a.txt"]);
    let refused = reason(commit_as_shown(shown));
    assert!(refused.contains("finished or undone"), "{refused}");
    assert_eq!(head(dir), before);
}

#[test]
fn a_stash_is_not_mixed_into_a_merge() {
    let temp = diverged();
    let dir = temp.path();
    write(dir, "c.txt", "stashed\n");
    stash(dir, "").unwrap();
    git(dir, &["merge", "-q", "--no-commit", "-s", "ours", "other"]);
    let all = stashes(dir).unwrap();
    let refused = reason(apply_stash(dir, &all[0]));
    assert!(refused.contains("To finish it, commit."), "{refused}");
    assert!(!dir.join("c.txt").exists());
}
