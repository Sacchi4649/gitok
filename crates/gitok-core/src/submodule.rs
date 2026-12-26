use std::{
    collections::HashMap,
    ffi::OsStr,
    path::{Path, PathBuf},
};

use crate::{
    branches::refuse_to_strand,
    cancel::Cancel,
    git::{self, GitError},
    ongoing,
    paths::path_from_bytes,
    remote,
    status::Branch,
};

/// Submodule sebagaimana dicatat oleh repo induknya.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) path: PathBuf,
    /// Commit yang dicatat di index induk.
    pub(crate) recorded: String,
    pub(crate) url: Option<String>,
}

/// Submodule langsung milik `repo`, urut berdasarkan path.
///
/// Sengaja tidak memakai `git submodule status`: perintah itu berhenti total
/// bila satu saja submodule tidak terdaftar di `.gitmodules`.
pub(crate) fn list(repo: &Path) -> Result<Vec<Entry>, GitError> {
    if !repo.join(".gitmodules").is_file() {
        return Ok(Vec::new());
    }
    let mut entries = parse_gitlinks(&git::read(repo, ["ls-files", "--stage", "-z"])?)?;
    if entries.is_empty() {
        return Ok(entries);
    }
    // Exit code 1 berarti tidak ada yang cocok, misalnya .gitmodules kosong.
    let config = git::read(
        repo,
        [
            "config",
            "-z",
            "--file",
            ".gitmodules",
            "--get-regexp",
            r"^submodule\..*\.(path|url)$",
        ],
    )
    .unwrap_or_default();
    let mut urls = parse_urls(&config);
    for entry in &mut entries {
        entry.url = urls.remove(&entry.path);
    }
    Ok(entries)
}

/// Pindahkan submodule di `path` ke commit yang dicatat `parent`. Commit
/// lokalnya tetap ada di branch-nya. Bisa mengakses jaringan.
pub fn update(parent: &Path, path: &Path) -> Result<(), GitError> {
    let repo = parent.join(path);
    let recorded = list(parent)?
        .into_iter()
        .find(|entry| entry.path == path)
        .map(|entry| entry.recorded)
        .ok_or_else(|| GitError::Failed(format!("{} is no longer a submodule.", path.display())))?;
    let unmerged: [&OsStr; 5] = [
        "--literal-pathspecs".as_ref(),
        "ls-files".as_ref(),
        "--unmerged".as_ref(),
        "--".as_ref(),
        path.as_os_str(),
    ];
    if !git::read(parent, unmerged)?.is_empty() {
        return Err(GitError::Failed(format!(
            "{} is in conflict. Resolve it first.",
            path.display()
        )));
    }
    // Tanpa `.git`, git akan naik ke atas dan bekerja pada repo induk.
    if repo.join(".git").exists() {
        // Git akan melupakan bahwa ini sedang berlangsung, tanpa peringatan.
        ongoing::refuse(&repo)?;
        if forward(&repo, &recorded)? {
            return Ok(());
        }
    }
    let arguments: [&OsStr; 7] = [
        "submodule".as_ref(),
        "--quiet".as_ref(),
        "update".as_ref(),
        "--init".as_ref(),
        "--checkout".as_ref(),
        "--".as_ref(),
        path.as_os_str(),
    ];
    git::write(parent, arguments, Vec::new())
}

/// Benar bila `repo` sudah berada di `recorded`, atau branch-nya bisa
/// dimajukan ke sana sehingga HEAD tidak perlu terlepas.
fn forward(repo: &Path, recorded: &str) -> Result<bool, GitError> {
    let branch = Branch::read(repo)?;
    if branch.oid.as_deref() == Some(recorded) {
        return Ok(true);
    }
    let commit = format!("{recorded}^{{commit}}");
    if git::read(repo, ["cat-file", "-e", &commit]).is_err() {
        // Bila gagal, `git submodule update` mencoba lagi dengan cara lain dan
        // melaporkan alasannya.
        let _ = remote::fetch(repo, &Cancel::default());
    }
    if branch.is_detached() {
        refuse_to_strand(repo, Some(recorded))?;
        return Ok(false);
    }
    if git::read(repo, ["merge-base", "--is-ancestor", "HEAD", recorded]).is_err() {
        return Ok(false);
    }
    git::write(
        repo,
        ["merge", "--quiet", "--ff-only", recorded],
        Vec::new(),
    )?;
    Ok(true)
}

/// Ambil gitlink (mode 160000) dari `<mode> <oid> <stage>\t<path>`.
fn parse_gitlinks(output: &[u8]) -> Result<Vec<Entry>, GitError> {
    let mut entries: Vec<Entry> = Vec::new();
    for record in output.split(|byte| *byte == 0) {
        if !record.starts_with(b"160000 ") {
            continue;
        }
        let unexpected = || GitError::Unexpected(String::from_utf8_lossy(record).into_owned());
        let tab = record
            .iter()
            .position(|byte| *byte == b'\t')
            .ok_or_else(unexpected)?;
        let oid = record[..tab]
            .split(|byte| *byte == b' ')
            .nth(1)
            .ok_or_else(unexpected)?;
        let path = path_from_bytes(&record[tab + 1..]);
        // Gitlink yang konflik muncul sekali untuk setiap stage.
        if entries.last().is_some_and(|entry| entry.path == path) {
            continue;
        }
        entries.push(Entry {
            path,
            recorded: String::from_utf8_lossy(oid).into_owned(),
            url: None,
        });
    }
    Ok(entries)
}

/// Petakan path submodule ke URL-nya dari record `<key>\n<value>`.
fn parse_urls(output: &[u8]) -> HashMap<PathBuf, String> {
    let mut paths = HashMap::new();
    let mut urls = HashMap::new();
    for record in output.split(|byte| *byte == 0) {
        let Some(newline) = record.iter().position(|byte| *byte == b'\n') else {
            continue;
        };
        let (key, value) = (&record[..newline], &record[newline + 1..]);
        if let Some(name) = key.strip_suffix(b".path") {
            paths.insert(name, path_from_bytes(value));
        } else if let Some(name) = key.strip_suffix(b".url") {
            urls.insert(name, String::from_utf8_lossy(value).into_owned());
        }
    }
    paths
        .into_iter()
        .filter_map(|(name, path)| Some((path, urls.remove(name)?)))
        .collect()
}
