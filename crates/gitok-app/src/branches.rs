//! Tab Branches: berpindah branch dan membuat yang baru.

use gitok_core::{BranchEntry, RepoNode, RepoStatus};
use gpui_kit::{
    AnyElement, App, Context, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window,
    assets::IconName,
    component::{ActiveTheme as _, Icon, h_flex, input::Input, scroll::Scrollbar, v_flex},
    div,
    prelude::FluentBuilder as _,
    px, uniform_list,
};

use crate::{
    app::Gitok,
    components::{ROW, blank, button, hint, primary_button},
    listing::Listing,
    operations::Action,
};

#[derive(Clone, Debug, PartialEq)]
enum Row {
    Group(&'static str, usize),
    Branch(BranchEntry),
}

/// Branch yang namanya memuat `filter`, dikelompokkan menurut letaknya.
fn rows(all: &[BranchEntry], filter: &str) -> Vec<Row> {
    let filter = filter.to_lowercase();
    let mut rows = Vec::new();
    for (title, is_remote) in [("Local", false), ("Only on the remote", true)] {
        let found = all
            .iter()
            .filter(|branch| branch.is_remote == is_remote)
            .filter(|branch| branch.name.to_lowercase().contains(&filter))
            .collect::<Vec<_>>();
        if !found.is_empty() {
            rows.push(Row::Group(title, found.len()));
            rows.extend(found.into_iter().cloned().map(Row::Branch));
        }
    }
    rows
}

/// Alasan branch `name` belum bisa dibuat.
fn refusal(all: &[BranchEntry], name: &str) -> Option<&'static str> {
    if name.is_empty() {
        Some("Type a name for the new branch first")
    } else if all.iter().any(|branch| branch.local_name() == name) {
        Some("This branch already exists. Switch to it instead")
    } else {
        None
    }
}

impl Gitok {
    fn all_branches(&self) -> Option<&[BranchEntry]> {
        match &self.listing {
            Some(Ok(Listing::Branches(all))) => Some(all),
            _ => None,
        }
    }

    pub(crate) fn create_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.branch_name.read(cx).value().trim().to_owned();
        let (Some(repo), Some(all)) = (self.selected.clone(), self.all_branches()) else {
            return;
        };
        if refusal(all, &name).is_none() && !self.is_moving(&repo) {
            self.act(repo, Action::CreateBranch(name), window, cx);
        }
    }

    pub(crate) fn render_branches(
        &self,
        repo: &RepoNode,
        status: &RepoStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let all = match &self.listing {
            Some(Ok(Listing::Branches(all))) => all.clone(),
            Some(Err(error)) => return blank(error.to_string(), cx).into_any_element(),
            _ => return div().into_any_element(),
        };
        let name = self.branch_name.read(cx).value().trim().to_owned();
        let busy = self.is_moving(&repo.path);
        let refusal = refusal(&all, &name);
        let enabled = refusal.is_none() && !busy;
        let create = primary_button("create", "Create branch", enabled, cx).when(enabled, |this| {
            this.on_click(cx.listener(|this, _, window, cx| this.create_branch(window, cx)))
        });
        let rows = rows(&all, &name);
        let merging = self.unfinished_merge(status);
        let owner = cx.entity().downgrade();
        let list = if rows.is_empty() {
            let text = if name.is_empty() {
                "No branches yet. The first commit creates one."
            } else {
                "No branch has this name yet."
            };
            blank(text, cx).into_any_element()
        } else {
            div()
                .relative()
                .size_full()
                .px(px(12.))
                .child(
                    uniform_list("branches", rows.len(), move |range, _, cx| {
                        range
                            .map(|ix| render_row(ix, &rows[ix], busy, merging, &owner, cx))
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
                    .pb_1()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.branch_name)
                                .cleanable(true)
                                .text_sm()
                                .aria_label("Branch name"),
                        ),
                    )
                    .child(hint(
                        create,
                        refusal.unwrap_or("Starts at the current commit and keeps your changes"),
                    )),
            )
            .child(div().flex_1().min_h_0().child(list))
            .into_any_element()
    }
}

fn render_row(
    ix: usize,
    row: &Row,
    busy: bool,
    merging: Option<&'static str>,
    owner: &WeakEntity<Gitok>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let (hover, dim) = (theme.list_hover, theme.muted_foreground);
    let branch = match row {
        Row::Group(title, count) => {
            return h_flex()
                .w_full()
                .h(px(ROW))
                .items_end()
                .px_3()
                .pb_1()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(dim)
                .child(format!("{title} ({count})"))
                .into_any_element();
        }
        Row::Branch(branch) => branch,
    };
    let elsewhere = branch.worktree.as_ref().map(|path| {
        let folder = path.file_name().unwrap_or(path.as_os_str());
        (
            format!("in {}", folder.display()),
            format!("Already in use by the worktree at {}", path.display()),
        )
    });
    let note = |text: String| {
        div()
            .id("note")
            .flex_none()
            .max_w(px(150.))
            .truncate()
            .text_size(px(11.))
            .text_color(dim)
            .child(text)
    };
    let end = if branch.is_current {
        note("current".into())
    } else if let Some((text, tip)) = elsewhere {
        hint(note(text), tip)
    } else {
        let enabled = !busy && merging.is_none();
        let (owner, target) = (owner.clone(), branch.clone());
        let switch = button("switch", "Switch", enabled, cx).when(enabled, |this| {
            this.on_click(move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    if let Some(repo) = this.selected.clone() {
                        this.act(repo, Action::Switch(target.clone()), window, cx);
                    }
                });
            })
        });
        let tip = if branch.is_remote {
            "Create a local branch that follows this one, and switch to it"
        } else {
            "Change your files to this branch"
        };
        hint(switch, merging.unwrap_or(tip))
    };
    h_flex()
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
            Icon::new(if branch.is_current {
                IconName::Check
            } else {
                IconName::GitBranch
            })
            .size(px(13.))
            .flex_none()
            .text_color(if branch.is_current {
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
                .child(branch.name.clone()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(11.))
                .text_color(dim)
                .child(format!("{}  ·  {}", branch.updated, branch.subject)),
        )
        .child(end)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn branch(name: &str, is_remote: bool) -> BranchEntry {
        BranchEntry {
            name: name.into(),
            is_remote,
            is_current: false,
            worktree: None,
            updated: String::new(),
            subject: String::new(),
        }
    }

    #[test]
    fn the_name_filters_and_must_be_new() {
        let all = [
            branch("main", false),
            branch("Fitur/a", false),
            branch("origin/fitur/b", true),
        ];
        assert_eq!(rows(&all, "").len(), 5);
        assert_eq!(
            rows(&all, "fitur"),
            [
                Row::Group("Local", 1),
                Row::Branch(all[1].clone()),
                Row::Group("Only on the remote", 1),
                Row::Branch(all[2].clone()),
            ]
        );
        assert!(refusal(&all, "").is_some());
        assert!(refusal(&all, "main").is_some());
        // Membuatnya dari commit ini akan bertabrakan dengan yang di remote.
        assert!(refusal(&all, "fitur/b").is_some());
        assert!(refusal(&all, "fitur").is_none());
    }
}
