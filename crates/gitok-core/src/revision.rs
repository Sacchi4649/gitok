//! Pratinjau dan perubahan commit terakhir, selalu terhadap HEAD yang dilihat
//! pengguna. Tidak ada perintah yang menulis ulang file di folder kerja.

use std::path::Path;

use crate::{Branch, Change, GitError, Head, git, history, ongoing};

const STALE: &str =
    "The branch, last commit, staged files or remote status changed. Review the last commit again.";

#[derive(Clone, Debug, PartialEq, Eq)]
struct State {
    head: Head,
    oid: String,
    tree: String,
    published: bool,
}

/// Hanya bisa dibuat dari isi repo. UI memegang hasil ini sampai konfirmasi.
#[derive(Debug)]
pub struct Revision {
    state: State,
    parents: Vec<String>,
    message: String,
    changes: Vec<Change>,
    staged: Vec<Change>,
}

fn text(bytes: Vec<u8>) -> Result<String, GitError> {
    String::from_utf8(bytes)
        .map_err(|_| GitError::Failed("The commit could not be read as UTF-8.".into()))
}

fn state(repo: &Path, expected: &Head, oid: &str) -> Result<State, GitError> {
    ongoing::refuse(repo)?;
    let branch = Branch::read(repo)?;
    if &branch.head != expected || branch.oid.as_deref() != Some(oid) {
        return Err(GitError::Failed(STALE.into()));
    }
    if git::directory(repo).join("index.lock").exists() {
        return Err(GitError::Failed(
            "The Git index is locked. Wait for the other operation to finish.".into(),
        ));
    }
    if git::has_conflicts(repo) {
        return Err(GitError::Failed("Resolve the conflicts first.".into()));
    }
    // --contains juga menemukan commit yang sudah disusul commit lain di remote.
    let published = !git::read(
        repo,
        [
            "for-each-ref",
            "--count=1",
            "--format=%(refname)",
            "--contains",
            oid,
            "refs/remotes/",
        ],
    )?
    .is_empty();
    // Hash seluruh index, bukan hanya nama file atau waktu modifikasinya.
    let tree = text(git::read(repo, ["write-tree"])?)?.trim().to_owned();
    Ok(State {
        head: branch.head,
        oid: oid.into(),
        tree,
        published,
    })
}

impl Revision {
    pub fn read(repo: &Path, branch: &Branch) -> Result<Self, GitError> {
        let oid = branch
            .oid
            .as_deref()
            .ok_or_else(|| GitError::Failed("No commits yet.".into()))?;
        let state = state(repo, &branch.head, oid)?;
        let data = text(git::read(
            repo,
            [
                "-c",
                "i18n.logOutputEncoding=UTF-8",
                "log",
                "-1",
                "--no-show-signature",
                "--no-notes",
                "--no-color",
                "--format=%P%x00%B",
                oid,
                "--",
            ],
        )?)?;
        let (parents, message) = data
            .split_once('\0')
            .ok_or_else(|| GitError::Unexpected("Missing commit message".into()))?;
        let parents = parents
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        // Batas shallow clone bisa terlihat seperti commit pertama. Jangan
        // sampai Undo menghapus branch karena induknya tersembunyi.
        let raw = git::read(repo, ["--no-replace-objects", "cat-file", "commit", oid])?;
        let real = raw
            .split(|&byte| byte == b'\n')
            .take_while(|line| !line.is_empty())
            .filter_map(|line| line.strip_prefix(b"parent "));
        if !real.eq(parents.iter().map(String::as_bytes)) {
            return Err(GitError::Failed("The original parents are hidden. Check for shallow history or replacement objects first.".into()));
        }
        let base = match parents.first() {
            Some(parent) => parent.clone(),
            None => text(git::ask(
                repo,
                ["hash-object", "-t", "tree", "--stdin"],
                b"",
            )?)?
            .trim()
            .to_owned(),
        };
        let changes = history::changes(repo, &[&base, &state.tree])?;
        let staged = history::changes(repo, &[oid, &state.tree])?;
        Ok(Self {
            state,
            parents,
            message: message.trim_end_matches('\n').into(),
            changes,
            staged,
        })
    }

    pub fn oid(&self) -> &str {
        &self.state.oid
    }
    pub fn message(&self) -> &str {
        &self.message
    }
    pub fn published(&self) -> bool {
        self.state.published
    }
    pub fn parents(&self) -> &[String] {
        &self.parents
    }
    /// Isi commit hasil amend, juga isi Staged setelah undo.
    pub fn changes(&self) -> &[Change] {
        &self.changes
    }
    /// Perubahan tambahan terhadap commit lama.
    pub fn staged(&self) -> &[Change] {
        &self.staged
    }

    fn verify(&self, repo: &Path) -> Result<(), GitError> {
        if state(repo, &self.state.head, self.oid())? != self.state {
            return Err(GitError::Failed(STALE.into()));
        }
        // Pencarian di remote-tracking refs bisa lama. Pastikan tujuan
        // masih benar setelahnya, termasuk bila dua branch menunjuk hash sama.
        let reference = match &self.state.head {
            Head::Branch(name) => format!("refs/heads/{name}"),
            Head::Detached => "HEAD".into(),
        };
        let current = text(git::read(
            repo,
            ["rev-parse", "--symbolic-full-name", "HEAD"],
        )?)?;
        let oid = text(git::read(repo, ["rev-parse", "--verify", "HEAD"])?)?;
        if current.trim_end() != reference || oid.trim_end() != self.oid() {
            return Err(GitError::Failed(STALE.into()));
        }
        ongoing::refuse(repo)
    }

    /// Seperti commit biasa, hook dan tanda tangan tetap berlaku.
    pub fn amend(&self, repo: &Path, message: &str) -> Result<Option<String>, GitError> {
        if message.trim().is_empty() {
            return Err(GitError::Failed("Write a commit message first.".into()));
        }
        self.verify(repo)?;
        git::write(
            repo,
            ["commit", "--amend", "--quiet", "--allow-empty", "--file=-"],
            message.as_bytes().to_vec(),
        )?;
        Ok(git::read(repo, ["rev-parse", "--short", "HEAD"])
            .ok()
            .map(|hash| String::from_utf8_lossy(&hash).trim().to_owned()))
    }

    pub fn can_undo(&self) -> bool {
        !self.parents.is_empty() || self.state.head != Head::Detached
    }

    /// Setara reset --soft ke induk pertama, dengan syarat hash lama cocok
    /// saat ref dikunci. Index dan folder kerja tidak disentuh. Commit pertama
    /// mengembalikan branch ke keadaan sebelum commit pertama dibuat.
    pub fn undo(&self, repo: &Path) -> Result<(), GitError> {
        if !self.can_undo() {
            return Err(GitError::Failed(
                "Switch to a branch before undoing an initial commit.".into(),
            ));
        }
        self.verify(repo)?;
        let oid = self.oid();
        let change = match (&self.state.head, self.parents.first()) {
            (Head::Branch(name), None) => format!("delete refs/heads/{name} {oid}"),
            (_, Some(parent)) => format!("update HEAD {parent} {oid}"),
            (Head::Detached, None) => unreachable!("can_undo"),
        };
        let transaction = format!("option no-deref\nupdate ORIG_HEAD {oid}\n{change}\n");
        git::write(
            repo,
            ["update-ref", "-m", "Gitok: undo last commit", "--stdin"],
            transaction.into_bytes(),
        )
    }
}
