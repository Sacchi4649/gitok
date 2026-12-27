//! Daftar remote dan alamatnya, serta cara pull menggabungkan commit.

mod common;

use std::path::Path;

use common::{Remotes, configure, git, push, repository, save, status};

use gitok_core::{
    Cancel, GitError, PullStrategy, Pulled, RemoteEntry, add_remote, pull, remotes, remove_remote,
    set_remote_url,
};

fn names(dir: &Path) -> Vec<String> {
    remotes(dir)
        .unwrap()
        .into_iter()
        .map(|remote| remote.name)
        .collect()
}

#[test]
fn remotes_show_the_addresses_git_uses() {
    let repo = repository(&[("a.txt", b"a\n")]);
    let dir = repo.path();
    assert_eq!(remotes(dir).unwrap(), []);
    add_remote(dir, "origin", "https://example.org/one.git").unwrap();
    add_remote(dir, "backup", "  git@example.org:team/two.git  ").unwrap();
    git(
        dir,
        &[
            "config",
            "remote.origin.pushurl",
            "https://example.org/mirror.git",
        ],
    );
    assert_eq!(
        remotes(dir).unwrap(),
        [
            RemoteEntry {
                name: "backup".into(),
                fetch: "git@example.org:team/two.git".into(),
                push: None,
            },
            RemoteEntry {
                name: "origin".into(),
                fetch: "https://example.org/one.git".into(),
                push: Some("https://example.org/mirror.git".into()),
            },
        ]
    );
}

#[test]
fn a_remote_can_be_added_changed_and_removed() {
    let repo = repository(&[("a.txt", b"a\n")]);
    let dir = repo.path();
    add_remote(dir, "origin", "https://example.org/one.git").unwrap();

    let error = add_remote(dir, "origin", "https://example.org/two.git")
        .unwrap_err()
        .to_string();
    assert!(error.contains("already exists"), "{error}");
    let error = add_remote(dir, "two words", "https://example.org/two.git")
        .unwrap_err()
        .to_string();
    assert!(error.contains("not a valid remote name"), "{error}");
    let error = add_remote(dir, "other", "https://user:secret@example.org/x.git")
        .unwrap_err()
        .to_string();
    assert!(error.contains("credentials"), "{error}");
    assert!(!error.contains("secret"), "{error}");
    assert_eq!(names(dir), ["origin"]);

    let original = remotes(dir).unwrap().remove(0);
    set_remote_url(dir, &original, "https://example.org/new.git").unwrap();
    assert_eq!(
        remotes(dir).unwrap()[0].fetch,
        "https://example.org/new.git"
    );
    let current = remotes(dir).unwrap().remove(0);
    let error = set_remote_url(dir, &current, "https://example.org/new.git")
        .unwrap_err()
        .to_string();
    assert!(error.contains("already the URL"), "{error}");
    let missing = RemoteEntry {
        name: "missing".into(),
        ..original
    };
    let error = set_remote_url(dir, &missing, "https://example.org/x.git")
        .unwrap_err()
        .to_string();
    assert!(error.contains("no remote named missing"), "{error}");

    remove_remote(dir, &current).unwrap();
    assert_eq!(remotes(dir).unwrap(), []);
    let error = remove_remote(dir, &current).unwrap_err().to_string();
    assert!(error.contains("no remote named origin"), "{error}");
}

#[test]
fn removing_a_remote_keeps_branches_and_files_but_clears_their_upstream() {
    let store = Remotes::new(&["app"]);
    let (_, second) = store.pair("app");
    configure(&second);
    let before = status(&second).branch;
    assert_eq!(before.upstream.as_deref(), Some("origin/main"));
    assert_eq!(before.behind, 0);

    remove_remote(&second, &remotes(&second).unwrap()[0]).unwrap();
    let after = status(&second).branch;
    assert_eq!(after.upstream, None);
    assert!(!after.has_remote);
    assert_eq!(after.label(), "main");
    assert!(second.join("a.txt").exists());
    assert_eq!(git(&second, &["for-each-ref", "refs/remotes"]), "");
    assert_eq!(remotes(&second).unwrap(), []);
}

#[test]
fn a_separate_push_address_survives_changing_the_fetch_address() {
    let repo = repository(&[("a.txt", b"a\n")]);
    let dir = repo.path();
    add_remote(dir, "origin", "https://example.org/fetch.git").unwrap();
    git(
        dir,
        &[
            "config",
            "remote.origin.pushurl",
            "https://example.org/push.git",
        ],
    );

    set_remote_url(
        dir,
        &remotes(dir).unwrap()[0],
        "https://example.org/new.git",
    )
    .unwrap();
    let entry = remotes(dir).unwrap().remove(0);
    assert_eq!(entry.fetch, "https://example.org/new.git");
    assert_eq!(entry.push.as_deref(), Some("https://example.org/push.git"));
}

#[test]
fn changes_made_outside_gitok_are_never_replaced_or_removed() {
    let repo = repository(&[("a", b"initial")]);
    let dir = repo.path();
    add_remote(dir, "origin", "https://example.org/one").unwrap();
    for key in ["url", "pushurl"] {
        let shown = remotes(dir).unwrap().remove(0);
        git(
            dir,
            &[
                "config",
                &format!("remote.origin.{key}"),
                "https://example.org/outside",
            ],
        );
        let after = remotes(dir).unwrap();
        assert!(set_remote_url(dir, &shown, "https://example.org/two").is_err());
        assert!(remove_remote(dir, &shown).is_err());
        assert_eq!(remotes(dir).unwrap(), after);
        git(
            dir,
            &["config", "remote.origin.url", "https://example.org/one"],
        );
    }
}

#[test]
fn partial_clones_and_multiple_push_destinations_are_listed() {
    let repo = repository(&[("a", b"initial")]);
    let dir = repo.path();
    add_remote(dir, "origin", "https://example.org/one").unwrap();
    git(dir, &["config", "remote.origin.promisor", "true"]);
    git(
        dir,
        &["config", "remote.origin.partialclonefilter", "blob:none"],
    );
    for path in ["a", "b"] {
        git(
            dir,
            &[
                "config",
                "--add",
                "remote.origin.pushurl",
                &format!("https://example.org/{path}"),
            ],
        );
    }
    let entry = remotes(dir).unwrap().remove(0);
    assert_eq!(entry.fetch, "https://example.org/one");
    assert_eq!(
        entry.push.as_deref(),
        Some("https://example.org/a\nhttps://example.org/b")
    );
}

#[test]
fn the_chosen_pull_strategy_overrides_the_repository_setting() {
    let store = Remotes::new(&["app"]);
    let (first, second) = store.pair("app");
    git(&second, &["config", "pull.rebase", "true"]);
    git(&second, &["config", "pull.ff", "only"]);
    save(&first, "b.txt", "first\n");
    push(&first).unwrap();
    save(&second, "c.txt", "second\n");
    let done = pull(
        &second,
        "main",
        Some(PullStrategy::Merge),
        &Cancel::default(),
    )
    .unwrap();
    assert!(matches!(done, Pulled::Done(_)));
    assert!(!git(&second, &["rev-list", "--merges", "HEAD"]).is_empty());
    assert!(second.join("b.txt").exists() && second.join("c.txt").exists());

    let store = Remotes::new(&["app"]);
    let (first, second) = store.pair("app");
    git(&second, &["config", "pull.rebase", "false"]);
    git(&second, &["config", "pull.ff", "only"]);
    save(&first, "b.txt", "first\n");
    push(&first).unwrap();
    save(&second, "c.txt", "second\n");
    let done = pull(
        &second,
        "main",
        Some(PullStrategy::Rebase),
        &Cancel::default(),
    )
    .unwrap();
    assert!(matches!(done, Pulled::Done(_)));
    assert_eq!(git(&second, &["rev-list", "--merges", "HEAD"]), "");
    assert_eq!(
        git(&second, &["log", "--format=%s", "-2"]),
        "c.txt: second\nb.txt: first"
    );
    let branch = status(&second).branch;
    assert_eq!((branch.ahead, branch.behind), (1, 0));
}

#[test]
fn fast_forward_only_stops_on_diverged_history_and_advances_otherwise() {
    let store = Remotes::new(&["app"]);
    let (first, second) = store.pair("app");
    save(&first, "b.txt", "first\n");
    push(&first).unwrap();
    save(&second, "c.txt", "second\n");
    git(&second, &["config", "pull.rebase", "true"]);
    let before = git(&second, &["rev-parse", "HEAD"]);
    let error = pull(
        &second,
        "main",
        Some(PullStrategy::FastForward),
        &Cancel::default(),
    )
    .unwrap_err();
    assert!(matches!(error, GitError::Failed(_)), "{error}");
    assert_eq!(git(&second, &["rev-parse", "HEAD"]), before);
    assert!(!second.join("b.txt").exists());

    let store = Remotes::new(&["app"]);
    let (first, second) = store.pair("app");
    save(&first, "b.txt", "first\n");
    push(&first).unwrap();
    let done = pull(
        &second,
        "main",
        Some(PullStrategy::FastForward),
        &Cancel::default(),
    )
    .unwrap();
    assert!(matches!(done, Pulled::Done(_)));
    assert_eq!(
        git(&second, &["rev-parse", "HEAD"]),
        git(&first, &["rev-parse", "HEAD"])
    );
    assert!(second.join("b.txt").exists());
}
