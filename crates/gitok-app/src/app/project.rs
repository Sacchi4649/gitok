//! Proyek yang sedang dibuka: folder pilihan pengguna dan isi terakhirnya.

use std::{path::PathBuf, time::Instant};

use gitok_core::{RepoNode, Workspace};
use gpui_kit::{AppContext as _, Context, PathPromptOptions, Task, Window};

use super::{Gitok, navigation::Navigation, operations::redraw_after, queue::QUIET};

#[derive(Default)]
pub(super) struct Project {
    /// Bisa berupa subfolder dari repo.
    folder: Option<PathBuf>,
    workspace: Option<Workspace>,
    reading: Option<Reading>,
}

/// Pembacaan yang sedang berjalan. Menggantinya membatalkan yang lama, jadi
/// hasil yang sudah usang tidak pernah menimpa yang lebih baru.
struct Reading {
    /// Sejak kapan, termasuk pembacaan sebelumnya yang dibatalkan.
    since: Instant,
    _task: Task<()>,
    _redraw: Task<()>,
}

impl Project {
    pub(super) fn folder(&self) -> Option<&PathBuf> {
        self.folder.as_ref()
    }

    /// `None` sampai selesai dibaca, atau bila tidak bisa dibaca.
    pub(super) fn workspace(&self) -> Option<&Workspace> {
        self.workspace.as_ref()
    }

    pub(super) fn is_reading(&self) -> bool {
        self.reading.is_some()
    }

    /// Sudah cukup lama untuk diterangkan.
    pub(super) fn is_slow(&self) -> bool {
        let reading = self.reading.as_ref();
        reading.is_some_and(|reading| reading.since.elapsed() >= QUIET)
    }
}

impl Gitok {
    /// Buka proyek di `folder`, dengan `repo` sebagai yang ditampilkan bila ada
    /// di dalamnya.
    pub(super) fn open(
        &mut self,
        folder: PathBuf,
        repo: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.project = Project {
            folder: Some(folder),
            ..Project::default()
        };
        self.navigation = Navigation::starting_at(repo);
        self.preferences = None;
        self.push_failure = None;
        self.clear_names(window, cx);
        self.reload(window, cx);
    }

    /// Muat ulang atas permintaan pengguna; pesan galat lama ikut dibersihkan.
    /// [`Self::refresh`] otomatis membiarkannya supaya sempat dibaca.
    pub(super) fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_news();
        self.refresh(window, cx);
    }

    /// Baca ulang semua repo di latar belakang. Data lama tetap tampil sampai
    /// hasil baru siap, supaya daftar tidak berkedip.
    pub(super) fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.project.folder.clone() else {
            return;
        };
        let since = self.project.reading.as_ref();
        let since = since.map_or_else(Instant::now, |reading| reading.since);
        let task = cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { Workspace::open(&folder) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.project.reading = None;
                this.operations.has_been_read();
                match result {
                    Ok(workspace) => this.install(workspace, window, cx),
                    Err(error) => {
                        this.project.workspace = None;
                        this.navigation.reset();
                        this.notice = Some(error.to_string().into());
                    }
                }
                cx.notify();
            });
        });
        self.project.reading = Some(Reading {
            since,
            _task: task,
            _redraw: redraw_after(QUIET.saturating_sub(since.elapsed()), cx),
        });
        cx.notify();
    }

    fn install(&mut self, workspace: Workspace, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.shown_rows();
        // Repo yang dipilih bisa hilang, misalnya submodule-nya dihapus.
        let selected = self.navigation.repo();
        if selected.is_none_or(|repo| workspace.find(repo).is_none()) {
            self.navigation.go_to(workspace.root().path.clone());
            self.clear_names(window, cx);
        }
        self.project.workspace = Some(workspace);
        if let Some(before) = before {
            self.keep_rows_in_place(&before, window, cx);
        }
        self.show_arrivals(cx);
        self.follow_file(cx);
        self.load_listing(cx);
    }

    pub(super) fn selected_repo(&self) -> Option<&RepoNode> {
        self.project.workspace()?.find(self.navigation.repo()?)
    }

    pub(super) fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            // Galat di lapisan luar berarti dialognya ditutup oleh sistem.
            let Ok(result) = paths.await else { return };
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(Some(mut paths)) => {
                    if let Some(folder) = paths.pop() {
                        this.open(folder, None, window, cx);
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    this.notice = Some(error.to_string().into());
                    cx.notify();
                }
            });
        })
        .detach();
    }
}
