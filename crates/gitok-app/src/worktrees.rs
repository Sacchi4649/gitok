//! Tab Worktrees: folder kerja tambahan milik repo terpilih.

use std::path::PathBuf;

use gitok_core::{RepoNode, RepoStatus, Worktree};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window,
    assets::IconName,
    component::{ActiveTheme as _, Icon, h_flex, input::Input, scroll::Scrollbar, v_flex},
    div,
    prelude::FluentBuilder as _,
    px, uniform_list,
};

use crate::{
    app::Gitok,
    components::{ROW, blank, button, hint, icon_button, primary_button},
    dialog::Question,
    listing::Listing,
    queue::{Action, Kind},
    repositories::short_path,
};

impl Gitok {
    pub(crate) fn create_worktree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let branch = self.worktree_name.read(cx).value().trim().to_owned();
        let (Some(repo), Some(Ok(Listing::Worktrees(all)))) = (self.selected_repo(), &self.listing)
        else {
            return;
        };
        let has_commits = repo
            .status()
            .is_some_and(|status| status.branch.oid.is_some());
        if branch.is_empty() || !has_commits {
            return;
        }
        let (repo, path) = (repo.path.clone(), all.path_for(&branch));
        self.act(repo, Action::AddWorktree { path, branch }, window, cx);
    }

    /// Buka worktree sebagai proyek. Bila itu sebuah submodule, yang dibuka
    /// adalah proyek yang memuatnya.
    fn open_worktree(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            let target = path.clone();
            let project = cx
                .background_spawn(async move { gitok_core::outermost(&target) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.open(project, Some(path), window, cx)
            });
        })
        .detach();
    }

    /// Folder-nya benar-benar terhapus, jadi tanyakan dulu.
    fn confirm_removal(
        &mut self,
        worktree: &Worktree,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.selected.clone() else {
            return;
        };
        let folder = short_path(&worktree.path);
        let description = if worktree.is_missing {
            format!(
                "{folder} cannot be found. Git will forget this worktree. If the folder is on a \
                 disk that is not connected, keep it instead."
            )
        } else {
            format!(
                "{folder} will be deleted and cannot be brought back, including files that Git \
                 ignores, such as .env and build output. Its branch and commits are kept."
            )
        };
        let question = Question {
            title: "Remove this worktree?".into(),
            description,
            button: "Remove",
        };
        let action = Action::RemoveWorktree(worktree.path.clone());
        self.confirm(question, repo, action, window, cx);
    }

    pub(crate) fn render_worktrees(
        &self,
        repo: &RepoNode,
        status: &RepoStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let all = match &self.listing {
            Some(Ok(Listing::Worktrees(all))) => all.clone(),
            Some(Err(error)) => return blank(error.to_string(), cx).into_any_element(),
            _ => return div().into_any_element(),
        };
        let branch = self.worktree_name.read(cx).value().trim().to_owned();
        let blocked = self.refusal(&repo.path, Kind::Worktree);
        let refusal = if blocked.is_some() {
            blocked
        } else if status.branch.oid.is_none() {
            Some("Make a first commit before adding worktrees")
        } else if branch.is_empty() {
            Some("Type a branch name first")
        } else {
            None
        };
        let enabled = refusal.is_none();
        let create =
            primary_button("create", "Create worktree", enabled, cx).when(enabled, |this| {
                this.on_click(cx.listener(|this, _, window, cx| this.create_worktree(window, cx)))
            });
        let explanation = if branch.is_empty() {
            "A worktree is another folder of this repository, with its own branch and files.".into()
        } else {
            format!("Creates {}", short_path(&all.path_for(&branch)))
        };
        let owner = cx.entity().downgrade();
        let count = all.entries.len();
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .flex_none()
                    .px_6()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.worktree_name)
                                .cleanable(true)
                                .text_sm()
                                .aria_label("Branch for the new worktree"),
                        ),
                    )
                    .child(hint(
                        create,
                        refusal.unwrap_or("Uses the branch if it exists, or creates it here"),
                    )),
            )
            .child(
                div()
                    .flex_none()
                    .px_6()
                    .pt_1()
                    .pb_3()
                    .truncate()
                    .text_size(px(11.))
                    .text_color(cx.theme().muted_foreground)
                    .child(explanation),
            )
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .px(px(12.))
                    .child(
                        uniform_list("worktrees", count, move |range, _, cx| {
                            range
                                .map(|ix| {
                                    render_row(ix, &all.entries[ix], blocked.is_some(), &owner, cx)
                                })
                                .collect()
                        })
                        .size_full()
                        .track_scroll(&self.listing_scroll),
                    )
                    .child(Scrollbar::vertical(&self.listing_scroll)),
            )
            .into_any_element()
    }
}

fn render_row(
    ix: usize,
    worktree: &Worktree,
    busy: bool,
    owner: &WeakEntity<Gitok>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let (hover, dim) = (theme.list_hover, theme.muted_foreground);
    let note = [
        (worktree.is_missing, "folder not found"),
        (worktree.is_locked, "locked"),
        (worktree.is_main, "main folder"),
        (worktree.is_current, "open now"),
    ]
    .into_iter()
    .filter(|(applies, _)| *applies)
    .map(|(_, text)| text)
    .collect::<Vec<_>>()
    .join(", ");
    let name = worktree
        .path
        .file_name()
        .unwrap_or(worktree.path.as_os_str());
    let line = h_flex()
        .id(ix)
        .w_full()
        .h(px(ROW))
        .pl_3()
        .pr_2()
        .gap_3()
        .rounded_lg()
        .text_sm()
        .hover(move |style| style.bg(hover))
        .child(
            Icon::new(if worktree.is_current {
                IconName::Check
            } else {
                IconName::Folder
            })
            .size(px(13.))
            .flex_none()
            .text_color(if worktree.is_current {
                theme.primary
            } else {
                dim
            }),
        )
        .child(
            div()
                .flex_none()
                .max_w_1_2()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(name.display().to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(11.))
                .text_color(dim)
                .child(match &worktree.branch {
                    Some(branch) => format!("on {branch}"),
                    None => format!("detached at {}", worktree.oid.get(..7).unwrap_or_default()),
                }),
        )
        .when(!note.is_empty(), |this| {
            this.child(
                div()
                    .flex_none()
                    .text_size(px(11.))
                    .text_color(if worktree.is_missing {
                        theme.warning
                    } else {
                        dim
                    })
                    .child(note),
            )
        })
        .when(!worktree.is_current && !worktree.is_missing, |this| {
            let (owner, path) = (owner.clone(), worktree.path.clone());
            this.child(
                button("open-worktree", "Open", true, cx).on_click(move |_, window, cx| {
                    let _ =
                        owner.update(cx, |this, cx| this.open_worktree(path.clone(), window, cx));
                }),
            )
        })
        .when(
            !worktree.is_main && !worktree.is_current && !worktree.is_locked && !busy,
            |this| {
                let (owner, target) = (owner.clone(), worktree.clone());
                this.child(
                    icon_button("remove", IconName::Trash, "Remove this worktree", cx).on_click(
                        move |_, window, cx| {
                            let _ = owner.update(cx, |this, cx| {
                                this.confirm_removal(&target, window, cx);
                            });
                        },
                    ),
                )
            },
        );
    hint(line, worktree.path.display().to_string()).into_any_element()
}
