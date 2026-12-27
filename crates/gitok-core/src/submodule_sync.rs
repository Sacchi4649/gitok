//! Rencana Smart Submodule Sync: susun commit pointer dan push dari submodule
//! terdalam sampai repo induk, lalu jalankan langkahnya satu per satu sambil
//! memeriksa ulang keadaan repo sebelum bertindak.

use std::{
    cmp::Reverse,
    collections::HashMap,
    ffi::OsStr,
    path::{Path, PathBuf},
};

use crate::{
    cancel::Cancel,
    git::{self, GitError},
    ongoing,
    remote::{self, PushTarget},
    status::{Branch, Head},
    submodule,
    workspace::{RepoKind, RepoNode, Workspace},
};

/// Pointer submodule yang dicatat ulang di repo induknya.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PointerUpdate {
    /// Path submodule relatif terhadap induknya.
    pub path: PathBuf,
    /// Commit submodule yang dicatat.
    pub oid: String,
}

/// Satu langkah rencana, dikerjakan berurutan dari yang pertama.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SyncStep {
    /// Catat pointer submodule yang sudah maju ke dalam commit induk.
    CommitPointers {
        repo: PathBuf,
        pointers: Vec<PointerUpdate>,
        /// Branch induk yang menerima commit. Dicek ulang sebelum commit.
        branch: String,
        message: String,
    },
    /// Kirim commit yang belum ada di remote. `after_commit` berarti sebuah
    /// commit pointer baru saja ditambahkan di langkah sebelumnya, sehingga
    /// ujung branch-nya tidak lagi sama dengan `target.commit`.
    Push {
        repo: PathBuf,
        target: PushTarget,
        after_commit: bool,
    },
}

impl SyncStep {
    /// Repo yang dikerjakan langkah ini.
    pub fn repo(&self) -> &Path {
        match self {
            Self::CommitPointers { repo, .. } | Self::Push { repo, .. } => repo,
        }
    }
}

/// Rencana yang siap ditinjau pengguna.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncPlan {
    pub steps: Vec<SyncStep>,
}

impl SyncPlan {
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }
}

/// Susun rencana dari `workspace`, atau jelaskan apa yang menghalanginya.
pub fn plan(workspace: &Workspace) -> Result<SyncPlan, GitError> {
    let mut repos = workspace.repos.iter().collect::<Vec<_>>();
    // Submodule selalu lebih dalam dari induknya, jadi yang terdalam maju
    // lebih dulu; yang sejajar tetap seurutan dengan daftarnya.
    repos.sort_by_key(|repo| Reverse(repo.depth));
    let mut steps = Vec::new();
    for repo in repos {
        let Some(status) = repo.status() else {
            continue;
        };
        let pointers = pointer_updates(repo, workspace)?;
        let has_pointers = !pointers.is_empty();
        // HEAD terlepas tidak punya branch, jadi commit barunya tidak bisa
        // dikirim, padahal induk akan menunjuk ke sana.
        let unrecorded = repo.drift.is_some_and(|drift| drift.ahead > 0);
        if unrecorded && status.branch.is_detached() {
            return Err(GitError::Failed(format!(
                "{} has a detached HEAD, so its new commits cannot be pushed. Check out a branch \
                 in it first.",
                repo.name()
            )));
        }
        if has_pointers {
            refuse_messy(repo, status)?;
            let branch = match &status.branch.head {
                Head::Branch(branch) => branch.clone(),
                Head::Detached => {
                    return Err(GitError::Failed(format!(
                        "{} has a detached HEAD. Check out a branch first.",
                        repo.name()
                    )));
                }
            };
            steps.push(SyncStep::CommitPointers {
                repo: repo.path.clone(),
                message: pointer_message(&pointers),
                branch,
                pointers,
            });
        }
        // Sebuah commit pointer juga menambah satu commit yang belum terkirim.
        let needs_push = status.branch.ahead > 0 || has_pointers;
        if needs_push {
            refuse_messy(repo, status)?;
            if status.branch.is_detached() {
                return Err(GitError::Failed(format!(
                    "{} has a detached HEAD, so there is no branch to push. Check out a branch first.",
                    repo.name()
                )));
            }
            if !status.branch.has_remote {
                return Err(GitError::Failed(format!(
                    "{} has no remote to push to.",
                    repo.name()
                )));
            }
            let target = status.branch.push_target().ok_or_else(|| {
                GitError::Failed(format!("{} has no commit to push.", repo.name()))
            })?;
            steps.push(SyncStep::Push {
                repo: repo.path.clone(),
                after_commit: has_pointers,
                target,
            });
        }
    }
    Ok(SyncPlan { steps })
}

/// Jalankan satu langkah, sesudah memeriksa ulang keadaannya. Kembaliannya
/// keterangan singkat untuk laporan.
pub fn run(step: &SyncStep, cancel: &Cancel) -> Result<String, GitError> {
    match step {
        SyncStep::CommitPointers {
            repo,
            pointers,
            branch,
            message,
        } => commit_pointers(repo, pointers, branch, message),
        SyncStep::Push {
            repo,
            target,
            after_commit,
        } => push(repo, target, *after_commit, cancel),
    }
}

/// Apakah repo induk punya pointer yang belum dicatat dan tidak bercabang.
fn pointer_updates(repo: &RepoNode, workspace: &Workspace) -> Result<Vec<PointerUpdate>, GitError> {
    let children = workspace.repos.iter().filter(
        |child| matches!(&child.kind, RepoKind::Submodule { parent, .. } if parent == &repo.path),
    );
    let recorded = submodule::list(&repo.path)?
        .into_iter()
        .map(|entry| (entry.path, entry.recorded))
        .collect::<HashMap<_, _>>();
    let mut pointers = Vec::new();
    for child in children {
        let RepoKind::Submodule { path, .. } = &child.kind else {
            continue;
        };
        let Some(oid) = child.status().and_then(|status| status.branch.oid.clone()) else {
            continue;
        };
        let Some(recorded) = recorded.get(path) else {
            continue;
        };
        if &oid == recorded {
            continue;
        }
        match child.drift {
            Some(drift) if drift.ahead > 0 && drift.behind == 0 => {
                pointers.push(PointerUpdate {
                    path: path.clone(),
                    oid,
                });
            }
            Some(drift) if drift.behind > 0 && drift.ahead == 0 => {
                return Err(GitError::Failed(format!(
                    "{} is behind the commit its parent records. Update the submodule first.",
                    child.name()
                )));
            }
            Some(_) => {
                return Err(GitError::Failed(format!(
                    "{} and the commit its parent records have diverged. Update the submodule first.",
                    child.name()
                )));
            }
            None => {
                return Err(GitError::Failed(format!(
                    "{} records a commit that is not here yet. Update the submodule first.",
                    child.name()
                )));
            }
        }
    }
    Ok(pointers)
}

/// Benar bila repo sudah bersih dari konflik dan operasi yang belum selesai.
fn refuse_messy(repo: &RepoNode, status: &crate::RepoStatus) -> Result<(), GitError> {
    if !status.conflicts.is_empty() {
        return Err(GitError::Failed(format!(
            "Resolve the conflicts in {} first.",
            repo.name()
        )));
    }
    ongoing::refuse(&repo.path).map_err(|_| {
        GitError::Failed(format!(
            "Finish the ongoing operation in {} first.",
            repo.name()
        ))
    })
}

fn pointer_message(pointers: &[PointerUpdate]) -> String {
    let names = pointers
        .iter()
        .map(|pointer| pointer.path.display().to_string())
        .collect::<Vec<_>>();
    match names.as_slice() {
        [only] => format!("Update submodule {only}"),
        _ => format!("Update submodules: {}", names.join(", ")),
    }
}

fn commit_pointers(
    repo: &Path,
    pointers: &[PointerUpdate],
    branch: &str,
    message: &str,
) -> Result<String, GitError> {
    let now = Branch::read(repo)?;
    match &now.head {
        Head::Branch(name) if name == branch => {}
        Head::Branch(name) => {
            return Err(GitError::Failed(format!(
                "This repository is on {name} now, not {branch}, so nothing was committed."
            )));
        }
        Head::Detached => {
            return Err(GitError::Failed(
                "HEAD is detached, so nothing was committed.".into(),
            ));
        }
    }
    if git::has_conflicts(repo) {
        return Err(GitError::Failed("Resolve the conflicts first.".into()));
    }
    ongoing::refuse(repo)?;
    let recorded = submodule::list(repo)?
        .into_iter()
        .map(|entry| (entry.path, entry.recorded))
        .collect::<HashMap<_, _>>();
    for pointer in pointers {
        let Some(recorded) = recorded.get(&pointer.path) else {
            return Err(GitError::Failed(format!(
                "{} is no longer a submodule.",
                pointer.path.display()
            )));
        };
        if recorded == &pointer.oid {
            return Err(GitError::Failed(format!(
                "The pointer of {} is already recorded. Review the plan again.",
                pointer.path.display()
            )));
        }
        let head = Branch::read(&repo.join(&pointer.path))?;
        if head.oid.as_deref() != Some(&pointer.oid) {
            return Err(GitError::Failed(format!(
                "{} has changed since the plan was made. Review the plan again.",
                pointer.path.display()
            )));
        }
    }
    let mut arguments: Vec<&OsStr> = vec![
        OsStr::new("--literal-pathspecs"),
        OsStr::new("commit"),
        OsStr::new("--quiet"),
        OsStr::new("-m"),
        OsStr::new(message),
        OsStr::new("--"),
    ];
    for pointer in pointers {
        arguments.push(pointer.path.as_os_str());
    }
    git::write(repo, arguments, Vec::new())?;
    let hash = git::read(repo, ["rev-parse", "--short", "HEAD"])?;
    Ok(String::from_utf8_lossy(&hash).trim().to_owned())
}

fn push(
    repo: &Path,
    planned: &PushTarget,
    after_commit: bool,
    cancel: &Cancel,
) -> Result<String, GitError> {
    let now = Branch::read(repo)?;
    let Head::Branch(name) = &now.head else {
        return Err(GitError::Failed(
            "HEAD is detached, so there is no branch to push.".into(),
        ));
    };
    if name != &planned.branch {
        return Err(GitError::Failed(format!(
            "This repository is on {name} now, not {}, so nothing was pushed.",
            planned.branch
        )));
    }
    let target = if after_commit {
        if now.oid.as_ref() == Some(&planned.commit) {
            return Err(GitError::Failed(format!(
                "{} did not record the planned pointer commit. Review the plan again.",
                planned.branch
            )));
        }
        PushTarget {
            branch: planned.branch.clone(),
            commit: now
                .oid
                .ok_or_else(|| GitError::Failed("This branch has no commit to push.".into()))?,
        }
    } else if now.oid.as_ref() != Some(&planned.commit) {
        return Err(GitError::Failed(format!(
            "{name} has changed since the plan was made. Review the plan again."
        )));
    } else {
        planned.clone()
    };
    remote::push(repo, &target, cancel)?;
    Ok(target.branch)
}
