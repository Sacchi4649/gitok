//! Menjalankan antrean tindakan, dan menampilkan hasilnya.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use gitok_core::{Area, GitError, PushTarget};
use gpui_kit::{App, AppContext as _, Context, Entity, Task, Window, component::input::InputState};

use super::{
    Gitok,
    notice::{self, Notice},
    queue::{Action, Ending, Job, Kind, LaneKey, Outcome},
    rules,
};

const PULL_CONFLICTS: &str = "Some files changed both here and on the remote. Fix them in your \
                              editor, mark them as resolved, then commit to finish the pull.";
const STASH_CONFLICTS: &str = "Some files in this stash also changed on this branch. Fix them in \
                               your editor, then mark them as resolved in Changes. The stash is \
                               still here; delete it when you no longer need it.";

impl Gitok {
    /// Alasan semua tindakan golongan `kind` belum bisa dilakukan di `repo`,
    /// menurut yang sedang berjalan dan keadaan repo yang terakhir dibaca.
    pub(super) fn refusal(&self, repo: &Path, kind: Kind) -> Option<&'static str> {
        self.operations.refusal(repo, kind).or_else(|| {
            let status = self.project.workspace()?.find(repo)?.status()?;
            rules::blocked(status, kind)
        })
    }

    /// Alasan `action` ini belum bisa dilakukan di `repo`. Dipakai oleh tombol,
    /// pintasan keyboard, dan [`Self::act`], supaya ketiganya selalu sama.
    pub(super) fn refusal_of(&self, repo: &Path, action: &Action) -> Option<&'static str> {
        self.refusal(repo, action.kind()).or_else(|| {
            let status = self.project.workspace()?.find(repo)?.status()?;
            let is_shown = self.navigation.repo().is_some_and(|shown| shown == repo);
            let listing = self.navigation.tab().listing.as_ref();
            let listing = listing
                .filter(|_| is_shown)
                .and_then(|all| all.as_ref().ok());
            rules::incomplete(status, listing, action)
        })
    }

    /// Terima `action`, atau jelaskan mengapa belum bisa.
    pub(super) fn act(
        &mut self,
        repo: PathBuf,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(reason) = self.refusal_of(&repo, &action) {
            // Klik kedua sebelum tombolnya sempat dimatikan bukan kesalahan.
            let kind = action.kind();
            let is_repeated = self.operations.is_doing(&repo, kind)
                || kind == Kind::Compose && self.operations.is_doing(&repo, Kind::Commit);
            if !is_repeated {
                self.report(&repo, format!("{reason}."));
                cx.notify();
            }
            return;
        }
        self.notice = None;
        self.start(repo, action, window, cx);
    }

    /// Seperti [`Self::act`], di repo yang sedang ditampilkan. `None` berarti
    /// isi tabnya belum selesai dibaca.
    pub(super) fn act_here(
        &mut self,
        action: Option<Action>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let (Some(repo), Some(action)) = (self.navigation.repo().cloned(), action) {
            self.act(repo, action, window, cx);
        }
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
            self.refresh(window, cx);
        }
        let mut kind = notice::Kind::Problem;
        let problem = match result {
            Ok(Outcome::NoMessage(reason)) => {
                kind = notice::Kind::NoMessage(repo.clone());
                Some(reason)
            }
            Ok(Outcome::Done | Outcome::Pulled(_) | Outcome::Composed(..)) => {
                self.settle(repo, &job.action, window, cx);
                None
            }
            Ok(Outcome::StashConflicts) => Some(STASH_CONFLICTS.to_owned()),
            Ok(Outcome::PullConflicts(message)) => {
                self.draft(repo, window, cx);
                self.drafts.suggest(repo, &message, window, cx);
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
            self.tell(repo, kind, lines.join("\n"));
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
            Action::Commit { message, .. } => self.drafts.committed(repo, message, window, cx),
            Action::CommitProposal { message, .. } => {
                // Pesannya belum pernah dilihat pengguna.
                let subject = message.lines().next().unwrap_or_default();
                let shown = self.notice.as_ref();
                if shown.is_none_or(|notice| notice.kind == notice::Kind::Done) {
                    self.tell(repo, notice::Kind::Done, format!("Committed: {subject}"));
                }
            }
            Action::CreateBranch(name) => clear(&self.branch_name, name, window, cx),
            Action::AddWorktree { branch, .. } => clear(&self.worktree_name, branch, window, cx),
            Action::Stash(message) => clear(&self.stash_message, message, window, cx),
            Action::PopStash(stash) | Action::DropStash(stash) => self.forget_stash(stash),
            Action::Stage(all) => self.navigation.has_moved(repo, Area::Staged, all),
            Action::Unstage(all) => self.navigation.has_moved(repo, Area::Unstaged, all),
            Action::StageHunk(change, _) => self.navigation.has_moved(repo, Area::Staged, [change]),
            Action::UnstageHunk(change, _) => {
                self.navigation.has_moved(repo, Area::Unstaged, [change]);
            }
            _ => {}
        }
    }

    /// Tampilkan masalah di `repo`, yang belum tentu repo yang sedang dilihat.
    fn report(&mut self, repo: &Path, text: String) {
        self.tell(repo, notice::Kind::Problem, text);
    }

    fn tell(&mut self, repo: &Path, kind: notice::Kind, text: String) {
        let is_shown = self.navigation.repo().is_some_and(|shown| shown == repo);
        let text = if is_shown {
            text.into()
        } else {
            format!("{}: {text}", self.repo_name(repo)).into()
        };
        self.notice = Some(Notice { kind, text });
    }

    pub(super) fn repo_name(&self, repo: &Path) -> String {
        match self.project.workspace().and_then(|all| all.find(repo)) {
            Some(repo) => repo.name(),
            // Proyek lain sudah dibuka selagi menunggu.
            None => repo.file_name().unwrap_or_default().display().to_string(),
        }
    }

    /// Pesan commit di `repo` sedang dipakai.
    pub(super) fn is_committing(&self, repo: &Path) -> bool {
        self.operations.is_using_draft(repo)
    }

    /// Yang akan dikirim oleh Push All, sesuai urutannya.
    pub(super) fn push_all_targets(&self) -> Vec<(PathBuf, PushTarget)> {
        let targets = self.project.workspace().map(|all| all.push_targets());
        let targets = targets.unwrap_or_default().into_iter();
        targets
            .map(|(repo, target)| (repo.path.clone(), target))
            .collect()
    }

    /// Repo pertama yang belum bisa dikirim, dan alasannya.
    pub(super) fn push_all_refusal<'a>(
        &self,
        targets: &'a [(PathBuf, PushTarget)],
    ) -> Option<(&'a Path, &'static str)> {
        targets.iter().find_map(|(repo, target)| {
            let reason = self.refusal_of(repo, &Action::Push(target.clone()))?;
            Some((repo.as_path(), reason))
        })
    }

    pub(super) fn push_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let targets = self.push_all_targets();
        if let Some((repo, reason)) = self.push_all_refusal(&targets) {
            // Klik kedua sebelum tombolnya sempat dimatikan bukan kesalahan.
            if self.operations.pushing_all().is_none() {
                self.report(repo, format!("{reason}."));
                cx.notify();
            }
            return;
        }
        self.notice = None;
        if let Some((repo, action)) = self.operations.push_all(targets) {
            self.start(repo, action, window, cx);
        }
    }

    /// Commit di repo yang sedang ditampilkan, menurut yang tertulis sekarang.
    pub(super) fn new_commit(&self, cx: &App) -> Option<Action> {
        let repo = self.selected_repo()?;
        Some(Action::Commit {
            message: self.drafts.message(&repo.path, cx).to_string(),
            during: repo.status()?.ongoing,
        })
    }

    pub(super) fn commit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.act_here(self.new_commit(cx), window, cx);
    }
}

/// Nama yang sedang ditulis di `input`.
pub(super) fn typed(input: &Entity<InputState>, cx: &App) -> String {
    input.read(cx).value().trim().to_owned()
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
    if typed(input, cx) == name {
        input.update(cx, |input, cx| input.set_value("", window, cx));
    }
}
