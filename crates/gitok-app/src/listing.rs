//! Tab di setiap repo, dan pembacaan isinya di latar belakang.

use std::sync::Arc;

use gitok_core::{BranchEntry, RepoStatus, Stash, Worktrees};
use gpui_kit::{AppContext as _, Context, Task, UniformListScrollHandle};

use crate::{
    app::Gitok,
    changes,
    history::{self, HistoryRow},
};

/// Jumlah commit yang dibaca di awal, dan ditambahkan setiap kali diminta.
pub(crate) const LOG_STEP: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    Changes,
    History,
    Branches,
    Stashes,
    Worktrees,
}

impl Page {
    pub(crate) const ALL: [Self; 5] = [
        Self::Changes,
        Self::History,
        Self::Branches,
        Self::Stashes,
        Self::Worktrees,
    ];

    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::Changes => "Changes",
            Self::History => "History",
            Self::Branches => "Branches",
            Self::Stashes => "Stashes",
            Self::Worktrees => "Worktrees",
        }
    }
}

/// Isi tab yang tidak ikut dibaca bersama status semua repo.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Listing {
    History {
        rows: Arc<Vec<HistoryRow>>,
        commits: usize,
        has_more: bool,
    },
    Branches(Arc<Vec<BranchEntry>>),
    Stashes(Arc<Vec<Stash>>),
    Worktrees(Arc<Worktrees>),
}

impl Gitok {
    pub(crate) fn show_page(&mut self, page: Page, cx: &mut Context<Self>) {
        // Menekan tab yang sama kembali ke daftarnya.
        if self.page != page {
            self.page = page;
            self.error = None;
            self.reset_page(cx);
        } else if self.commit.take().is_some() {
            self.opened = None;
            cx.notify();
        }
    }

    /// Mulai dari awal lagi, untuk tab atau repo yang lain.
    pub(crate) fn reset_page(&mut self, cx: &mut Context<Self>) {
        self.opened = None;
        self.commit = None;
        self.listing = None;
        self.log_limit = LOG_STEP;
        self.changes_scroll = UniformListScrollHandle::new();
        self.listing_scroll = UniformListScrollHandle::new();
        self.load_listing(cx);
        cx.notify();
    }

    /// Tutup yang paling baru dibuka.
    pub(crate) fn back(&mut self, cx: &mut Context<Self>) {
        if self.opened.is_some() {
            self.close_file(cx);
        } else if self.commit.take().is_some() {
            cx.notify();
        }
    }

    /// Baca isi tab ini. Isi lama tetap tampil sampai yang baru siap.
    pub(crate) fn load_listing(&mut self, cx: &mut Context<Self>) {
        let (page, limit) = (self.page, self.log_limit);
        let repo = self.selected_repo().and_then(|repo| {
            let has_commits = repo.status()?.branch.oid.is_some();
            Some((repo.path.clone(), has_commits))
        });
        let root = self.workspace.as_ref().map(|all| all.root().path.clone());
        let (Some((repo, has_commits)), Some(root)) = (repo, root) else {
            self.listing = None;
            self.listing_load = Task::ready(());
            return;
        };
        if page == Page::Changes {
            self.listing_load = Task::ready(());
            return;
        }
        self.listing_load = cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    Ok(match page {
                        Page::Changes | Page::History => {
                            // `git log` gagal di repo yang belum punya commit.
                            let log = if has_commits {
                                gitok_core::log(&repo, limit)?
                            } else {
                                gitok_core::Log::default()
                            };
                            Listing::History {
                                commits: log.commits.len(),
                                has_more: log.has_more,
                                rows: Arc::new(history::rows(log)),
                            }
                        }
                        Page::Branches => Listing::Branches(Arc::new(gitok_core::branches(&repo)?)),
                        Page::Stashes => Listing::Stashes(Arc::new(gitok_core::stashes(&repo)?)),
                        Page::Worktrees => {
                            Listing::Worktrees(Arc::new(gitok_core::worktrees(&root, &repo)?))
                        }
                    })
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.listing = Some(result);
                cx.notify();
            });
        });
    }

    /// Ringkasan isi tab di footer.
    pub(crate) fn summary(&self, status: &RepoStatus) -> String {
        let plural = |count: usize, one: &str, many: &str| match count {
            1 => format!("1 {one}"),
            _ => format!("{count} {many}"),
        };
        if let Some(commit) = &self.commit {
            return match &commit.details {
                Some(Ok(details)) => plural(details.changes.len(), "file changed", "files changed"),
                _ => String::new(),
            };
        }
        match &self.listing {
            _ if self.page == Page::Changes => changes::summary(status),
            Some(Ok(Listing::History {
                commits, has_more, ..
            })) => {
                let count = plural(*commits, "commit", "commits");
                if *has_more {
                    format!("Latest {count}")
                } else {
                    count
                }
            }
            Some(Ok(Listing::Branches(all))) => {
                let remote = all.iter().filter(|branch| branch.is_remote).count();
                let local = all.len() - remote;
                match remote {
                    0 => format!("{local} local"),
                    _ => format!("{local} local, {remote} only on the remote"),
                }
            }
            Some(Ok(Listing::Stashes(all))) => plural(all.len(), "stash", "stashes"),
            Some(Ok(Listing::Worktrees(all))) => plural(all.entries.len(), "worktree", "worktrees"),
            _ => String::new(),
        }
    }
}
