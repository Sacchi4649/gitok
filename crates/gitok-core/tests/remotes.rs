//! Fetch, pull, dan push terhadap remote sungguhan di folder sementara.

mod common;

use std::{fs, path::Path, process::Command};

use common::{Remotes, configure, git, save, status};

use gitok_core::{GitError, Pulled, Workspace, commit, fetch, pull, push, stage};

/// (ahead, behind)
fn distance(dir: &Path) -> (u32, u32) {
    let branch = status(dir).branch;
    (branch.ahead, branch.behind)
}

fn head(dir: &Path) -> String {
    git(dir, &["rev-parse", "HEAD"])
}

#[test]
fn fetch_only_updates_the_counters() {
    let remotes = Remotes::new(&["app"]);
    let (first, second) = remotes.pair("app");
    save(&first, "b.txt", "baru\n");
    push(&first).unwrap();

    assert_eq!(distance(&second), (0, 0));
    let before = head(&second);
    fetch(&second).unwrap();
    assert_eq!(distance(&second), (0, 1));
    assert_eq!(head(&second), before);
    assert!(!second.join("b.txt").exists());

    assert_eq!(pull(&second), Ok(Pulled::Done));
    assert_eq!(distance(&second), (0, 0));
    assert!(second.join("b.txt").exists());
}

#[test]
fn diverged_branches_are_merged_then_pushed() {
    let remotes = Remotes::new(&["app"]);
    let (first, second) = remotes.pair("app");
    if ["pull.rebase", "pull.ff"].iter().any(|key| {
        let output = Command::new("git")
            .args(["config", "--global", key])
            .output();
        output.unwrap().status.success()
    }) {
        eprintln!("dilewati: komputer ini sudah memilih cara pull");
        return;
    }
    save(&first, "b.txt", "pertama\n");
    push(&first).unwrap();
    save(&second, "c.txt", "kedua\n");

    // Remote punya commit yang belum ada di sini: tidak boleh tertimpa.
    let error = push(&second).unwrap_err().to_string();
    assert!(error.contains("The remote has 1 commit"), "{error}");
    assert_eq!(distance(&second), (1, 1));
    assert_eq!(
        git(&first, &["ls-remote", "origin", "main"])[..40],
        head(&first)
    );

    assert_eq!(pull(&second), Ok(Pulled::Done));
    assert_eq!(distance(&second), (2, 0));
    push(&second).unwrap();
    assert_eq!(distance(&second), (0, 0));
    pull(&first).unwrap();
    assert_eq!(head(&first), head(&second));
}

#[test]
fn a_conflicting_pull_is_finished_with_a_commit() {
    let remotes = Remotes::new(&["app"]);
    let (first, second) = remotes.pair("app");
    git(&second, &["config", "pull.rebase", "false"]);
    save(&first, "a.txt", "dari pertama\n");
    push(&first).unwrap();
    save(&second, "a.txt", "dari kedua\n");

    let Ok(Pulled::Conflicts { message }) = pull(&second) else {
        panic!("seharusnya bentrok");
    };
    assert!(message.starts_with("Merge branch 'main' of "), "{message}");
    assert!(
        !message.contains('#') && !message.contains("a.txt"),
        "{message}"
    );
    let conflicted = status(&second);
    assert!(conflicted.merging);
    assert_eq!(conflicted.conflicts.len(), 1);

    // Bentrok yang belum dibereskan dilaporkan apa adanya oleh git.
    assert!(matches!(pull(&second), Err(GitError::Failed(_))));
    assert_eq!(status(&second).conflicts, conflicted.conflicts);

    // Hasilnya sama persis dengan versi di sini, jadi tidak ada yang di-stage,
    // tetapi merge-nya tetap harus bisa diselesaikan.
    fs::write(second.join("a.txt"), "dari kedua\n").unwrap();
    stage(&second, &conflicted.conflicts).unwrap();
    let resolved = status(&second);
    assert_eq!(resolved.change_count(), 0);
    assert!(resolved.merging && !resolved.is_clean());
    commit(&second, &message).unwrap();

    let done = status(&second);
    assert!(!done.merging && done.is_clean());
    assert_eq!(
        git(&second, &["rev-list", "--parents", "-n1", "HEAD"])
            .split(' ')
            .count(),
        3
    );
    assert_eq!(git(&second, &["log", "-1", "--format=%B"]), message);
    push(&second).unwrap();
    assert_eq!(distance(&second), (0, 0));
}

#[test]
fn a_conflicting_rebase_leaves_everything_as_it_was() {
    let remotes = Remotes::new(&["app"]);
    let (first, second) = remotes.pair("app");
    git(&second, &["config", "pull.rebase", "true"]);
    save(&first, "a.txt", "dari pertama\n");
    push(&first).unwrap();
    save(&second, "a.txt", "dari kedua\n");
    let before = head(&second);

    let error = pull(&second).unwrap_err().to_string();
    assert!(error.contains("the rebase was undone"), "{error}");
    assert_eq!(head(&second), before);
    let after = status(&second);
    assert_eq!(after.branch.label(), "main");
    assert!(after.is_clean());
    assert!(!second.join(".git/rebase-merge").exists());

    // Tanpa bentrok, pilihan rebase milik pengguna tetap dipakai.
    git(&second, &["reset", "-q", "--hard", "HEAD~1"]);
    save(&second, "c.txt", "kedua\n");
    assert_eq!(pull(&second), Ok(Pulled::Done));
    assert_eq!(git(&second, &["rev-list", "--merges", "HEAD"]), "");
    assert_eq!(distance(&second), (1, 0));
}

#[test]
fn pull_never_overwrites_uncommitted_work() {
    let remotes = Remotes::new(&["app"]);
    let (first, second) = remotes.pair("app");
    save(&first, "a.txt", "dari pertama\n");
    push(&first).unwrap();
    fs::write(second.join("a.txt"), "belum di-commit\n").unwrap();

    let error = pull(&second).unwrap_err().to_string();
    assert!(error.contains("a.txt"), "{error}");
    assert_eq!(
        fs::read_to_string(second.join("a.txt")).unwrap(),
        "belum di-commit\n"
    );
}

#[test]
fn new_branches_are_published() {
    let remotes = Remotes::new(&["app"]);
    let (_, dir) = remotes.pair("app");
    git(&dir, &["switch", "-qc", "fitur/baru"]);
    let branch = status(&dir).branch;
    assert_eq!(
        (branch.upstream, branch.has_remote, branch.ahead),
        (None, true, 0)
    );
    save(&dir, "b.txt", "b\n");
    assert_eq!(distance(&dir), (1, 0));

    // Remote yang dipilih pengguna didahulukan dari `origin`.
    git(&dir, &["remote", "add", "cadangan", &remotes.url("app")]);
    git(&dir, &["config", "remote.pushDefault", "cadangan"]);
    push(&dir).unwrap();
    let branch = status(&dir).branch;
    assert_eq!(branch.upstream.as_deref(), Some("cadangan/fitur/baru"));
    assert_eq!(branch.ahead, 0);
}

#[test]
fn repositories_without_a_place_to_push_are_explained() {
    let remotes = Remotes::new(&["kosong"]);
    // Klon repo kosong: upstream sudah disetel, tetapi belum ada di remote.
    let dir = remotes.clone("kosong", "klon");
    assert_eq!(status(&dir).branch.upstream, None);
    save(&dir, "a.txt", "a\n");
    save(&dir, "b.txt", "b\n");
    let branch = status(&dir).branch;
    assert_eq!(
        (branch.upstream, branch.has_remote, branch.ahead),
        (None, true, 2)
    );
    push(&dir).unwrap();
    assert_eq!(status(&dir).branch.upstream.as_deref(), Some("origin/main"));

    git(&dir, &["checkout", "-q", "--detach"]);
    save(&dir, "c.txt", "c\n");
    let branch = status(&dir).branch;
    assert_eq!((branch.has_remote, branch.ahead), (true, 0));
    let error = push(&dir).unwrap_err().to_string();
    assert!(error.contains("HEAD is detached"), "{error}");

    git(&dir, &["switch", "-qc", "sendiri"]);
    git(&dir, &["remote", "add", "lain", "/tidak/ada"]);
    git(&dir, &["remote", "rename", "origin", "asal"]);
    let error = push(&dir).unwrap_err().to_string();
    assert!(error.contains("asal, lain"), "{error}");

    git(&dir, &["remote", "remove", "lain"]);
    git(&dir, &["remote", "remove", "asal"]);
    let branch = status(&dir).branch;
    assert_eq!((branch.has_remote, branch.ahead), (false, 0));
    let error = push(&dir).unwrap_err().to_string();
    assert!(error.contains("no remote"), "{error}");
}

#[test]
fn a_parent_waits_for_its_submodules() {
    let remotes = Remotes::new(&["app", "auth"]);
    let auth = remotes.clone("auth", "auth");
    save(&auth, "a.txt", "awal\n");
    push(&auth).unwrap();
    let app = remotes.clone("app", "app");
    git(
        &app,
        &[
            "submodule",
            "--quiet",
            "add",
            &remotes.url("auth"),
            "libs/auth",
        ],
    );
    git(&app, &["commit", "-qm", "submodule"]);
    push(&app).unwrap();
    let other = remotes.clone("app", "lain");
    git(&other, &["submodule", "--quiet", "update", "--init"]);

    let submodule = app.join("libs/auth");
    configure(&submodule);
    save(&submodule, "a.txt", "baru\n");
    git(&app, &["commit", "-qam", "pointer"]);
    let error = push(&app).unwrap_err().to_string();
    assert!(error.ends_with("Push these first: libs/auth"), "{error}");
    assert_eq!(distance(&app), (1, 0));

    push(&submodule).unwrap();
    push(&app).unwrap();
    assert_eq!(distance(&app), (0, 0));

    // Pull di induk membawa commit submodule-nya, tetapi tidak menggeser
    // submodule yang mungkin sedang dikerjakan.
    let before = head(&other.join("libs/auth"));
    assert_eq!(pull(&other), Ok(Pulled::Done));
    assert_eq!(head(&other.join("libs/auth")), before);
    let workspace = Workspace::open(&other).unwrap();
    let drift = workspace.repos[1].drift.unwrap();
    assert_eq!((drift.ahead, drift.behind), (0, 1));
    assert!(!workspace.repos[1].status().unwrap().merging);
}

#[test]
fn a_refusal_by_the_server_keeps_its_reason() {
    let remotes = Remotes::new(&["app"]);
    let (first, _) = remotes.pair("app");
    let hook = remotes.path().join("app.git/hooks/pre-receive");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    fs::write(&hook, "#!/bin/sh\necho 'Branch ini dilindungi'\nexit 1\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    save(&first, "b.txt", "b\n");
    let error = push(&first).unwrap_err().to_string();
    assert!(error.contains("Branch ini dilindungi"), "{error}");
    assert_eq!(distance(&first), (1, 0));
}
