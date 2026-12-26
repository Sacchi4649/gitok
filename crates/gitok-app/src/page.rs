//! Kerangka halaman: judul, tab, pesan, dan footer yang sama untuk semua isi.

use gitok_core::{RepoKind, RepoNode, RepoState, RepoStatus};
use gpui_kit::{
    AnyElement, App, Context, Div, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _, Window,
    assets::IconName,
    component::{ActiveTheme as _, Icon, Sizable as _, h_flex, spinner::Spinner, v_flex},
    div,
    prelude::FluentBuilder as _,
    px,
};

use crate::{
    app::Gitok,
    components::{self, Pressable as _, blank, button, counted, hint, primary_button},
    listing::Page,
    operations::{Action, NOTHING_TO_PUSH},
    repositories::{branch_label, drift_label},
};

impl Gitok {
    pub(crate) fn render_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let draft = self
            .selected
            .clone()
            .map(|repo| self.draft(&repo, window, cx));
        let page = v_flex().size_full().min_w_0();
        let (Some(repo), Some(draft)) = (self.selected_repo(), draft) else {
            if let Some(folder) = self.folder.as_ref().filter(|_| self.loading) {
                let name = folder.file_name().unwrap_or(folder.as_os_str());
                return page
                    .child(heading(name.display().to_string()))
                    .child(blank("Opening...", cx))
                    .into_any_element();
            }
            return page
                .child(heading("Open a project"))
                .children(self.render_error(cx))
                .child(self.render_welcome(cx))
                .into_any_element();
        };
        let content = match &repo.state {
            RepoState::Ready(status) => match self.page {
                Page::Changes => self.render_changes(repo, status, &draft, cx),
                Page::History => self.render_history(cx),
                Page::Branches => self.render_branches(repo, status, cx),
                Page::Stashes => self.render_stashes(repo, status, cx),
                Page::Worktrees => self.render_worktrees(repo, status, cx),
            },
            RepoState::Uninitialized => blank(
                match &repo.kind {
                    RepoKind::Submodule { url: Some(url), .. } => {
                        format!("This submodule has no files yet. They come from {url}")
                    }
                    _ => {
                        "This submodule has no files yet, and .gitmodules has no URL for it.".into()
                    }
                },
                cx,
            )
            .into_any_element(),
            RepoState::Failed(error) => {
                blank(format!("This repository could not be read. {error}"), cx).into_any_element()
            }
        };
        page.child(self.render_heading(repo, cx))
            .when(repo.status().is_some(), |this| {
                this.child(self.render_tabs(cx))
            })
            .children(self.render_error(cx))
            .child(div().flex_1().min_h_0().child(content))
            .child(self.render_footer(repo, cx))
            .into_any_element()
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (fill, bright, dim) = (theme.muted, theme.foreground, theme.muted_foreground);
        h_flex()
            .flex_none()
            .px_6()
            .pb_2()
            // Tulisannya, bukan latarnya, yang sejajar dengan judul.
            .ml(px(-8.))
            .gap(px(2.))
            .children(Page::ALL.map(|page| {
                let active = self.page == page;
                div()
                    .id(page.title())
                    .px_2()
                    .py(px(2.))
                    .rounded_md()
                    .text_size(px(12.))
                    .text_color(if active { bright } else { dim })
                    .cursor_pointer()
                    .hover(move |style| style.text_color(bright))
                    .when(active, |this| this.bg(fill).font_weight(FontWeight::MEDIUM))
                    .pressable(page.title(), cx)
                    .aria_selected(active)
                    .child(page.title())
                    .on_click(cx.listener(move |this, _, _, cx| this.show_page(page, cx)))
            }))
    }

    fn render_error(&self, cx: &App) -> Option<AnyElement> {
        let error = self.error.clone()?;
        Some(components::message(
            "error",
            Icon::new(IconName::CircleAlert).xsmall(),
            error,
            cx.theme().danger,
            cx,
        ))
    }

    fn render_welcome(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .flex_1()
            .min_h_0()
            .items_center()
            .child(blank(
                "Choose a git repository. Its submodules appear in the sidebar.",
                cx,
            ))
            .child(
                primary_button("open", "Open folder", true, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.choose_folder(window, cx))),
            )
    }

    fn render_heading(&self, repo: &RepoNode, cx: &mut Context<Self>) -> impl IntoElement {
        let mut notes = Vec::new();
        if let Some(status) = repo.status() {
            notes.push(branch_label(&status.branch));
            if !status.branch.has_remote {
                notes.push("no remote".into());
            } else if status.branch.upstream.is_none() && !status.branch.is_detached() {
                notes.push("not on the remote yet".into());
            }
        }
        if repo.drift.is_some() {
            notes.push(format!(
                "{} compared to the parent",
                drift_label(repo.drift)
            ));
        }
        heading(repo.name())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(12.))
                    .text_color(cx.theme().muted_foreground)
                    .child(notes.join("  ·  ")),
            )
            .children(
                repo.status()
                    .map(|status| self.render_remote_buttons(repo, status, cx)),
            )
    }

    /// Hanya tombol yang masuk akal untuk repo ini; yang belum bisa ditekan
    /// menjelaskan alasannya.
    fn render_remote_buttons(
        &self,
        repo: &RepoNode,
        status: &RepoStatus,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let branch = &status.branch;
        let busy = self.is_remote_busy(&repo.path);
        let label = |name: &str, arrow: char, count: u32| match count {
            0 => name.to_owned(),
            _ => format!("{name} {arrow}{count}"),
        };
        let merging = self.unfinished_merge(status);
        let mut buttons = Vec::new();
        let mut add = |id: &'static str,
                       label: String,
                       tip: &'static str,
                       blocked: Option<&'static str>,
                       action: fn() -> Action| {
            let enabled = !busy && blocked.is_none();
            let path = repo.path.clone();
            let button = button(id, label, enabled, cx).when(enabled, |this| {
                this.on_click(cx.listener(move |this, _, window, cx| {
                    this.act(path.clone(), action(), window, cx);
                }))
            });
            buttons.push(hint(button, blocked.unwrap_or(tip)));
        };
        if branch.has_remote {
            add(
                "fetch",
                "Fetch".into(),
                "Check the remote for new commits without changing your files",
                None,
                || Action::Fetch,
            );
        }
        if branch.upstream.is_some() {
            add(
                "pull",
                label("Pull", '↓', branch.behind),
                "Get new commits and merge them into this branch",
                merging,
                || Action::Pull { then_push: false },
            );
            add(
                "push",
                label("Push", '↑', branch.ahead),
                "Send your commits to the remote",
                (branch.ahead == 0).then_some(NOTHING_TO_PUSH),
                || Action::Push,
            );
            add("sync", "Sync".into(), "Pull, then push", merging, || {
                Action::Pull { then_push: true }
            });
        } else if branch.has_remote && !branch.is_detached() && branch.oid.is_some() {
            add(
                "publish",
                label("Publish", '↑', branch.ahead),
                "Create this branch on the remote and push its commits",
                None,
                || Action::Push,
            );
        }
        h_flex().flex_none().gap(px(6.)).children(buttons)
    }

    /// Ringkasan di kiri, tindakan di kanan. Tingginya sama di semua halaman.
    fn render_footer(&self, repo: &RepoNode, cx: &mut Context<Self>) -> impl IntoElement {
        let progress = self.progress(&repo.path);
        let initializing = self.initializing.as_ref() == Some(&repo.path);
        let text = match &repo.state {
            RepoState::Ready(status) => {
                progress.map_or_else(|| self.summary(status), str::to_owned)
            }
            RepoState::Uninitialized if initializing => "Initializing...".into(),
            RepoState::Uninitialized => "Not initialized".into(),
            RepoState::Failed(_) => "Could not be read".into(),
        };
        h_flex()
            .flex_none()
            .h(px(46.))
            .px_6()
            .gap_2()
            .border_t_1()
            .border_color(cx.theme().border)
            .when(progress.is_some() || initializing, |this| {
                this.child(Spinner::new().xsmall())
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(text),
            )
            .child(
                button("open", "Open folder", true, cx)
                    .on_click(cx.listener(|this, _, window, cx| this.choose_folder(window, cx))),
            )
            .child(
                button("refresh", "Refresh", true, cx)
                    .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
            )
            .when_some(
                repo.status().filter(|_| self.page == Page::Changes),
                |this, status| {
                    let ready = self.ready_to_commit(cx);
                    let enabled = ready.is_ok() && !self.is_committing(&repo.path);
                    let commit = counted(
                        primary_button("commit", "Commit", enabled, cx),
                        status.staged.len(),
                    );
                    this.child(match ready {
                        Ok(_) if enabled => commit
                            .on_click(cx.listener(|this, _, window, cx| this.commit(window, cx))),
                        Ok(_) => commit,
                        Err(reason) => hint(commit, reason),
                    })
                },
            )
            .when(repo.state == RepoState::Uninitialized, |this| {
                let enabled = self.initializing.is_none();
                let repo = repo.clone();
                this.child(
                    primary_button("initialize", "Initialize", enabled, cx).when(enabled, |this| {
                        this.on_click(
                            cx.listener(move |this, _, _, cx| this.initialize(repo.clone(), cx)),
                        )
                    }),
                )
            })
    }
}

fn heading(title: impl Into<SharedString>) -> Div {
    h_flex()
        .flex_none()
        .gap_3()
        .pt(px(26.))
        .pb_2()
        .px_6()
        .child(
            div()
                .min_w_0()
                .max_w_1_2()
                .truncate()
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.into()),
        )
}
