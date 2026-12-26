//! Antrean tindakan, dan aturan tentang mana yang boleh berjalan bersamaan.
//!
//! Sengaja tidak mengenal GPUI, supaya bisa diuji tanpa jendela.

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};

use gitok_core::{
    Agent, BranchEntry, Cancel, Change, GitError, Hunk, Ongoing, Proposal, Pulled, PushTarget,
    RepoNode, Restored, Scope, Stash,
};

use super::auto_commit::compose;
use crate::platform::trash::SystemTrash;

#[derive(Clone)]
pub(super) enum Action {
    Stage(Vec<Change>),
    Unstage(Vec<Change>),
    /// Kembalikan ke versi yang di-stage atau di-commit.
    Discard(Vec<Change>),
    StageHunk(Change, Hunk),
    UnstageHunk(Change, Hunk),
    DiscardHunk(Change, Hunk),
    Commit {
        message: String,
        /// Operasi yang belum selesai saat pengguna menekan tombolnya.
        during: Option<Ongoing>,
    },
    /// Susun pesan untuk Auto Commit, lalu lanjutkan dengan `CommitProposal`.
    Compose {
        scope: Scope,
        /// `None` berarti tanpa AI.
        agent: Option<Agent>,
    },
    CommitProposal {
        proposal: Arc<Proposal>,
        message: String,
    },
    Fetch,
    /// Sync adalah pull yang dilanjutkan dengan push.
    Pull {
        branch: String,
        then_push: bool,
    },
    Push(PushTarget),
    Switch(BranchEntry),
    CreateBranch(String),
    /// Ambil isi submodule untuk pertama kali.
    Initialize(RepoNode),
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
pub(super) enum Outcome {
    Done,
    Pulled(PushTarget),
    /// Pull berhenti di tengah merge; ini pesan commit untuk menyelesaikannya.
    PullConflicts(String),
    StashConflicts,
    /// Pesan untuk Auto Commit sudah siap.
    Composed(Arc<Proposal>, String),
    /// Agent tidak memberi pesan; isinya alasannya.
    NoMessage(String),
}

impl From<Pulled> for Outcome {
    fn from(pulled: Pulled) -> Self {
        match pulled {
            Pulled::Done(target) => Self::Pulled(target),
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

/// Golongan tindakan. Semua aturan hanya bergantung pada ini.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// Stage, unstage, dan discard. Sebanyak apa pun boleh mengantre.
    Edit,
    /// Menyusun pesan untuk Auto Commit, yang berakhir dengan commit.
    Compose,
    Commit,
    /// Memindahkan HEAD ke branch atau commit lain.
    Checkout,
    Initialize,
    Stash,
    DropStash,
    Pull,
    Fetch,
    Push,
    Worktree,
}

/// Tindakan di jalur yang sama dikerjakan satu per satu sesuai urutan klik,
/// karena git mengunci area stage selama menulis. Jalur dan repo yang berbeda
/// tidak saling menunggu, supaya push yang lambat tidak menahan stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Lane {
    /// Mengubah file atau area stage.
    Files,
    /// Menyusun pesan. Tidak menahan stage, walau agent-nya lama menjawab.
    Message,
    /// Hanya bertukar commit dengan remote.
    Remote,
    /// Membuat atau menghapus folder lain di luar repo ini.
    Worktrees,
}

pub(super) type LaneKey = (PathBuf, Lane);

impl Kind {
    fn lane(self) -> Lane {
        match self {
            Self::Fetch | Self::Push => Lane::Remote,
            Self::Worktree => Lane::Worktrees,
            Self::Compose => Lane::Message,
            Self::Edit
            | Self::Commit
            | Self::Checkout
            | Self::Initialize
            | Self::Stash
            | Self::DropStash
            | Self::Pull => Lane::Files,
        }
    }

    fn uses_remote(self) -> bool {
        matches!(self, Self::Pull | Self::Fetch | Self::Push)
    }

    /// HEAD menunjuk ke commit atau branch lain sesudahnya.
    fn moves_head(self) -> bool {
        matches!(
            self,
            Self::Compose | Self::Commit | Self::Checkout | Self::Initialize | Self::Pull
        )
    }

    /// `new` tidak boleh menyusul di repo yang sama selama `self` belum selesai.
    fn excludes(self, new: Self) -> bool {
        match new {
            Self::Edit => false,
            // Yang dibaca harus sudah termasuk semua yang diminta sebelumnya.
            Self::Compose => matches!(self.lane(), Lane::Files | Lane::Message),
            Self::Commit | Self::Checkout | Self::Initialize => self.moves_head(),
            // Hasilnya akan tertinggal atau salah branch bila HEAD berpindah.
            Self::Pull | Self::Fetch | Self::Push => self.moves_head() || self.uses_remote(),
            // Menyimpan yang sedang disusun pesannya hanya akan membatalkannya.
            Self::Stash if self == Self::Compose => true,
            Self::Stash | Self::DropStash => matches!(self, Self::Stash | Self::DropStash),
            Self::Worktree => self == Self::Worktree,
        }
    }

    /// Alasan yang lain harus menunggu.
    fn wait(self) -> &'static str {
        match self {
            Self::Edit => "Wait for your last change to finish",
            Self::Compose => "Wait for Auto Commit to finish",
            Self::Commit => "Wait for the commit to finish",
            Self::Checkout => "Wait for the checkout to finish",
            Self::Initialize => "Wait for the submodule to finish initializing",
            Self::Stash | Self::DropStash => "Wait for the other stash to finish",
            Self::Pull => "Wait for the pull to finish",
            Self::Fetch => "Wait for the fetch to finish",
            Self::Push => "Wait for the push to finish",
            Self::Worktree => "Wait for the other worktree to finish",
        }
    }
}

const IS_CLOSING: &str = "Gitok is about to quit";
const IN_PUSH_ALL: &str = "Wait for Push all to finish";

impl Action {
    pub(super) fn kind(&self) -> Kind {
        match self {
            Self::Stage(_)
            | Self::Unstage(_)
            | Self::Discard(_)
            | Self::StageHunk(..)
            | Self::UnstageHunk(..)
            | Self::DiscardHunk(..) => Kind::Edit,
            Self::Compose { .. } => Kind::Compose,
            Self::Commit { .. } | Self::CommitProposal { .. } => Kind::Commit,
            Self::Switch(_) | Self::CreateBranch(_) | Self::UpdateSubmodule { .. } => {
                Kind::Checkout
            }
            Self::Initialize(_) => Kind::Initialize,
            Self::Stash(_) | Self::ApplyStash(_) | Self::PopStash(_) => Kind::Stash,
            Self::DropStash(_) => Kind::DropStash,
            Self::Pull { .. } => Kind::Pull,
            Self::Fetch => Kind::Fetch,
            Self::Push(_) => Kind::Push,
            Self::AddWorktree { .. } | Self::RemoveWorktree(_) => Kind::Worktree,
        }
    }

    /// Menghentikan yang lain bisa meninggalkan file setengah jadi.
    fn can_cancel(&self) -> bool {
        let kind = self.kind();
        kind.uses_remote()
            || kind == Kind::Compose
            || gitok_core::CAN_CANCEL_COMMIT && kind == Kind::Commit
    }

    fn run(&self, repo: &Path, cancel: &Cancel) -> Result<Outcome, GitError> {
        match self {
            Self::Stage(changes) => gitok_core::stage(repo, changes),
            Self::Unstage(changes) => gitok_core::unstage(repo, changes),
            Self::Discard(changes) => gitok_core::discard(repo, changes, &SystemTrash),
            Self::StageHunk(change, hunk) => gitok_core::stage_hunk(repo, change, hunk),
            Self::UnstageHunk(change, hunk) => gitok_core::unstage_hunk(repo, change, hunk),
            Self::DiscardHunk(change, hunk) => gitok_core::discard_hunk(repo, change, hunk),
            Self::Commit { message, during } => gitok_core::commit(repo, message, *during, cancel),
            Self::Compose { scope, agent } => return compose(repo, *scope, *agent, cancel),
            Self::CommitProposal { proposal, message } => proposal.commit(repo, message, cancel),
            Self::Fetch => gitok_core::fetch(repo, cancel),
            Self::Pull { branch, .. } => {
                return gitok_core::pull(repo, branch, cancel).map(Outcome::from);
            }
            Self::Push(target) => gitok_core::push(repo, target, cancel),
            Self::Switch(branch) => gitok_core::switch(repo, branch),
            Self::CreateBranch(name) => gitok_core::create_branch(repo, name),
            Self::Initialize(submodule) => submodule.initialize(),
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

    /// Keterangan selama berjalan, misalnya "Committing". Yang selesai dalam
    /// sekejap tidak punya, karena tulisannya hanya akan berkedip.
    fn progress(&self) -> Option<&'static str> {
        match self {
            Self::Stage(_)
            | Self::Unstage(_)
            | Self::StageHunk(..)
            | Self::UnstageHunk(..)
            | Self::DiscardHunk(..)
            | Self::CreateBranch(_)
            | Self::DropStash(_)
            | Self::Compose { agent: None, .. } => None,
            Self::Discard(_) => Some("Discarding changes"),
            Self::Compose { agent, .. } => Some(match (*agent)? {
                Agent::Claude => "Claude is writing",
                Agent::OpenCode => "OpenCode is writing",
                Agent::Hermes => "Hermes is writing",
            }),
            Self::Commit { .. } | Self::CommitProposal { .. } => Some("Committing"),
            Self::Fetch => Some("Fetching"),
            Self::Pull { .. } => Some("Pulling"),
            Self::Push(_) => Some("Pushing"),
            Self::Switch(_) => Some("Switching branch"),
            Self::Initialize(_) => Some("Initializing"),
            Self::UpdateSubmodule { .. } => Some("Updating submodule"),
            Self::AddWorktree { .. } => Some("Creating worktree"),
            Self::RemoveWorktree(_) => Some("Removing worktree"),
            Self::Stash(_) => Some("Stashing changes"),
            Self::ApplyStash(_) | Self::PopStash(_) => Some("Bringing changes back"),
        }
    }

    /// Sebutannya di tengah kalimat, misalnya "commit".
    pub(super) fn name(&self) -> &'static str {
        match self {
            Self::Stage(_) | Self::StageHunk(..) => "stage",
            Self::Unstage(_) | Self::UnstageHunk(..) => "unstage",
            Self::Discard(_) | Self::DiscardHunk(..) => "discard",
            Self::Commit { .. } => "commit",
            Self::Compose { .. } | Self::CommitProposal { .. } => "auto commit",
            Self::Fetch => "fetch",
            Self::Pull { .. } => "pull",
            Self::Push(_) => "push",
            Self::Switch(_) => "switch branch",
            Self::CreateBranch(_) => "create branch",
            Self::Initialize(_) => "initialize submodule",
            Self::UpdateSubmodule { .. } => "update submodule",
            Self::AddWorktree { .. } => "create worktree",
            Self::RemoveWorktree(_) => "remove worktree",
            Self::Stash(_) => "stash",
            Self::ApplyStash(_) => "apply stash",
            Self::PopStash(_) => "pop stash",
            Self::DropStash(_) => "delete stash",
        }
    }
}

/// Satu tindakan yang sudah diterima.
pub(super) struct Job {
    pub(super) repo: PathBuf,
    pub(super) action: Action,
    cancel: Cancel,
    started: OnceLock<Instant>,
}

/// Sebelum ini, lamanya belum perlu disebut.
const SLOW: Duration = Duration::from_secs(10);

impl Job {
    pub(super) fn run(&self) -> Result<Outcome, GitError> {
        self.action.run(&self.repo, &self.cancel)
    }

    pub(super) fn can_cancel(&self) -> bool {
        self.action.can_cancel() && self.cancel.is_open()
    }

    fn elapsed(&self) -> Duration {
        self.started.get().map(Instant::elapsed).unwrap_or_default()
    }

    /// Misalnya "Pushing... 1:05".
    pub(super) fn progress(&self) -> Option<String> {
        let progress = self.action.progress()?;
        Some(if self.cancel.is_requested() {
            "Cancelling...".into()
        } else if self.elapsed() < SLOW {
            format!("{progress}...")
        } else {
            let seconds = self.elapsed().as_secs();
            format!("{progress}... {}:{:02}", seconds / 60, seconds % 60)
        })
    }
}

/// Bagaimana sebuah tindakan berakhir, sejauh yang penting bagi antrean.
pub(super) enum Ending {
    Done,
    /// Yang sekarang bisa dikirim, bila pull ini bagian dari Sync.
    Pulled(PushTarget),
    /// Pesan Auto Commit sudah ada; yang tersisa adalah commit-nya.
    Composed(Arc<Proposal>, String),
    /// Gagal, dibatalkan, atau berhenti karena bentrok.
    Stopped,
}

impl From<&Result<Outcome, GitError>> for Ending {
    fn from(result: &Result<Outcome, GitError>) -> Self {
        match result {
            Ok(Outcome::Done) => Self::Done,
            Ok(Outcome::Pulled(target)) => Self::Pulled(target.clone()),
            Ok(Outcome::Composed(proposal, message)) => {
                Self::Composed(proposal.clone(), message.clone())
            }
            Ok(Outcome::PullConflicts(_) | Outcome::StashConflicts | Outcome::NoMessage(_))
            | Err(_) => Self::Stopped,
        }
    }
}

/// Yang berubah setelah sebuah tindakan selesai.
#[derive(Default)]
pub(super) struct Finished {
    /// Tidak ada lagi yang mengantre di jalurnya.
    pub(super) is_idle: bool,
    /// Langkah berikutnya, yang sudah termasuk dalam permintaan pengguna.
    pub(super) then: Option<(PathBuf, Action)>,
    /// Tidak jadi dikerjakan, karena mengandalkan yang baru saja gagal.
    pub(super) dropped: Vec<&'static str>,
    /// Sisa Push All yang tidak jadi dikirim.
    pub(super) not_pushed: Vec<PathBuf>,
}

/// Semua tindakan yang belum selesai.
#[derive(Default)]
pub(super) struct Operations {
    /// Yang terdepan sedang dikerjakan. Jalur yang kosong tidak disimpan.
    lanes: HashMap<LaneKey, VecDeque<Arc<Job>>>,
    /// Sisa Push All; yang terdepan sedang dikirim.
    push_all: VecDeque<(PathBuf, PushTarget)>,
    /// Jangan lanjutkan Push All setelah yang sedang dikirim ini.
    stops_push_all: bool,
    is_closing: bool,
}

impl Operations {
    /// Alasan tindakan baru belum bisa diterima. Dipakai oleh tombol maupun
    /// saat menerima tindakannya, supaya keduanya tidak pernah berbeda.
    pub(super) fn refusal(&self, repo: &Path, new: Kind) -> Option<&'static str> {
        if self.is_closing {
            return Some(IS_CLOSING);
        }
        if new.uses_remote() && self.push_all.iter().any(|(waiting, _)| waiting == repo) {
            return Some(IN_PUSH_ALL);
        }
        if new == Kind::Initialize && self.kinds(None).any(|kind| kind == Kind::Initialize) {
            // Semuanya menulis ke konfigurasi induk yang sama.
            return Some(Kind::Initialize.wait());
        }
        self.kinds(Some(repo))
            .find(|active| active.excludes(new))
            .map(Kind::wait)
    }

    fn kinds(&self, repo: Option<&Path>) -> impl Iterator<Item = Kind> {
        self.lanes
            .iter()
            .filter(move |((path, _), _)| repo.is_none_or(|repo| repo == path))
            .flat_map(|(_, queue)| queue.iter().map(|job| job.action.kind()))
    }

    pub(super) fn is_doing(&self, repo: &Path, kind: Kind) -> bool {
        self.kinds(Some(repo)).any(|active| active == kind)
    }

    /// Pesan yang ditulis pengguna di repo ini sedang di-commit.
    pub(super) fn is_using_draft(&self, repo: &Path) -> bool {
        let queue = self.lanes.get(&(repo.to_owned(), Lane::Files));
        let mut jobs = queue.into_iter().flatten();
        jobs.any(|job| matches!(job.action, Action::Commit { .. }))
    }

    /// Masukkan ke antrean tanpa memeriksa aturannya; itu tugas pemanggil.
    /// Mengembalikan jalurnya bila belum ada yang mengerjakannya.
    pub(super) fn add(&mut self, repo: PathBuf, action: Action) -> Option<LaneKey> {
        let lane = (repo.clone(), action.kind().lane());
        let queue = self.lanes.entry(lane.clone()).or_default();
        queue.push_back(Arc::new(Job {
            repo,
            action,
            cancel: Cancel::default(),
            started: OnceLock::new(),
        }));
        (queue.len() == 1).then_some(lane)
    }

    /// Yang harus dikerjakan sekarang di jalur ini.
    pub(super) fn next(&self, lane: &LaneKey) -> Option<Arc<Job>> {
        let job = self.lanes.get(lane)?.front()?;
        job.started.get_or_init(Instant::now);
        Some(job.clone())
    }

    /// Catat akhir dari yang terdepan di jalur ini.
    pub(super) fn finish(&mut self, lane: &LaneKey, ending: Ending) -> Finished {
        let mut finished = Finished::default();
        let Some(queue) = self.lanes.get_mut(lane) else {
            return finished;
        };
        let Some(job) = queue.pop_front() else {
            return finished;
        };
        let has_stopped = matches!(ending, Ending::Stopped);
        if has_stopped {
            // Langkah berikutnya mengandalkan yang gagal ini: commit tanpa
            // file yang gagal di-stage lebih buruk daripada tidak commit.
            finished.dropped = queue.drain(..).map(|job| job.action.name()).collect();
        }
        if queue.is_empty() {
            self.lanes.remove(lane);
            finished.is_idle = true;
        }
        match (&job.action, ending) {
            (
                Action::Pull {
                    then_push: true, ..
                },
                Ending::Pulled(target),
            ) => finished.then = Some((job.repo.clone(), Action::Push(target))),
            (_, Ending::Composed(proposal, message)) => {
                let action = Action::CommitProposal { proposal, message };
                finished.then = Some((job.repo.clone(), action));
            }
            (Action::Push(target), _)
                if self
                    .push_all
                    .front()
                    .is_some_and(|front| front == &(job.repo.clone(), target.clone())) =>
            {
                self.push_all.pop_front();
                if has_stopped || self.stops_push_all {
                    // Sisanya bisa bergantung pada yang gagal ini.
                    let rest = self.push_all.drain(..).map(|(repo, _)| repo);
                    finished.not_pushed = rest.collect();
                }
                finished.then = self.next_push();
            }
            _ => {}
        }
        if self.push_all.is_empty() {
            self.stops_push_all = false;
        }
        finished
    }

    fn next_push(&self) -> Option<(PathBuf, Action)> {
        let (repo, target) = self.push_all.front()?.clone();
        Some((repo, Action::Push(target)))
    }

    /// Kirim semuanya sesuai urutannya. Mengembalikan yang pertama.
    pub(super) fn push_all(
        &mut self,
        targets: Vec<(PathBuf, PushTarget)>,
    ) -> Option<(PathBuf, Action)> {
        self.push_all = targets.into();
        self.next_push()
    }

    /// Repo yang sedang dikirim oleh Push All, dan jumlah yang tersisa.
    pub(super) fn pushing_all(&self) -> Option<(&Path, usize)> {
        let (repo, _) = self.push_all.front()?;
        Some((repo, self.push_all.len()))
    }

    /// Hentikan Push All, termasuk yang sedang dikirim bila masih bisa.
    /// Push All sudah diminta berhenti, tetapi yang berjalan belum selesai.
    pub(super) fn is_stopping(&self) -> bool {
        self.stops_push_all
    }

    pub(super) fn stop_push_all(&mut self) {
        if let Some((repo, _)) = self.push_all.front() {
            let lane = (repo.clone(), Lane::Remote);
            self.stops_push_all = true;
            if let Some(job) = self.lanes.get(&lane).and_then(|queue| queue.front()) {
                job.cancel.request();
            }
        }
    }

    /// Yang sedang berjalan di repo ini bila perlu waktu, dan jumlah yang
    /// menunggunya.
    pub(super) fn current(&self, repo: &Path) -> Option<(&Job, usize)> {
        [Lane::Files, Lane::Message, Lane::Remote, Lane::Worktrees]
            .into_iter()
            .find_map(|lane| {
                let queue = self.lanes.get(&(repo.to_owned(), lane))?;
                let job = queue.front()?;
                job.action.progress()?;
                Some((&**job, queue.len() - 1))
            })
    }

    /// Batalkan yang sedang berjalan di repo ini bila masih bisa. Bila tidak,
    /// batalkan yang masih menunggu di belakangnya.
    pub(super) fn cancel(&mut self, repo: &Path) {
        let Some((job, waiting)) = self.current(repo) else {
            return;
        };
        if job.can_cancel() && job.cancel.request() {
            return;
        }
        let lane = (repo.to_owned(), job.action.kind().lane());
        if let Some(queue) = self.lanes.get_mut(&lane).filter(|_| waiting > 0) {
            queue.truncate(1);
        }
    }

    pub(super) fn is_idle(&self) -> bool {
        self.lanes.is_empty()
    }

    /// Ada yang cukup lama sehingga lamanya ditampilkan.
    pub(super) fn is_slow(&self) -> bool {
        self.active().any(|job| job.elapsed() >= SLOW)
    }

    /// Yang sedang dikerjakan di semua repo.
    pub(super) fn active(&self) -> impl Iterator<Item = &Job> {
        self.lanes
            .values()
            .filter_map(|queue| queue.front().map(|job| &**job))
    }

    /// Jumlah yang sudah diterima tetapi belum mulai.
    pub(super) fn waiting(&self) -> usize {
        let queued = self.lanes.values().map(|queue| queue.len() - 1);
        queued.sum::<usize>() + self.push_all.len().saturating_sub(1)
    }

    /// Selesaikan yang sudah diterima, dan tolak yang baru.
    pub(super) fn close(&mut self) {
        self.is_closing = true;
    }

    pub(super) fn keep_open(&mut self) {
        self.is_closing = false;
    }

    pub(super) fn is_closing(&self) -> bool {
        self.is_closing
    }
}

#[cfg(test)]
mod tests;
