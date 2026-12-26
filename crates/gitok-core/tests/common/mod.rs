//! Dipakai oleh beberapa berkas tes; tidak semuanya memakai semuanya.
#![allow(dead_code)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use gitok_core::{RepoState, RepoStatus, Workspace, push};
use tempfile::TempDir;

pub fn git(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "protocol.file.allow=always"])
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

pub fn status(dir: &Path) -> RepoStatus {
    let workspace = Workspace::open(dir).unwrap();
    match &workspace.root().state {
        RepoState::Ready(status) => status.clone(),
        state => panic!("{state:?}"),
    }
}

/// Repo dengan satu commit berisi `files`.
pub fn repository(files: &[(&str, &[u8])]) -> TempDir {
    let temp = TempDir::new().unwrap();
    git(temp.path(), &["init", "-qb", "main"]);
    configure(temp.path());
    for (name, content) in files {
        write(temp.path(), name, content);
    }
    git(temp.path(), &["add", "-A"]);
    git(temp.path(), &["commit", "-qm", "awal"]);
    temp
}

pub fn write(dir: &Path, name: &str, content: impl AsRef<[u8]>) {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

/// Folder berisi remote `<nama>.git` dan beberapa klonnya.
pub struct Remotes(TempDir);

impl Remotes {
    pub fn new(names: &[&str]) -> Self {
        let temp = TempDir::new().unwrap();
        for name in names {
            let remote = temp.path().join(format!("{name}.git"));
            fs::create_dir(&remote).unwrap();
            git(&remote, &["init", "-q", "--bare", "-b", "main"]);
        }
        Self(temp)
    }

    pub fn url(&self, name: &str) -> String {
        self.0
            .path()
            .join(format!("{name}.git"))
            .display()
            .to_string()
    }

    pub fn path(&self) -> PathBuf {
        // Sama dengan yang dilaporkan git; di macOS folder sementara adalah
        // symlink.
        fs::canonicalize(self.0.path()).unwrap()
    }

    pub fn clone(&self, name: &str, folder: &str) -> PathBuf {
        let path = self.path().join(folder);
        git(
            self.0.path(),
            &["clone", "-q", &self.url(name), path.to_str().unwrap()],
        );
        configure(&path);
        path
    }

    /// Dua klon dari remote yang sama, dengan satu commit yang sudah di-push.
    pub fn pair(&self, name: &str) -> (PathBuf, PathBuf) {
        let first = self.clone(name, "pertama");
        save(&first, "a.txt", "awal\n");
        push(&first).unwrap();
        (first, self.clone(name, "kedua"))
    }
}

/// Diatur per repo supaya tidak bergantung pada konfigurasi komputer ini.
pub fn configure(dir: &Path) {
    for (key, value) in [
        ("user.name", "Tes"),
        ("user.email", "tes@example.com"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", ".git/hooks"),
        ("core.autocrlf", "false"),
        ("push.default", "simple"),
    ] {
        git(dir, &["config", key, value]);
    }
}

/// Tulis satu file lalu commit.
pub fn save(dir: &Path, name: &str, content: &str) {
    fs::write(dir.join(name), content).unwrap();
    git(dir, &["add", "--", name]);
    git(dir, &["commit", "-qm", &format!("{name}: {content}")]);
}
