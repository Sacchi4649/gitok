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
    operations::{Action, HAS_CONFLICTS},
};

/// Jumlah perubahan yang akan disisihkan. Pointer submodule yang belum
/// di-stage tidak ikut.
fn stashable(status: &RepoStatus) -> usize {
    let unstaged = status.unstaged.iter();
    // File yang sebagian di-stage muncul di kedua daftar.
    status.staged.len()
        + unstaged
            .filter(|change| !change.is_submodule)
            .filter(|change| status.staged.iter().all(|other| other.path != change.path))
            .count()
}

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
    /// Alasan perubahan di repo ini belum bisa disisihkan.
    fn stash_refusal(&self, status: &RepoStatus) -> Option<&'static str> {
        if let Some(reason) = self.unfinished_merge(status) {
            Some(reason)
        } else if status.branch.oid.is_none() {
            Some("Make a first commit before stashing")
        } else if stashable(status) == 0 {
            Some("There is nothing to stash")
        } else {
            None
        }
    }

    pub(crate) fn create_stash(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let message = self.stash_message.read(cx).value().trim().to_owned();
        let Some(repo) = self.selected_repo() else {
            return;
        };
        let refused = repo
            .status()
            .is_none_or(|status| self.stash_refusal(status).is_some());
        if !refused && !self.is_stashing(&repo.path) {
            self.act(repo.path.clone(), Action::Stash(message), window, cx);
        }
    }

    fn use_stash(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(repo) = self.selected.clone().filter(|repo| !self.is_stashing(repo)) {
            self.act(repo, action, window, cx);
        }
    }

    fn confirm_drop(&mut self, stash: &Stash, window: &mut Window, cx: &mut Context<Self>) {
        let Some(repo) = self.selected.clone() else {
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

    /// Hilangkan dari layar tanpa menunggu daftarnya dibaca ulang, supaya
    /// tidak bisa dipakai lagi.
    pub(crate) fn forget_stash(&mut self, stash: &Stash) {
        if let Some(Ok(Listing::Stashes(all))) = &mut self.listing {
            let left = all.iter().filter(|other| *other != stash).cloned();
            *all = left.collect::<Vec<_>>().into();
        }
        if self
            .commit
            .as_ref()
            .is_some_and(|opened| opened.stash.as_ref() == Some(stash))
        {
            self.commit = None;
            self.opened = None;
        }
    }

    pub(crate) fn render_stashes(
        &self,
        repo: &RepoNode,
        status: &RepoStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(opened) = &self.commit {
            return self.render_commit(opened, cx);
        }
        let all = match &self.listing {
            Some(Ok(Listing::Stashes(all))) => all.clone(),
            Some(Err(error)) => return blank(error.to_string(), cx).into_any_element(),
            _ => return div().into_any_element(),
        };
        let refusal = self.stash_refusal(status);
        let busy = self.is_stashing(&repo.path);
        let enabled = refusal.is_none() && !busy;
        let create = counted(
            primary_button("create", "Stash changes", enabled, cx).when(enabled, |this| {
                this.on_click(cx.listener(|this, _, window, cx| this.create_stash(window, cx)))
            }),
            stashable(status),
        );
        let blocked = (!status.conflicts.is_empty()).then_some(HAS_CONFLICTS);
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
                            .map(|ix| render_row(ix, &all[ix], busy, blocked, &owner, cx))
                            .collect()
                    })
                    .size_full()
                    .track_scroll(&self.listing_scroll),
                )
                .child(Scrollbar::vertical(&self.listing_scroll))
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
        let status = self.selected_repo().and_then(|repo| repo.status());
        let blocked = status
            .is_some_and(|status| !status.conflicts.is_empty())
            .then_some(HAS_CONFLICTS);
        let busy = self
            .selected
            .as_ref()
            .is_some_and(|repo| self.is_stashing(repo));
        stash_buttons(stash, busy, blocked, &cx.entity().downgrade(), cx)
    }
}

fn stash_buttons(
    stash: &Stash,
    busy: bool,
    blocked: Option<&'static str>,
    owner: &WeakEntity<Gitok>,
    cx: &App,
) -> Div {
    let enabled = !busy && blocked.is_none();
    let restore =
        |id: &'static str, label: &'static str, tip: &'static str, action: fn(Stash) -> Action| {
            let (owner, stash) = (owner.clone(), stash.clone());
            let button = button(id, label, enabled, cx).when(enabled, |this| {
                this.on_click(move |_, window, cx| {
                    // Barisnya sendiri juga bisa ditekan.
                    cx.stop_propagation();
                    let _ = owner.update(cx, |this, cx| {
                        this.use_stash(action(stash.clone()), window, cx);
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
    busy: bool,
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
        .child(stash_buttons(stash, busy, blocked, owner, cx))
        .on_click(move |_, _, cx| {
            let _ = opener.update(cx, |this, cx| this.open_stash(target.clone(), cx));
        })
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use gitok_core::{Branch, Change, ChangeKind, Head};

    use super::*;

    #[test]
    fn a_partly_staged_file_counts_once() {
        let change = |path: &str, is_submodule| Change {
            path: path.into(),
            kind: ChangeKind::Modified,
            original: None,
            is_submodule,
            snapshot: Default::default(),
        };
        let status = RepoStatus {
            branch: Branch {
                head: Head::Detached,
                oid: None,
                upstream: None,
                has_remote: false,
                ahead: 0,
                behind: 0,
            },
            conflicts: Vec::new(),
            staged: vec![change("a", false), change("modul", true)],
            unstaged: vec![change("a", false), change("b", false), change("lain", true)],
            merging: false,
        };
        assert_eq!(stashable(&status), 3);
    }
}
