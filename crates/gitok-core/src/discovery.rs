//! Cari worktree untuk dipilih sebelum menyimpan workspace.

use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{Cancel, GitError, repository_root};

#[derive(Default, Debug)]
pub struct RepositoryScan {
    pub roots: Vec<PathBuf>,
    /// Folder yang tak terbaca atau penanda Git yang tidak sah.
    pub skipped: usize,
}

/// Turuni folder biasa sampai menemukan worktree. Isi repo, termasuk
/// submodule, dibaca saat repo dibuka. Jangan ikuti symlink anak atau .git.
pub fn scan_repositories(folder: &Path, cancel: &Cancel) -> Result<RepositoryScan, GitError> {
    let mut scan = RepositoryScan::default();
    let mut pending = vec![folder.to_owned()];
    while let Some(path) = pending.pop() {
        if cancel.is_requested() {
            return Err(GitError::Cancelled("Folder scan cancelled."));
        }
        if path.file_name().is_some_and(|name| name == ".git") {
            continue;
        }
        if path.join(".git").exists() {
            match repository_root(&path) {
                Ok(root) => scan.roots.push(root),
                Err(GitError::NotARepository(_)) => scan.skipped += 1,
                Err(error)
                    if path == folder
                        || matches!(error, GitError::NotInstalled | GitError::Unavailable(_)) =>
                {
                    return Err(error);
                }
                Err(_) => scan.skipped += 1,
            }
            continue;
        }
        let entries = match fs::read_dir(&path) {
            Ok(entries) => entries,
            Err(error) if path == folder => {
                return Err(GitError::Failed(format!(
                    "Cannot scan {}. {error}",
                    path.display()
                )));
            }
            Err(_) => {
                scan.skipped += 1;
                continue;
            }
        };
        for entry in entries {
            if cancel.is_requested() {
                return Err(GitError::Cancelled("Folder scan cancelled."));
            }
            match entry.and_then(|entry| Ok((entry.file_type()?, entry))) {
                Ok((kind, entry)) if kind.is_dir() => pending.push(entry.path()),
                Ok(_) => (),
                Err(_) => scan.skipped += 1,
            }
        }
    }
    scan.roots.sort();
    scan.roots.dedup();
    Ok(scan)
}
