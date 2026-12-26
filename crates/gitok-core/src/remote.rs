//! Bertukar commit dengan remote: fetch, pull, dan push.

use std::{fs, path::Path};

use crate::{
    git::{self, GitError},
    status::{Branch, Head},
    submodule,
};

/// Akhir dari pull yang tidak gagal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pulled {
    Done,
    /// Merge berhenti di tengah. Setelah bentroknya dibereskan, commit
    /// menyelesaikannya; `message` adalah pesan yang disiapkan git.
    Conflicts {
        message: String,
    },
}

/// Ambil commit baru dari remote tanpa mengubah branch atau file.
pub fn fetch(repo: &Path) -> Result<(), GitError> {
    git::write(repo, ["fetch", "--quiet"], Vec::new())
}

/// Ambil commit baru dan gabungkan ke branch saat ini.
pub fn pull(repo: &Path) -> Result<Pulled, GitError> {
    let branch = Branch::read(repo)?;
    // Bentrok yang sudah ada sebelumnya bukan akibat pull ini.
    let conflicted = git::has_conflicts(repo);
    let mut arguments = vec!["pull", "--quiet", "--no-edit"];
    // Tanpa pilihan dari pengguna, git menolak bila kedua sisi punya commit
    // baru. Merge dipilih karena tidak mengubah commit yang sudah ada.
    let chosen = ["pull.rebase", "pull.ff"].map(str::to_owned);
    let own = format!("branch.{}.rebase", branch.label());
    if !chosen.iter().chain([&own]).any(|key| is_set(repo, key)) {
        arguments.push("--no-rebase");
    }
    let Err(error) = git::write(repo, arguments, Vec::new()) else {
        return Ok(Pulled::Done);
    };
    if conflicted || !git::has_conflicts(repo) {
        return Err(error);
    }
    let directory = git::directory(repo);
    if ["rebase-merge", "rebase-apply"]
        .iter()
        .any(|name| directory.join(name).exists())
    {
        // Rebase tidak selesai dengan commit biasa, jadi jangan tinggalkan
        // repo di tengah-tengahnya.
        git::write(repo, ["rebase", "--abort"], Vec::new())?;
        return Err(GitError::Failed(
            "Your commits change the same lines as the remote's, so the rebase was undone and \
             nothing changed here. Run git pull in a terminal to resolve it."
                .into(),
        ));
    }
    Ok(Pulled::Conflicts {
        message: merge_message(&directory),
    })
}

/// Kirim commit di branch saat ini. Branch yang belum ada di remote dibuat di
/// sana dan dijadikan upstream.
pub fn push(repo: &Path) -> Result<(), GitError> {
    let branch = Branch::read(repo)?;
    let Head::Branch(name) = &branch.head else {
        return Err(GitError::Failed(
            "HEAD is detached, so there is no branch to push. Switch to a branch first.".into(),
        ));
    };
    if branch.upstream.is_some() && branch.ahead == 0 {
        return Ok(());
    }
    let mut arguments = vec!["push".to_owned(), "--quiet".into()];
    // Induk yang menunjuk commit yang hanya ada di komputer ini tidak bisa
    // dibuka orang lain, dan git tidak memeriksanya secara bawaan.
    if !["push.recurseSubmodules", "submodule.recurse"]
        .iter()
        .any(|key| is_set(repo, key))
    {
        arguments.push("--recurse-submodules=check".into());
    }
    if branch.upstream.is_none() {
        arguments.extend([
            "--set-upstream".into(),
            "--".into(),
            publish_remote(repo, name)?,
            format!("refs/heads/{name}"),
        ]);
    }
    git::write(repo, arguments, Vec::new()).map_err(|error| explain(repo, error))
}

/// Ganti dua penolakan yang paling sering dengan langkah berikutnya.
fn explain(repo: &Path, error: GitError) -> GitError {
    let submodules = unpushed_submodules(repo);
    if !submodules.is_empty() {
        return GitError::Failed(format!(
            "This repository points to submodule commits that are only on this computer. Push \
             these first: {}",
            submodules.join(", ")
        ));
    }
    // Tanda ini sama dalam semua bahasa, sedangkan alasannya diterjemahkan.
    let refused = |message: &str| {
        message
            .lines()
            .any(|line| line.trim_start().starts_with("! ["))
    };
    // Remote sudah menjawab, jadi mengambil isinya aman dan sekaligus
    // memperbarui hitungan yang dilihat pengguna.
    if matches!(&error, GitError::Failed(message) if refused(message))
        && fetch(repo).is_ok()
        && let Ok(branch) = Branch::read(repo)
        && branch.behind > 0
    {
        let commits = match branch.behind {
            1 => "1 commit that is".to_owned(),
            count => format!("{count} commits that are"),
        };
        return GitError::Failed(format!(
            "The remote has {commits} not here yet. Pull first, then push again."
        ));
    }
    error
}

fn setting(repo: &Path, key: &str) -> Option<String> {
    let output = git::read(repo, ["config", "--get", key]).ok()?;
    Some(String::from_utf8_lossy(&output).trim_end().to_owned())
}

fn is_set(repo: &Path, key: &str) -> bool {
    setting(repo, key).is_some()
}

/// Pesan merge dari git tanpa baris komentarnya.
fn merge_message(directory: &Path) -> String {
    let text = fs::read_to_string(directory.join("MERGE_MSG")).unwrap_or_default();
    let lines = text.lines().filter(|line| !line.starts_with('#'));
    lines.collect::<Vec<_>>().join("\n").trim().to_owned()
}

/// Remote untuk branch baru, dengan urutan pilihan yang sama seperti git.
fn publish_remote(repo: &Path, branch: &str) -> Result<String, GitError> {
    let chosen = [
        format!("branch.{branch}.pushRemote"),
        "remote.pushDefault".into(),
        format!("branch.{branch}.remote"),
    ];
    if let Some(remote) = chosen.iter().find_map(|key| setting(repo, key)) {
        return Ok(remote);
    }
    let output = git::read(repo, ["remote"])?;
    let output = String::from_utf8_lossy(&output);
    let remotes = output.lines().collect::<Vec<_>>();
    match remotes[..] {
        [] => Err(GitError::Failed(
            "This repository has no remote to push to.".into(),
        )),
        [only] => Ok(only.to_owned()),
        _ if remotes.contains(&"origin") => Ok("origin".into()),
        _ => Err(GitError::Failed(format!(
            "This branch could go to several remotes ({}). Choose one with git config \
             remote.pushDefault.",
            remotes.join(", ")
        ))),
    }
}

/// Submodule yang commit tercatatnya belum ada di remote mana pun.
fn unpushed_submodules(repo: &Path) -> Vec<String> {
    let entries = submodule::list(repo).unwrap_or_default();
    let unpushed = entries.iter().filter(|entry| {
        let path = repo.join(&entry.path);
        path.join(".git").exists()
            && git::read(
                &path,
                [
                    "rev-list",
                    "--max-count=1",
                    &entry.recorded,
                    "--not",
                    "--remotes",
                ],
            )
            .is_ok_and(|output| !output.is_empty())
    });
    unpushed
        .map(|entry| entry.path.display().to_string())
        .collect()
}
