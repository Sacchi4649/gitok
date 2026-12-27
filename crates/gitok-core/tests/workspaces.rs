//! Membuka beberapa repo terpisah dan memilih hasil pemindaian.

mod common;

use common::{configure, git, real, repository, save};
use gitok_core::{
    Cancel, GitError, RepoKind, RepoState, Workspace, repository_root, scan_repositories,
};
use std::fs;

#[test]
fn a_scan_finds_worktrees_and_stops_at_repository_boundaries() {
    let temp = tempfile::tempdir().unwrap();
    let folder = real(temp.path());
    let first = folder.join("a/team project");
    let second = folder.join("b");
    let nested = first.join("child");
    for path in [&first, &second, &nested] {
        fs::create_dir_all(path).unwrap();
        git(path, &["init", "-q"]);
    }
    fs::create_dir_all(folder.join("broken/.git")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&folder, folder.join("loop")).unwrap();
    let result = scan_repositories(&folder, &Cancel::default()).unwrap();
    assert_eq!(result.roots, [first.clone(), second.clone()]);
    assert_eq!(result.skipped, 1);
    let subfolder = first.join("src");
    fs::create_dir(&subfolder).unwrap();
    assert_eq!(repository_root(&subfolder).unwrap(), first);
    assert!(repository_root(&folder).is_err());
    let cancelled = Cancel::default();
    cancelled.request();
    assert!(matches!(
        scan_repositories(&folder, &cancelled),
        Err(GitError::Cancelled(_))
    ));
    assert!(scan_repositories(&folder.join("missing"), &Cancel::default()).is_err());
}

#[test]
fn a_missing_member_never_selects_its_parent_or_hides_other_repositories() {
    let parent = repository(&[("a", b"a")]);
    let other = repository(&[("b", b"b")]);
    let missing = real(parent.path()).join("missing");
    let former = real(parent.path()).join("plain");
    fs::create_dir(&former).unwrap();
    let root = real(other.path());
    let workspace = Workspace::open_many(&[missing, former, root.clone(), root.clone()]).unwrap();
    assert_eq!(workspace.repos.len(), 3);
    assert!(matches!(
        workspace.repos[0].state,
        RepoState::Failed(GitError::NoFolder(_))
    ));
    assert!(matches!(
        workspace.repos[1].state,
        RepoState::Failed(GitError::NotARepository(_))
    ));
    assert!(workspace.find(&root).unwrap().status().is_some());
    assert_eq!(workspace.folders(), [root]);
    assert!(Workspace::open_many(&[]).is_err());
}

#[test]
fn a_submodule_selected_first_keeps_its_parent_and_appears_only_once() {
    let parent = repository(&[("a", b"a")]);
    let source = repository(&[("b", b"b")]);
    let root = real(parent.path());
    let other = real(source.path());
    let child = root.join("lib");
    git(
        &root,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            other.to_str().unwrap(),
            "lib",
        ],
    );
    git(&root, &["commit", "-qm", "Add submodule"]);
    configure(&child);
    save(&child, "b", "first\n");
    git(&root, &["add", "lib"]);
    save(&child, "b", "second\n");
    let workspace = Workspace::open_many(&[child.clone(), other.clone(), root.clone()]).unwrap();
    let status = workspace.find(&root).unwrap().status().unwrap();
    assert_eq!(status.staged.len(), 1);
    assert_eq!(status.unstaged.len(), 1);
    assert_eq!(status.changed_path_count(), 1);
    assert_eq!(
        workspace.folders(),
        [other.clone(), root.clone(), child.clone()]
    );
    assert_eq!(workspace.root_for(&child), Some(root.as_path()));
    assert_eq!(workspace.root_for(&other), Some(other.as_path()));
    assert!(matches!(
        workspace.find(&child).unwrap().kind,
        RepoKind::Submodule { .. }
    ));
    let found = scan_repositories(&child, &Cancel::default()).unwrap();
    assert_eq!(found.roots, [child]);
}
