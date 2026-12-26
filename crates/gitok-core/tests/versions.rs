mod common;

use std::fs;

use common::{git, repository, status, write};
use gitok_core::{
    Area,
    FileContent::{self, Missing},
    commit_versions, details, log, stash, stash_details, stashes, versions,
};

fn bytes(data: &[u8]) -> FileContent {
    FileContent::Bytes(data.to_vec())
}

#[test]
fn stage_and_worktree_are_separate_even_for_the_same_path() {
    let path = "sub/-é baru.png";
    let temp = repository(&[(path, b"a\0")]);
    let repo = temp.path();
    write(repo, path, b"b\0");
    git(repo, &["add", "-A"]);
    write(repo, path, b"c\0");
    let state = status(repo);
    assert_eq!(
        versions(repo, Area::Staged, &state.staged[0]),
        [bytes(b"a\0"), bytes(b"b\0")]
    );
    assert_eq!(
        versions(repo, Area::Unstaged, &state.unstaged[0]),
        [bytes(b"b\0"), bytes(b"c\0")]
    );
    fs::remove_file(repo.join(path)).unwrap();
    assert_eq!(
        versions(repo, Area::Unstaged, &status(repo).unstaged[0]),
        [bytes(b"b\0"), Missing]
    );
}

#[test]
fn history_follows_renames_and_never_reads_the_current_worktree() {
    let temp = repository(&[("a.png", b"a\0")]);
    let repo = temp.path();
    git(repo, &["mv", "a.png", "b.png"]);
    assert_eq!(
        versions(repo, Area::Staged, &status(repo).staged[0]),
        [bytes(b"a\0"), bytes(b"a\0")]
    );
    git(repo, &["commit", "-qm", "rename"]);
    write(repo, "b.png", b"other");
    let commits = log(repo, 2).unwrap().commits;
    let pair = |commit| commit_versions(repo, commit, &details(repo, commit).unwrap().changes[0]);
    assert_eq!(pair(&commits[1]), [Missing, bytes(b"a\0")]);
    assert_eq!(pair(&commits[0]), [bytes(b"a\0"), bytes(b"a\0")]);
}

#[test]
fn untracked_image_lives_in_the_third_parent_of_a_stash() {
    let temp = repository(&[("base", b"base")]);
    let repo = temp.path();
    write(repo, "new.png", b"x\0");
    let expected = [Missing, bytes(b"x\0")];
    assert_eq!(
        versions(repo, Area::Unstaged, &status(repo).unstaged[0]),
        expected
    );
    stash(repo, "new").unwrap();
    let entry = &stashes(repo).unwrap()[0];
    let change = &stash_details(repo, entry).unwrap().changes[0];
    assert_eq!(commit_versions(repo, &entry.commit, change), expected);
}

#[test]
fn oversized_files_are_not_read_in_full() {
    let temp = repository(&[("base", b"base")]);
    let repo = temp.path();
    fs::File::create(repo.join("huge.png"))
        .unwrap()
        .set_len(17 * 1024 * 1024)
        .unwrap();
    assert_eq!(
        versions(repo, Area::Unstaged, &status(repo).unstaged[0]),
        [Missing, FileContent::TooLarge]
    );
}

#[cfg(unix)]
#[test]
fn a_link_is_not_an_image() {
    let temp = repository(&[("base", b"base")]);
    let repo = temp.path();
    std::os::unix::fs::symlink("base", repo.join("link.png")).unwrap();
    assert_eq!(
        versions(repo, Area::Unstaged, &status(repo).unstaged[0]),
        [Missing, FileContent::Unavailable]
    );
}
