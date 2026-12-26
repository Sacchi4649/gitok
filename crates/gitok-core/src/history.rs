//! Riwayat commit dari HEAD.

use std::path::Path;

use crate::{
    git::{self, GitError},
    paths::path_from_bytes,
    status::{Change, ChangeKind, Snapshot},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefKind {
    /// Branch yang sedang dipakai, atau HEAD itu sendiri bila terlepas.
    Head,
    Branch,
    Remote,
    Tag,
}

/// Nama yang menunjuk ke sebuah commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ref {
    pub kind: RefKind,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub oid: String,
    /// Kosong untuk commit pertama, lebih dari satu untuk merge.
    pub parents: Vec<String>,
    pub author: String,
    /// Tanggal dan jam masuknya ke branch, menurut zona waktu komputer ini.
    pub day: String,
    pub time: String,
    pub refs: Vec<Ref>,
    pub subject: String,
}

impl Commit {
    pub fn short_oid(&self) -> &str {
        self.oid.get(..7).unwrap_or(&self.oid)
    }

    pub fn is_merge(&self) -> bool {
        self.parents.len() > 1
    }

    /// Commit berisi file yang belum dilacak, bila ini sebuah stash.
    pub(crate) fn untracked(&self) -> Option<&str> {
        self.parents.get(2).map(String::as_str)
    }

    /// Argumen `git diff-tree` untuk isi commit ini. Merge dibandingkan
    /// dengan branch yang menerimanya.
    pub(crate) fn range(&self) -> Vec<&str> {
        match self.parents.first() {
            Some(parent) => vec![parent, &self.oid],
            None => vec!["--root", "--no-commit-id", &self.oid],
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Log {
    /// Yang terbaru lebih dulu.
    pub commits: Vec<Commit>,
    /// Masih ada yang lebih lama.
    pub has_more: bool,
}

/// Yang tidak ikut dibaca di daftar riwayat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitDetails {
    /// Pesan commit tanpa baris judulnya.
    pub body: String,
    pub changes: Vec<Change>,
}

const FIELDS: usize = 7;

/// Paling banyak `limit` commit terakhir dari HEAD. HEAD harus punya commit.
pub fn log(repo: &Path, limit: usize) -> Result<Log, GitError> {
    // Satu lebih banyak, untuk mengetahui apakah masih ada sisanya.
    let count = format!("--max-count={}", limit.saturating_add(1));
    let mut commits = commits(repo, &[&count, "HEAD"])?;
    let has_more = commits.len() > limit;
    commits.truncate(limit);
    Ok(Log { commits, has_more })
}

/// Commit yang dipilih `selection`, yaitu argumen untuk `git log`.
pub(crate) fn commits(repo: &Path, selection: &[&str]) -> Result<Vec<Commit>, GitError> {
    let options = [
        "-c",
        "i18n.logOutputEncoding=UTF-8",
        "log",
        "-z",
        "--no-color",
        "--no-show-signature",
        "--decorate=full",
        "--date=format-local:%d %b %Y|%H:%M",
        "--format=%H%x00%P%x00%an%x00%cd%x00%D%x00%s%x00",
    ];
    parse_log(&git::read(
        repo,
        options.iter().chain(selection).chain(&["--"]),
    )?)
}

fn parse_log(output: &[u8]) -> Result<Vec<Commit>, GitError> {
    let text = String::from_utf8_lossy(output);
    let fields = text.split('\0').collect::<Vec<_>>();
    // Setiap commit ditutup dua NUL: dari format, lalu dari `-z`.
    fields
        .chunks(FIELDS)
        .filter(|record| record.len() > 1)
        .map(|record| {
            let [oid, parents, author, date, refs, subject, _] = record else {
                return Err(GitError::Unexpected(record.join(" ")));
            };
            let (day, time) = date.split_once('|').unwrap_or((date, ""));
            Ok(Commit {
                oid: (*oid).to_owned(),
                parents: parents.split_whitespace().map(str::to_owned).collect(),
                author: (*author).to_owned(),
                day: day.to_owned(),
                time: time.to_owned(),
                refs: refs.split(", ").filter_map(parse_ref).collect(),
                subject: (*subject).to_owned(),
            })
        })
        .collect()
}

/// Satu bagian dari `%D` dengan `--decorate=full`.
fn parse_ref(text: &str) -> Option<Ref> {
    let (kind, name) = if text == "HEAD" {
        (RefKind::Head, text)
    } else if let Some(name) = text.strip_prefix("HEAD -> refs/heads/") {
        (RefKind::Head, name)
    } else if let Some(name) = text.strip_prefix("tag: refs/tags/") {
        (RefKind::Tag, name)
    } else if let Some(name) = text.strip_prefix("refs/heads/") {
        (RefKind::Branch, name)
    } else {
        // Yang lain, misalnya stash, bukan bagian dari riwayat.
        let name = text.strip_prefix("refs/remotes/")?;
        // Hanya penunjuk ke branch utama remote, yang juga ada di daftar.
        if name.ends_with("/HEAD") {
            return None;
        }
        (RefKind::Remote, name)
    };
    Some(Ref {
        kind,
        name: name.to_owned(),
    })
}

pub fn details(repo: &Path, commit: &Commit) -> Result<CommitDetails, GitError> {
    let body = git::read(
        repo,
        [
            "-c",
            "i18n.logOutputEncoding=UTF-8",
            "log",
            "--max-count=1",
            "--no-color",
            "--no-show-signature",
            "--format=%b",
            &commit.oid,
            "--",
        ],
    )?;
    Ok(CommitDetails {
        body: String::from_utf8_lossy(&body).trim().to_owned(),
        changes: changes(repo, &commit.range())?,
    })
}

/// File yang berubah di `range`, yaitu argumen untuk `git diff-tree`.
pub(crate) fn changes(repo: &Path, range: &[&str]) -> Result<Vec<Change>, GitError> {
    let options = ["diff-tree", "-r", "-z", "--raw", "--find-renames"];
    parse_changes(&git::read(
        repo,
        options.iter().chain(range).chain(&["--"]),
    )?)
}

/// `:<mode lama> <mode baru> <oid> <oid> <status>\0<path>\0`, dengan path asal
/// lebih dulu untuk rename dan copy.
fn parse_changes(output: &[u8]) -> Result<Vec<Change>, GitError> {
    let mut changes = Vec::new();
    let mut fields = output.split(|byte| *byte == 0);
    while let Some(header) = fields.next().filter(|header| !header.is_empty()) {
        let unexpected = || GitError::Unexpected(String::from_utf8_lossy(header).into_owned());
        let parts = header.split(|byte| *byte == b' ').collect::<Vec<_>>();
        let [old, new, _, _, status] = parts[..] else {
            return Err(unexpected());
        };
        let code = *status.first().ok_or_else(unexpected)?;
        let kind = ChangeKind::from_code(code)?.ok_or_else(unexpected)?;
        let mut path = || fields.next().map(path_from_bytes).ok_or_else(unexpected);
        let original = matches!(kind, ChangeKind::Renamed | ChangeKind::Copied)
            .then(&mut path)
            .transpose()?;
        changes.push(Change {
            path: path()?,
            kind,
            original,
            is_submodule: old == b":160000" || new == b"160000",
            snapshot: Snapshot::default(),
        });
    }
    Ok(changes)
}
