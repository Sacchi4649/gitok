//! Yang sedang dilihat pengguna: repo, tab, dan yang dibuka di dalamnya.
//!
//! Setiap pembacaan disimpan bersama tempat hasilnya ditampilkan. Berpindah
//! repo atau tab membuang keduanya sekaligus, dan GPUI tidak melanjutkan task
//! yang sudah dibuang. Karena itu hasil yang terlambat tidak pernah muncul di
//! repo atau tab yang lain.

use std::path::PathBuf;

use gitok_core::{GitError, Stash};
use gpui_kit::{Context, Task, UniformListScrollHandle, Window};

use crate::{
    app::Gitok,
    diff::OpenedFile,
    history::OpenedCommit,
    listing::{LOG_STEP, Listing},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Page {
    #[default]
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

/// Repo dan tabnya hanya bisa diganti lewat fungsi di sini, yang selalu ikut
/// mengganti [`Tab`].
#[derive(Default)]
pub(crate) struct Navigation {
    /// Akar repo yang sedang ditampilkan.
    repo: Option<PathBuf>,
    page: Page,
    pub(crate) tab: Tab,
}

/// Semua yang hanya berlaku untuk satu tab di satu repo.
pub(crate) struct Tab {
    /// Isi tab selain Changes; `None` sampai selesai dibaca.
    pub(crate) listing: Option<Result<Listing, GitError>>,
    /// Pembacaan `listing` yang sedang berjalan.
    pub(crate) reading: Task<()>,
    /// Pencarian proyek dari worktree yang baru saja ditekan.
    pub(crate) opening: Task<()>,
    /// Jumlah commit yang dibaca di tab History.
    pub(crate) log_limit: usize,
    /// Commit atau stash yang sedang dibuka.
    pub(crate) commit: Option<OpenedCommit>,
    /// File yang diff-nya sedang dibuka.
    pub(crate) file: Option<OpenedFile>,
    pub(crate) changes_scroll: UniformListScrollHandle,
    pub(crate) listing_scroll: UniformListScrollHandle,
    pub(crate) commit_scroll: UniformListScrollHandle,
}

impl Default for Tab {
    fn default() -> Self {
        Self {
            listing: None,
            reading: Task::ready(()),
            opening: Task::ready(()),
            log_limit: LOG_STEP,
            commit: None,
            file: None,
            changes_scroll: UniformListScrollHandle::new(),
            listing_scroll: UniformListScrollHandle::new(),
            commit_scroll: UniformListScrollHandle::new(),
        }
    }
}

impl Navigation {
    /// Mulai di tab Changes milik `repo`, atau repo utama bila tidak disebut.
    pub(crate) fn starting_at(repo: Option<PathBuf>) -> Self {
        Self {
            repo,
            ..Self::default()
        }
    }

    pub(crate) fn repo(&self) -> Option<&PathBuf> {
        self.repo.as_ref()
    }

    pub(crate) fn page(&self) -> Page {
        self.page
    }

    /// Pindah ke `repo` di tab yang sama. `false` bila sudah di sana.
    pub(crate) fn go_to(&mut self, repo: PathBuf) -> bool {
        let moves = self.repo.as_ref() != Some(&repo);
        if moves {
            self.repo = Some(repo);
            self.reset();
        }
        moves
    }

    /// Pindah ke tab `page` di repo yang sama. `false` bila sudah di sana.
    fn show(&mut self, page: Page) -> bool {
        let moves = self.page != page;
        if moves {
            self.page = page;
            self.reset();
        }
        moves
    }

    /// Buang yang tampil beserta semua yang masih dibaca untuknya.
    pub(crate) fn reset(&mut self) {
        self.tab = Tab::default();
    }

    /// Tutup yang paling baru dibuka. `false` bila tidak ada.
    fn close_last(&mut self) -> bool {
        self.tab.file.take().is_some() || self.tab.commit.take().is_some()
    }

    /// Kembali ke daftar. `false` bila sudah di sana.
    fn close_commit(&mut self) -> bool {
        self.tab.commit.take().is_some_and(|_| {
            // File yang terbuka adalah bagian dari commit itu.
            self.tab.file = None;
            true
        })
    }
}

impl Gitok {
    pub(crate) fn select(&mut self, repo: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.navigation.go_to(repo) {
            self.error = None;
            self.clear_names(window, cx);
            self.load_listing(cx);
            cx.notify();
        }
    }

    pub(crate) fn show_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.navigation.show(page) {
            self.error = None;
            self.load_listing(cx);
            cx.notify();
        } else {
            // Menekan tab yang sama kembali ke daftarnya.
            self.close_commit(cx);
        }
    }

    /// Tutup yang paling baru dibuka.
    pub(crate) fn back(&mut self, cx: &mut Context<Self>) {
        if self.navigation.close_last() {
            cx.notify();
        }
    }

    pub(crate) fn close_commit(&mut self, cx: &mut Context<Self>) {
        if self.navigation.close_commit() {
            cx.notify();
        }
    }

    /// Hilangkan dari layar tanpa menunggu daftarnya dibaca ulang, supaya
    /// tidak bisa dipakai lagi.
    pub(crate) fn forget_stash(&mut self, stash: &Stash) {
        if let Some(Ok(Listing::Stashes(all))) = &mut self.navigation.tab.listing {
            let left = all.iter().filter(|other| *other != stash).cloned();
            *all = left.collect::<Vec<_>>().into();
        }
        let opened = self.navigation.tab.commit.as_ref();
        if opened.is_some_and(|opened| opened.stash.as_ref() == Some(stash)) {
            self.navigation.close_commit();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Tab yang sudah berisi, seperti setelah selesai dibaca.
    fn filled(navigation: &mut Navigation) {
        let error = GitError::Failed("isi lama".into());
        navigation.tab.listing = Some(Err(error));
        navigation.tab.log_limit = LOG_STEP * 3;
    }

    fn is_empty(navigation: &Navigation) -> bool {
        navigation.tab.listing.is_none() && navigation.tab.log_limit == LOG_STEP
    }

    #[test]
    fn moving_leaves_nothing_behind() {
        let mut navigation = Navigation::starting_at(Some("induk".into()));
        assert!(is_empty(&navigation));

        filled(&mut navigation);
        assert!(navigation.show(Page::History));
        assert!(is_empty(&navigation));

        filled(&mut navigation);
        assert!(navigation.go_to("induk/sub".into()));
        assert!(is_empty(&navigation));
        // Tab yang sama tetap terbuka di repo yang lain.
        assert_eq!(navigation.page(), Page::History);
        assert_eq!(navigation.repo(), Some(&"induk/sub".into()));
    }

    #[test]
    fn staying_keeps_what_is_shown() {
        let mut navigation = Navigation::starting_at(Some("induk".into()));
        filled(&mut navigation);
        assert!(!navigation.go_to("induk".into()));
        assert!(!navigation.show(Page::Changes));
        assert!(!is_empty(&navigation));
        assert!(!navigation.close_last() && !navigation.close_commit());
    }
}
