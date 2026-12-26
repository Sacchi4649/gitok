//! Operasi pada area stage: stage, unstage, dan commit.

use std::{fs, path::Path};

use crate::{
    git::{self, GitError, path_bytes},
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
pub fn commit(repo: &Path, message: &str) -> Result<(), GitError> {
    git::write(
        repo,
        ["commit", "--quiet", "--file=-"],
        message.as_bytes().to_vec(),
    )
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
