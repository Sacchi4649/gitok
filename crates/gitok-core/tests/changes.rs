//! Diff, stage, unstage, dan commit terhadap repo git sungguhan.

use std::{fs, path::Path, process::Command};

use gitok_core::{
    Area, Change, ChangeKind, Diff, GitError, RepoState, RepoStatus, Workspace, diff, stage,
    unstage,
};
use tempfile::TempDir;

mod common;
use common::{ODD_NAMES, commit, hook};

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "protocol.file.allow=always"])
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// Repo tanpa commit. Identitas dan tanda tangan diatur per repo supaya tidak
/// bergantung pada konfigurasi komputer yang menjalankan tes.
fn empty_repository() -> TempDir {
    let temp = TempDir::new().unwrap();
    git(temp.path(), &["init", "-qb", "main"]);
    for (key, value) in [
        ("user.name", "Test"),
        ("user.email", "test@example.com"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", ".git/hooks"),
        ("core.autocrlf", "false"),
    ] {
        git(temp.path(), &["config", key, value]);
    }
    temp
}

fn repository(files: &[(&str, &str)]) -> TempDir {
    let temp = empty_repository();
    for (name, content) in files {
        write(temp.path(), name, content);
    }
    git(temp.path(), &["add", "-A"]);
    git(temp.path(), &["commit", "-qm", "initial"]);
    temp
}

fn write(dir: &Path, name: &str, content: impl AsRef<[u8]>) {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn status(dir: &Path) -> RepoStatus {
    let workspace = Workspace::open(dir).unwrap();
    match &workspace.root().state {
        RepoState::Ready(status) => status.clone(),
        state => panic!("{state:?}"),
    }
}

fn names(changes: &[Change]) -> Vec<(&str, ChangeKind)> {
    let mut names = changes
        .iter()
        .map(|change| (change.path.to_str().unwrap(), change.kind))
        .collect::<Vec<_>>();
    names.sort_by_key(|(name, _)| *name);
    names
}

fn patch(dir: &Path, area: Area, change: &Change) -> String {
    match diff(dir, area, change).unwrap() {
        Diff::Patch(patch) => patch,
        Diff::TooLarge => panic!("too large"),
    }
}

#[test]
fn only_the_chosen_files_are_staged_and_unstaged() {
    let temp = repository(&[("a.txt", "a\n"), ("b.txt", "b\n"), ("remove.txt", "h\n")]);
    let dir = temp.path();
    write(dir, "a.txt", "edit\n");
    write(dir, "b.txt", "edit\n");
    fs::remove_file(dir.join("remove.txt")).unwrap();
    for name in ODD_NAMES {
        write(dir, name, "new\n");
    }

    let chosen = status(dir)
        .unstaged
        .into_iter()
        .filter(|change| change.path != Path::new("a.txt") && change.path != Path::new("b.txt"))
        .collect::<Vec<_>>();
    assert_eq!(chosen.len(), ODD_NAMES.len() + 1);
    stage(dir, &chosen).unwrap();
    let after = status(dir);
    assert_eq!(after.staged.len(), chosen.len());
    assert_eq!(
        names(&after.unstaged),
        [
            ("a.txt", ChangeKind::Modified),
            ("b.txt", ChangeKind::Modified)
        ]
    );

    // Sebagai pola, nama ini juga cocok dengan `remove.txt`.
    let pattern = after
        .staged
        .iter()
        .find(|change| change.path == Path::new(ODD_NAMES[0]))
        .unwrap();
    unstage(dir, std::slice::from_ref(pattern)).unwrap();
    let after = status(dir);
    assert_eq!(after.staged.len(), chosen.len() - 1);
    assert!(names(&after.staged).contains(&("remove.txt", ChangeKind::Deleted)));

    // Tanpa pilihan, tidak ada yang berubah.
    unstage(dir, &[]).unwrap();
    assert_eq!(status(dir), after);
    unstage(dir, &after.staged).unwrap();
    assert_eq!(status(dir).staged, []);
    assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "edit\n");
}

#[test]
fn unstaging_a_rename_restores_both_sides() {
    let temp = repository(&[("old.txt", "one\ntwo\nthree\n")]);
    let dir = temp.path();
    git(dir, &["mv", "old.txt", "new.txt"]);

    let staged = status(dir).staged;
    assert_eq!(names(&staged), [("new.txt", ChangeKind::Renamed)]);
    let text = patch(dir, Area::Staged, &staged[0]);
    assert!(text.contains("rename from old.txt"), "{text}");

    unstage(dir, &staged).unwrap();
    let after = status(dir);
    assert_eq!(after.staged, []);
    assert_eq!(
        names(&after.unstaged),
        [
            ("new.txt", ChangeKind::Untracked),
            ("old.txt", ChangeKind::Deleted)
        ]
    );
    stage(dir, &after.unstaged).unwrap();
    assert_eq!(status(dir).staged, staged);
}

#[test]
fn the_first_commit_can_be_prepared_undone_and_made() {
    let temp = empty_repository();
    let dir = temp.path();
    write(dir, "a.txt", "a\n");

    stage(dir, &status(dir).unstaged).unwrap();
    assert_eq!(names(&status(dir).staged), [("a.txt", ChangeKind::Added)]);
    unstage(dir, &status(dir).staged).unwrap();
    assert_eq!(
        names(&status(dir).unstaged),
        [("a.txt", ChangeKind::Untracked)]
    );

    stage(dir, &status(dir).unstaged).unwrap();
    // Baris berawalan `#` adalah bagian pesan, bukan komentar editor.
    let message = "Title é\n\n# not a comment\nLine \"second\"";
    let hash = commit(dir, message).unwrap();
    assert!(status(dir).is_clean());
    assert_eq!(git(dir, &["log", "-1", "--format=%B"]).trim(), message);
    let latest = git(dir, &["log", "-1", "--format=%h"]);
    assert_eq!(hash.as_deref(), Some(latest.trim()));
}

#[test]
fn a_refused_commit_explains_why_and_keeps_the_staged_files() {
    let temp = repository(&[("a.txt", "a\n")]);
    let dir = temp.path();
    let reason = |result: Result<_, GitError>| match result {
        Err(GitError::Failed(message)) => message,
        other => panic!("{other:?}"),
    };
    assert!(reason(commit(dir, "empty")).contains("nothing to commit"));

    write(dir, "a.txt", "edit\n");
    stage(dir, &status(dir).unstaged).unwrap();
    assert!(reason(commit(dir, "  \n")).contains("empty commit message"));

    let pre_commit = dir.join(".git/hooks/pre-commit");
    hook(&pre_commit, "echo 'lint failed'\nexit 1");
    assert_eq!(reason(commit(dir, "rejected")), "lint failed");
    fs::remove_file(pre_commit).unwrap();
    assert_eq!(status(dir).staged.len(), 1);
    commit(dir, "ok").unwrap();
    assert!(status(dir).is_clean());
}

#[test]
fn hooks_may_still_complete_the_commit() {
    let temp = repository(&[("a.txt", "a\n")]);
    let dir = temp.path();
    write(dir, "a.txt", "edit\n");
    stage(dir, &status(dir).unstaged).unwrap();
    let hooks = dir.join(".git/hooks");
    hook(
        &hooks.join("pre-commit"),
        "echo formatted >> a.txt; git add a.txt",
    );
    hook(
        &hooks.join("commit-msg"),
        "echo 'Reviewed-by: hook' >> \"$1\"",
    );
    commit(dir, "message").unwrap();
    assert_eq!(git(dir, &["show", "HEAD:a.txt"]), "edit\nformatted\n");
    let message = git(dir, &["log", "-1", "--format=%B"]);
    assert!(message.contains("Reviewed-by: hook"), "{message}");
    assert!(status(dir).is_clean());
}

#[test]
fn each_area_shows_its_own_difference() {
    let temp = repository(&[("a.txt", "one\ntwo\n")]);
    let dir = temp.path();
    // Konfigurasi yang mengubah bentuk patch tidak boleh berpengaruh.
    for (key, value) in [
        ("diff.noprefix", "true"),
        ("diff.mnemonicPrefix", "true"),
        ("diff.external", "false"),
        ("color.ui", "always"),
        ("core.quotePath", "true"),
    ] {
        git(dir, &["config", key, value]);
    }
    write(dir, "a.txt", "one\nstage\n");
    stage(dir, &status(dir).unstaged).unwrap();
    write(dir, "a.txt", "one\nwork\n");
    write(dir, "sub/é new.txt", "content\n");
    write(dir, "empty", "");
    write(dir, "binary", [0, 159, 146, 150]);

    let status = status(dir);
    let staged = patch(dir, Area::Staged, &status.staged[0]);
    assert!(staged.contains("--- a/a.txt\n+++ b/a.txt\n"), "{staged}");
    assert!(staged.contains("\n-two\n+stage\n"), "{staged}");
    let find = |name: &str| {
        status
            .unstaged
            .iter()
            .find(|change| change.path == Path::new(name))
            .unwrap()
    };
    let unstaged = patch(dir, Area::Unstaged, find("a.txt"));
    assert!(unstaged.contains("\n-stage\n+work\n"), "{unstaged}");
    let new = patch(dir, Area::Unstaged, find("sub/é new.txt"));
    assert!(new.contains("+++ b/sub/é new.txt"), "{new}");
    assert!(new.ends_with("+content\n"), "{new}");
    assert!(patch(dir, Area::Unstaged, find("empty")).contains("new file mode"));
    assert!(patch(dir, Area::Unstaged, find("binary")).contains("Binary files"));

    fs::remove_file(dir.join("empty")).unwrap();
    assert!(diff(dir, Area::Unstaged, find("empty")).is_err());
}

#[test]
fn a_huge_difference_is_not_loaded() {
    let temp = repository(&[("a.txt", "a\n")]);
    let dir = temp.path();
    write(dir, "big.txt", "a sufficiently long line\n".repeat(400_000));
    let status = status(dir);
    assert_eq!(
        diff(dir, Area::Unstaged, &status.unstaged[0]).unwrap(),
        Diff::TooLarge
    );
}

#[test]
fn a_conflict_is_shown_against_this_branch_and_resolved_by_staging() {
    let temp = repository(&[("a.txt", "initial\n"), ("b.txt", "initial\n")]);
    let dir = temp.path();
    git(dir, &["switch", "-qc", "other"]);
    write(dir, "a.txt", "from other\n");
    git(dir, &["commit", "-qam", "other"]);
    git(dir, &["switch", "-q", "main"]);
    write(dir, "a.txt", "from main\n");
    git(dir, &["commit", "-qam", "main"]);
    let merge = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["merge", "-q", "other"])
        .output()
        .unwrap();
    assert!(!merge.status.success());

    let conflicts = status(dir).conflicts;
    assert_eq!(names(&conflicts), [("a.txt", ChangeKind::Conflicted)]);
    let text = patch(dir, Area::Conflicts, &conflicts[0]);
    assert!(text.starts_with("diff --git a/a.txt b/a.txt\n"), "{text}");
    assert!(text.contains("+from other\n"), "{text}");

    let refused = stage(dir, &conflicts).unwrap_err().to_string();
    assert!(refused.contains("still has conflict markers"), "{refused}");
    assert_eq!(status(dir).conflicts, conflicts);

    write(dir, "a.txt", "merged\n");
    stage(dir, &conflicts).unwrap();
    assert_eq!(status(dir).conflicts, []);
    commit(dir, "merge").unwrap();
    assert_eq!(
        git(dir, &["log", "-1", "--format=%P"])
            .split_whitespace()
            .count(),
        2
    );
}

#[test]
fn thousands_of_files_are_staged_at_once() {
    let temp = empty_repository();
    let dir = temp.path();
    let folder = "folder-with-a-very-long-name/".repeat(4);
    for index in 0..5_000 {
        write(dir, &format!("{folder}{index}.txt"), "");
    }
    stage(dir, &status(dir).unstaged).unwrap();
    let staged = status(dir).staged;
    assert_eq!(staged.len(), 5_000);
    unstage(dir, &staged).unwrap();
    assert_eq!(status(dir).staged, []);
}

#[test]
fn a_submodule_commit_is_recorded_by_staging_its_pointer() {
    let origin = repository(&[("a.txt", "a\n")]);
    let temp = repository(&[("README.md", "app\n")]);
    let dir = temp.path();
    git(
        dir,
        &[
            "submodule",
            "add",
            "-q",
            origin.path().to_str().unwrap(),
            "libs/a",
        ],
    );
    git(dir, &["commit", "-qm", "submodule"]);
    let submodule = dir.join("libs/a");
    git(&submodule, &["config", "user.name", "Test"]);
    git(&submodule, &["config", "user.email", "test@example.com"]);
    git(&submodule, &["config", "commit.gpgsign", "false"]);

    write(&submodule, "a.txt", "edit\n");
    let changes = Workspace::open(dir)
        .unwrap()
        .find(&common::real(&submodule))
        .unwrap()
        .status()
        .unwrap()
        .unstaged
        .clone();
    stage(&submodule, &changes).unwrap();
    commit(&submodule, "in submodule").unwrap();

    let pointer = status(dir).unstaged;
    assert_eq!(names(&pointer), [("libs/a", ChangeKind::Modified)]);
    assert!(pointer[0].is_submodule);
    stage(dir, &pointer).unwrap();
    commit(dir, "record submodule").unwrap();
    let workspace = Workspace::open(dir).unwrap();
    assert!(workspace.root().status().unwrap().is_clean());
    assert_eq!(workspace.repos[1].drift, None);
}
