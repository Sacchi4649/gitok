use std::{path::PathBuf, sync::Arc};

use gitok_core::{Branch, BranchEntry, Change, ChangeKind, Head, PushTarget, Worktrees};

use super::*;

fn change(path: &str) -> Change {
    Change {
        path: path.into(),
        kind: ChangeKind::Modified,
        original: None,
        is_submodule: false,
        snapshot: Default::default(),
    }
}

fn submodule(path: &str) -> Change {
    Change {
        is_submodule: true,
        ..change(path)
    }
}

/// Repo yang sudah punya commit dan remote, tanpa perubahan apa pun.
fn clean() -> RepoStatus {
    RepoStatus {
        branch: Branch {
            head: Head::Branch("main".into()),
            oid: Some("a1b2c3".into()),
            upstream: Some("origin/main".into()),
            has_remote: true,
            ahead: 0,
            behind: 0,
        },
        conflicts: Vec::new(),
        staged: Vec::new(),
        unstaged: Vec::new(),
        ongoing: None,
        lock: None,
    }
}

/// Repo yang belum punya commit.
fn unborn() -> RepoStatus {
    let mut status = clean();
    status.branch.oid = None;
    status
}

fn commit(message: &str) -> Action {
    Action::Commit {
        message: message.into(),
        during: None,
    }
}

fn worktree(name: &str) -> Worktree {
    Worktree {
        path: name.into(),
        branch: Some(name.into()),
        oid: "a1b2c3".into(),
        is_main: false,
        is_current: false,
        is_locked: false,
        is_missing: false,
    }
}

/// Alasan pertama tanpa isi tab, seperti tindakan yang tidak membutuhkannya.
fn alone(status: &RepoStatus, action: &Action) -> Option<&'static str> {
    incomplete(status, None, action)
}

#[test]
fn an_unfinished_operation_blocks_what_would_break_it() {
    let mut status = clean();
    let mut check = |ongoing, commit, checkout| {
        status.ongoing = ongoing;
        assert_eq!(blocked(&status, Kind::Commit).is_none(), commit);
        for kind in [Kind::Checkout, Kind::Pull, Kind::Stash] {
            assert_eq!(blocked(&status, kind).is_none(), checkout, "{kind:?}");
        }
        for kind in [Kind::Edit, Kind::Fetch, Kind::Push, Kind::DropStash] {
            assert_eq!(blocked(&status, kind), None);
        }
    };
    check(None, true, true);
    check(Some(Ongoing::Merge), true, false);
    check(Some(Ongoing::Rebase), false, false);
    check(Some(Ongoing::Patches), false, false);
    check(Some(Ongoing::CherryPick { is_paused: true }), true, false);
}

#[test]
fn conflicts_come_before_everything_else() {
    let mut status = clean();
    status.ongoing = Some(Ongoing::Merge);
    status.conflicts = vec![change("a")];
    for kind in [Kind::Commit, Kind::Checkout, Kind::Pull, Kind::Stash] {
        assert_eq!(blocked(&status, kind), Some(HAS_CONFLICTS), "{kind:?}");
    }
    // Yang ini justru dibutuhkan untuk menyelesaikannya, atau tidak terkait.
    for kind in [Kind::Edit, Kind::Fetch, Kind::Push] {
        assert_eq!(blocked(&status, kind), None, "{kind:?}");
    }
}

#[test]
fn a_commit_needs_changes_and_a_message() {
    let mut status = clean();
    assert_eq!(alone(&status, &commit("pesan")), Some(NOTHING_STAGED));
    status.unstaged = vec![change("a")];
    assert_eq!(alone(&status, &commit("pesan")), Some(NOTHING_STAGED));
    status.staged = vec![change("a")];
    assert_eq!(alone(&status, &commit(" \n")), Some(NO_MESSAGE));
    assert_eq!(alone(&status, &commit("pesan")), None);
}

#[test]
fn a_merge_is_committed_even_without_changes() {
    let mut status = clean();
    status.ongoing = Some(Ongoing::Merge);
    assert_eq!(alone(&status, &commit("")), Some(NO_MESSAGE));
    assert_eq!(alone(&status, &commit("Merge")), None);
    // Yang lain tidak menghasilkan commit bila tidak ada isinya.
    status.ongoing = Some(Ongoing::CherryPick { is_paused: false });
    assert_eq!(alone(&status, &commit("pesan")), Some(NOTHING_STAGED));
}

#[test]
fn a_push_needs_something_the_remote_lacks() {
    let push = Action::Push(PushTarget {
        branch: "main".into(),
        commit: "a1b2c3".into(),
    });
    let mut status = clean();
    assert_eq!(alone(&status, &push), Some(NOTHING_TO_PUSH));
    status.branch.ahead = 1;
    assert_eq!(alone(&status, &push), None);
    // Branch yang belum ada di remote tetap bisa dikirim.
    status.branch.ahead = 0;
    status.branch.upstream = None;
    assert_eq!(alone(&status, &push), None);
}

#[test]
fn checkout_needs_the_reviewed_head_and_an_unlocked_index() {
    let mut status = clean();
    let checkout = |status: &RepoStatus| Action::CheckoutCommit {
        from: status.branch.clone(),
        oid: status.branch.oid.clone().unwrap(),
    };
    let action = checkout(&status);
    assert_eq!(action.kind(), Kind::Checkout);
    assert_eq!(alone(&status, &action), None);
    status.lock = Some("index.lock".into());
    assert!(alone(&status, &action).is_some());
    status.lock = None;
    status.branch.head = Head::Detached;
    assert!(alone(&status, &action).is_some());
    assert!(alone(&status, &checkout(&status)).is_some());
    let other = Action::CheckoutCommit {
        from: status.branch.clone(),
        oid: "b2c3d4".into(),
    };
    assert_eq!(alone(&status, &other), None);
}

#[test]
fn a_new_branch_needs_a_name_of_its_own() {
    let branch = |name: &str, is_remote| BranchEntry {
        name: name.into(),
        is_remote,
        is_current: false,
        worktree: None,
        updated: String::new(),
        subject: String::new(),
    };
    let all = vec![branch("main", false), branch("origin/fitur/b", true)];
    let all = Listing::Branches(Arc::new(all));
    let refusal = |name: &str| {
        let action = Action::CreateBranch(name.into());
        incomplete(&clean(), Some(&all), &action)
    };
    assert_eq!(refusal(""), Some(NO_BRANCH_NAME));
    assert_eq!(refusal("main"), Some(BRANCH_EXISTS));
    // Membuatnya dari commit ini akan bertabrakan dengan yang di remote.
    assert_eq!(refusal("fitur/b"), Some(BRANCH_EXISTS));
    assert_eq!(refusal("fitur"), None);
    // Selama daftarnya belum terbaca, git yang memeriksa namanya.
    let action = Action::CreateBranch("main".into());
    assert_eq!(alone(&clean(), &action), None);
}

#[test]
fn renaming_needs_a_fresh_local_name() {
    let branch = |name: &str| BranchEntry {
        name: name.into(),
        is_remote: false,
        is_current: false,
        worktree: None,
        updated: String::new(),
        subject: String::new(),
    };
    let mut fitur = branch("fitur");
    let remote = |name: &str| BranchEntry {
        name: name.into(),
        is_remote: true,
        is_current: false,
        worktree: None,
        updated: String::new(),
        subject: String::new(),
    };
    let all = vec![branch("main"), fitur.clone(), remote("origin/remote")];
    let all = Listing::Branches(Arc::new(all));
    let refusal = |branch: &BranchEntry, to: &str| {
        let action = Action::RenameBranch {
            branch: branch.clone(),
            to: to.into(),
        };
        incomplete(&clean(), Some(&all), &action)
    };
    assert_eq!(refusal(&fitur, ""), Some(NO_NEW_NAME));
    assert_eq!(refusal(&fitur, "fitur"), Some(SAME_BRANCH_NAME));
    assert_eq!(refusal(&fitur, "main"), Some(BRANCH_EXISTS));
    // Remote bukan milik repo ini.
    assert_eq!(
        refusal(&remote("origin/remote"), "remote"),
        Some(REMOTE_BRANCH)
    );

    // Branch lain yang memakainya tetap bisa berganti nama sendiri.
    assert_eq!(refusal(&branch("main"), "utama"), None);

    // Dipakai worktree lain: dilindungi, tanpa memandang namanya.
    fitur.worktree = Some(PathBuf::from("/kapan pun"));
    assert_eq!(refusal(&fitur, "baru"), Some(WORKTREE_HAS_IT));
}

#[test]
fn deleting_keeps_the_branches_that_are_still_needed() {
    let branch = |name: &str| BranchEntry {
        name: name.into(),
        is_remote: false,
        is_current: false,
        worktree: None,
        updated: String::new(),
        subject: String::new(),
    };
    let current = BranchEntry {
        is_current: true,
        ..branch("main")
    };
    let remote = BranchEntry {
        is_remote: true,
        ..branch("origin/remote")
    };
    let action = |branch: &BranchEntry| Action::DeleteBranch(branch.clone());
    assert_eq!(alone(&clean(), &action(&current)), Some(CURRENT_BRANCH));
    assert_eq!(alone(&clean(), &action(&remote)), Some(REMOTE_BRANCH));
    let mut elsewhere = branch("fitur");
    elsewhere.worktree = Some(PathBuf::from("/kapan pun"));
    assert_eq!(alone(&clean(), &action(&elsewhere)), Some(WORKTREE_HAS_IT));
    assert_eq!(alone(&clean(), &action(&branch("fitur"))), None);
}

#[test]
fn merging_needs_a_branch_other_than_this_one() {
    let current = BranchEntry {
        name: "main".into(),
        is_remote: false,
        is_current: true,
        worktree: None,
        updated: String::new(),
        subject: String::new(),
    };
    let action = Action::Merge {
        source: current,
        into: "main".into(),
    };
    assert_eq!(alone(&clean(), &action), Some(CURRENT_BRANCH));
    let mut status = clean();
    status.branch.head = Head::Detached;
    assert_eq!(
        alone(&status, &action),
        Some("Switch to a branch before merging")
    );
    status.conflicts = vec![change("a")];
    // Konflik dan operasi yang belum selesai dicek lewat golongannya.
    assert_eq!(blocked(&status, action.kind()), Some(HAS_CONFLICTS));
}

#[test]
fn a_new_worktree_needs_a_commit_and_a_branch() {
    let add = |branch: &str| Action::AddWorktree {
        path: PathBuf::from("lain"),
        branch: branch.into(),
    };
    assert_eq!(alone(&unborn(), &add("fitur")), Some(WORKTREE_NEEDS_COMMIT));
    assert_eq!(alone(&clean(), &add("")), Some(NO_WORKTREE_BRANCH));
    assert_eq!(alone(&clean(), &add("fitur")), None);
}

#[test]
fn some_worktrees_must_stay() {
    let mut all = ["utama", "terbuka", "terkunci", "biasa"].map(worktree);
    all[0].is_main = true;
    all[1].is_current = true;
    all[2].is_locked = true;
    assert_eq!(
        all.each_ref().map(|one| kept(one).is_some()),
        [true, true, true, false]
    );
    let reasons = all.each_ref().map(kept);
    let mut worktrees = Worktrees::default();
    worktrees.entries = all.to_vec();
    let listing = Listing::Worktrees(Arc::new(worktrees));
    for (worktree, reason) in all.iter().zip(reasons) {
        let action = Action::RemoveWorktree(worktree.path.clone());
        assert_eq!(incomplete(&clean(), Some(&listing), &action), reason);
    }
}

#[test]
fn a_stash_needs_a_commit_and_changes() {
    let stash = Action::Stash(String::new());
    let mut status = unborn();
    status.staged = vec![change("a")];
    assert_eq!(alone(&status, &stash), Some(STASH_NEEDS_COMMIT));
    let mut status = clean();
    assert_eq!(alone(&status, &stash), Some(NOTHING_TO_STASH));
    status.unstaged = vec![submodule("modul")];
    assert_eq!(alone(&status, &stash), Some(NOTHING_TO_STASH));
    status.unstaged.push(change("a"));
    assert_eq!(alone(&status, &stash), None);
}

#[test]
fn a_partly_staged_file_counts_once() {
    let mut status = clean();
    status.staged = vec![change("a"), submodule("modul")];
    status.unstaged = vec![change("a"), change("b"), submodule("lain")];
    assert_eq!(stashable(&status), 3);
}

#[test]
fn auto_commit_explains_why_it_is_off() {
    let auto_commit = Action::Compose {
        scope: Scope::Staged,
        agent: None,
        replaces: String::new(),
    };
    let reason = |status: &RepoStatus| {
        let blocked = blocked(status, Kind::Compose);
        blocked.or_else(|| alone(status, &auto_commit))
    };
    let mut status = clean();
    assert_eq!(reason(&status), Some("There is nothing to commit"));

    status.unstaged = vec![Change {
        kind: ChangeKind::Untracked,
        ..change("baru")
    }];
    assert!(reason(&status).unwrap().contains("Stage the new files"));
    status.unstaged.push(submodule("lib"));
    assert!(reason(&status).is_some());
    status.unstaged.push(change("a"));
    assert_eq!(reason(&status), None);
    status.unstaged.clear();
    status.staged = vec![change("a")];
    assert_eq!(reason(&status), None);

    // Berbeda dari Commit biasa, yang justru menyelesaikan merge.
    status.ongoing = Some(Ongoing::Merge);
    assert_eq!(blocked(&status, Kind::Commit), None);
    assert!(reason(&status).unwrap().contains("finish the merge"));
    status.ongoing = None;
    status.conflicts = vec![change("a")];
    assert_eq!(reason(&status), Some(HAS_CONFLICTS));
}
