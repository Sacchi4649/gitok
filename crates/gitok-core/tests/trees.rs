//! Riwayat, branch, worktree, dan pointer submodule pada repo sungguhan.

mod common;

use std::{fs, path::Path};

use common::{Remotes, git, push, save};
use gitok_core::{
    BranchEntry, ChangeKind, Commit, Diff, GitError, RefKind, Workspace, Worktree, add_worktree,
    branches, commit_diff, create_branch, details, log, outermost, remove_worktree, switch,
    update_submodule, worktrees,
};

fn head(dir: &Path) -> String {
    git(dir, &["rev-parse", "HEAD"])
}

fn branch(dir: &Path) -> String {
    git(dir, &["branch", "--show-current"])
}

fn entry(dir: &Path, name: &str) -> BranchEntry {
    let all = branches(dir).unwrap();
    let found = all.iter().find(|entry| entry.name == name);
    found.unwrap_or_else(|| panic!("{name}: {all:?}")).clone()
}

fn commits(dir: &Path) -> Vec<Commit> {
    log(dir, 100).unwrap().commits
}

fn patch(dir: &Path, commit: &Commit, path: &str) -> String {
    let details = details(dir, commit).unwrap();
    let change = details
        .changes
        .iter()
        .find(|change| change.path == Path::new(path))
        .unwrap();
    match commit_diff(dir, commit, change).unwrap() {
        Diff::Patch(patch) => patch,
        Diff::TooLarge => panic!("terlalu besar"),
    }
}

fn message(result: Result<(), GitError>) -> String {
    match result {
        Err(GitError::Failed(message)) => message,
        other => panic!("{other:?}"),
    }
}

/// Proyek `app` dengan submodule `libs/sub`, semuanya sudah di-push.
fn project(remotes: &Remotes) -> std::path::PathBuf {
    let sub = remotes.clone("sub", "sub-lain");
    save(&sub, "s.txt", "satu\n");
    push(&sub).unwrap();
    let app = remotes.clone("app", "app");
    save(&app, "a.txt", "satu\n");
    let url = remotes.url("sub");
    git(&app, &["submodule", "--quiet", "add", &url, "libs/sub"]);
    git(&app, &["commit", "-qm", "Tambah submodule"]);
    push(&app).unwrap();
    // `git submodule update` dijalankan Gitok tanpa `-c` milik tes.
    git(&app, &["config", "protocol.file.allow", "always"]);
    for (key, value) in [("user.name", "Tes"), ("user.email", "tes@example.com")] {
        git(&app.join("libs/sub"), &["config", key, value]);
    }
    app
}

fn worktree(root: &Path, repo: &Path, name: &str) -> Worktree {
    let all = worktrees(root, repo).unwrap();
    let path = all.path_for(name);
    let found = all.entries.iter().find(|entry| entry.path == path);
    found.unwrap_or_else(|| panic!("{path:?}: {all:?}")).clone()
}

#[test]
fn history_lists_commits_with_their_names() {
    let remotes = Remotes::new(&["app"]);
    let (app, _) = remotes.pair("app");
    git(&app, &["tag", "-a", "v1", "-m", "rilis"]);
    git(
        &app,
        &[
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "Judul é, dua\n\nIsi satu\n\nIsi dua",
        ],
    );

    let commits = commits(&app);
    assert_eq!(commits.len(), 2);
    assert_eq!(commits[0].subject, "Judul é, dua");
    assert_eq!(commits[0].author, "Tes");
    assert_eq!(commits[0].oid, head(&app));
    assert_eq!(commits[0].parents, [commits[1].oid.clone()]);
    assert_eq!(commits[0].time.len(), 5, "{:?}", commits[0].time);
    let names = |commit: &Commit| {
        let refs = commit.refs.iter();
        refs.map(|item| (item.kind, item.name.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&commits[0]), [(RefKind::Head, "main".into())]);
    assert_eq!(
        names(&commits[1]),
        [
            (RefKind::Tag, "v1".into()),
            (RefKind::Remote, "origin/main".into())
        ]
    );
    let details = details(&app, &commits[0]).unwrap();
    assert_eq!(details.body, "Isi satu\n\nIsi dua");
    assert!(details.changes.is_empty());

    let short = log(&app, 1).unwrap();
    assert_eq!((short.commits.len(), short.has_more), (1, true));
    let exact = log(&app, 2).unwrap();
    assert_eq!((exact.commits.len(), exact.has_more), (2, false));
}

#[test]
fn user_configuration_does_not_change_the_history() {
    let remotes = Remotes::new(&["app"]);
    let (app, _) = remotes.pair("app");
    for (key, value) in [
        ("log.showSignature", "true"),
        ("log.decorate", "no"),
        ("log.date", "relative"),
        ("format.pretty", "oneline"),
        ("color.ui", "always"),
        ("diff.noprefix", "true"),
    ] {
        git(&app, &["config", key, value]);
    }
    let commits = commits(&app);
    assert_eq!(commits.len(), 1);
    assert_eq!(commits[0].refs.len(), 2);
    let patch = patch(&app, &commits[0], "a.txt");
    assert!(patch.starts_with("diff --git a/a.txt b/a.txt\n"), "{patch}");
}

#[test]
fn a_commit_shows_what_it_changed() {
    let remotes = Remotes::new(&["app"]);
    let (app, _) = remotes.pair("app");
    let long = "baris yang cukup panjang untuk dikenali\n".repeat(5);
    save(&app, "lama é.txt", &long);
    git(&app, &["mv", "lama é.txt", "baru.txt"]);
    git(&app, &["rm", "-q", "a.txt"]);
    git(&app, &["commit", "-qm", "Pindah dan hapus"]);

    let commits = commits(&app);
    let changes = details(&app, &commits[0]).unwrap().changes;
    let kinds = changes
        .iter()
        .map(|change| (change.path.to_str().unwrap(), change.kind))
        .collect::<Vec<_>>();
    assert_eq!(
        kinds,
        [
            ("a.txt", ChangeKind::Deleted),
            ("baru.txt", ChangeKind::Renamed)
        ]
    );
    assert_eq!(
        changes[1].original.as_deref(),
        Some(Path::new("lama é.txt"))
    );
    assert!(patch(&app, &commits[0], "a.txt").contains("\n-awal\n"));
    assert!(patch(&app, &commits[0], "baru.txt").contains("rename from lama é.txt"));

    // Commit pertama tidak punya induk.
    let first = commits.last().unwrap();
    assert!(first.parents.is_empty());
    assert_eq!(
        details(&app, first).unwrap().changes[0].kind,
        ChangeKind::Added
    );
    assert!(patch(&app, first, "a.txt").contains("\n+awal\n"));
}

#[test]
fn a_merge_shows_what_it_brought_in() {
    let remotes = Remotes::new(&["app"]);
    let (app, _) = remotes.pair("app");
    create_branch(&app, "fitur").unwrap();
    save(&app, "fitur.txt", "x\n");
    switch(&app, &entry(&app, "main")).unwrap();
    save(&app, "utama.txt", "y\n");
    git(&app, &["merge", "-q", "--no-edit", "fitur"]);

    let merge = &commits(&app)[0];
    assert!(merge.is_merge());
    let changes = details(&app, merge).unwrap().changes;
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].path, Path::new("fitur.txt"));
}

#[test]
fn branches_can_be_created_and_switched() {
    let remotes = Remotes::new(&["app"]);
    let (app, other) = remotes.pair("app");
    git(&other, &["switch", "-qc", "dari/teman"]);
    save(&other, "teman.txt", "x\n");
    git(&other, &["push", "-q", "-u", "origin", "dari/teman"]);
    git(&app, &["fetch", "-q"]);
    git(&app, &["remote", "set-head", "origin", "main"]);

    fs::write(app.join("a.txt"), "belum di-commit\n").unwrap();
    create_branch(&app, "fitur/baru").unwrap();
    assert_eq!(branch(&app), "fitur/baru");
    assert_eq!(
        fs::read_to_string(app.join("a.txt")).unwrap(),
        "belum di-commit\n"
    );

    // Di-push tanpa `-u`: namanya sama walau belum saling terhubung.
    git(&app, &["push", "-q", "origin", "fitur/baru"]);
    // `origin/main` sudah diwakili `main`, dan `origin/HEAD` hanya penunjuk.
    let names = branches(&app).unwrap();
    let mut names = names
        .iter()
        .map(|entry| (entry.name.as_str(), entry.is_remote, entry.is_current))
        .collect::<Vec<_>>();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            ("fitur/baru", false, true),
            ("main", false, false),
            ("origin/dari/teman", true, false)
        ]
    );

    let remote = entry(&app, "origin/dari/teman");
    assert_eq!(remote.local_name(), "dari/teman");
    switch(&app, &remote).unwrap();
    assert_eq!(branch(&app), "dari/teman");
    assert_eq!(
        git(&app, &["rev-parse", "--abbrev-ref", "@{upstream}"]),
        "origin/dari/teman"
    );

    let invalid = message(create_branch(&app, "dua kata"));
    assert_eq!(invalid, "fatal: 'dua kata' is not a valid branch name");
    assert!(message(create_branch(&app, "-x")).contains("not a valid branch name"));
    assert!(message(create_branch(&app, "main")).contains("already exists"));
    assert_eq!(branch(&app), "dari/teman");
}

#[test]
fn switching_never_overwrites_or_strands_work() {
    let remotes = Remotes::new(&["app"]);
    let (app, _) = remotes.pair("app");
    create_branch(&app, "fitur").unwrap();
    save(&app, "a.txt", "versi fitur\n");
    fs::write(app.join("a.txt"), "belum di-commit\n").unwrap();
    let refused = message(switch(&app, &entry(&app, "main")));
    assert!(refused.contains("would be overwritten"), "{refused}");
    assert_eq!(
        fs::read_to_string(app.join("a.txt")).unwrap(),
        "belum di-commit\n"
    );
    git(&app, &["restore", "a.txt"]);

    git(&app, &["switch", "-q", "--detach"]);
    // Terlepas tetapi masih dimiliki sebuah branch: aman ditinggalkan.
    switch(&app, &entry(&app, "main")).unwrap();
    git(&app, &["switch", "-q", "--detach"]);
    save(&app, "lepas.txt", "x\n");
    let lost = head(&app);
    let refused = message(switch(&app, &entry(&app, "main")));
    assert_eq!(
        refused,
        "1 commit here is on no branch and would be lost. Create a branch first to keep it."
    );
    assert_eq!(head(&app), lost);
    create_branch(&app, "selamat").unwrap();
    switch(&app, &entry(&app, "main")).unwrap();
    assert_eq!(git(&app, &["rev-parse", "selamat"]), lost);
}

#[test]
fn worktrees_are_added_next_to_the_project() {
    let remotes = Remotes::new(&["app", "sub"]);
    let app = project(&remotes);
    let all = worktrees(&app, &app).unwrap();
    assert_eq!(all.entries.len(), 1);
    assert!(all.entries[0].is_main && all.entries[0].is_current);
    assert_eq!(all.entries[0].path, app);
    let path = all.path_for("fitur/baru");
    assert_eq!(path, remotes.path().join("app.worktrees/fitur-baru"));

    add_worktree(&app, &path, "fitur/baru").unwrap();
    let added = worktree(&app, &app, "fitur/baru");
    assert_eq!(added.branch.as_deref(), Some("fitur/baru"));
    assert_eq!(added.oid, head(&app));
    assert!(!added.is_main && !added.is_current && !added.is_missing);
    assert_eq!(entry(&app, "fitur/baru").worktree, Some(path.clone()));
    assert!(message(switch(&app, &entry(&app, "fitur/baru"))).contains("already used"));

    // Dilihat dari worktree itu, tempat untuk yang berikutnya tetap sama.
    let from_there = worktrees(&path, &path).unwrap();
    assert!(from_there.entries[1].is_current && !from_there.entries[0].is_current);
    assert_eq!(from_there.path_for("x"), all.path_for("x"));

    // Branch yang sudah ada dipakai, bukan ditolak.
    git(&app, &["branch", "lama"]);
    add_worktree(&app, &all.path_for("lama"), "lama").unwrap();
    assert_eq!(branch(&all.path_for("lama")), "lama");

    // `fitur/baru` sudah memakai nama ini sebagai folder, tetapi bukan branch
    // yang diminta.
    let taken = message(add_worktree(&app, &all.path_for("fitur"), "fitur"));
    assert!(taken.contains("'refs/heads/fitur/baru' exists"), "{taken}");

    let invalid = message(add_worktree(&app, &all.path_for("a b"), "a b"));
    assert_eq!(invalid, "fatal: 'a b' is not a valid branch name");
}

#[test]
fn submodules_have_their_own_worktrees() {
    let remotes = Remotes::new(&["app", "sub"]);
    let app = project(&remotes);
    let sub = app.join("libs/sub");
    let all = worktrees(&app, &sub).unwrap();
    // Git menyebut `.git/modules/libs/sub`.
    assert_eq!(all.entries[0].path, sub);
    assert!(all.entries[0].is_current);
    let path = all.path_for("uji");
    assert_eq!(path, remotes.path().join("app-libs-sub.worktrees/uji"));
    add_worktree(&sub, &path, "uji").unwrap();
    // Induknya tidak melihat folder baru.
    assert_eq!(git(&app, &["status", "--porcelain"]), "");
    assert_eq!(outermost(&sub), app);
    assert_eq!(outermost(&app), app);
    remove_worktree(&sub, &path).unwrap();
    assert!(!path.exists());
}

#[test]
fn removing_a_worktree_keeps_unsaved_work() {
    let remotes = Remotes::new(&["app", "sub"]);
    let app = project(&remotes);
    let path = worktrees(&app, &app).unwrap().path_for("fitur");
    add_worktree(&app, &path, "fitur").unwrap();
    let sub = path.join("libs/sub");
    git(&path, &["submodule", "--quiet", "update", "--init"]);
    for (key, value) in [("user.name", "Tes"), ("user.email", "tes@example.com")] {
        git(&sub, &["config", key, value]);
    }

    let refused = |expected: &str| {
        let message = message(remove_worktree(&app, &path));
        assert!(message.ends_with(&format!(": {expected}.")), "{message}");
        assert!(sub.join("s.txt").exists());
    };
    fs::write(path.join("baru.txt"), "x").unwrap();
    refused("uncommitted changes");
    fs::remove_file(path.join("baru.txt")).unwrap();

    fs::write(sub.join("s.txt"), "diubah\n").unwrap();
    refused("uncommitted changes, uncommitted changes in libs/sub");
    git(&sub, &["stash", "-q"]);
    refused("stashed changes in libs/sub");
    git(&sub, &["stash", "drop", "-q"]);

    // Commit submodule di worktree tidak ada di tempat lain sampai di-push.
    git(&sub, &["switch", "-qc", "kerja"]);
    save(&sub, "kerja.txt", "x\n");
    git(&sub, &["switch", "-q", "--detach", "HEAD~"]);
    refused("1 commit in libs/sub on no remote");
    git(&sub, &["push", "-q", "origin", "kerja"]);

    git(&path, &["switch", "-q", "--detach"]);
    save(&path, "lepas.txt", "x\n");
    refused("commits on no branch");
    git(&path, &["branch", "simpan"]);

    remove_worktree(&app, &path).unwrap();
    assert!(!path.exists());
    assert_eq!(worktrees(&app, &app).unwrap().entries.len(), 1);
    // Branch-nya tetap ada.
    entry(&app, "fitur");
    entry(&app, "simpan");
}

#[test]
fn locked_missing_and_main_worktrees() {
    let remotes = Remotes::new(&["app"]);
    let (app, _) = remotes.pair("app");
    let path = worktrees(&app, &app).unwrap().path_for("x");
    add_worktree(&app, &path, "x").unwrap();
    git(&app, &["worktree", "lock", path.to_str().unwrap()]);
    assert!(worktree(&app, &app, "x").is_locked);
    assert!(message(remove_worktree(&app, &path)).contains("locked"));
    assert!(path.exists());
    git(&app, &["worktree", "unlock", path.to_str().unwrap()]);

    fs::remove_dir_all(&path).unwrap();
    assert!(worktree(&app, &app, "x").is_missing);
    remove_worktree(&app, &path).unwrap();
    assert_eq!(worktrees(&app, &app).unwrap().entries.len(), 1);

    assert!(message(remove_worktree(&app, &app)).contains("main working tree"));
    assert!(app.join("a.txt").exists());
}

#[test]
fn submodules_follow_the_commit_of_their_parent() {
    let remotes = Remotes::new(&["app", "sub"]);
    let app = project(&remotes);
    let (sub, path) = (app.join("libs/sub"), Path::new("libs/sub"));
    let first = head(&sub);
    save(&sub, "s.txt", "dua\n");
    push(&sub).unwrap();
    let second = head(&sub);
    git(&app, &["commit", "-qam", "Majukan submodule"]);

    // Bisa dimajukan: tetap di branch-nya.
    git(&sub, &["reset", "-q", "--hard", &first]);
    update_submodule(&app, path).unwrap();
    assert_eq!((head(&sub), branch(&sub)), (second.clone(), "main".into()));

    // Induk kembali ke versi lama: branch submodule tetap menyimpan commit-nya.
    git(&app, &["reset", "-q", "--hard", "HEAD~"]);
    update_submodule(&app, path).unwrap();
    assert_eq!((head(&sub), branch(&sub)), (first.clone(), String::new()));
    assert_eq!(git(&sub, &["rev-parse", "main"]), second);
    assert!(
        Workspace::open(&app)
            .unwrap()
            .root()
            .status()
            .unwrap()
            .is_clean()
    );

    // Commit yang tidak dimiliki branch mana pun tidak ditinggalkan.
    save(&sub, "lepas.txt", "x\n");
    let stranded = head(&sub);
    assert!(message(update_submodule(&app, path)).contains("on no branch"));
    assert_eq!(head(&sub), stranded);
    git(&sub, &["switch", "-qc", "simpan"]);

    // Perubahan yang belum di-commit tidak tertimpa.
    save(&sub, "s.txt", "lain\n");
    fs::write(sub.join("s.txt"), "belum di-commit\n").unwrap();
    assert!(update_submodule(&app, path).is_err());
    assert_eq!(
        fs::read_to_string(sub.join("s.txt")).unwrap(),
        "belum di-commit\n"
    );
}

#[test]
fn updating_an_empty_submodule_leaves_the_parent_alone() {
    let remotes = Remotes::new(&["app", "sub"]);
    let app = project(&remotes);
    git(&app, &["submodule", "--quiet", "deinit", "libs/sub"]);
    let before = head(&app);
    // Data git-nya masih ada, jadi tidak perlu meng-clone lagi.
    update_submodule(&app, Path::new("libs/sub")).unwrap();
    assert!(app.join("libs/sub/s.txt").exists());
    assert_eq!((head(&app), branch(&app)), (before, "main".into()));
}

#[test]
fn a_submodule_commit_is_fetched_when_missing() {
    let remotes = Remotes::new(&["app", "sub"]);
    let app = project(&remotes);
    let other = remotes.path().join("sub-lain");
    save(&other, "s.txt", "dari teman\n");
    push(&other).unwrap();
    let recorded = head(&other);
    let info = format!("160000,{recorded},libs/sub");
    git(&app, &["update-index", "--cacheinfo", &info]);

    let sub = app.join("libs/sub");
    update_submodule(&app, Path::new("libs/sub")).unwrap();
    assert_eq!((head(&sub), branch(&sub)), (recorded, "main".into()));
}
