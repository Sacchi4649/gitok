//! Bahan pencarian di satu repo. Semua path tetap dalam bentuk aslinya.

use std::path::{Path, PathBuf};

use crate::{
    git::{self, GitError},
    history::{Commit, commits},
    paths::path_from_bytes,
};

/// File dalam index dan file baru yang tidak diabaikan Git. Sebuah konflik
/// bisa mencatat path yang sama beberapa kali.
pub fn files(repo: &Path) -> Result<Vec<PathBuf>, GitError> {
    let bytes = git::read(
        repo,
        [
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
    )?;
    let mut paths = bytes
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(path_from_bytes)
        .collect::<Vec<_>>();
    paths.sort_unstable();
    paths.dedup();
    Ok(paths)
}

/// Paling banyak `limit` commit dari riwayat HEAD. Cari teks biasa di seluruh
/// pesan, juga awalan hash mulai empat digit. HEAD harus punya commit.
pub fn find_commits(repo: &Path, query: &str, limit: usize) -> Result<Vec<Commit>, GitError> {
    let query = query.trim();
    let count = format!("--max-count={limit}");
    if query.is_empty() {
        return commits(repo, &[&count, "HEAD"]);
    }
    let mut found = Vec::new();
    if (4..=64).contains(&query.len()) && query.bytes().all(|b| b.is_ascii_hexdigit()) {
        // Hanya hash dari Git yang menjadi argumen revisi. Masukan pengguna
        // tidak pernah ditafsirkan sebagai nama branch, opsi, atau rentang.
        let prefix = query.to_ascii_lowercase();
        let ids = git::read(repo, ["rev-list", "HEAD", "--"])?;
        let ids = String::from_utf8_lossy(&ids);
        let matches = ids.lines().filter(|id| id.starts_with(&prefix)).take(limit);
        let selection = ["--no-walk=unsorted"]
            .into_iter()
            .chain(matches)
            .collect::<Vec<_>>();
        if selection.len() > 1 {
            found = commits(repo, &selection)?;
        }
    }
    if found.len() < limit {
        let pattern = format!("--grep={query}");
        let matches = commits(
            repo,
            &[
                &count,
                "--fixed-strings",
                "--regexp-ignore-case",
                &pattern,
                "HEAD",
            ],
        )?;
        for commit in matches {
            if !found.iter().any(|other| other.oid == commit.oid) {
                found.push(commit);
                if found.len() == limit {
                    break;
                }
            }
        }
    }
    Ok(found)
}
