//! Auto Commit: perubahan yang akan di-commit dibekukan lebih dulu, pesannya
//! disusun dari situ, lalu di-commit hanya bila isinya masih sama.

use std::{
    ffi::OsString,
    fs,
    io::{ErrorKind, Write as _},
    path::Path,
};

use crate::{
    cancel::Cancel,
    diff,
    discard::some_of,
    environment,
    git::{self, GitError},
    history,
    index::{self, path_list},
    status::{Change, ChangeKind, Head, RepoStatus},
};

const CANCELLED: &str = "Auto Commit was cancelled. Nothing was committed.";

/// Yang ikut di-commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// Hanya yang sudah di-stage pengguna.
    Staged,
    /// Tidak ada yang di-stage: semua perubahan pada file yang sudah dikenal
    /// git, tanpa file baru.
    Tracked,
}

impl Scope {
    /// Cakupan untuk keadaan ini, atau alasan Auto Commit tidak bisa dipakai.
    pub fn of(status: &RepoStatus) -> Result<Self, &'static str> {
        if !status.conflicts.is_empty() {
            Err("Resolve the conflicts first")
        } else if status.ongoing.is_some() {
            Err("Finish or undo the operation in progress first")
        } else if !status.staged.is_empty() {
            Ok(Self::Staged)
        } else if status.unstaged.iter().any(is_tracked) {
            Ok(Self::Tracked)
        } else if status.unstaged.is_empty() {
            Err("There is nothing to commit")
        } else if status.unstaged.iter().all(|change| change.is_submodule) {
            Err("Stage the submodule first. Auto Commit does not add it by itself")
        } else {
            Err("Stage the new files first. Auto Commit does not add them by itself")
        }
    }
}

/// Pointer submodule tidak ikut: yang tertinggal dari commit induknya terlihat
/// sama seperti yang sengaja dimajukan.
fn is_tracked(change: &Change) -> bool {
    change.kind != ChangeKind::Untracked && !change.is_submodule
}

/// Isi sebuah commit yang belum dibuat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proposal {
    scope: Scope,
    head: Head,
    parent: Option<String>,
    /// Isi area stage saat ini.
    staged: String,
    /// Isi commit-nya nanti. Seperti `staged`, ini nama sebuah tree.
    tree: String,
    changes: Vec<Change>,
    /// Yang diminta dari git, bila `scope` adalah [`Scope::Tracked`].
    paths: Vec<u8>,
}

impl Proposal {
    /// Area stage milik pengguna tidak disentuh.
    pub fn new(repo: &Path) -> Result<Self, GitError> {
        let status = RepoStatus::read(repo)?;
        let scope = Scope::of(&status).map_err(|reason| GitError::Failed(format!("{reason}.")))?;
        let index = Index::copy(repo)?;
        let staged = index.tree(repo)?;
        let (tree, paths) = match scope {
            Scope::Staged => (staged.clone(), Vec::new()),
            Scope::Tracked => {
                let changes = status.unstaged.iter().filter(|change| is_tracked(change));
                let paths = path_list(changes)?;
                index.run(repo, &index::on_paths(&["add", "--all"]), paths.clone())?;
                (index.tree(repo)?, paths)
            }
        };
        let base = match &status.branch.oid {
            Some(commit) => commit.clone(),
            None => empty_tree(repo)?,
        };
        let changes = history::changes(repo, &[&base, &tree])?;
        if changes.is_empty() {
            return Err(GitError::Failed(
                "There is nothing to commit. The files have the same content as the last commit."
                    .into(),
            ));
        }
        Ok(Self {
            scope,
            head: status.branch.head,
            parent: status.branch.oid,
            staged,
            tree,
            changes,
            paths,
        })
    }

    pub fn scope(&self) -> Scope {
        self.scope
    }

    pub fn changes(&self) -> &[Change] {
        &self.changes
    }

    /// Pesan yang hanya menyebut apa yang berubah, tanpa menebak tujuannya.
    pub fn plain_message(&self) -> String {
        const LISTED: usize = 50;
        if let [change] = &self.changes[..] {
            return describe(change);
        }
        let mut message = summarize(&self.changes);
        message.push('\n');
        for change in self.changes.iter().take(LISTED) {
            message.push_str(&format!("\n- {}", describe(change)));
        }
        if let Some(more @ 1..) = self.changes.len().checked_sub(LISTED) {
            message.push_str(&format!("\n- and {more} more"));
        }
        message
    }

    /// Daftar perubahan dan isinya, untuk dibaca agent. Yang terlalu panjang
    /// dipotong, dan potongannya disebutkan.
    pub fn details(&self, repo: &Path) -> Result<String, GitError> {
        const LISTED: usize = 300;
        let base = match &self.parent {
            Some(commit) => commit.clone(),
            None => empty_tree(repo)?,
        };
        let mut text = String::from("Changed files:\n");
        for change in self.changes.iter().take(LISTED) {
            text.push_str(&format!("- {}\n", describe(change)));
        }
        if let Some(more @ 1..) = self.changes.len().checked_sub(LISTED) {
            text.push_str(&format!("- and {more} more\n"));
        }
        text.push_str("\nDiff:\n");
        text.push_str(&diff::excerpt(repo, &base, &self.tree)?);
        Ok(text)
    }

    /// Buat commit-nya, bila repo masih sama seperti saat usulan ini disusun.
    /// Hook dan tanda tangan berlaku seperti di terminal. Mengembalikan hash
    /// singkatnya, atau `None` bila git tidak bisa menyebutnya.
    pub fn commit(
        &self,
        repo: &Path,
        message: &str,
        cancel: &Cancel,
    ) -> Result<Option<String>, GitError> {
        self.verify(repo)?;
        // Mulai di sini, menghentikannya berarti menghentikan `git commit`.
        if cancel.is_requested() || !environment::CAN_CANCEL_COMMIT && !cancel.close() {
            return Err(GitError::Cancelled(CANCELLED));
        }
        let result = match self.scope {
            Scope::Staged => index::run_commit(
                repo,
                &["--file=-".as_ref()],
                message.as_bytes().to_vec(),
                cancel,
                CANCELLED,
            ),
            Scope::Tracked => {
                // Stdin sudah dipakai untuk daftar path.
                let mut file = tempfile::NamedTempFile::new().map_err(no_temporary_file)?;
                file.write_all(message.as_bytes())
                    .map_err(no_temporary_file)?;
                let mut option = OsString::from("--file=");
                option.push(file.path());
                // Git menyusunnya di area stage sementara, dan baru memakainya
                // setelah commit berhasil. Bila hook menolak, area stage
                // pengguna tidak pernah berubah.
                let arguments = [
                    "--include".as_ref(),
                    "--pathspec-from-file=-".as_ref(),
                    "--pathspec-file-nul".as_ref(),
                    option.as_os_str(),
                ];
                index::run_commit(repo, &arguments, self.paths.clone(), cancel, CANCELLED)
            }
        };
        result.map_err(|error| self.explain(repo, error))
    }

    /// Pastikan branch, commit terakhir, area stage, dan isi filenya masih sama.
    fn verify(&self, repo: &Path) -> Result<(), GitError> {
        let changed = |detail: String| {
            Err(GitError::Failed(format!(
                "Nothing was committed, because this repository changed while Auto Commit was \
                 working. {detail} Check the changes, then try again."
            )))
        };
        let now = match Self::new(repo) {
            Ok(now) => now,
            Err(GitError::Failed(reason)) => return changed(reason),
            Err(error) => return Err(error),
        };
        if now == *self {
            Ok(())
        } else if now.head != self.head {
            changed("Another branch is checked out.".into())
        } else if now.parent != self.parent {
            changed("The branch points to another commit.".into())
        } else if now.scope != self.scope || now.staged != self.staged {
            changed(difference(repo, "Staged", &self.staged, &now.staged))
        } else {
            changed(difference(repo, "Edited", &self.tree, &now.tree))
        }
    }

    /// Hook, atau pengguna dari terminal, bisa mengubah area stage walau
    /// commit-nya gagal. Yang terbaru dibiarkan, dan perbedaannya disebutkan.
    fn explain(&self, repo: &Path, error: GitError) -> GitError {
        let GitError::Failed(message) = error else {
            return error;
        };
        let now = Index::copy(repo).and_then(|index| index.tree(repo));
        GitError::Failed(match now {
            Ok(now) if now != self.staged => format!(
                "{message}\n\nThe staged changes are different now, and were kept that way. {}",
                difference(repo, "Changed", &self.staged, &now)
            ),
            _ => message,
        })
    }
}

/// Misalnya "Staged: a.txt, b.txt."
fn difference(repo: &Path, label: &str, before: &str, after: &str) -> String {
    match history::changes(repo, &[before, after]) {
        Ok(changes) if !changes.is_empty() => {
            let paths = changes.iter().map(|change| change.path.as_path());
            format!("{label}: {}.", some_of(paths))
        }
        _ => "The staged changes are different.".into(),
    }
}

/// Salinan area stage, supaya isinya bisa dihitung tanpa mengunci atau
/// mengubah yang asli.
struct Index(tempfile::TempDir);

impl Index {
    fn copy(repo: &Path) -> Result<Self, GitError> {
        let folder = tempfile::TempDir::new().map_err(no_temporary_file)?;
        // Git menggantinya dengan rename, jadi yang terbaca selalu utuh.
        match copy_with_time(
            &git::directory(repo).join("index"),
            &folder.path().join("index"),
        ) {
            Ok(()) => Ok(Self(folder)),
            // Belum pernah ada yang di-stage.
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self(folder)),
            Err(error) => Err(GitError::Failed(format!(
                "The staging area could not be read: {error}"
            ))),
        }
    }

    fn run(&self, repo: &Path, arguments: &[&str], input: Vec<u8>) -> Result<Vec<u8>, GitError> {
        git::with_index(repo, &self.0.path().join("index"), arguments, input)
    }

    fn tree(&self, repo: &Path) -> Result<String, GitError> {
        self.run(repo, &["write-tree"], Vec::new()).map(name)
    }
}

/// Git membandingkan waktu file ini dengan waktu file kerja untuk tahu mana
/// yang isinya masih harus dibaca. Dengan waktu yang lebih baru, perubahan pada
/// detik yang sama dengan `git add` terakhir bisa terlewat.
fn copy_with_time(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut from = fs::File::open(from)?;
    let time = from.metadata()?.modified()?;
    let mut to = fs::File::create(to)?;
    std::io::copy(&mut from, &mut to)?;
    to.set_modified(time)
}

/// Pembanding untuk repo yang belum punya commit. Namanya bergantung pada jenis
/// hash yang dipakai repo.
fn empty_tree(repo: &Path) -> Result<String, GitError> {
    git::read(repo, ["hash-object", "-t", "tree", "--stdin"]).map(name)
}

fn name(output: Vec<u8>) -> String {
    String::from_utf8_lossy(&output).trim().to_owned()
}

fn no_temporary_file(error: std::io::Error) -> GitError {
    GitError::Failed(format!("A temporary file could not be created: {error}"))
}

/// Kata kerja untuk pesan commit, sesuai urutan penyebutannya.
const VERBS: [&str; 4] = ["Add", "Update", "Rename", "Delete"];

fn verb(change: &Change) -> &'static str {
    match change.kind {
        ChangeKind::Added | ChangeKind::Copied | ChangeKind::Untracked => VERBS[0],
        ChangeKind::Modified | ChangeKind::TypeChanged | ChangeKind::Conflicted => VERBS[1],
        ChangeKind::Renamed => VERBS[2],
        ChangeKind::Deleted => VERBS[3],
    }
}

/// Misalnya "Update src/history.rs".
fn describe(change: &Change) -> String {
    let verb = verb(change);
    let noun = if change.is_submodule {
        "submodule "
    } else {
        ""
    };
    let path = one_line(&change.path);
    match &change.original {
        Some(original) if change.kind == ChangeKind::Renamed => {
            format!("{verb} {noun}{} to {path}", one_line(original))
        }
        _ => format!("{verb} {noun}{path}"),
    }
}

/// Nama file boleh berisi baris baru, yang akan memecah pesannya.
fn one_line(path: &Path) -> String {
    let text = path.to_string_lossy();
    text.replace(|letter: char| letter.is_control(), "?")
}

/// Misalnya "Update 3 files, delete 1 file".
fn summarize(changes: &[Change]) -> String {
    let mut parts = Vec::new();
    for word in VERBS {
        for (noun, is_submodule) in [("file", false), ("submodule", true)] {
            let same =
                |change: &&Change| verb(change) == word && change.is_submodule == is_submodule;
            let word = if parts.is_empty() {
                word.to_owned()
            } else {
                word.to_lowercase()
            };
            match changes.iter().filter(same).count() {
                0 => {}
                1 => parts.push(format!("{word} 1 {noun}")),
                count => parts.push(format!("{word} {count} {noun}s")),
            }
        }
    }
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status::Snapshot;

    fn change(kind: ChangeKind, path: &str) -> Change {
        Change {
            path: path.into(),
            kind,
            original: (kind == ChangeKind::Renamed).then(|| "lama.rs".into()),
            is_submodule: false,
            snapshot: Snapshot::default(),
        }
    }

    fn message(changes: Vec<Change>) -> String {
        let proposal = Proposal {
            scope: Scope::Staged,
            head: Head::Detached,
            parent: None,
            staged: String::new(),
            tree: String::new(),
            changes,
            paths: Vec::new(),
        };
        proposal.plain_message()
    }

    #[test]
    fn one_change_fits_on_one_line() {
        for (kind, expected) in [
            (ChangeKind::Modified, "Update src/history.rs"),
            (ChangeKind::Added, "Add src/history.rs"),
            (ChangeKind::Deleted, "Delete src/history.rs"),
            (ChangeKind::Renamed, "Rename lama.rs to src/history.rs"),
            (ChangeKind::Copied, "Add src/history.rs"),
            (ChangeKind::TypeChanged, "Update src/history.rs"),
        ] {
            assert_eq!(message(vec![change(kind, "src/history.rs")]), expected);
        }
        let submodule = Change {
            is_submodule: true,
            ..change(ChangeKind::Modified, "vendor/lib")
        };
        assert_eq!(message(vec![submodule]), "Update submodule vendor/lib");
        // Nama file tidak boleh menambah baris pada pesan.
        let odd = message(vec![change(ChangeKind::Added, "dua\nbaris")]);
        assert_eq!(odd, "Add dua?baris");
    }

    #[test]
    fn several_changes_are_counted_and_listed() {
        let mut changes = vec![
            change(ChangeKind::Deleted, "d"),
            change(ChangeKind::Modified, "a"),
            change(ChangeKind::Modified, "b"),
            change(ChangeKind::Modified, "c"),
        ];
        assert_eq!(
            message(changes.clone()),
            "Update 3 files, delete 1 file\n\n- Delete d\n- Update a\n- Update b\n- Update c"
        );
        changes.push(Change {
            is_submodule: true,
            ..change(ChangeKind::Modified, "lib")
        });
        let text = message(changes);
        assert!(text.starts_with("Update 3 files, update 1 submodule, delete 1 file\n"));

        let many = (0..60).map(|index| change(ChangeKind::Added, &format!("{index}")));
        let text = message(many.collect());
        assert!(text.starts_with("Add 60 files\n\n- Add 0\n"), "{text}");
        assert!(text.ends_with("- Add 49\n- and 10 more"), "{text}");
    }
}
