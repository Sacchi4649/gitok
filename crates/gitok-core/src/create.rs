//! Membuat proyek sebelum ada worktree yang bisa dibuka Gitok.

use std::{fs, io::ErrorKind, path::Path};

use crate::{Cancel, GitError, git};

const CANCELLED: &str =
    "Clone cancelled. Check the destination for partial files before trying again.";

fn folder_error(path: &Path, error: std::io::Error) -> GitError {
    GitError::Failed(format!("Cannot use {}. {error}", path.display()))
}

/// Git menyimpan URL apa adanya di origin. Hindari kredensial dalam URL
/// maupun pesan galat. Terima juga bentuk SSH seperti git@host:org/repo.git.
pub fn repository_url(url: &str) -> Result<&str, GitError> {
    let url = url.trim();
    let invalid = || GitError::Failed("Enter a Git URL or an absolute repository path.".into());
    if url.is_empty() || url.starts_with('-') || url.contains(['\n', '\r', '\0']) {
        return Err(invalid());
    }
    if Path::new(url).is_absolute() {
        return Ok(url);
    }
    if let Some((scheme, rest)) = url.split_once("://") {
        let protocol = scheme.to_ascii_lowercase();
        let host = rest.split('/').next().unwrap_or_default();
        if !matches!(protocol.as_str(), "https" | "http" | "ssh" | "git" | "file")
            || rest.is_empty()
            || (host.is_empty() && protocol != "file")
        {
            return Err(invalid());
        }
        if host
            .rsplit_once('@')
            .is_some_and(|(user, _)| protocol != "ssh" || user.contains(':'))
            || rest.contains(['?', '#'])
        {
            return Err(GitError::Failed(
                "Use a repository URL without credentials, query or fragment. Sign in with a Git credential helper or SSH key.".into(),
            ));
        }
    } else {
        let (host, path) = url.split_once(':').ok_or_else(invalid)?;
        if host.is_empty()
            || host.contains(['/', '\\', ' '])
            || path.is_empty()
            || path.starts_with(':')
        {
            return Err(invalid());
        }
    }
    Ok(url)
}

/// Git memeriksa lagi bahwa tujuan kosong saat clone dimulai. Jangan
/// membersihkan sendiri folder pengguna bila jaringan gagal atau dibatalkan.
pub fn clone_repository(url: &str, destination: &Path, cancel: &Cancel) -> Result<(), GitError> {
    let url = repository_url(url)?;
    if cancel.is_requested() {
        return Err(GitError::Cancelled(CANCELLED));
    }
    let Some(parent) = destination.parent().filter(|path| path.is_absolute()) else {
        return Err(GitError::Failed("Choose a destination folder.".into()));
    };
    if !parent.is_dir() {
        return Err(GitError::NoFolder(parent.to_owned()));
    }
    match fs::symlink_metadata(destination) {
        Ok(info) if !info.is_dir() => {
            return Err(GitError::Failed(
                "Choose a folder, not a file or a link.".into(),
            ));
        }
        Ok(_) => {
            let mut entries =
                fs::read_dir(destination).map_err(|e| folder_error(destination, e))?;
            if entries.next().is_some() {
                return Err(GitError::Failed(
                    "The destination is not empty. Choose an empty folder or enter a new subfolder name.".into(),
                ));
            }
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(folder_error(destination, error)),
    }
    git::write_until(
        parent,
        [
            "clone".as_ref(),
            "--quiet".as_ref(),
            "--no-hardlinks".as_ref(),
            "--".as_ref(),
            url.as_ref(),
            destination.as_os_str(),
        ],
        Vec::new(),
        cancel,
        CANCELLED,
    )
}

/// Buat .git di folder pilihan. Jangan menginisialisasi ulang worktree,
/// membuat repo di dalam repo lain, atau mengikuti penunjuk .git yang rusak.
pub fn init_repository(folder: &Path) -> Result<(), GitError> {
    if !folder.is_absolute() || !folder.is_dir() {
        return Err(GitError::NoFolder(folder.to_owned()));
    }
    match fs::symlink_metadata(folder.join(".git")) {
        Ok(_) => return Err(GitError::Failed(
            "This folder already contains .git. Use Open folder to open an existing repository."
                .into(),
        )),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(folder_error(folder, error)),
    }
    match git::read(folder, ["rev-parse", "--git-dir"]) {
        Ok(_) => return Err(GitError::Failed(
            "This folder is already part of a Git repository. Use Open folder or choose another folder.".into(),
        )),
        Err(GitError::Failed(message)) if message.contains("not a git repository") => {}
        Err(error) => return Err(error),
    }
    git::write(folder, ["init", "--quiet"], Vec::new())
}
