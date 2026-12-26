//! Daftar branch, berpindah, dan membuat yang baru.

use std::path::{Path, PathBuf};

use crate::{
    git::{self, GitError},
    ongoing,
    paths::path_from_bytes,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchEntry {
    /// Misalnya `main`, atau `origin/main` untuk branch di remote.
    pub name: String,
    pub is_remote: bool,
    pub is_current: bool,
    /// Worktree lain yang sedang memakainya. Git tidak mengizinkan satu
    /// branch dipakai di dua tempat.
    pub worktree: Option<PathBuf>,
    /// Umur commit terakhirnya, misalnya "3 days ago".
    pub updated: String,
    pub subject: String,
}

impl BranchEntry {
    /// Nama branch lokalnya, misalnya `main` untuk `origin/main`.
    pub fn local_name(&self) -> &str {
        match self.name.split_once('/') {
            Some((_, name)) if self.is_remote => name,
            _ => &self.name,
        }
    }
}

const FIELDS: usize = 7;

/// Branch lokal, lalu branch remote yang belum punya pasangan lokal. Di setiap
/// kelompok, yang terakhir di-commit lebih dulu.
pub fn branches(repo: &Path) -> Result<Vec<BranchEntry>, GitError> {
    let output = git::read(
        repo,
        [
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname)%00%(HEAD)%00%(upstream)%00%(worktreepath)%00%(symref)%00\
             %(committerdate:relative)%00%(contents:subject)%00",
            "refs/heads",
            "refs/remotes",
        ],
    )?;
    let fields = output.split(|byte| *byte == 0).collect::<Vec<_>>();
    let text = |field: &[u8]| String::from_utf8_lossy(field).into_owned();
    let (mut local, mut remote, mut tracked) = (Vec::<BranchEntry>::new(), Vec::new(), Vec::new());
    for record in fields.as_chunks::<FIELDS>().0 {
        // Baris baru penutup catatan sebelumnya ikut terbawa.
        let full_name = text(record[0].trim_ascii_start());
        if !record[4].is_empty() {
            continue;
        }
        let entry = |name: &str, is_remote| BranchEntry {
            name: name.to_owned(),
            is_remote,
            is_current: record[1] == b"*",
            worktree: Some(record[3])
                .filter(|path| !path.is_empty() && record[1] != b"*")
                .map(path_from_bytes),
            updated: text(record[5]),
            subject: text(record[6]),
        };
        if let Some(name) = full_name.strip_prefix("refs/heads/") {
            tracked.push(text(record[2]));
            local.push(entry(name, false));
        } else if let Some(name) = full_name.strip_prefix("refs/remotes/") {
            remote.push((entry(name, true), full_name));
        }
    }
    let remote = remote
        .into_iter()
        .filter(|(entry, full_name)| {
            // Yang namanya sama juga pasangannya, walau belum terhubung.
            !tracked.contains(full_name)
                && !local.iter().any(|other| other.name == entry.local_name())
        })
        .map(|(entry, _)| entry)
        .collect::<Vec<_>>();
    local.extend(remote);
    Ok(local)
}

/// Pindah ke `branch`. Branch remote dibuatkan branch lokal yang mengikutinya.
/// Git menolak bila ada perubahan lokal yang akan tertimpa.
pub fn switch(repo: &Path, branch: &BranchEntry) -> Result<(), GitError> {
    ongoing::refuse(repo)?;
    refuse_to_strand(repo, None)?;
    let mode = if branch.is_remote {
        "--track"
    } else {
        "--no-guess"
    };
    git::write(repo, ["switch", "--quiet", mode, &branch.name], Vec::new())
}

/// Buat branch dari commit saat ini dan pindah ke sana. Perubahan yang belum
/// di-commit ikut terbawa.
pub fn create_branch(repo: &Path, name: &str) -> Result<(), GitError> {
    ongoing::refuse(repo)?;
    let arguments = [
        "-c",
        "advice.refSyntax=false",
        "switch",
        "--quiet",
        "--create",
        name,
    ];
    git::write(repo, arguments, Vec::new())
}

/// Tolak meninggalkan commit yang tidak dimiliki branch mana pun: setelah
/// HEAD pindah, commit itu hanya bisa ditemukan lewat reflog. `target` adalah
/// commit tujuannya, bila bukan sebuah branch.
pub(crate) fn refuse_to_strand(repo: &Path, target: Option<&str>) -> Result<(), GitError> {
    let detached = git::read(repo, ["symbolic-ref", "--quiet", "HEAD"]).is_err();
    if !detached {
        return Ok(());
    }
    let range = ["HEAD", "--not", "--branches", "--tags", "--remotes"];
    match git::count(repo, range.into_iter().chain(target))? {
        0 => Ok(()),
        count => Err(GitError::Failed(format!(
            "{} here {} on no branch and would be lost. Create a branch first to keep {}.",
            commits(count),
            if count == 1 { "is" } else { "are" },
            if count == 1 { "it" } else { "them" },
        ))),
    }
}

pub(crate) fn commits(count: u32) -> String {
    match count {
        1 => "1 commit".into(),
        _ => format!("{count} commits"),
    }
}
