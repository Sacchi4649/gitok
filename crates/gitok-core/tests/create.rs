mod common;

use std::fs;

use common::{real, repository, status, write};
use gitok_core::{Cancel, GitError, Workspace, clone_repository, init_repository};
use tempfile::TempDir;

#[test]
fn init_keeps_existing_files_out_of_the_index() {
    for populated in [false, true] {
        let dir = TempDir::new().unwrap();
        let folder = dir.path().join("project 日本");
        fs::create_dir(&folder).unwrap();
        if populated {
            write(&folder, "draft", "not ready");
        }
        init_repository(&folder).unwrap();
        let repo = Workspace::open(&folder).unwrap();
        assert_eq!(repo.root().path, real(&folder));
        let initial = repo.root().status().unwrap();
        assert!(initial.branch.oid.is_none());
        assert!(initial.staged.is_empty());
        assert_eq!(initial.unstaged.len(), usize::from(populated));
        if populated {
            assert_eq!(fs::read(folder.join("draft")).unwrap(), b"not ready");
        }
    }
}

#[test]
fn init_refuses_existing_repositories_and_broken_git_files() {
    let dir = repository(&[("sub/file", b"original")]);
    let repo = dir.path();
    let before = status(repo);
    init_repository(repo).unwrap_err();
    init_repository(&repo.join("sub")).unwrap_err();
    assert!(!repo.join("sub/.git").exists());
    assert_eq!(status(repo), before);

    let plain = TempDir::new().unwrap();
    write(plain.path(), ".git", "broken");
    init_repository(plain.path()).unwrap_err();
    assert_eq!(fs::read(plain.path().join(".git")).unwrap(), b"broken");
}

#[test]
fn clone_opens_an_empty_folder_or_creates_a_new_one() {
    let original = repository(&[("a", b"initial")]);
    let source = real(original.path());
    let parent = TempDir::new().unwrap();
    for existing in [false, true] {
        let folder = parent.path().join(format!("copy é {existing}"));
        if existing {
            fs::create_dir(&folder).unwrap();
        }
        let url = if existing {
            source.display().to_string()
        } else {
            let path = source.to_str().unwrap().replace('\\', "/");
            format!("file:///{}", path.trim_start_matches('/'))
        };
        clone_repository(&url, &folder, &Cancel::default()).unwrap();
        let workspace = Workspace::open(&folder).unwrap();
        assert_eq!(workspace.root().path, real(&folder));
        let cloned = workspace.root().status().unwrap();
        assert_eq!(cloned.branch.oid, status(&source).branch.oid);
        assert_eq!(cloned.branch.upstream.as_deref(), Some("origin/main"));
        assert_eq!(fs::read(folder.join("a")).unwrap(), b"initial");
    }
}

#[test]
fn clone_never_replaces_a_file_or_nonempty_directory() {
    let original = repository(&[("a", b"remote")]);
    let url = original.path().to_str().unwrap();
    let parent = TempDir::new().unwrap();
    let file = parent.path().join(".hidden");
    fs::write(&file, "local").unwrap();
    for target in [parent.path(), &file] {
        clone_repository(url, target, &Cancel::default()).unwrap_err();
        assert_eq!(fs::read(&file).unwrap(), b"local");
        assert!(!parent.path().join(".git").exists());
    }
}

#[test]
fn invalid_or_cancelled_requests_do_not_start_a_clone() {
    let parent = TempDir::new().unwrap();
    let destination = parent.path().join("new");
    for url in [
        " ",
        "--bare",
        "ext::invalid",
        "relative",
        "https://name:secret@example.invalid/repo",
        "https://example.invalid/repo?token=secret",
    ] {
        let error = clone_repository(url, &destination, &Cancel::default()).unwrap_err();
        assert!(!error.to_string().contains("secret"));
        assert!(!destination.exists());
    }
    let cancel = Cancel::default();
    cancel.request();
    assert!(matches!(
        clone_repository("git@example.invalid:repo", &destination, &cancel),
        Err(GitError::Cancelled(_))
    ));
    assert!(!destination.exists());
}

#[test]
fn a_missing_remote_does_not_turn_the_destination_into_a_repository() {
    let parent = TempDir::new().unwrap();
    let destination = parent.path().join("empty");
    fs::create_dir(&destination).unwrap();
    let source = parent.path().join("missing");
    clone_repository(source.to_str().unwrap(), &destination, &Cancel::default()).unwrap_err();
    assert_eq!(fs::read_dir(destination).unwrap().count(), 0);
}
