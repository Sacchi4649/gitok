//! Operasi git yang berhenti di tengah jalan dan menunggu dilanjutkan, dimulai
//! dari Gitok, terminal, maupun editor.

use std::{fs, path::Path};

use crate::git::{self, GitError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ongoing {
    Merge,
    Rebase,
    /// `git am`, yang menerapkan patch dari email.
    Patches,
    /// `is_paused` bila commit yang sedang dikerjakan sudah selesai, tetapi
    /// masih ada commit lain yang menunggu.
    CherryPick {
        is_paused: bool,
    },
    Revert {
        is_paused: bool,
    },
}

impl Ongoing {
    pub(crate) fn read(repo: &Path) -> Option<Self> {
        let directory = git::directory(repo);
        let has = |name: &str| directory.join(name).exists();
        // Format reftable menyimpan penunjuk ini di dalam databasenya.
        let points = |name: &str| {
            has(name)
                || has("reftable")
                    && git::read(repo, ["rev-parse", "--verify", "--quiet", name]).is_ok()
        };
        // Rebase lebih dulu, karena ia juga memakai penunjuk milik yang lain.
        if has("rebase-apply/applying") {
            Some(Self::Patches)
        } else if has("rebase-merge") || has("rebase-apply") {
            Some(Self::Rebase)
        } else if has("MERGE_HEAD") {
            Some(Self::Merge)
        } else if points("CHERRY_PICK_HEAD") {
            Some(Self::CherryPick { is_paused: false })
        } else if points("REVERT_HEAD") {
            Some(Self::Revert { is_paused: false })
        } else {
            // Bentroknya sudah di-commit, tetapi sisa commit-nya belum.
            let steps = fs::read_to_string(directory.join("sequencer/todo")).ok()?;
            let is_revert = steps.trim_start().starts_with("revert ");
            Some(if is_revert {
                Self::Revert { is_paused: true }
            } else {
                Self::CherryPick { is_paused: true }
            })
        }
    }

    /// Nama perintah git-nya.
    fn command(self) -> &'static str {
        match self {
            Self::Merge => "merge",
            Self::Rebase => "rebase",
            Self::Patches => "am",
            Self::CherryPick { .. } => "cherry-pick",
            Self::Revert { .. } => "revert",
        }
    }

    /// Commit biasa menyelesaikannya. Selain itu, git harus dilanjutkan dengan
    /// perintahnya sendiri, dan commit biasa akan tersisip di tengahnya.
    pub fn ends_with_commit(self) -> bool {
        match self {
            Self::Merge => true,
            Self::CherryPick { is_paused } | Self::Revert { is_paused } => !is_paused,
            Self::Rebase | Self::Patches => false,
        }
    }

    /// Commit biasa boleh dibuat selagi ini berlangsung.
    pub fn allows_commit(self) -> bool {
        !matches!(self, Self::Rebase | Self::Patches)
    }

    /// Yang masih perlu dilakukan. `has_conflicts` bila ada file yang bentrok.
    pub fn next_step(self, has_conflicts: bool) -> String {
        let command = self.command();
        let subject = match self {
            Self::Patches => "Applying patches".into(),
            _ => format!("A {command}"),
        };
        let conflicts = if has_conflicts {
            " Resolve the conflicts and mark them as resolved."
        } else {
            ""
        };
        let finish = if self.ends_with_commit() {
            "commit".into()
        } else {
            format!("run git {command} --continue in a terminal")
        };
        // Perintahnya di awal baris, supaya tidak terpotong di "--".
        format!(
            "{subject} is not finished yet.{conflicts}\nTo finish it, {finish}.\nTo undo it, run \
             git {command} --abort in a terminal."
        )
    }
}

/// Tolak tindakan yang akan membatalkan atau mengacaukan operasi yang belum
/// selesai. Diperiksa tepat sebelum bertindak, karena operasi itu bisa dimulai
/// dari terminal setelah tampilan terakhir dibaca.
pub(crate) fn refuse(repo: &Path) -> Result<(), GitError> {
    match Ongoing::read(repo) {
        Some(ongoing) => Err(GitError::Failed(
            ongoing.next_step(git::has_conflicts(repo)),
        )),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_step_names_the_right_command() {
        assert_eq!(
            Ongoing::Merge.next_step(true),
            "A merge is not finished yet. Resolve the conflicts and mark them as resolved.\nTo \
             finish it, commit.\nTo undo it, run git merge --abort in a terminal."
        );
        assert_eq!(
            Ongoing::CherryPick { is_paused: true }.next_step(false),
            "A cherry-pick is not finished yet.\nTo finish it, run git cherry-pick --continue in \
             a terminal.\nTo undo it, run git cherry-pick --abort in a terminal."
        );
        let patches = Ongoing::Patches.next_step(false);
        assert!(patches.contains("run git am --continue"), "{patches}");
    }
}
