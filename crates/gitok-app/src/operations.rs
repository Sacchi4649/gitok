//! Menjalankan antrean tindakan, dan menampilkan hasilnya.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use gitok_core::{GitError, Ongoing, RepoStatus};
use gpui_kit::{
    AppContext as _, Context, Entity, SharedString, Subscription, Task, Window,
    component::input::{InputEvent, InputState, TextareaState},
};

use crate::{
    app::Gitok,
    queue::{self, Action, Ending, Job, Kind, LaneKey, Outcome},
};

/// Pesan commit yang sedang ditulis. Disimpan per repo, jadi berpindah ke
/// submodule lain tidak menghilangkan atau mencampur isinya.
pub(crate) struct Draft {
    pub(crate) input: Entity<TextareaState>,
    _subscription: Subscription,
}

/// Alasan sebuah tindakan belum bisa dilakukan.
pub(crate) const NOTHING_STAGED: &str = "Stage a change first";
pub(crate) const NO_MESSAGE: &str = "Write a commit message first";
pub(crate) const NOTHING_TO_PUSH: &str = "Every commit is already on the remote";

const PULL_CONFLICTS: &str = "Some files changed both here and on the remote. Fix them in your \
                              editor, mark them as resolved, then commit to finish the pull.";
const STASH_CONFLICTS: &str = "Some files in this stash also changed on this branch. Fix them in \
                               your editor, then mark them as resolved in Changes. The stash is \
                               still here; delete it when you no longer need it.";

impl Gitok {
    /// Alasan `kind` belum bisa dilakukan di `repo`, menurut yang sedang
    /// berjalan dan keadaan repo yang terakhir dibaca. Dipakai oleh tombol,
    /// pintasan keyboard, dan [`Self::act`].
    pub(crate) fn refusal(&self, repo: &Path, kind: Kind) -> Option<&'static str> {
        self.operations.refusal(repo, kind).or_else(|| {
            let status = self.workspace.as_ref()?.find(repo)?.status()?;
            queue::blocked(status, kind)
        })
    }

    pub(crate) fn act(
        &mut self,
        repo: PathBuf,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(reason) = self.refusal(&repo, action.kind()) {
            // Klik kedua sebelum tombolnya sempat dimatikan bukan kesalahan.
            if !self.operations.is_doing(&repo, action.kind()) {
                self.report(&repo, format!("{reason}."));
                cx.notify();
            }
            return;
        }
        self.error = None;
        self.start(repo, action, window, cx);
    }

    /// Kerjakan `action` yang sudah diizinkan, sekarang atau setelah gilirannya.
    fn start(
        &mut self,
        repo: PathBuf,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.notify();
        let Some(lane) = self.operations.add(repo, action) else {
            return;
        };
        if self.clock.is_none() {
            self.clock = Some(watch_time(cx));
        }
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let job = this.read_with(cx, |this, _| this.operations.next(&lane));
                let Ok(Some(job)) = job else { return };
                let running = job.clone();
                let result = cx.background_spawn(async move { running.run() }).await;
                let finished = this.update_in(cx, |this, window, cx| {
                    this.finish(&lane, &job, result, window, cx);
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
        lane: &LaneKey,
        job: &Job,
        result: Result<Outcome, GitError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let repo = &job.repo;
        let finished = self.operations.finish(lane, Ending::from(&result));
        if finished.is_idle {
            self.refresh(cx);
        }
        let problem = match result {
            Ok(Outcome::Done | Outcome::Pulled(_)) => {
                self.settle(repo, &job.action, window, cx);
                None
            }
            Ok(Outcome::StashConflicts) => Some(STASH_CONFLICTS.to_owned()),
            Ok(Outcome::PullConflicts(message)) => {
                let input = self.draft(repo, window, cx);
                if input.read(cx).value().trim().is_empty() {
                    input.update(cx, |input, cx| input.set_value(message, window, cx));
                }
                Some(PULL_CONFLICTS.to_owned())
            }
            Err(error) => Some(error.to_string()),
        };
        let left = [
            (
                "Not done, because it was waiting for this",
                finished.dropped.join(", "),
            ),
            (
                "Not pushed yet",
                finished
                    .not_pushed
                    .iter()
                    .map(|repo| self.repo_name(repo))
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        ];
        let left = left.iter().filter(|(_, names)| !names.is_empty());
        let left = left.map(|(label, names)| format!("{label}: {names}"));
        let has_failed = problem.is_some();
        let lines = problem.into_iter().chain(left).collect::<Vec<_>>();
        if !lines.is_empty() {
            self.report(repo, lines.join("\n"));
        }
        if let Some((repo, action)) = finished.then {
            self.start(repo, action, window, cx);
        }
        self.quit_when_done(has_failed, window, cx);
        cx.notify();
    }

    /// Bereskan masukan yang sudah dipakai oleh `action`.
    fn settle(
        &mut self,
        repo: &Path,
        action: &Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            Action::Commit { .. } => {
                if let Some(draft) = self.drafts.get(repo) {
                    draft
                        .input
                        .update(cx, |input, cx| input.set_value("", window, cx));
                }
            }
            Action::CreateBranch(name) => clear(&self.branch_name, name, window, cx),
            Action::AddWorktree { branch, .. } => clear(&self.worktree_name, branch, window, cx),
            Action::Stash(message) => clear(&self.stash_message, message, window, cx),
            Action::PopStash(stash) | Action::DropStash(stash) => self.forget_stash(stash),
            _ => {}
        }
    }

    /// Tampilkan masalah di `repo`, yang belum tentu repo yang sedang dilihat.
    fn report(&mut self, repo: &Path, text: String) {
        self.error = Some(if self.selected.as_deref() == Some(repo) {
            text.into()
        } else {
            format!("{}: {text}", self.repo_name(repo)).into()
        });
    }

    pub(crate) fn repo_name(&self, repo: &Path) -> String {
        match self.workspace.as_ref().and_then(|all| all.find(repo)) {
            Some(repo) => repo.name(),
            // Proyek lain sudah dibuka selagi menunggu.
            None => repo.file_name().unwrap_or_default().display().to_string(),
        }
    }

    /// Pesan commit di `repo` sedang dipakai.
    pub(crate) fn is_committing(&self, repo: &Path) -> bool {
        self.operations.is_doing(repo, Kind::Commit)
    }

    pub(crate) fn push_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let targets = match &self.workspace {
            Some(workspace) => workspace
                .push_targets()
                .into_iter()
                .map(|(repo, target)| (repo.path.clone(), target))
                .collect::<Vec<_>>(),
            None => return,
        };
        let is_refused = |(repo, _): &(PathBuf, _)| self.refusal(repo, Kind::Push).is_some();
        if targets.iter().any(is_refused) {
            return;
        }
        self.error = None;
        if let Some((repo, action)) = self.operations.push_all(targets) {
            self.start(repo, action, window, cx);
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
        if let Some(reason) = queue::blocked(status, Kind::Commit) {
            return Err(reason);
        }
        if status.staged.is_empty() && !is_ready_without_changes(status) {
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
        if let (Ok(message), Some(repo)) = (self.ready_to_commit(cx), self.selected_repo()) {
            let action = Action::Commit {
                message: message.to_string(),
                during: repo.status().and_then(|status| status.ongoing),
            };
            self.act(repo.path.clone(), action, window, cx);
        }
    }
}

/// Merge tetap perlu di-commit walau hasilnya tidak mengubah apa pun.
pub(crate) fn is_ready_without_changes(status: &RepoStatus) -> bool {
    status.conflicts.is_empty() && status.ongoing == Some(Ongoing::Merge)
}

/// Perbarui lamanya setiap detik, selama ada yang cukup lama untuk disebut.
fn watch_time(cx: &mut Context<Gitok>) -> Task<()> {
    cx.spawn(async move |this, cx| {
        loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let is_running = this.update(cx, |this, cx| {
                if this.operations.is_slow() {
                    cx.notify();
                }
                let is_running = !this.operations.is_idle();
                if !is_running {
                    this.clock = None;
                }
                is_running
            });
            if !is_running.unwrap_or(false) {
                return;
            }
        }
    })
}

/// Kosongkan kotak nama setelah dipakai, kecuali isinya sudah diganti lagi.
fn clear(input: &Entity<InputState>, name: &str, window: &mut Window, cx: &mut Context<Gitok>) {
    if input.read(cx).value().trim() == name {
        input.update(cx, |input, cx| input.set_value("", window, cx));
    }
}
