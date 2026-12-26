//! Proyek yang sedang dibuka: folder pilihan pengguna dan isi terakhirnya.

use std::path::PathBuf;

use gitok_core::{RepoNode, Workspace};
use gpui_kit::{AppContext as _, Context, PathPromptOptions, Task, Window};

use super::{Gitok, navigation::Navigation};

#[derive(Default)]
pub(super) struct Project {
    /// Bisa berupa subfolder dari repo.
    folder: Option<PathBuf>,
    workspace: Option<Workspace>,
    /// Mengganti task membatalkan yang lama, jadi hasil pembacaan yang sudah
    /// usang tidak pernah menimpa yang lebih baru.
    reading: Option<Task<()>>,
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
        self.clear_names(window, cx);
        self.reload(window, cx);
    }

    /// Muat ulang atas permintaan pengguna; pesan galat lama ikut dibersihkan.
    /// [`Self::refresh`] otomatis membiarkannya supaya sempat dibaca.
    pub(super) fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        self.refresh(window, cx);
    }

    /// Baca ulang semua repo di latar belakang. Data lama tetap tampil sampai
    /// hasil baru siap, supaya daftar tidak berkedip.
    pub(super) fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(folder) = self.project.folder.clone() else {
            return;
        };
        self.project.reading = Some(cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { Workspace::open(&folder) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.project.reading = None;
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
        }));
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
