//! Tab Branches: berpindah branch dan membuat yang baru.

use gitok_core::{BranchEntry, RepoNode};
use gpui_kit::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window,
    assets::IconName,
    component::{ActiveTheme as _, v_flex},
    div,
    prelude::FluentBuilder as _,
    px,
};

use super::{
    Gitok,
    listing::Listing,
    operations::typed,
    queue::{Action, Kind},
};
use crate::{
    components::{self, blank, button, hint, primary_button},
    theme,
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

impl Gitok {
    pub(super) fn new_branch(&self, cx: &App) -> Action {
        Action::CreateBranch(typed(&self.branch_name, cx))
    }

    pub(super) fn create_branch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.act_here(Some(self.new_branch(cx)), window, cx);
    }

    pub(super) fn render_branches(&self, repo: &RepoNode, cx: &mut Context<Self>) -> AnyElement {
        let tab = self.navigation.tab();
        let all = match &tab.listing {
            Some(Ok(Listing::Branches(all))) => all.clone(),
            Some(Err(error)) => return blank(error.to_string(), cx).into_any_element(),
            _ => return div().into_any_element(),
        };
        let name = typed(&self.branch_name, cx);
        let blocked = self.refusal(&repo.path, Kind::Checkout);
        let refusal = self.refusal_of(&repo.path, &self.new_branch(cx));
        let enabled = refusal.is_none();
        let create = primary_button("create", "Create branch", enabled, cx).when(enabled, |this| {
            this.on_click(cx.listener(|this, _, window, cx| this.create_branch(window, cx)))
        });
        let rows = rows(&all, &name);
        let owner = cx.entity().downgrade();
        let list = if rows.is_empty() {
            let text = if name.is_empty() {
                "No branches yet. The first commit creates one."
            } else {
                "No branch has this name yet."
            };
            blank(text, cx).into_any_element()
        } else {
            components::list(
                "branches",
                rows.len(),
                &tab.listing_place.scroll,
                move |ix, cx| render_row(ix, &rows[ix], blocked, &owner, cx),
            )
        };
        v_flex()
            .size_full()
            .child(
                components::entry(
                    &self.branch_name,
                    "Branch name",
                    hint(
                        create,
                        refusal.unwrap_or("Starts at the current commit and keeps your changes"),
                    ),
                )
                .pb_1(),
            )
            .child(div().flex_1().min_h_0().child(list))
            .into_any_element()
    }
}

fn render_row(
    ix: usize,
    row: &Row,
    blocked: Option<&'static str>,
    owner: &WeakEntity<Gitok>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let dim = theme.muted_foreground;
    let branch = match row {
        Row::Group(title, count) => {
            return components::counted_group(title, *count, None, cx).into_any_element();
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
            .text_size(theme::SMALL)
            .text_color(dim)
            .child(text)
    };
    let end = if branch.is_current {
        note("current".into())
    } else if let Some((text, tip)) = elsewhere {
        hint(note(text), tip)
    } else {
        let enabled = blocked.is_none();
        let (owner, target) = (owner.clone(), branch.clone());
        let switch = button("switch", "Switch", enabled, cx).when(enabled, |this| {
            this.on_click(move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    this.act_here(Some(Action::Switch(target.clone())), window, cx);
                });
            })
        });
        let tip = if branch.is_remote {
            "Create a local branch that follows this one, and switch to it"
        } else {
            "Change your files to this branch"
        };
        hint(switch, blocked.unwrap_or(tip))
    };
    let (icon, color) = match branch.is_current {
        true => (IconName::Check, theme.info),
        false => (IconName::GitBranch, dim),
    };
    components::row(ix, cx)
        .child(components::row_icon(icon, color))
        .child(components::row_name(branch.name.clone()))
        .child(components::row_facts(
            format!("{}  ·  {}", branch.updated, branch.subject),
            cx,
        ))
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
    fn the_name_filters_the_list() {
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
    }
}
