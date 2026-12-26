//! Membuang perubahan yang belum di-stage.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use crate::{
    git::GitError,
    index::with_paths,
    status::{Change, ChangeKind, RepoStatus},
};

/// Kembalikan file ke versi yang di-stage, atau ke commit terakhir bila tidak
/// ada yang di-stage. File yang belum dikenal git tidak punya versi lama, jadi
/// diserahkan ke `trash` alih-alih dihapus.
///
/// `changes` adalah yang disetujui pengguna. Bila salah satunya sudah berubah
/// lagi sejak ditampilkan, tidak ada yang dibuang.
pub fn discard(
    repo: &Path,
    changes: &[Change],
    trash: impl Fn(&Path) -> Result<(), String>,
) -> Result<(), GitError> {
    if let Some(change) = changes.iter().find(|change| !change.can_discard()) {
        return Err(GitError::Failed(format!(
            "{} cannot be discarded here.",
            change.path.display()
        )));
    }
    let now = RepoStatus::read(repo)?.unstaged;
    let now: HashMap<_, _> = now.iter().map(|change| (&change.path, change)).collect();
    if let Some(change) = changes
        .iter()
        .find(|change| now.get(&change.path) != Some(change))
    {
        return Err(GitError::Failed(format!(
            "{} has changed since it was shown, so nothing was discarded. Look at it again, then \
             retry.",
            change.path.display()
        )));
    }
    let (created, existing): (Vec<_>, Vec<_>) =
        changes.iter().cloned().partition(Change::is_created);
    // Lebih dulu dari pemulihan, karena file baru bisa menempati tempat file
    // yang dihapus.
    for change in &created {
        trash(&repo.join(&change.path)).map_err(|reason| {
            GitError::Failed(format!(
                "{} could not be moved to the Trash, so it was left as it is. {reason}",
                change.path.display()
            ))
        })?;
    }
    // `git add --intent-to-add` mencatat namanya di area stage.
    let recorded = created
        .iter()
        .filter(|change| change.kind != ChangeKind::Untracked)
        .cloned()
        .collect::<Vec<_>>();
    with_paths(repo, &["reset", "--quiet"], &recorded)?;

    for change in existing
        .iter()
        .filter(|change| change.kind == ChangeKind::Deleted)
    {
        if let Some(obstacle) = obstacle(repo, &change.path) {
            return Err(GitError::Failed(format!(
                "{} cannot be brought back, because {} is in its place. Move that away first.",
                change.path.display(),
                obstacle.display()
            )));
        }
    }
    with_paths(repo, &["restore", "--worktree"], &existing)
}

/// Yang akan hilang tanpa peringatan bila git menulis file di `path`: sebuah
/// file di tempat folder induknya, atau folder berisi di tempat file itu.
/// Hasilnya relatif terhadap `repo`.
pub(crate) fn obstacle(repo: &Path, path: &Path) -> Option<PathBuf> {
    let parent = path
        .ancestors()
        .skip(1)
        .filter(|parent| !parent.as_os_str().is_empty())
        .find(|parent| {
            fs::symlink_metadata(repo.join(parent)).is_ok_and(|metadata| !metadata.is_dir())
        });
    match parent {
        Some(parent) => Some(parent.to_owned()),
        None => holds_files(&repo.join(path)).then(|| path.to_owned()),
    }
}

/// Benar bila di `path` ada file, langsung atau di dalam foldernya. Yang tidak
/// bisa dibaca dianggap berisi.
fn holds_files(path: &Path) -> bool {
    match fs::symlink_metadata(path) {
        Err(_) => false,
        Ok(metadata) if !metadata.is_dir() => true,
        Ok(_) => fs::read_dir(path).map_or(true, |entries| {
            entries
                .into_iter()
                .any(|entry| entry.map_or(true, |entry| holds_files(&entry.path())))
        }),
    }
}
