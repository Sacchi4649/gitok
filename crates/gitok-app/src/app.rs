use std::path::PathBuf;

use gitok_core::update::Version;
use gpui_kit::{
    AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Subscription, Task,
    UniformListScrollHandle, Window,
    component::{
        ActiveTheme as _,
        dialog::DialogId,
        input::{InputEvent, InputState},
        resizable::{h_resizable, resizable_panel},
    },
    div,
    prelude::FluentBuilder as _,
    px,
};

use crate::{
    drafts::Drafts,
    navigation::{Navigation, Page},
    project::Project,
    queue::Operations,
    shortcuts::{self, Back, Commit, OpenFolder, Refresh},
    theme, updates,
};

pub(crate) struct Gitok {
    pub(crate) project: Project,
    pub(crate) navigation: Navigation,
    /// Nama branch baru, sekaligus saringan daftar branch.
    pub(crate) branch_name: Entity<InputState>,
    /// Branch untuk worktree baru.
    pub(crate) worktree_name: Entity<InputState>,
    /// Pesan untuk stash baru; boleh kosong.
    pub(crate) stash_message: Entity<InputState>,
    pub(crate) drafts: Drafts,
    pub(crate) operations: Operations,
    /// Berjalan selama ada tindakan yang belum selesai.
    pub(crate) clock: Option<Task<()>>,
    /// Dialog tentang tindakan yang masih berjalan, saat pengguna mau keluar.
    pub(crate) closing_dialog: Option<DialogId>,
    pub(crate) error: Option<SharedString>,
    pub(crate) update: Option<Version>,
    pub(crate) repositories_scroll: UniformListScrollHandle,
    focus: FocusHandle,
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
                let project = &this.project;
                if window.is_window_active()
                    && project.workspace().is_some()
                    && !project.is_reading()
                {
                    this.refresh(window, cx);
                }
            }),
        ];
        let mut this = Self {
            project: Project::default(),
            navigation: Navigation::default(),
            branch_name,
            worktree_name,
            stash_message,
            drafts: Drafts::default(),
            operations: Operations::default(),
            clock: None,
            closing_dialog: None,
            error: None,
            update: None,
            repositories_scroll: UniformListScrollHandle::new(),
            focus,
            _updates: updates::watch(cx),
            _subscriptions: subscriptions,
        };
        if let Some(folder) = folder {
            this.open(folder, None, window, cx);
        }
        this
    }

    /// Nama yang diketik juga menyaring daftar, jadi jangan sampai terbawa ke
    /// repo lain dan menyembunyikan branch di sana.
    pub(crate) fn clear_names(&self, window: &mut Window, cx: &mut Context<Self>) {
        for input in [&self.branch_name, &self.worktree_name, &self.stash_message] {
            input.update(cx, |input, cx| input.set_value("", window, cx));
        }
    }
}

impl Render for Gitok {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("gitok")
            .key_context(shortcuts::CONTEXT)
            .track_focus(&self.focus)
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .on_action(
                cx.listener(|this, _: &OpenFolder, window, cx| this.choose_folder(window, cx)),
            )
            .on_action(cx.listener(|this, _: &Refresh, window, cx| this.reload(window, cx)))
            // Di tab lain kotak pesannya tidak terlihat.
            .when(self.navigation.page() == Page::Changes, |this| {
                this.on_action(cx.listener(|this, _: &Commit, window, cx| this.commit(window, cx)))
            })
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
