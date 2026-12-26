//! Operasi pada area stage: stage, unstage, dan commit.

use std::{fs, path::Path};

use crate::{
    cancel::Cancel,
    git::{self, GitError},
    ongoing::Ongoing,
    paths::path_bytes,
    status::{Change, ChangeKind},
};

/// Masukkan keadaan file saat ini ke area stage, termasuk penghapusannya.
/// Untuk file yang bentrok, ini menandainya sudah selesai; ditolak selama
/// penanda konfliknya masih ada, karena akan ikut ter-commit.
pub fn stage(repo: &Path, changes: &[Change]) -> Result<(), GitError> {
    if let Some(change) = changes.iter().find(|change| {
        change.kind == ChangeKind::Conflicted && has_conflict_markers(&repo.join(&change.path))
    }) {
        return Err(GitError::Failed(format!(
            "{} still has conflict markers (<<<<<<<). Edit the file first, then mark it as resolved.",
            change.path.display()
        )));
    }
    with_paths(repo, &["add", "--all"], changes)
}

/// Keluarkan dari area stage. Isi file di folder kerja tidak berubah.
pub fn unstage(repo: &Path, changes: &[Change]) -> Result<(), GitError> {
    with_paths(repo, &["reset", "--quiet"], changes)
}

/// Commit isi area stage. Hook dan tanda tangan berlaku seperti di terminal.
///
/// `during` adalah operasi yang belum selesai menurut tampilan terakhir. Bila
/// sudah berubah, commit ini bisa berarti lain dari yang dimaksud: misalnya
/// menyelesaikan merge yang baru saja dimulai dari terminal.
pub fn commit(
    repo: &Path,
    message: &str,
    during: Option<Ongoing>,
    cancel: &Cancel,
) -> Result<(), GitError> {
    let ongoing = Ongoing::read(repo);
    if let Some(ongoing) = ongoing.filter(|ongoing| !ongoing.allows_commit()) {
        return Err(GitError::Failed(
            ongoing.next_step(git::has_conflicts(repo)),
        ));
    }
    if ongoing != during {
        let reason = match ongoing {
            Some(ongoing) => ongoing.next_step(git::has_conflicts(repo)),
            None => "It was finished or undone outside Gitok.".into(),
        };
        return Err(GitError::Failed(format!(
            "Nothing was committed, because this repository has changed since it was shown. \
             {reason}"
        )));
    }
    let before = head(repo);
    let result = git::write_until(
        repo,
        ["commit", "--quiet", "--file=-"],
        message.as_bytes().to_vec(),
        cancel,
        "The commit was cancelled. Your changes are still staged.",
    );
    match result {
        // Commit-nya sudah jadi; yang dihentikan hanya hook sesudahnya.
        Err(GitError::Cancelled(_)) if head(repo) != before => Ok(()),
        result => result,
    }
}

/// Commit pada HEAD; `None` bila belum ada.
fn head(repo: &Path) -> Option<Vec<u8>> {
    git::read(repo, ["rev-parse", "--verify", "--quiet", "HEAD"]).ok()
}

/// File yang tidak bisa dibaca, misalnya sudah dihapus, tidak punya penanda.
fn has_conflict_markers(file: &Path) -> bool {
    fs::read(file).is_ok_and(|content| {
        content
            .split(|byte| *byte == b'\n')
            .any(|line| line.starts_with(b"<<<<<<< "))
    })
}

pub(crate) fn with_paths(
    repo: &Path,
    command: &[&str],
    changes: &[Change],
) -> Result<(), GitError> {
    // Tanpa path, `git reset` akan mengosongkan seluruh area stage.
    if changes.is_empty() {
        return Ok(());
    }
    // Lewat stdin, karena ribuan path tidak muat sebagai argumen.
    let mut paths = Vec::new();
    for change in changes {
        // Rename adalah dua perubahan: file lama hilang, file baru muncul.
        let original = change
            .original
            .as_deref()
            .filter(|_| change.kind == ChangeKind::Renamed);
        for path in original.into_iter().chain([change.path.as_path()]) {
            paths.extend_from_slice(&path_bytes(path)?);
            paths.push(0);
        }
    }
    // Nama file seperti `*.rs` atau `:(top)` bukan pola.
    let arguments = ["--literal-pathspecs"]
        .iter()
        .chain(command)
        .chain(&["--pathspec-from-file=-", "--pathspec-file-nul"]);
    git::write(repo, arguments, paths)
}
