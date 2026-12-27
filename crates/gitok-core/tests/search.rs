mod common;

use common::{ODD_NAMES, git, repository, write};
use gitok_core::{files, find_commits};
use std::path::Path;

#[test]
fn file_search_keeps_exact_paths_and_skips_ignored_files() {
    let temp = repository(&[(".gitignore", b"build/\n"), ("src/initial", b"initial")]);
    let dir = temp.path();
    write(dir, "build/result", b"");
    for name in ODD_NAMES {
        write(dir, name, b"new");
    }
    let paths = files(dir).unwrap();
    assert_eq!(paths.len(), 2 + ODD_NAMES.len());
    for name in ODD_NAMES.into_iter().chain(["src/initial", ".gitignore"]) {
        assert!(
            paths.iter().any(|path| path == Path::new(name)),
            "{paths:?}"
        );
    }
}

#[test]
fn commit_search_is_literal_bounded_and_reaches_beyond_the_first_page() {
    let temp = repository(&[("a", b"content")]);
    let dir = temp.path();
    git(
        dir,
        &[
            "commit",
            "--allow-empty",
            "-m",
            "Second",
            "-m",
            "Content [.*] --all",
        ],
    );
    let oid = git(dir, &["rev-parse", "HEAD"]);
    git(dir, &["commit", "--allow-empty", "-m", "Third"]);
    for query in [
        "content [.*]",
        "--all",
        "SECOND",
        &oid[..7].to_uppercase(),
        &oid,
    ] {
        let found = find_commits(dir, query, 1).unwrap();
        assert_eq!(found.len(), 1, "{query}");
        assert_eq!(found[0].oid, oid);
    }
    assert_eq!(find_commits(dir, "", 1).unwrap()[0].subject, "Third");
    assert!(find_commits(dir, "HEAD~1", 5).unwrap().is_empty());
    assert!(find_commits(dir, "new", 5).unwrap().is_empty());
}
