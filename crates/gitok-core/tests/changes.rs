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
        ("user.name", "Tes"),
        ("user.email", "tes@example.com"),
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
    git(temp.path(), &["commit", "-qm", "awal"]);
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
        Diff::TooLarge => panic!("terlalu besar"),
    }
}

#[test]
fn only_the_chosen_files_are_staged_and_unstaged() {
    let temp = repository(&[("a.txt", "a\n"), ("b.txt", "b\n"), ("hapus.txt", "h\n")]);
    let dir = temp.path();
    write(dir, "a.txt", "ubah\n");
    write(dir, "b.txt", "ubah\n");
    fs::remove_file(dir.join("hapus.txt")).unwrap();
    for name in ODD_NAMES {
        write(dir, name, "baru\n");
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

    // Sebagai pola, nama ini juga cocok dengan `hapus.txt`.
    let pattern = after
        .staged
        .iter()
        .find(|change| change.path == Path::new(ODD_NAMES[0]))
        .unwrap();
    unstage(dir, std::slice::from_ref(pattern)).unwrap();
    let after = status(dir);
    assert_eq!(after.staged.len(), chosen.len() - 1);
    assert!(names(&after.staged).contains(&("hapus.txt", ChangeKind::Deleted)));

    // Tanpa pilihan, tidak ada yang berubah.
    unstage(dir, &[]).unwrap();
    assert_eq!(status(dir), after);
    unstage(dir, &after.staged).unwrap();
    assert_eq!(status(dir).staged, []);
    assert_eq!(fs::read_to_string(dir.join("a.txt")).unwrap(), "ubah\n");
}

#[test]
fn unstaging_a_rename_restores_both_sides() {
    let temp = repository(&[("lama.txt", "satu\ndua\ntiga\n")]);
    let dir = temp.path();
    git(dir, &["mv", "lama.txt", "baru.txt"]);

    let staged = status(dir).staged;
    assert_eq!(names(&staged), [("baru.txt", ChangeKind::Renamed)]);
    let text = patch(dir, Area::Staged, &staged[0]);
    assert!(text.contains("rename from lama.txt"), "{text}");

    unstage(dir, &staged).unwrap();
    let after = status(dir);
    assert_eq!(after.staged, []);
    assert_eq!(
        names(&after.unstaged),
        [
            ("baru.txt", ChangeKind::Untracked),
            ("lama.txt", ChangeKind::Deleted)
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
    let message = "Judul é\n\n# bukan komentar\nBaris \"kedua\"";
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
    assert!(reason(commit(dir, "kosong")).contains("nothing to commit"));

    write(dir, "a.txt", "ubah\n");
    stage(dir, &status(dir).unstaged).unwrap();
    assert!(reason(commit(dir, "  \n")).contains("empty commit message"));

    let pre_commit = dir.join(".git/hooks/pre-commit");
    hook(&pre_commit, "echo 'lint gagal'\nexit 1");
    assert_eq!(reason(commit(dir, "ditolak")), "lint gagal");
    fs::remove_file(pre_commit).unwrap();
    assert_eq!(status(dir).staged.len(), 1);
    commit(dir, "ok").unwrap();
    assert!(status(dir).is_clean());
}

#[test]
fn hooks_may_still_complete_the_commit() {
    let temp = repository(&[("a.txt", "a\n")]);
    let dir = temp.path();
    write(dir, "a.txt", "ubah\n");
    stage(dir, &status(dir).unstaged).unwrap();
    let hooks = dir.join(".git/hooks");
    hook(
        &hooks.join("pre-commit"),
        "echo rapi >> a.txt; git add a.txt",
    );
    hook(
        &hooks.join("commit-msg"),
        "echo 'Reviewed-by: hook' >> \"$1\"",
    );
    commit(dir, "pesan").unwrap();
    assert_eq!(git(dir, &["show", "HEAD:a.txt"]), "ubah\nrapi\n");
    let message = git(dir, &["log", "-1", "--format=%B"]);
    assert!(message.contains("Reviewed-by: hook"), "{message}");
    assert!(status(dir).is_clean());
}

#[test]
fn each_area_shows_its_own_difference() {
    let temp = repository(&[("a.txt", "satu\ndua\n")]);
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
    write(dir, "a.txt", "satu\nstage\n");
    stage(dir, &status(dir).unstaged).unwrap();
    write(dir, "a.txt", "satu\nkerja\n");
    write(dir, "sub/é baru.txt", "isi\n");
    write(dir, "kosong", "");
    write(dir, "biner", [0, 159, 146, 150]);

    let status = status(dir);
    let staged = patch(dir, Area::Staged, &status.staged[0]);
    assert!(staged.contains("--- a/a.txt\n+++ b/a.txt\n"), "{staged}");
    assert!(staged.contains("\n-dua\n+stage\n"), "{staged}");
    let find = |name: &str| {
        status
            .unstaged
            .iter()
            .find(|change| change.path == Path::new(name))
            .unwrap()
    };
    let unstaged = patch(dir, Area::Unstaged, find("a.txt"));
    assert!(unstaged.contains("\n-stage\n+kerja\n"), "{unstaged}");
    let new = patch(dir, Area::Unstaged, find("sub/é baru.txt"));
    assert!(new.contains("+++ b/sub/é baru.txt"), "{new}");
    assert!(new.ends_with("+isi\n"), "{new}");
    assert!(patch(dir, Area::Unstaged, find("kosong")).contains("new file mode"));
    assert!(patch(dir, Area::Unstaged, find("biner")).contains("Binary files"));

    fs::remove_file(dir.join("kosong")).unwrap();
    assert!(diff(dir, Area::Unstaged, find("kosong")).is_err());
}

#[test]
fn a_huge_difference_is_not_loaded() {
    let temp = repository(&[("a.txt", "a\n")]);
    let dir = temp.path();
    write(
        dir,
        "besar.txt",
        "baris yang cukup panjang\n".repeat(400_000),
    );
    let status = status(dir);
    assert_eq!(
        diff(dir, Area::Unstaged, &status.unstaged[0]).unwrap(),
        Diff::TooLarge
    );
}

#[test]
fn a_conflict_is_shown_against_this_branch_and_resolved_by_staging() {
    let temp = repository(&[("a.txt", "awal\n"), ("b.txt", "awal\n")]);
    let dir = temp.path();
    git(dir, &["switch", "-qc", "lain"]);
    write(dir, "a.txt", "dari lain\n");
    git(dir, &["commit", "-qam", "lain"]);
    git(dir, &["switch", "-q", "main"]);
    write(dir, "a.txt", "dari main\n");
    git(dir, &["commit", "-qam", "main"]);
    let merge = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["merge", "-q", "lain"])
        .output()
        .unwrap();
    assert!(!merge.status.success());

    let conflicts = status(dir).conflicts;
    assert_eq!(names(&conflicts), [("a.txt", ChangeKind::Conflicted)]);
    let text = patch(dir, Area::Conflicts, &conflicts[0]);
    assert!(text.starts_with("diff --git a/a.txt b/a.txt\n"), "{text}");
    assert!(text.contains("+dari lain\n"), "{text}");

    let refused = stage(dir, &conflicts).unwrap_err().to_string();
    assert!(refused.contains("still has conflict markers"), "{refused}");
    assert_eq!(status(dir).conflicts, conflicts);

    write(dir, "a.txt", "gabungan\n");
    stage(dir, &conflicts).unwrap();
    assert_eq!(status(dir).conflicts, []);
    commit(dir, "gabung").unwrap();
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
    let folder = "folder-dengan-nama-yang-panjang-sekali/".repeat(4);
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
    git(&submodule, &["config", "user.name", "Tes"]);
    git(&submodule, &["config", "user.email", "tes@example.com"]);
    git(&submodule, &["config", "commit.gpgsign", "false"]);

    write(&submodule, "a.txt", "ubah\n");
    let changes = Workspace::open(dir)
        .unwrap()
        .find(&common::real(&submodule))
        .unwrap()
        .status()
        .unwrap()
        .unstaged
        .clone();
    stage(&submodule, &changes).unwrap();
    commit(&submodule, "di submodule").unwrap();

    let pointer = status(dir).unstaged;
    assert_eq!(names(&pointer), [("libs/a", ChangeKind::Modified)]);
    assert!(pointer[0].is_submodule);
    stage(dir, &pointer).unwrap();
    commit(dir, "catat submodule").unwrap();
    let workspace = Workspace::open(dir).unwrap();
    assert!(workspace.root().status().unwrap().is_clean());
    assert_eq!(workspace.repos[1].drift, None);
}
