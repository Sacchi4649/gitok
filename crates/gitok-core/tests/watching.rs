//! Perubahan dari luar terdengar, dan yang tidak berarti tidak.

mod common;

use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use common::*;
use gitok_core::{News, Watch, Workspace};
use tempfile::TempDir;

struct Listening {
    watch: Watch,
    news: News,
    folder: PathBuf,
}

/// Cukup lama untuk semua sistem melaporkan perubahannya.
const SETTLE: Duration = Duration::from_millis(700);

impl Listening {
    fn to(folder: &Path) -> Self {
        let news = News::default();
        let mut listening = Self {
            watch: Watch::new(&news).unwrap(),
            news,
            folder: folder.to_owned(),
        };
        assert!(listening.follow());
        // Yang ditulis tepat sebelum ini bisa ikut terdengar.
        thread::sleep(SETTLE);
        listening.news.take();
        listening
    }

    fn follow(&mut self) -> bool {
        let folders = Workspace::open(&self.folder).unwrap().folders();
        self.watch.follow(&folders).unwrap()
    }

    /// Ada yang perlu dibaca ulang setelah `change`.
    fn hears(&mut self, change: impl FnOnce()) -> bool {
        change();
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(50));
            if self.news.take().matters() {
                // Sisanya, supaya tidak terhitung untuk perubahan berikutnya.
                thread::sleep(SETTLE);
                self.news.take();
                return true;
            }
        }
        false
    }

    /// Tidak ada yang perlu dibaca ulang setelah `change`.
    fn ignores(&mut self, change: impl FnOnce()) -> bool {
        change();
        thread::sleep(SETTLE);
        !self.news.take().matters()
    }
}

#[test]
fn files_and_branches_changed_elsewhere_are_noticed() {
    let temp = repository(&[
        ("a.txt", b"one\n"),
        ("nested/b.txt", b"b\n"),
        (".gitignore", b"target/\n*.log\n"),
    ]);
    let repo = real(temp.path());
    let mut all = Listening::to(&repo);
    assert!(all.hears(|| write(&repo, "a.txt", "two\n")), "modified");
    assert!(all.hears(|| write(&repo, "nested/new.txt", "")), "created");
    let remove = || fs::remove_file(repo.join("nested/b.txt")).unwrap();
    assert!(all.hears(remove), "deleted");
    let stage = || {
        git(&repo, &["add", "-A"]);
    };
    assert!(all.hears(stage), "staged");
    let commit = || {
        git(&repo, &["commit", "-qm", "from terminal"]);
    };
    assert!(all.hears(commit), "committed");
    let branch = || {
        git(&repo, &["branch", "feature/new"]);
    };
    assert!(all.hears(branch), "branch created");
    let stash = || {
        write(&repo, "a.txt", "three\n");
        git(&repo, &["stash", "-q"]);
    };
    assert!(all.hears(stash), "stashed");
}

#[test]
fn builds_and_git_reading_the_project_are_not_noticed() {
    let temp = repository(&[
        ("a.txt", b"one\n"),
        (".gitignore", b"target/\n*.log\n"),
        ("target/old.o", b""),
    ]);
    let repo = real(temp.path());
    git(&repo, &["config", "user.name", "Test"]);
    let mut all = Listening::to(&repo);
    let build = || {
        for ix in 0..50 {
            write(&repo, &format!("target/debug/{ix}.o"), "content");
        }
        write(&repo, "output.log", "line\n");
    };
    assert!(all.ignores(build), "build output");
    write(&repo, "a.txt", "two\n");
    thread::sleep(SETTLE);
    all.news.take();
    // Bila ini terdengar, Gitok akan membaca ulang tanpa henti.
    let read = || {
        let workspace = Workspace::open(&repo).unwrap();
        let change = &workspace.root().status().unwrap().unstaged[0];
        gitok_core::diff(&repo, gitok_core::Area::Unstaged, change).unwrap();
        gitok_core::log(&repo, 10).unwrap();
        gitok_core::branches(&repo).unwrap();
        gitok_core::stashes(&repo).unwrap();
        gitok_core::worktrees(&repo, &repo).unwrap();
    };
    assert!(all.ignores(read), "read by Gitok");
    let object = || {
        git(&repo, &["hash-object", "-w", "a.txt"]);
    };
    assert!(all.ignores(object), "Git object");
    // File yang dikenal git tetap penting walau cocok dengan polanya.
    write(&repo, "important.log", "one\n");
    git(&repo, &["add", "-f", "important.log"]);
    thread::sleep(SETTLE);
    all.news.take();
    assert!(all.hears(|| write(&repo, "important.log", "two\n")));
}

#[test]
fn new_folders_are_watched_too() {
    let temp = repository(&[("a.txt", b"")]);
    let repo = real(temp.path());
    let mut all = Listening::to(&repo);
    let folder = repo.join("new/deeper/inside");
    assert!(all.hears(|| fs::create_dir_all(&folder).unwrap()));
    all.follow();
    assert!(all.hears(|| write(&folder, "a.txt", "")), "empty folder");
    // Dihapus lalu dibuat lagi, seperti saat berpindah branch.
    let again = || {
        fs::remove_dir_all(repo.join("new")).unwrap();
        write(&folder, "a.txt", "");
    };
    assert!(all.hears(again));
    all.follow();
    assert!(
        all.hears(|| write(&folder, "a.txt", "content")),
        "recreated"
    );
}

#[test]
fn submodules_and_other_worktrees_are_noticed() {
    let temp = TempDir::new().unwrap();
    let root = real(temp.path());
    let library = repository(&[("lib.txt", b"one\n")]);
    git(&root, &["init", "-qb", "main", "app"]);
    let app = root.join("app");
    configure(&app);
    let url = library.path().to_str().unwrap();
    git(&app, &["submodule", "--quiet", "add", url, "libs/lib"]);
    git(&app, &["commit", "-qm", "initial"]);
    let library = app.join("libs/lib");
    configure(&library);

    let mut all = Listening::to(&app);
    assert!(all.hears(|| write(&library, "lib.txt", "two\n")));
    let commit = || {
        git(&library, &["commit", "-qam", "inside submodule"]);
    };
    assert!(all.hears(commit), "commit in submodule");
    let other = root.join("other");
    let add = || {
        git(&app, &["worktree", "add", "-q", other.to_str().unwrap()]);
    };
    assert!(all.hears(add), "new worktree");

    // Folder git-nya ada di luar proyek, dan branch-nya dipakai bersama.
    let mut all = Listening::to(&other);
    let stage = || {
        write(&other, "new.txt", "");
        git(&other, &["add", "new.txt"]);
    };
    assert!(all.hears(stage), "staged");
    let branch = || {
        git(&app, &["branch", "from-app"]);
    };
    assert!(all.hears(branch), "branch from another worktree");
}
