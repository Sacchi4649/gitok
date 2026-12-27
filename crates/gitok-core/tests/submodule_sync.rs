//! Smart Submodule Sync: rencana commit pointer dan push dari terdalam sampai
//! induk, serta pemeriksaan ulang sebelum tiap langkah.

mod common;

use common::{Remotes, configure, git, push, real, save};
use gitok_core::{Cancel, SyncStep, Workspace, plan_submodule_sync, run_submodule_sync};
use std::path::{Path, PathBuf};

/// `app` memuat submodule `libs` di `app/libs`, keduanya sudah punya remote
/// dan satu commit di `main`. Submodule dibiarkan di branch `main`.
fn nested() -> (Remotes, PathBuf, PathBuf) {
    let remotes = Remotes::new(&["app", "libs"]);
    let app = remotes.clone("app", "app");
    save(&app, "a.txt", "initial\n");
    push(&app).unwrap();
    let libs = remotes.clone("libs", "libs");
    save(&libs, "b.txt", "initial\n");
    push(&libs).unwrap();
    let url = remotes.url("libs");
    git(&app, &["submodule", "--quiet", "add", &url, "libs"]);
    git(&app, &["commit", "-qm", "Add libs"]);
    push(&app).unwrap();
    let sub = app.join("libs");
    configure(&sub);
    git(&sub, &["switch", "-q", "main"]);
    (remotes, app, sub)
}

fn bare(remotes: &Remotes, name: &str) -> PathBuf {
    real(&remotes.path().join(format!("{name}.git")))
}

fn subjects(bare: &Path) -> Vec<String> {
    git(bare, &["log", "--format=%s", "main"])
        .lines()
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_plan_goes_from_the_deepest_submodule_to_the_parent() {
    let (remotes, app, sub) = nested();
    save(&sub, "b.txt", "new\n");
    let workspace = Workspace::open(&app).unwrap();
    let plan = plan_submodule_sync(&workspace).unwrap();
    assert_eq!(plan.steps.len(), 3, "{:?}", plan.steps);

    let SyncStep::Push {
        repo,
        target,
        after_commit,
    } = &plan.steps[0]
    else {
        panic!("{:?}", plan.steps[0]);
    };
    assert_eq!(repo, &sub);
    assert_eq!(target.branch, "main");
    assert!(!after_commit);

    let SyncStep::CommitPointers {
        repo,
        pointers,
        branch,
        message,
    } = &plan.steps[1]
    else {
        panic!("{:?}", plan.steps[1]);
    };
    assert_eq!(repo, &app);
    assert_eq!(branch, "main");
    assert_eq!(pointers.len(), 1);
    assert_eq!(pointers[0].path, Path::new("libs"));
    assert!(message.contains("libs"), "{message}");

    let SyncStep::Push {
        repo,
        target: _,
        after_commit,
    } = &plan.steps[2]
    else {
        panic!("{:?}", plan.steps[2]);
    };
    assert_eq!(repo, &app);
    assert!(after_commit);
    assert_eq!(subjects(&bare(&remotes, "libs")), ["b.txt: initial"]);
}

#[test]
fn running_the_plan_pushes_and_records_every_pointer() {
    let (remotes, app, sub) = nested();
    save(&sub, "b.txt", "new\n");
    let workspace = Workspace::open(&app).unwrap();
    let plan = plan_submodule_sync(&workspace).unwrap();
    for step in &plan.steps {
        run_submodule_sync(step, &Cancel::default()).unwrap();
    }
    assert_eq!(
        subjects(&bare(&remotes, "libs")),
        ["b.txt: new", "b.txt: initial"]
    );
    let workspace = Workspace::open(&app).unwrap();
    assert!(plan_submodule_sync(&workspace).unwrap().is_empty());
    let subjects = subjects(&bare(&remotes, "app"));
    assert!(
        subjects
            .iter()
            .any(|line| line.contains("Update submodule")),
        "{subjects:?}"
    );
}

#[test]
fn a_step_stops_when_its_target_has_changed() {
    let (remotes, app, sub) = nested();
    save(&sub, "b.txt", "new\n");
    let workspace = Workspace::open(&app).unwrap();
    let plan = plan_submodule_sync(&workspace).unwrap();

    // Submodule dipindah ke commit lain sesudah rencana disusun.
    save(&sub, "b.txt", "newer\n");
    let error = run_submodule_sync(&plan.steps[1], &Cancel::default()).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("has changed since the plan was made"),
        "{error}"
    );
    assert_eq!(subjects(&bare(&remotes, "libs")), ["b.txt: initial"]);

    // Branch induk berpindah: push-nya tidak boleh jalan.
    git(&app, &["switch", "-qc", "other"]);
    let error = run_submodule_sync(&plan.steps[1], &Cancel::default()).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("on other now, not main, so nothing was committed"),
        "{error}"
    );
}

#[test]
fn the_plan_refuses_a_submodule_that_is_behind_its_parent() {
    let (_remotes, app, sub) = nested();
    // Induk mencatat commit yang tidak dimiliki submodule lokal.
    save(&sub, "b.txt", "new\n");
    git(&app, &["add", "libs"]);
    git(&app, &["commit", "-qm", "Record libs"]);
    git(&sub, &["reset", "-q", "--hard", "HEAD~1"]);
    let workspace = Workspace::open(&app).unwrap();
    let error = plan_submodule_sync(&workspace).unwrap_err().to_string();
    assert!(
        error.contains("behind the commit its parent records"),
        "{error}"
    );
}

#[test]
fn the_plan_refuses_a_detached_head_with_commits_to_push() {
    let (_remotes, app, sub) = nested();
    save(&sub, "b.txt", "new\n");
    // Submodule terlepas sesudah commit-nya dibuat.
    git(&sub, &["checkout", "-q", "--detach"]);
    let workspace = Workspace::open(&app).unwrap();
    let error = plan_submodule_sync(&workspace).unwrap_err().to_string();
    assert!(error.contains("detached HEAD"), "{error}");
}
