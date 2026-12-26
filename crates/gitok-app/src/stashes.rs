//! Tab Stashes: perubahan yang disisihkan di repo terpilih.

use gitok_core::{RepoNode, RepoStatus, Stash};
use gpui_kit::{
    AnyElement, App, Context, Div, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window,
    assets::IconName,
    component::{ActiveTheme as _, Icon, h_flex, input::Input, scroll::Scrollbar, v_flex},
    div,
    prelude::FluentBuilder as _,
    px, uniform_list,
};

use crate::{
    app::Gitok,
    components::{Pressable as _, ROW, blank, button, counted, hint, icon_button, primary_button},
    dialog::Question,
    listing::Listing,
    operations::typed,
    queue::{Action, Kind},
    rules,
};

pub(crate) fn title(stash: &Stash) -> String {
    match &stash.message {
        Some(message) => message.clone(),
        None => "No message".into(),
    }
}

/// Tempat stash dibuat.
pub(crate) fn origin(stash: &Stash) -> String {
    match &stash.branch {
        Some(branch) => format!("on {branch}"),
        None => "on a detached HEAD".into(),
    }
}

impl Gitok {
    fn new_stash(&self, cx: &App) -> Action {
        Action::Stash(typed(&self.stash_message, cx))
    }

    pub(crate) fn create_stash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.act_here(Some(self.new_stash(cx)), window, cx);
    }

    fn confirm_drop(&mut self, stash: &Stash, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.navigation.repo().cloned() else {
            return;
        };
        let name = match &stash.message {
            Some(message) => format!("\"{message}\""),
            None => format!("The stash from {} {}", stash.commit.day, stash.commit.time),
        };
        let question = Question {
            title: "Delete this stash?".into(),
            description: format!(
                "{name} and the changes in it will be deleted and cannot be brought back."
            ),
            button: "Delete",
        };
        let action = Action::DropStash(stash.clone());
        self.confirm(question, repo, action, window, cx);
    }

    pub(crate) fn render_stashes(
        &self,
        repo: &RepoNode,
        status: &RepoStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let tab = &self.navigation.tab;
        if let Some(opened) = &tab.commit {
            return self.render_commit(opened, cx);
        }
        let all = match &tab.listing {
            Some(Ok(Listing::Stashes(all))) => all.clone(),
            Some(Err(error)) => return blank(error.to_string(), cx).into_any_element(),
            _ => return div().into_any_element(),
        };
        let refusal = self.refusal_of(&repo.path, &self.new_stash(cx));
        let enabled = refusal.is_none();
        let create = counted(
            primary_button("create", "Stash changes", enabled, cx).when(enabled, |this| {
                this.on_click(cx.listener(|this, _, window, cx| this.create_stash(window, cx)))
            }),
            rules::stashable(status),
        );
        let blocked = self.refusal(&repo.path, Kind::Stash);
        let owner = cx.entity().downgrade();
        let list = if all.is_empty() {
            blank(
                "No stashes. Stashing sets your changes aside, so you can work on something else \
                 and bring them back later.",
                cx,
            )
            .into_any_element()
        } else {
            div()
                .relative()
                .size_full()
                .px(px(12.))
                .child(
                    uniform_list("stashes", all.len(), move |range, _, cx| {
                        range
                            .map(|ix| render_row(ix, &all[ix], blocked, &owner, cx))
                            .collect()
                    })
                    .size_full()
                    .track_scroll(&tab.listing_scroll),
                )
                .child(Scrollbar::vertical(&tab.listing_scroll))
                .into_any_element()
        };
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .flex_none()
                    .px_6()
                    .pb_2()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.stash_message)
                                .cleanable(true)
                                .text_sm()
                                .aria_label("Message for the new stash"),
                        ),
                    )
                    .child(hint(
                        create,
                        refusal.unwrap_or(
                            "Set every change aside, including new files, and go back to the last \
                             commit",
                        ),
                    )),
            )
            .child(div().flex_1().min_h_0().child(list))
            .into_any_element()
    }

    /// Tombol untuk stash yang sedang dibuka.
    pub(crate) fn render_stash_buttons(&self, stash: &Stash, cx: &mut Context<Self>) -> Div {
        let selected = self.navigation.repo();
        let blocked = selected.and_then(|repo| self.refusal(repo, Kind::Stash));
        stash_buttons(stash, blocked, &cx.entity().downgrade(), cx)
    }
}

fn stash_buttons(
    stash: &Stash,
    blocked: Option<&'static str>,
    owner: &WeakEntity<Gitok>,
    cx: &App,
) -> Div {
    let enabled = blocked.is_none();
    let restore =
        |id: &'static str, label: &'static str, tip: &'static str, action: fn(Stash) -> Action| {
            let (owner, stash) = (owner.clone(), stash.clone());
            let button = button(id, label, enabled, cx).when(enabled, |this| {
                this.on_click(move |_, window, cx| {
                    // Barisnya sendiri juga bisa ditekan.
                    cx.stop_propagation();
                    let _ = owner.update(cx, |this, cx| {
                        this.act_here(Some(action(stash.clone())), window, cx);
                    });
                })
            });
            hint(button, blocked.unwrap_or(tip))
        };
    let (remover, target) = (owner.clone(), stash.clone());
    h_flex()
        .flex_none()
        .gap(px(6.))
        .child(restore(
            "pop",
            "Pop",
            "Bring these changes back and remove the stash",
            Action::PopStash,
        ))
        .child(restore(
            "apply",
            "Apply",
            "Bring these changes back and keep the stash",
            Action::ApplyStash,
        ))
        .child(
            icon_button("drop", IconName::Trash, "Delete this stash", cx).on_click(
                move |_, window, cx| {
                    cx.stop_propagation();
                    let _ = remover.update(cx, |this, cx| this.confirm_drop(&target, window, cx));
                },
            ),
        )
}

fn render_row(
    ix: usize,
    stash: &Stash,
    blocked: Option<&'static str>,
    owner: &WeakEntity<Gitok>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let (hover, press, dim) = (theme.list_hover, theme.border, theme.muted_foreground);
    let (day, time) = (&stash.commit.day, &stash.commit.time);
    let facts = format!("{}  ·  {day} {time}", origin(stash));
    let (opener, target) = (owner.clone(), stash.clone());
    h_flex()
        .id(ix)
        .w_full()
        .h(px(ROW))
        .pl_3()
        .pr_2()
        .gap_3()
        .rounded_lg()
        .text_sm()
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .active(move |style| style.bg(press))
        .pressable(format!("{}, {facts}", title(stash)), cx)
        .child(
            Icon::new(IconName::Archive)
                .size(px(13.))
                .flex_none()
                .text_color(dim),
        )
        .child(
            div()
                .flex_none()
                .max_w_1_2()
                .truncate()
                .when(stash.message.is_some(), |this| {
                    this.font_weight(FontWeight::MEDIUM)
                })
                .when(stash.message.is_none(), |this| this.text_color(dim))
                .child(title(stash)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(11.))
                .text_color(dim)
                .child(facts),
        )
        .child(stash_buttons(stash, blocked, owner, cx))
        .on_click(move |_, _, cx| {
            let _ = opener.update(cx, |this, cx| this.open_stash(target.clone(), cx));
        })
        .into_any_element()
}
