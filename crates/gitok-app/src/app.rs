use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
};

use gitok_core::{GitError, RepoNode, Workspace, update::Version};
use gpui_kit::{
    AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, PathPromptOptions, Render, SharedString, Styled as _, Subscription, Task,
    UniformListScrollHandle, Window,
    component::{
        ActiveTheme as _,
        input::{InputEvent, InputState},
        resizable::{h_resizable, resizable_panel},
    },
    div, px,
};

use crate::{
    diff::OpenedFile,
    history::OpenedCommit,
    listing::{LOG_STEP, Listing, Page},
    operations::{Draft, Lane, Queue},
    theme, updates,
};

gpui_kit::actions!(gitok, [OpenFolder, Refresh, Back, Quit]);

pub(crate) struct Gitok {
    /// Folder yang dipilih pengguna; bisa berupa subfolder dari repo.
    pub(crate) folder: Option<PathBuf>,
    pub(crate) workspace: Option<Workspace>,
    /// Akar repo yang changes-nya sedang ditampilkan.
    pub(crate) selected: Option<PathBuf>,
    pub(crate) page: Page,
    /// Isi tab selain Changes; `None` sampai selesai dibaca.
    pub(crate) listing: Option<Result<Listing, GitError>>,
    pub(crate) listing_load: Task<()>,
    /// Jumlah commit yang dibaca di tab History.
    pub(crate) log_limit: usize,
    /// File di repo terpilih yang diff-nya sedang dibuka.
    pub(crate) opened: Option<OpenedFile>,
    /// Commit yang sedang dibuka di tab History.
    pub(crate) commit: Option<OpenedCommit>,
    /// Nama branch baru, sekaligus saringan daftar branch.
    pub(crate) branch_name: Entity<InputState>,
    /// Branch untuk worktree baru.
    pub(crate) worktree_name: Entity<InputState>,
    /// Pesan untuk stash baru; boleh kosong.
    pub(crate) stash_message: Entity<InputState>,
    pub(crate) drafts: HashMap<PathBuf, Draft>,
    /// Tindakan yang belum selesai; jalur yang kosong tidak disimpan.
    pub(crate) lanes: HashMap<(PathBuf, Lane), Queue>,
    /// Sisa "Push all"; yang terdepan sedang di-push.
    pub(crate) push_all: VecDeque<PathBuf>,
    /// Submodule yang sedang di-init.
    pub(crate) initializing: Option<PathBuf>,
    pub(crate) error: Option<SharedString>,
    pub(crate) update: Option<Version>,
    pub(crate) loading: bool,
    pub(crate) repositories_scroll: UniformListScrollHandle,
    pub(crate) changes_scroll: UniformListScrollHandle,
    pub(crate) listing_scroll: UniformListScrollHandle,
    pub(crate) commit_scroll: UniformListScrollHandle,
    focus: FocusHandle,
    // Mengganti task membatalkan yang lama, jadi hasil pemindaian yang sudah
    // usang tidak pernah menimpa yang lebih baru.
    scan: Task<()>,
    _updates: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl Gitok {
    pub(crate) fn new(
        folder: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        theme::follow_system(window, cx);
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let branch_name = cx
            .new(|cx| InputState::new(window, cx).placeholder("Find a branch, or name a new one"));
        let worktree_name =
            cx.new(|cx| InputState::new(window, cx).placeholder("Branch for the new worktree"));
        let stash_message = cx.new(|cx| {
            InputState::new(window, cx).placeholder("What are these changes? (optional)")
        });
        let subscriptions = vec![
            cx.subscribe_in(
                &branch_name,
                window,
                |this, _, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.create_branch(window, cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            ),
            cx.subscribe_in(
                &worktree_name,
                window,
                |this, _, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.create_worktree(window, cx),
                    InputEvent::Change => cx.notify(),
                    _ => {}
                },
            ),
            cx.subscribe_in(&stash_message, window, |this, _, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.create_stash(window, cx);
                }
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                theme::follow_system(window, cx);
            }),
            // Elemen yang terfokus bisa hilang, misalnya kotak pesan saat pindah
            // repo atau baris yang baru di-stage. Tanpa ini semua pintasan mati.
            cx.on_focus_lost(window, |this, window, cx| {
                this.focus.focus(window, cx);
            }),
            // Pengguna biasanya kembali dari editor atau terminal: perbarui.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() && this.workspace.is_some() && !this.loading {
                    this.refresh(cx);
                }
            }),
        ];
        let mut this = Self {
            folder: None,
            workspace: None,
            selected: None,
            page: Page::Changes,
            listing: None,
            listing_load: Task::ready(()),
            log_limit: LOG_STEP,
            opened: None,
            commit: None,
            branch_name,
            worktree_name,
            stash_message,
            drafts: HashMap::new(),
            lanes: HashMap::new(),
            push_all: VecDeque::new(),
            initializing: None,
            error: None,
            update: None,
            loading: false,
            repositories_scroll: UniformListScrollHandle::new(),
            changes_scroll: UniformListScrollHandle::new(),
            listing_scroll: UniformListScrollHandle::new(),
            commit_scroll: UniformListScrollHandle::new(),
            focus,
            scan: Task::ready(()),
            _updates: updates::watch(cx),
            _subscriptions: subscriptions,
        };
        if let Some(folder) = folder {
            this.open(folder, None, window, cx);
        }
        this
    }

    /// Buka proyek di `folder`, dengan `selected` sebagai repo terpilih bila
    /// ada di dalamnya.
    pub(crate) fn open(
        &mut self,
        folder: PathBuf,
        selected: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.folder = Some(folder);
        self.workspace = None;
        self.selected = selected;
        self.page = Page::Changes;
        self.clear_names(window, cx);
        self.reset_page(cx);
        self.initializing = None;
        self.reload(cx);
    }

    /// Muat ulang atas permintaan pengguna; pesan galat lama ikut dibersihkan.
    /// [`Self::refresh`] otomatis membiarkannya supaya sempat dibaca.
    pub(crate) fn reload(&mut self, cx: &mut Context<Self>) {
        self.error = None;
        self.refresh(cx);
    }

    /// Baca ulang semua repo di latar belakang. Data lama tetap tampil sampai
    /// hasil baru siap, supaya daftar tidak berkedip.
    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        self.loading = true;
        self.scan = cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { Workspace::open(&folder) })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Ok(workspace) => this.install(workspace, cx),
                    Err(error) => {
                        this.workspace = None;
                        this.opened = None;
                        this.error = Some(error.to_string().into());
                    }
                }
                cx.notify();
            });
        });
        cx.notify();
    }

    fn install(&mut self, workspace: Workspace, cx: &mut Context<Self>) {
        // Repo yang dipilih bisa hilang, misalnya submodule-nya dihapus.
        if self
            .selected
            .as_ref()
            .is_none_or(|path| workspace.find(path).is_none())
        {
            self.selected = Some(workspace.root().path.clone());
            self.reset_page(cx);
        }
        self.workspace = Some(workspace);
        self.follow_file(cx);
        self.load_listing(cx);
    }

    pub(crate) fn selected_repo(&self) -> Option<&RepoNode> {
        self.workspace.as_ref()?.find(self.selected.as_ref()?)
    }

    pub(crate) fn select(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.as_ref() != Some(&path) {
            self.selected = Some(path);
            self.error = None;
            self.clear_names(window, cx);
            self.reset_page(cx);
        }
    }

    /// Nama yang diketik juga menyaring daftar, jadi jangan sampai terbawa ke
    /// repo lain dan menyembunyikan branch di sana.
    fn clear_names(&self, window: &mut Window, cx: &mut Context<Self>) {
        for input in [&self.branch_name, &self.worktree_name, &self.stash_message] {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    pub(crate) fn initialize(&mut self, repo: RepoNode, cx: &mut Context<Self>) {
        if self.initializing.is_some() {
            return;
        }
        let path = repo.path.clone();
        self.initializing = Some(path.clone());
        self.error = None;
        cx.spawn(async move |this, cx| {
            let result = cx.background_spawn(async move { repo.initialize() }).await;
            let _ = this.update(cx, |this, cx| {
                // Proyek lain mungkin sudah dibuka selagi menunggu.
                if this.initializing.as_ref() != Some(&path) {
                    return;
                }
                this.initializing = None;
                match result {
                    Ok(()) => this.refresh(cx),
                    Err(error) => this.error = Some(error.to_string().into()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn choose_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                    this.error = Some(error.to_string().into());
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

impl Render for Gitok {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("gitok")
            .key_context("Gitok")
            .track_focus(&self.focus)
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(
                cx.listener(|this, _: &OpenFolder, window, cx| this.choose_folder(window, cx)),
            )
            .on_action(cx.listener(|this, _: &Refresh, _, cx| this.reload(cx)))
            .on_action(cx.listener(|this, _: &Back, _, cx| this.back(cx)))
            .child(
                h_resizable("panes")
                    .child(
                        resizable_panel()
                            .size(px(210.))
                            .size_range(px(158.)..px(380.))
                            .child(self.render_sidebar(cx)),
                    )
                    .child(resizable_panel().child(self.render_page(window, cx))),
            )
    }
}
