//! Tab History: daftar commit, dan isi satu commit.

use std::sync::Arc;

use gitok_core::{Change, Commit, CommitDetails, GitError, Log, Ref, RefKind, Stash};
use gpui_kit::{
    AnyElement, App, AppContext as _, ClipboardItem, Context, Div, FontWeight,
    InteractiveElement as _, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, Task, UniformListScrollHandle, WeakEntity,
    assets::IconName,
    component::{ActiveTheme as _, Icon, h_flex, scroll::Scrollbar, v_flex},
    div,
    prelude::FluentBuilder as _,
    px, uniform_list,
};

use crate::{
    app::Gitok,
    changes::{change_line, describe},
    components::{Pressable as _, ROW, blank, hint, icon_button, link},
    diff::Source,
    listing::{LOG_STEP, Listing},
    shortcuts, stashes,
};

/// Nama branch dan tag yang muat di satu baris; sisanya ada di tooltip.
const REFS: usize = 2;

/// Satu baris daftar. Tanggal ikut menjadi baris supaya seluruh daftar bisa
/// divirtualisasi.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum HistoryRow {
    Day(String),
    Commit(Commit),
    More,
}

pub(crate) struct OpenedCommit {
    pub(crate) commit: Commit,
    /// Commit ini adalah isi sebuah stash.
    pub(crate) stash: Option<Stash>,
    /// `None` sampai selesai dibaca.
    pub(crate) details: Option<Result<CommitDetails, GitError>>,
    _load: Task<()>,
}

pub(crate) fn rows(log: Log) -> Vec<HistoryRow> {
    let mut rows = Vec::with_capacity(log.commits.len() + 1);
    let mut day = String::new();
    for commit in log.commits {
        if commit.day != day {
            day.clone_from(&commit.day);
            rows.push(HistoryRow::Day(day.clone()));
        }
        rows.push(HistoryRow::Commit(commit));
    }
    if log.has_more {
        rows.push(HistoryRow::More);
    }
    rows
}

impl Gitok {
    pub(crate) fn open_stash(&mut self, stash: Stash, cx: &mut Context<Self>) {
        self.open_details(stash.commit.clone(), Some(stash), cx);
    }

    fn open_details(&mut self, commit: Commit, stash: Option<Stash>, cx: &mut Context<Self>) {
        let Some(repo) = self.navigation.repo().cloned() else {
            return;
        };
        let (target, source) = (commit.clone(), stash.clone());
        let load = cx.spawn(async move |this, cx| {
            let details = cx
                .background_spawn(async move {
                    match source {
                        Some(stash) => gitok_core::stash_details(&repo, &stash),
                        None => gitok_core::details(&repo, &target),
                    }
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(opened) = &mut this.navigation.tab.commit {
                    opened.details = Some(details);
                    cx.notify();
                }
            });
        });
        let tab = &mut self.navigation.tab;
        tab.file = None;
        tab.commit_scroll = UniformListScrollHandle::new();
        tab.commit = Some(OpenedCommit {
            commit,
            stash,
            details: None,
            _load: load,
        });
        cx.notify();
    }

    fn show_more_history(&mut self, cx: &mut Context<Self>) {
        self.navigation.tab.log_limit += LOG_STEP;
        self.load_listing(cx);
    }

    pub(crate) fn render_history(&self, cx: &mut Context<Self>) -> AnyElement {
        let tab = &self.navigation.tab;
        if let Some(opened) = &tab.commit {
            return self.render_commit(opened, cx);
        }
        let rows = match &tab.listing {
            Some(Ok(Listing::History { rows, .. })) => rows.clone(),
            Some(Err(error)) => return blank(error.to_string(), cx).into_any_element(),
            _ => return div().into_any_element(),
        };
        if rows.is_empty() {
            return blank("No commits yet.", cx).into_any_element();
        }
        let owner = cx.entity().downgrade();
        div()
            .relative()
            .size_full()
            .px(px(12.))
            .child(
                uniform_list("history", rows.len(), move |range, _, cx| {
                    range
                        .map(|ix| render_row(ix, &rows[ix], &owner, cx))
                        .collect()
                })
                .size_full()
                .track_scroll(&tab.listing_scroll),
            )
            .child(Scrollbar::vertical(&tab.listing_scroll))
            .into_any_element()
    }

    /// Isi satu commit: pesannya, lalu file yang berubah.
    pub(crate) fn render_commit(
        &self,
        opened: &OpenedCommit,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let commit = &opened.commit;
        let content = match &opened.details {
            None => div().into_any_element(),
            Some(Err(error)) => blank(error.to_string(), cx).into_any_element(),
            Some(Ok(details)) if details.changes.is_empty() => {
                blank("No files were changed.", cx).into_any_element()
            }
            Some(Ok(details)) => {
                let list = self.render_commit_files(commit, &details.changes, cx);
                self.render_files(list, cx)
            }
        };
        let body = match &opened.details {
            Some(Ok(details)) if !details.body.is_empty() => Some(details.body.clone()),
            _ => None,
        };
        let dim = cx.theme().muted_foreground;
        let date = format!("{} {}", commit.day, commit.time);
        let (title, facts) = match &opened.stash {
            Some(stash) => (stashes::title(stash), vec![stashes::origin(stash), date]),
            None => {
                let mut facts = vec![commit.author.clone(), date];
                if commit.is_merge() {
                    facts.push("merge, compared to the branch it went into".into());
                }
                (commit.subject.clone(), facts)
            }
        };
        let buttons = opened
            .stash
            .as_ref()
            .map(|stash| self.render_stash_buttons(stash, cx));
        let oid = commit.oid.clone();
        let copy = link("copy", commit.short_oid().to_owned(), cx)
            .font_family(cx.theme().mono_font_family.clone())
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(oid.clone()));
            });
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .flex_none()
                    .items_start()
                    .pl(px(16.))
                    .pr_6()
                    .pb_2()
                    .gap_2()
                    .child(
                        icon_button(
                            "back",
                            IconName::ArrowLeft,
                            shortcuts::with_key("Back to the list", shortcuts::BACK),
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.close_commit(cx))),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(title),
                                    )
                                    .children(commit.refs.iter().map(|item| chip(item, cx))),
                            )
                            .child(
                                h_flex()
                                    .gap_1()
                                    .text_size(px(11.))
                                    .text_color(dim)
                                    .child(div().min_w_0().truncate().child(facts.join("  ·  ")))
                                    .child("·")
                                    .child(hint(copy, "Copy the full hash")),
                            )
                            .children(body.map(|body| {
                                div()
                                    .id("body")
                                    .pt_1()
                                    .max_h(px(110.))
                                    .overflow_y_scroll()
                                    .text_size(px(12.))
                                    .child(body)
                            })),
                    )
                    .children(buttons),
            )
            .child(div().flex_1().min_h_0().child(content))
            .into_any_element()
    }

    fn render_commit_files(
        &self,
        commit: &Commit,
        changes: &[Change],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let changes = Arc::new(changes.to_vec());
        let source = Source::Commit(commit.clone());
        let tab = &self.navigation.tab;
        let active = tab.file.as_ref().map(|opened| opened.change.path.clone());
        let owner = cx.entity().downgrade();
        div()
            .relative()
            .size_full()
            .px(px(12.))
            .child(
                uniform_list("commit-files", changes.len(), move |range, _, cx| {
                    let theme = cx.theme();
                    let (hover, press, fill) = (theme.list_hover, theme.border, theme.muted);
                    range
                        .map(|ix| {
                            let change = &changes[ix];
                            let (owner, source) = (owner.clone(), source.clone());
                            let target = change.clone();
                            let line = change_line(ix, change, cx)
                                .cursor_pointer()
                                .hover(move |style| style.bg(hover))
                                .active(move |style| style.bg(press))
                                .when(active.as_ref() == Some(&change.path), |this| this.bg(fill))
                                .pressable(describe(change), cx)
                                .on_click(move |_, _, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.toggle_file(source.clone(), target.clone(), cx);
                                    });
                                });
                            line.into_any_element()
                        })
                        .collect()
                })
                .size_full()
                .track_scroll(&tab.commit_scroll),
            )
            .child(Scrollbar::vertical(&tab.commit_scroll))
            .into_any_element()
    }
}

fn render_row(ix: usize, row: &HistoryRow, owner: &WeakEntity<Gitok>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (hover, press, dim) = (theme.list_hover, theme.border, theme.muted_foreground);
    let commit = match row {
        HistoryRow::Commit(commit) => commit,
        HistoryRow::Day(day) => {
            return h_flex()
                .w_full()
                .h(px(ROW))
                .items_end()
                .px_3()
                .pb_1()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(dim)
                .child(day.clone())
                .into_any_element();
        }
        HistoryRow::More => {
            let owner = owner.clone();
            return h_flex()
                .w_full()
                .h(px(ROW))
                .px_2()
                .child(
                    link("more", "Show older commits", cx).on_click(move |_, _, cx| {
                        let _ = owner.update(cx, |this, cx| this.show_more_history(cx));
                    }),
                )
                .into_any_element();
        }
    };
    let (owner, target) = (owner.clone(), commit.clone());
    let names = commit.refs.iter().map(|item| item.name.as_str());
    let tip = [commit.short_oid(), &commit.author]
        .into_iter()
        .chain(names)
        .collect::<Vec<_>>()
        .join("  ·  ");
    let hidden = commit.refs.len().saturating_sub(REFS);
    let line = h_flex()
        .id(ix)
        .w_full()
        .h(px(ROW))
        .pl_3()
        // Scrollbar muncul di atas tepi kanan daftar.
        .pr_5()
        .gap_3()
        .rounded_lg()
        .text_sm()
        .cursor_pointer()
        .hover(move |style| style.bg(hover))
        .active(move |style| style.bg(press))
        .pressable(
            format!("{}, {}, {}", commit.subject, commit.author, commit.time),
            cx,
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .when(commit.is_merge(), |this| this.text_color(dim))
                .child(commit.subject.clone()),
        )
        .when(!commit.refs.is_empty(), |this| {
            this.child(
                h_flex()
                    .flex_none()
                    .gap_1()
                    .children(commit.refs.iter().take(REFS).map(|item| chip(item, cx)))
                    .when(hidden > 0, |this| {
                        this.child(
                            div()
                                .text_size(px(10.))
                                .text_color(dim)
                                .child(format!("+{hidden}")),
                        )
                    }),
            )
        })
        .child(
            div()
                .flex_none()
                .w(px(96.))
                .truncate()
                .text_size(px(11.))
                .text_color(dim)
                .child(commit.author.clone()),
        )
        .child(
            div()
                .flex_none()
                .w(px(34.))
                .text_right()
                .text_size(px(11.))
                .text_color(dim)
                .child(commit.time.clone()),
        )
        .on_click(move |_, _, cx| {
            let _ = owner.update(cx, |this, cx| this.open_details(target.clone(), None, cx));
        });
    hint(line, tip).into_any_element()
}

/// Nama branch atau tag di sebelah commit yang ditunjuknya.
fn chip(item: &Ref, cx: &App) -> Div {
    let theme = cx.theme();
    let (icon, color) = match item.kind {
        RefKind::Head => (IconName::GitBranch, theme.primary),
        RefKind::Branch => (IconName::GitBranch, theme.muted_foreground),
        RefKind::Remote => (IconName::Cloud, theme.muted_foreground),
        RefKind::Tag => (IconName::Tag, theme.yellow),
    };
    h_flex()
        .flex_none()
        .max_w(px(130.))
        .px(px(5.))
        .gap(px(3.))
        .rounded_sm()
        .bg(theme.secondary)
        .text_size(px(10.))
        .line_height(px(15.))
        .font_weight(FontWeight::NORMAL)
        .text_color(color)
        .child(Icon::new(icon).size(px(10.)).flex_none())
        .child(div().min_w_0().truncate().child(item.name.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commits_are_grouped_by_day() {
        let commit = |oid: &str, day: &str| Commit {
            oid: oid.into(),
            parents: Vec::new(),
            author: "Tes".into(),
            day: day.into(),
            time: "10:00".into(),
            refs: Vec::new(),
            subject: String::new(),
        };
        let (a, b, c) = (
            commit("a", "2 Jan"),
            commit("b", "2 Jan"),
            commit("c", "1 Jan"),
        );
        let log = Log {
            commits: vec![a.clone(), b.clone(), c.clone()],
            has_more: true,
        };
        assert_eq!(
            rows(log),
            [
                HistoryRow::Day("2 Jan".into()),
                HistoryRow::Commit(a),
                HistoryRow::Commit(b),
                HistoryRow::Day("1 Jan".into()),
                HistoryRow::Commit(c),
                HistoryRow::More,
            ]
        );
        assert!(rows(Log::default()).is_empty());
    }
}
