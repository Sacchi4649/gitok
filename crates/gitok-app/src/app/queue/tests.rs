use std::{fs, process::Command};

use gitok_core::{RepoStatus, Workspace};
use tempfile::TempDir;

use super::*;

fn target(branch: &str) -> PushTarget {
    PushTarget {
        branch: branch.into(),
        commit: format!("commit di {branch}"),
    }
}

fn commit() -> Action {
    Action::Commit {
        message: "pesan".into(),
        during: None,
    }
}

fn pull(then_push: bool) -> Action {
    Action::Pull {
        branch: "main".into(),
        then_push,
    }
}

fn stage() -> Action {
    Action::Stage(Vec::new())
}

/// Tambahkan dan kembalikan jalurnya, yang harus belum dipakai.
fn begin(all: &mut Operations, repo: &str, action: Action) -> LaneKey {
    let lane = all.add(repo.into(), action).expect("jalurnya kosong");
    all.next(&lane).unwrap();
    lane
}

fn names(all: &Operations, lane: &LaneKey) -> Vec<&'static str> {
    let queue = all.lanes.get(lane).into_iter().flatten();
    queue.map(|job| job.action.name()).collect()
}

#[test]
fn one_repository_works_in_the_order_of_the_clicks() {
    let mut all = Operations::default();
    let lane = begin(&mut all, "a", stage());
    assert_eq!(all.add("a".into(), Action::Unstage(Vec::new())), None);
    assert_eq!(all.add("a".into(), commit()), None);
    assert_eq!(names(&all, &lane), ["stage", "unstage", "commit"]);
    assert_eq!(all.waiting(), 2);

    for left in [&["unstage", "commit"][..], &["commit"], &[]] {
        let finished = all.finish(&lane, Ending::Done);
        assert_eq!(names(&all, &lane), left);
        assert_eq!(finished.is_idle, left.is_empty());
        assert!(finished.dropped.is_empty() && finished.then.is_none());
    }
    assert!(all.is_idle() && all.next(&lane).is_none());
}

#[test]
fn a_failure_only_drops_what_was_waiting_for_it() {
    let mut all = Operations::default();
    let lane = begin(&mut all, "a", stage());
    all.add("a".into(), commit());
    let push = begin(&mut all, "a", Action::Fetch);
    let other = begin(&mut all, "b", stage());
    all.add("b".into(), commit());

    let finished = all.finish(&lane, Ending::Stopped);
    assert_eq!(finished.dropped, ["commit"]);
    assert!(finished.is_idle);
    assert_eq!(names(&all, &push), ["fetch"]);
    assert_eq!(names(&all, &other), ["stage", "commit"]);
}

#[test]
fn independent_repositories_and_lanes_run_side_by_side() {
    let mut all = Operations::default();
    begin(&mut all, "a", Action::Push(target("main")));
    // `begin` gagal bila harus menunggu.
    begin(&mut all, "a", stage());
    begin(&mut all, "a", Action::RemoveWorktree("w".into()));
    begin(&mut all, "b", Action::Push(target("main")));
    begin(&mut all, "b", pull(false));
    assert_eq!(all.active().count(), 5);
    assert_eq!(all.waiting(), 0);
}

#[test]
fn every_action_knows_what_it_has_to_wait_for() {
    use Kind::*;
    const ALL: [Kind; 11] = [
        Edit, Compose, Commit, Checkout, Initialize, Stash, DropStash, Pull, Fetch, Push, Worktree,
    ];
    let moving = [Compose, Commit, Checkout, Initialize, Pull, Fetch, Push];
    // Yang tidak boleh menyusul selama yang di kiri belum selesai.
    for (active, refused) in [
        (Edit, &[Compose][..]),
        (
            Compose,
            &[
                Compose, Commit, Checkout, Initialize, Stash, Pull, Fetch, Push,
            ],
        ),
        (Commit, &moving),
        (Checkout, &moving),
        (Initialize, &moving),
        (Stash, &[Compose, Stash, DropStash]),
        (DropStash, &[Compose, Stash, DropStash]),
        (Pull, &moving),
        (Fetch, &[Pull, Fetch, Push]),
        (Push, &[Pull, Fetch, Push]),
        (Worktree, &[Worktree]),
    ] {
        let found = ALL
            .into_iter()
            .filter(|new| active.excludes(*new))
            .collect::<Vec<_>>();
        assert_eq!(found, refused, "selama {active:?}");
    }
}

#[test]
fn a_refusal_only_concerns_its_own_repository() {
    let mut all = Operations::default();
    begin(&mut all, "a", commit());
    let ask = |repo: &str, kind| all.refusal(repo.as_ref(), kind);
    assert_eq!(ask("a", Kind::Push), Some("Wait for the commit to finish"));
    assert_eq!(ask("a", Kind::Edit), None);
    assert_eq!(ask("b", Kind::Push), None);
}

/// Usulan untuk isi folder kerja `dir`, seperti saat pesannya selesai disusun.
fn composed(dir: &Path) -> Ending {
    let proposal = gitok_core::Proposal::new(dir).unwrap();
    Ending::Composed(Arc::new(proposal), "pesan agent".into())
}

#[test]
fn auto_commit_writes_first_and_lets_staging_continue() {
    let temp = repository();
    let dir = temp.path().to_str().unwrap();
    fs::write(temp.path().join("a.txt"), "ubah\n").unwrap();
    let compose = Action::Compose {
        scope: Scope::Tracked,
        agent: Some(Agent::Claude),
    };
    let mut all = Operations::default();
    let writing = begin(&mut all, dir, compose.clone());
    // `begin` gagal bila harus menunggu.
    let editing = begin(&mut all, dir, stage());
    assert!(!all.is_using_draft(temp.path()));
    let (job, _) = all.current(temp.path()).unwrap();
    assert_eq!(job.progress().unwrap(), "Claude is writing...");
    assert!(job.can_cancel());

    // Commit-nya menunggu di belakang yang sedang mengubah area stage.
    let (repo, then) = all.finish(&writing, composed(temp.path())).then.unwrap();
    assert_eq!((&repo, then.kind()), (&temp.path().into(), Kind::Commit));
    assert_eq!(all.add(repo, then), None);
    assert_eq!(names(&all, &editing), ["stage", "auto commit"]);
    assert!(!all.is_using_draft(temp.path()));

    // Tanpa pesan, tidak ada yang di-commit.
    let mut all = Operations::default();
    let writing = begin(&mut all, dir, compose);
    let finished = all.finish(&writing, Ending::Stopped);
    assert!(finished.then.is_none() && finished.is_idle);
}

#[test]
fn sync_only_pushes_what_was_pulled() {
    let pulled = || Ending::Pulled(target("main"));
    let end = |then_push, ending| {
        let mut all = Operations::default();
        let lane = begin(&mut all, "a", pull(then_push));
        all.finish(&lane, ending).then
    };
    let Some((repo, Action::Push(sent))) = end(true, pulled()) else {
        panic!("Sync harus dilanjutkan dengan push");
    };
    assert_eq!((repo, sent), ("a".into(), target("main")));
    assert!(end(true, Ending::Stopped).is_none());
    assert!(end(false, pulled()).is_none());
}

#[test]
fn push_all_goes_one_by_one_and_stops_at_a_failure() {
    let mut all = Operations::default();
    let targets = ["inti", "libs", "app"].map(|repo| (repo.into(), target(repo)));
    let (repo, action) = all.push_all(targets.to_vec()).unwrap();
    assert_eq!(repo, Path::new("inti"));
    let first = all.add(repo, action).unwrap();
    assert_eq!(all.pushing_all(), Some((Path::new("inti"), 3)));
    assert_eq!(all.waiting(), 2);
    // Yang menunggu giliran tidak boleh didahului.
    assert_eq!(all.refusal("app".as_ref(), Kind::Pull), Some(IN_PUSH_ALL));
    assert_eq!(all.refusal("app".as_ref(), Kind::Edit), None);

    let (repo, action) = all.finish(&first, Ending::Done).then.unwrap();
    assert_eq!(repo, Path::new("libs"));
    let second = all.add(repo, action).unwrap();
    let finished = all.finish(&second, Ending::Stopped);
    assert!(finished.then.is_none());
    assert_eq!(finished.not_pushed, [Path::new("app")]);
    assert!(all.is_idle() && all.pushing_all().is_none());
    assert_eq!(all.refusal("app".as_ref(), Kind::Pull), None);
}

#[test]
fn push_all_can_be_stopped() {
    let mut all = Operations::default();
    let targets = ["libs", "app"].map(|repo| (repo.into(), target(repo)));
    let (repo, action) = all.push_all(targets.to_vec()).unwrap();
    let lane = all.add(repo, action).unwrap();
    assert!(!all.is_stopping());
    all.stop_push_all();
    assert!(all.is_stopping());
    assert!(all.next(&lane).unwrap().cancel.is_requested());
    // Permintaannya terlambat: yang ini terkirim, tetapi sisanya tidak.
    let finished = all.finish(&lane, Ending::Done);
    assert!(finished.then.is_none());
    assert_eq!(finished.not_pushed, [Path::new("app")]);

    // Tidak terbawa ke Push All berikutnya.
    assert!(!all.is_stopping());
    let (repo, action) = all.push_all(targets.to_vec()).unwrap();
    let lane = all.add(repo, action).unwrap();
    assert!(all.finish(&lane, Ending::Done).then.is_some());
}

#[test]
fn running_and_waiting_actions_are_cancelled_separately() {
    let mut all = Operations::default();
    // Discard tidak aman dihentikan di tengah jalan, jadi yang dibatalkan
    // hanya yang belum mulai.
    let lane = begin(&mut all, "a", Action::Discard(Vec::new()));
    all.add("a".into(), stage());
    all.add("a".into(), commit());
    let (job, waiting) = all.current("a".as_ref()).unwrap();
    assert!(!job.can_cancel());
    assert_eq!(waiting, 2);
    all.cancel("a".as_ref());
    assert_eq!(names(&all, &lane), ["discard"]);

    let lane = begin(&mut all, "b", pull(false));
    all.add("b".into(), stage());
    all.cancel("b".as_ref());
    let (job, _) = all.current("b".as_ref()).unwrap();
    assert!(!job.can_cancel(), "sudah diminta");
    assert_eq!(job.progress().unwrap(), "Cancelling...");
    // Yang menunggu ikut batal bila yang ini memang berhenti.
    assert_eq!(names(&all, &lane), ["pull", "stage"]);
    assert_eq!(all.finish(&lane, Ending::Stopped).dropped, ["stage"]);
}

#[test]
fn nothing_new_is_accepted_while_closing() {
    let mut all = Operations::default();
    let lane = begin(&mut all, "a", pull(true));
    all.add("a".into(), stage());
    all.close();
    for repo in ["a", "b"] {
        assert_eq!(all.refusal(repo.as_ref(), Kind::Edit), Some(IS_CLOSING));
    }
    // Yang sudah diterima tetap diselesaikan, sekali saja.
    let finished = all.finish(&lane, Ending::Pulled(target("main")));
    let (repo, action) = finished.then.unwrap();
    let push = all.add(repo, action).unwrap();
    assert_eq!(names(&all, &lane), ["stage"]);
    assert_eq!(names(&all, &push), ["push"]);
    for lane in [&lane, &push] {
        assert!(!all.is_idle());
        all.finish(lane, Ending::Done);
    }
    assert!(all.is_idle() && all.is_closing());

    all.keep_open();
    assert_eq!(all.refusal("a".as_ref(), Kind::Edit), None);
}

// --- Dengan git sungguhan ---

fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn configure(dir: &Path) {
    for (key, value) in [
        ("user.name", "Tes"),
        ("user.email", "tes@example.com"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", ".git/hooks"),
        ("core.autocrlf", "false"),
        ("pull.rebase", "false"),
        ("push.default", "simple"),
    ] {
        git(dir, &["config", key, value]);
    }
}

fn save(dir: &Path, content: &str) {
    fs::write(dir.join("a.txt"), content).unwrap();
    git(dir, &["add", "a.txt"]);
    git(dir, &["commit", "-qm", content.trim()]);
}

fn repository() -> TempDir {
    let temp = TempDir::new().unwrap();
    git(temp.path(), &["init", "-qb", "main"]);
    configure(temp.path());
    save(temp.path(), "awal\n");
    temp
}

fn status(dir: &Path) -> RepoStatus {
    let workspace = Workspace::open(dir).unwrap();
    workspace.root().status().unwrap().clone()
}

/// Remote bernama `name` beserta dua klonnya, dengan satu commit bersama.
fn pair(temp: &TempDir, name: &str) -> (PathBuf, PathBuf) {
    let remote = temp.path().join(format!("{name}.git"));
    fs::create_dir(&remote).unwrap();
    git(&remote, &["init", "-q", "--bare", "-b", "main"]);
    let clone = |suffix: &str| {
        let path = temp.path().join(format!("{name}{suffix}"));
        let (from, to) = (remote.to_str().unwrap(), path.to_str().unwrap());
        // Bawaan Git for Windows. Diatur sesudah klon, filenya sudah telanjur
        // berubah.
        let config = "core.autocrlf=false";
        git(temp.path(), &["clone", "-q", "-c", config, from, to]);
        configure(&path);
        path
    };
    let first = clone("-1");
    save(&first, "awal\n");
    git(&first, &["push", "-q", "-u", "origin", "main"]);
    (first, clone("-2"))
}

/// Kerjakan semuanya seperti aplikasinya, dan kembalikan yang gagal.
/// `between` dipanggil sebelum setiap tindakan.
fn work(all: &mut Operations, lane: LaneKey, mut between: impl FnMut(&Job)) -> Vec<String> {
    let (mut lanes, mut problems) = (VecDeque::from([lane]), Vec::new());
    while let Some(lane) = lanes.pop_front() {
        while let Some(job) = all.next(&lane) {
            between(&job);
            let result = job.run();
            let finished = all.finish(&lane, Ending::from(&result));
            if let Err(error) = result {
                let rest = finished.not_pushed.iter();
                let rest = rest.map(|path| path.file_name().unwrap().to_str().unwrap());
                let rest = finished.dropped.iter().copied().chain(rest);
                let rest = rest.collect::<Vec<_>>().join(", ");
                problems.push(format!("{error} [{rest}]"));
            }
            if let Some((repo, action)) = finished.then {
                lanes.extend(all.add(repo, action));
            }
        }
    }
    assert!(all.is_idle());
    problems
}

#[test]
fn nothing_is_committed_when_staging_fails() {
    let temp = repository();
    let dir = temp.path();
    let before = git(dir, &["rev-parse", "HEAD"]);
    git(dir, &["switch", "-qc", "lain"]);
    save(dir, "dari lain\n");
    git(dir, &["switch", "-q", "main"]);
    save(dir, "dari main\n");
    let _ = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["merge", "-q", "lain"])
        .output();
    // Masih berisi penanda bentrok, jadi tidak boleh di-stage.
    let conflicts = status(dir).conflicts;
    assert_eq!(conflicts.len(), 1);
    let mut all = Operations::default();
    let lane = all.add(dir.into(), Action::Stage(conflicts)).unwrap();
    all.add(
        dir.into(),
        Action::Commit {
            message: "tidak boleh jadi".into(),
            during: Some(Ongoing::Merge),
        },
    );
    let problems = work(&mut all, lane, |_| {});
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("conflict markers"), "{problems:?}");
    assert!(problems[0].ends_with("[commit]"), "{problems:?}");
    assert_eq!(git(dir, &["rev-parse", "HEAD~1"]), before);
    assert_eq!(status(dir).ongoing, Some(Ongoing::Merge));
}

#[test]
fn sync_stops_before_pushing_when_the_pull_does_not_finish() {
    let temp = TempDir::new().unwrap();
    let (first, second) = pair(&temp, "app");
    let sync = |dir: &Path, between: &dyn Fn(&Job)| {
        let mut all = Operations::default();
        let lane = all.add(dir.into(), pull(true)).unwrap();
        work(&mut all, lane, between)
    };
    let remote = || git(&first, &["ls-remote", "origin", "main"])[..40].to_owned();

    // Berhasil: yang di-pull digabung lalu dikirim.
    save(&first, "dari pertama\n");
    git(&first, &["push", "-q"]);
    fs::write(second.join("b.txt"), "b\n").unwrap();
    git(&second, &["add", "b.txt"]);
    git(&second, &["commit", "-qm", "b"]);
    assert_eq!(sync(&second, &|_| {}), [""; 0]);
    assert_eq!(remote(), git(&second, &["rev-parse", "HEAD"]));

    // Gagal: ada perubahan yang akan tertimpa.
    git(&first, &["pull", "-q"]);
    save(&first, "lebih baru\n");
    git(&first, &["push", "-q"]);
    let published = remote();
    fs::write(second.join("a.txt"), "belum di-commit\n").unwrap();
    let problems = sync(&second, &|_| {});
    assert!(problems[0].contains("a.txt"), "{problems:?}");
    assert_eq!(remote(), published);

    // Bentrok: menunggu diselesaikan, dan belum ada yang dikirim.
    save(&second, "bentrok\n");
    assert_eq!(sync(&second, &|_| {}), [""; 0]);
    assert_eq!(status(&second).ongoing, Some(Ongoing::Merge));
    assert_eq!(remote(), published);

    // Pindah branch di antara pull dan push.
    git(&second, &["merge", "--abort"]);
    git(&second, &["reset", "-q", "--hard", "origin/main"]);
    fs::write(second.join("c.txt"), "c\n").unwrap();
    git(&second, &["add", "c.txt"]);
    git(&second, &["commit", "-qm", "c"]);
    let problems = sync(&second, &|job| {
        if job.action.kind() == Kind::Push {
            git(&second, &["switch", "-qc", "rahasia"]);
        }
    });
    assert!(
        problems[0].contains("is on rahasia now, not main"),
        "{problems:?}"
    );
    assert_eq!(remote(), published);
}

#[test]
fn push_all_stops_when_a_waiting_repository_changes() {
    for from_terminal in [false, true] {
        let temp = TempDir::new().unwrap();
        let repos = ["satu", "dua", "tiga"].map(|name| pair(&temp, name).0);
        let mut targets = Vec::new();
        for repo in &repos {
            save(repo, "baru\n");
            let target = status(repo).branch.push_target().unwrap();
            targets.push((repo.clone(), target));
        }
        git(&repos[1], &["branch", "rahasia"]);
        let mut all = Operations::default();
        let (repo, action) = all.push_all(targets).unwrap();
        let lane = all.add(repo, action).unwrap();
        let problems = work(&mut all, lane, |job| {
            if job.repo != repos[0] {
                return;
            }
            // Selagi yang pertama dikirim, yang kedua pindah branch.
            if from_terminal {
                git(&repos[1], &["switch", "-q", "rahasia"]);
            } else {
                let branches = gitok_core::branches(&repos[1]).unwrap();
                let branch = branches.into_iter().find(|branch| branch.name == "rahasia");
                Action::Switch(branch.unwrap())
                    .run(&repos[1], &Cancel::default())
                    .unwrap();
            }
        });
        assert_eq!(
            problems,
            ["This repository is on rahasia now, not main, so nothing was pushed. [tiga-1]"]
        );
        let is_sent = repos.each_ref().map(|repo| {
            git(repo, &["ls-remote", "origin", "main"])[..40] == git(repo, &["rev-parse", "main"])
        });
        assert_eq!(is_sent, [true, false, false]);
        let branches = git(&repos[1], &["ls-remote", "--heads", "origin"]);
        assert!(!branches.contains("rahasia"), "{branches}");
    }
}
