//! Tindakan yang mengubah repo atau berhubungan dengan remote-nya.

use std::{
    cmp::Reverse,
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::Arc,
};

use gitok_core::{BranchEntry, Change, GitError, Hunk, Pulled, RepoStatus, Restored, Stash};
use gpui_kit::{
    AppContext as _, Context, Entity, SharedString, Subscription, Window,
    component::input::{InputEvent, InputState, TextareaState},
};

use crate::{app::Gitok, trash::SystemTrash};

pub(crate) enum Action {
    Stage(Vec<Change>),
    Unstage(Vec<Change>),
    /// Kembalikan ke versi yang di-stage atau di-commit.
    Discard(Vec<Change>),
    StageHunk(Change, Hunk),
    UnstageHunk(Change, Hunk),
    DiscardHunk(Change, Hunk),
    Commit(String),
    Fetch,
    /// Sync adalah pull yang dilanjutkan dengan push.
    Pull {
        then_push: bool,
    },
    Push,
    Switch(BranchEntry),
    CreateBranch(String),
    /// Dikerjakan atas nama submodule-nya, yang berada di `path` dalam `parent`.
    UpdateSubmodule {
        parent: PathBuf,
        path: PathBuf,
    },
    AddWorktree {
        path: PathBuf,
        branch: String,
    },
    RemoveWorktree(PathBuf),
    /// Pesannya boleh kosong.
    Stash(String),
    ApplyStash(Stash),
    PopStash(Stash),
    DropStash(Stash),
}

/// Akhir dari tindakan yang tidak gagal.
enum Outcome {
    Done,
    /// Pull berhenti di tengah merge; ini pesan commit untuk menyelesaikannya.
    PullConflicts(String),
    StashConflicts,
}

impl From<Pulled> for Outcome {
    fn from(pulled: Pulled) -> Self {
        match pulled {
            Pulled::Done => Self::Done,
            Pulled::Conflicts { message } => Self::PullConflicts(message),
        }
    }
}

impl From<Restored> for Outcome {
    fn from(restored: Restored) -> Self {
        match restored {
            Restored::Done => Self::Done,
            Restored::Conflicts => Self::StashConflicts,
        }
    }
}

/// Tindakan di jalur yang sama dikerjakan satu per satu sesuai urutan klik,
/// karena git mengunci area stage selama menulis. Jalur dan repo yang berbeda
/// tidak saling menunggu, supaya push yang lambat tidak menahan stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Lane {
    /// Mengubah file atau area stage.
    Files,
    /// Hanya bertukar commit dengan remote.
    Remote,
    /// Membuat atau menghapus folder lain di luar repo ini.
    Worktrees,
}

/// Tindakan sebuah repo di satu jalur. Yang terdepan sedang dikerjakan.
pub(crate) type Queue = VecDeque<Arc<Action>>;

impl Action {
    fn lane(&self) -> Lane {
        match self {
            Self::Fetch | Self::Push => Lane::Remote,
            Self::AddWorktree { .. } | Self::RemoveWorktree(_) => Lane::Worktrees,
            Self::Stage(_)
            | Self::Unstage(_)
            | Self::Discard(_)
            | Self::StageHunk(..)
            | Self::UnstageHunk(..)
            | Self::DiscardHunk(..)
            | Self::Commit(_)
            | Self::Pull { .. }
            | Self::Switch(_)
            | Self::CreateBranch(_)
            | Self::UpdateSubmodule { .. }
            | Self::Stash(_)
            | Self::ApplyStash(_)
            | Self::PopStash(_)
            | Self::DropStash(_) => Lane::Files,
        }
    }

    /// HEAD menunjuk ke commit atau branch lain sesudahnya.
    fn moves_head(&self) -> bool {
        matches!(
            self,
            Self::Commit(_)
                | Self::Switch(_)
                | Self::CreateBranch(_)
                | Self::UpdateSubmodule { .. }
        )
    }

    fn uses_remote(&self) -> bool {
        matches!(self, Self::Fetch | Self::Pull { .. } | Self::Push)
    }

    fn run(&self, repo: &Path) -> Result<Outcome, GitError> {
        match self {
            Self::Stage(changes) => gitok_core::stage(repo, changes),
            Self::Unstage(changes) => gitok_core::unstage(repo, changes),
            Self::Discard(changes) => gitok_core::discard(repo, changes, &SystemTrash),
            Self::StageHunk(change, hunk) => gitok_core::stage_hunk(repo, change, hunk),
            Self::UnstageHunk(change, hunk) => gitok_core::unstage_hunk(repo, change, hunk),
            Self::DiscardHunk(change, hunk) => gitok_core::discard_hunk(repo, change, hunk),
            Self::Commit(message) => gitok_core::commit(repo, message),
            Self::Fetch => gitok_core::fetch(repo),
            Self::Pull { .. } => return gitok_core::pull(repo).map(Outcome::from),
            Self::Push => gitok_core::push(repo),
            Self::Switch(branch) => gitok_core::switch(repo, branch),
            Self::CreateBranch(name) => gitok_core::create_branch(repo, name),
            Self::UpdateSubmodule { parent, path } => gitok_core::update_submodule(parent, path),
            Self::AddWorktree { path, branch } => gitok_core::add_worktree(repo, path, branch),
            Self::RemoveWorktree(path) => gitok_core::remove_worktree(repo, path),
            Self::Stash(message) => gitok_core::stash(repo, message),
            Self::ApplyStash(stash) => {
                return gitok_core::apply_stash(repo, stash).map(Outcome::from);
            }
            Self::PopStash(stash) => return gitok_core::pop_stash(repo, stash).map(Outcome::from),
            Self::DropStash(stash) => gitok_core::drop_stash(repo, stash),
        }
        .map(|()| Outcome::Done)
    }

    /// Keterangan selama berjalan. Yang selesai dalam sekejap tidak punya,
    /// karena tulisannya hanya akan berkedip.
    fn progress(&self) -> Option<&'static str> {
        match self {
            Self::Stage(_)
            | Self::Unstage(_)
            | Self::StageHunk(..)
            | Self::UnstageHunk(..)
            | Self::DiscardHunk(..)
            | Self::CreateBranch(_)
            | Self::DropStash(_) => None,
            Self::Discard(_) => Some("Discarding changes..."),
            Self::Commit(_) => Some("Committing..."),
            Self::Fetch => Some("Fetching..."),
            Self::Pull { .. } => Some("Pulling..."),
            Self::Push => Some("Pushing..."),
            Self::Switch(_) => Some("Switching branch..."),
            Self::UpdateSubmodule { .. } => Some("Updating submodule..."),
            Self::AddWorktree { .. } => Some("Creating worktree..."),
            Self::RemoveWorktree(_) => Some("Removing worktree..."),
            Self::Stash(_) => Some("Stashing changes..."),
            Self::ApplyStash(_) | Self::PopStash(_) => Some("Bringing changes back..."),
        }
    }
}

/// Pesan commit yang sedang ditulis. Disimpan per repo, jadi berpindah ke
/// submodule lain tidak menghilangkan atau mencampur isinya.
pub(crate) struct Draft {
    pub(crate) input: Entity<TextareaState>,
    _subscription: Subscription,
}

/// Alasan sebuah tindakan belum bisa dilakukan.
pub(crate) const NOTHING_STAGED: &str = "Stage a change first";
pub(crate) const NO_MESSAGE: &str = "Write a commit message first";
pub(crate) const HAS_CONFLICTS: &str = "Resolve the conflicts first";
const IS_MERGING: &str = "Commit to finish the merge first";
pub(crate) const NOTHING_TO_PUSH: &str = "Every commit is already on the remote";

const PULL_CONFLICTS: &str = "Some files changed both here and on the remote. Fix them in your \
                              editor, mark them as resolved, then commit to finish the pull.";
const STASH_CONFLICTS: &str = "Some files in this stash also changed on this branch. Fix them in \
                               your editor, then mark them as resolved in Changes. The stash is \
                               still here; delete it when you no longer need it.";

impl Gitok {
    pub(crate) fn act(
        &mut self,
        repo: PathBuf,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.error = None;
        let lane = (repo, action.lane());
        let queue = self.lanes.entry(lane.clone()).or_default();
        queue.push_back(Arc::new(action));
        let working = queue.len() > 1;
        cx.notify();
        if working {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let action = this.read_with(cx, |this, _| this.lanes.get(&lane)?.front().cloned());
                let Ok(Some(action)) = action else { return };
                let (repo, running) = (lane.0.clone(), action.clone());
                let result = cx.background_spawn(async move { running.run(&repo) }).await;
                let finished = this.update_in(cx, |this, window, cx| {
                    this.finish(&lane, &action, result, window, cx);
                });
                if finished.is_err() {
                    return;
                }
            }
        })
        .detach();
    }

    fn finish(
        &mut self,
        lane: &(PathBuf, Lane),
        action: &Action,
        result: Result<Outcome, GitError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let repo = &lane.0;
        let done = matches!(result, Ok(Outcome::Done));
        if let Some(queue) = self.lanes.get_mut(lane) {
            if done {
                queue.pop_front();
            } else {
                // Langkah berikutnya mengandalkan yang gagal ini: commit tanpa
                // file yang gagal di-stage lebih buruk daripada tidak commit.
                queue.clear();
            }
            if queue.is_empty() {
                self.lanes.remove(lane);
                self.refresh(cx);
            }
        }
        let pushing_all = matches!(action, Action::Push) && self.push_all.front() == Some(repo);
        match result {
            Ok(Outcome::Done) => match action {
                Action::Commit(_) => {
                    if let Some(draft) = self.drafts.get(repo) {
                        draft
                            .input
                            .update(cx, |input, cx| input.set_value("", window, cx));
                    }
                }
                Action::CreateBranch(name) => clear(&self.branch_name, name, window, cx),
                Action::AddWorktree { branch, .. } => {
                    clear(&self.worktree_name, branch, window, cx);
                }
                Action::Stash(message) => clear(&self.stash_message, message, window, cx),
                Action::PopStash(stash) | Action::DropStash(stash) => self.forget_stash(stash),
                Action::Pull { then_push: true } => {
                    self.act(repo.clone(), Action::Push, window, cx);
                }
                Action::Push if pushing_all => {
                    self.push_all.pop_front();
                    if let Some(next) = self.push_all.front().cloned() {
                        self.act(next, Action::Push, window, cx);
                    }
                }
                _ => {}
            },
            Ok(Outcome::StashConflicts) => self.report(repo, STASH_CONFLICTS.into()),
            Ok(Outcome::PullConflicts(message)) => {
                let input = self.draft(repo, window, cx);
                if input.read(cx).value().trim().is_empty() {
                    input.update(cx, |input, cx| input.set_value(message, window, cx));
                }
                self.report(repo, PULL_CONFLICTS.into());
            }
            Err(error) => {
                let mut text = error.to_string();
                if pushing_all {
                    // Sisanya bisa bergantung pada yang gagal ini.
                    self.push_all.pop_front();
                    let rest = std::mem::take(&mut self.push_all);
                    if !rest.is_empty() {
                        let names = rest.iter().map(|repo| self.repo_name(repo));
                        let names = names.collect::<Vec<_>>().join(", ");
                        text = format!("{text}\nNot pushed yet: {names}");
                    }
                }
                self.report(repo, text);
            }
        }
        cx.notify();
    }

    /// Tampilkan masalah di `repo`, yang belum tentu repo yang sedang dilihat.
    fn report(&mut self, repo: &Path, text: String) {
        self.error = Some(if self.selected.as_deref() == Some(repo) {
            text.into()
        } else {
            format!("{}: {text}", self.repo_name(repo)).into()
        });
    }

    fn repo_name(&self, repo: &Path) -> String {
        match self.workspace.as_ref().and_then(|all| all.find(repo)) {
            Some(repo) => repo.name(),
            // Proyek lain sudah dibuka selagi menunggu.
            None => repo.file_name().unwrap_or_default().display().to_string(),
        }
    }

    fn is_doing(&self, repo: &Path, matches: impl Fn(&Action) -> bool) -> bool {
        self.lanes
            .iter()
            .filter(|((path, _), _)| path == repo)
            .any(|(_, queue)| queue.iter().any(|action| matches(action)))
    }

    pub(crate) fn is_committing(&self, repo: &Path) -> bool {
        self.is_doing(repo, |action| matches!(action, Action::Commit(_)))
    }

    /// Stash di `repo` sedang dibuat, dikembalikan, atau dihapus.
    pub(crate) fn is_stashing(&self, repo: &Path) -> bool {
        self.is_doing(repo, |action| {
            matches!(
                action,
                Action::Stash(_)
                    | Action::ApplyStash(_)
                    | Action::PopStash(_)
                    | Action::DropStash(_)
            )
        })
    }

    /// Ada tindakan yang akan memindahkan HEAD atau mengubah file di `repo`.
    pub(crate) fn is_moving(&self, repo: &Path) -> bool {
        self.is_doing(repo, |action| {
            action.moves_head() || matches!(action, Action::Pull { .. })
        })
    }

    pub(crate) fn is_changing_worktrees(&self, repo: &Path) -> bool {
        self.lanes.contains_key(&(repo.to_owned(), Lane::Worktrees))
    }

    /// Alasan branch belum bisa ditinggalkan atau digabungkan.
    pub(crate) fn unfinished_merge(&self, status: &RepoStatus) -> Option<&'static str> {
        if status.conflicts.is_empty() {
            status.merging.then_some(IS_MERGING)
        } else {
            Some(HAS_CONFLICTS)
        }
    }

    /// Tindakan remote dikerjakan satu per satu, dan tidak selagi HEAD akan
    /// berpindah: hasilnya akan tertinggal atau salah branch.
    pub(crate) fn is_remote_busy(&self, repo: &Path) -> bool {
        self.push_all.iter().any(|waiting| waiting == repo)
            || self.is_doing(repo, |action| action.moves_head() || action.uses_remote())
    }

    /// Yang sedang terjadi di `repo`, bila perlu waktu.
    pub(crate) fn progress(&self, repo: &Path) -> Option<&'static str> {
        [Lane::Files, Lane::Remote, Lane::Worktrees]
            .into_iter()
            .find_map(|lane| {
                let queue = self.lanes.get(&(repo.to_owned(), lane))?;
                queue.front()?.progress()
            })
    }

    /// Repo yang punya commit untuk di-push, submodule lebih dulu dari
    /// induknya. Induk hanya berguna bagi orang lain bila commit submodule
    /// yang ditunjuknya sudah ada di remote.
    pub(crate) fn pushable(&self) -> Vec<PathBuf> {
        let Some(workspace) = &self.workspace else {
            return Vec::new();
        };
        let mut repos = workspace
            .repos
            .iter()
            .filter(|repo| repo.status().is_some_and(|status| status.branch.ahead > 0))
            .collect::<Vec<_>>();
        // Submodule selalu lebih dalam dari induknya; yang sejajar tetap
        // seurutan dengan daftar di sidebar.
        repos.sort_by_key(|repo| Reverse(repo.depth));
        repos.into_iter().map(|repo| repo.path.clone()).collect()
    }

    pub(crate) fn push_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let repos = self.pushable();
        if repos.iter().any(|repo| self.is_remote_busy(repo)) {
            return;
        }
        self.push_all = repos.into();
        if let Some(first) = self.push_all.front().cloned() {
            self.act(first, Action::Push, window, cx);
        }
    }

    pub(crate) fn draft(
        &mut self,
        repo: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextareaState> {
        if let Some(draft) = self.drafts.get(repo) {
            return draft.input.clone();
        }
        let input = cx.new(|cx| {
            TextareaState::new(window, cx).auto_grow(1, 6).placeholder(
                if cfg!(target_os = "macos") {
                    "Commit message (⌘↩ to commit)"
                } else {
                    "Commit message (Ctrl+Enter to commit)"
                },
            )
        });
        let subscription = cx.subscribe_in(&input, window, |this, _, event, window, cx| {
            match event {
                InputEvent::PressEnter {
                    secondary: true, ..
                } => this.commit(window, cx),
                // Tombol Commit bergantung pada isinya.
                InputEvent::Change => cx.notify(),
                _ => {}
            }
        });
        self.drafts.insert(
            repo.to_owned(),
            Draft {
                input: input.clone(),
                _subscription: subscription,
            },
        );
        input
    }

    /// Pesan yang siap di-commit di repo terpilih, atau alasan belum bisa.
    pub(crate) fn ready_to_commit(&self, cx: &Context<Self>) -> Result<SharedString, &'static str> {
        let Some(status) = self.selected_repo().and_then(|repo| repo.status()) else {
            return Err(NOTHING_STAGED);
        };
        if !status.conflicts.is_empty() {
            return Err(HAS_CONFLICTS);
        }
        // Merge tetap perlu di-commit walau hasilnya tidak mengubah apa pun.
        if status.staged.is_empty() && !status.merging {
            return Err(NOTHING_STAGED);
        }
        self.selected
            .as_ref()
            .and_then(|repo| self.drafts.get(repo))
            .map(|draft| draft.input.read(cx).value())
            .filter(|message| !message.trim().is_empty())
            .ok_or(NO_MESSAGE)
    }

    pub(crate) fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let (Ok(message), Some(repo)) = (self.ready_to_commit(cx), self.selected.clone())
            && !self.is_committing(&repo)
        {
            self.act(repo, Action::Commit(message.to_string()), window, cx);
        }
    }
}

/// Kosongkan kotak nama setelah dipakai, kecuali isinya sudah diganti lagi.
fn clear(input: &Entity<InputState>, name: &str, window: &mut Window, cx: &mut Context<Gitok>) {
    if input.read(cx).value().trim() == name {
        input.update(cx, |input, cx| input.set_value("", window, cx));
    }
}
