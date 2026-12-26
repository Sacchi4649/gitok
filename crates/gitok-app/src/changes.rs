//! Tab Changes: perubahan yang belum di-commit di repo atau submodule terpilih.

use std::path::{Path, PathBuf};

use gitok_core::{Area, Change, ChangeKind, Drift, RepoNode, RepoStatus};
use gpui_kit::{
    AnyElement, App, Context, Div, Entity, FontWeight, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window,
    assets::IconName,
    component::{
        ActiveTheme as _, Icon, Sizable as _, h_flex,
        input::{Textarea, TextareaState},
        scroll::Scrollbar,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px, uniform_list,
};

use crate::{
    app::Gitok,
    components::{self, Pressable as _, ROW, blank, hint, icon_button, link, row_hint},
    diff::Source,
    discard::discardable,
    queue::Action,
    repositories::drift_label,
    rules::is_ready_without_changes,
};

const DETACHED: &str = "HEAD is detached. Commits made here belong to no branch and are easy to \
                        lose, so switch to a branch before committing.";

/// Satu baris daftar. Judul grup ikut menjadi baris supaya seluruh daftar
/// bisa divirtualisasi.
#[derive(Clone, Debug, PartialEq)]
enum Row {
    Group {
        area: Area,
        count: usize,
        /// Submodule yang tertinggal dari commit yang dicatat di sini.
        outdated: Vec<PathBuf>,
        can_discard: bool,
    },
    File {
        area: Area,
        change: Change,
    },
    /// Pointer submodule; mengekliknya membuka submodule tersebut.
    Submodule {
        area: Area,
        change: Change,
        repo: PathBuf,
        note: String,
        /// Bisa dipindahkan ke commit yang dicatat di sini.
        can_update: bool,
    },
}

/// Susun daftar changes milik `repo`. `find` mencari node submodule.
fn rows<'a>(
    repo: &RepoNode,
    status: &RepoStatus,
    find: impl Fn(&Path) -> Option<&'a RepoNode>,
) -> Vec<Row> {
    let mut rows = Vec::new();
    for area in [Area::Conflicts, Area::Staged, Area::Unstaged] {
        let changes = status.changes(area);
        if changes.is_empty() {
            continue;
        }
        let submodule = |change: &Change| {
            Some(change)
                .filter(|change| change.is_submodule && area == Area::Unstaged)
                .and_then(|change| find(&repo.path.join(&change.path)))
        };
        rows.push(Row::Group {
            area,
            count: changes.len(),
            outdated: changes
                .iter()
                .filter(|change| submodule(change).is_some_and(is_outdated))
                .map(|change| change.path.clone())
                .collect(),
            can_discard: area == Area::Unstaged && !discardable(changes).is_empty(),
        });
        rows.extend(changes.iter().map(|change| {
            if !change.is_submodule {
                return Row::File {
                    area,
                    change: change.clone(),
                };
            }
            let path = repo.path.join(&change.path);
            // Selisih yang dihitung adalah index induk terhadap HEAD
            // submodule, jadi hanya berlaku untuk pointer yang belum di-stage.
            let note = if area == Area::Staged {
                "submodule".into()
            } else {
                drift_label(find(&path).and_then(|submodule| submodule.drift))
            };
            Row::Submodule {
                area,
                change: change.clone(),
                can_update: submodule(change).is_some_and(|repo| repo.status().is_some()),
                repo: path,
                note,
            }
        }));
    }
    rows
}

/// Benar bila submodule hanya tertinggal, misalnya setelah induknya di-pull
/// atau pindah branch. Submodule di sebuah branch dengan commit yang belum
/// dicatat induknya sedang dikerjakan pengguna, jadi tidak termasuk.
fn is_outdated(submodule: &RepoNode) -> bool {
    let detached = submodule.status().map(|status| status.branch.is_detached());
    match (detached, submodule.drift) {
        (Some(detached), Some(Drift { ahead, .. })) => detached || ahead == 0,
        _ => false,
    }
}

/// Ringkasan di footer.
pub(crate) fn summary(status: &RepoStatus) -> String {
    let parts = [
        (status.conflicts.len(), "in conflict"),
        (status.staged.len(), "staged"),
        (status.unstaged.len(), "not staged"),
    ]
    .into_iter()
    .filter(|(count, _)| *count > 0)
    .map(|(count, label)| format!("{count} {label}"))
    .collect::<Vec<_>>();
    if is_ready_without_changes(status) && parts.is_empty() {
        "Merge ready to commit".into()
    } else if parts.is_empty() {
        "Nothing to commit".into()
    } else {
        parts.join(", ")
    }
}

impl Gitok {
    /// Daftar perubahan dan kotak pesan commit.
    pub(crate) fn render_changes(
        &self,
        repo: &RepoNode,
        status: &RepoStatus,
        draft: &Entity<TextareaState>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let content = if status.change_count() == 0 {
            blank("No changes. Every file matches the last commit.", cx).into_any_element()
        } else {
            self.render_status(repo, status, cx)
        };
        // Pesan yang belum di-commit tetap terlihat walau perubahannya hilang.
        let shows_draft = !status.is_clean() || !draft.read(cx).value().is_empty();
        let warning = |id: &'static str, text: String| {
            let icon = Icon::new(IconName::TriangleAlert).xsmall();
            components::message(id, icon, text, cx.theme().warning, cx)
        };
        let unfinished = match status.ongoing {
            Some(ongoing) => Some(ongoing.next_step(!status.conflicts.is_empty())),
            // Rebase juga melepaskan HEAD, tetapi hanya untuk sementara.
            None => status.branch.is_detached().then(|| DETACHED.to_owned()),
        };
        v_flex()
            .size_full()
            .children(status.lock.as_ref().map(|lock| {
                let text = format!(
                    "Git was interrupted here, or is still busy. Nothing can be staged or \
                     committed until its lock is gone. If no Git command is running, delete {}, \
                     then refresh.",
                    lock.display()
                );
                warning("lock", text)
            }))
            .children(unfinished.map(|text| warning("unfinished", text)))
            .child(div().flex_1().min_h_0().child(content))
            .when(shows_draft, |this| {
                this.child(
                    div().flex_none().px_6().py_2().child(
                        Textarea::new(draft)
                            .text_sm()
                            .aria_label("Commit message")
                            .disabled(self.is_committing(&repo.path)),
                    ),
                )
            })
            .into_any_element()
    }

    fn render_status(
        &self,
        repo: &RepoNode,
        status: &RepoStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows = rows(repo, status, |path| self.project.workspace()?.find(path));
        let owner = cx.entity().downgrade();
        let tab = &self.navigation.tab;
        let opened = tab
            .file
            .as_ref()
            .map(|opened| (opened.source.clone(), opened.change.path.clone()));
        let list = div()
            .relative()
            .size_full()
            .px(px(12.))
            .child(
                uniform_list("changes", rows.len(), move |range, _, cx| {
                    range
                        .map(|ix| render_row(ix, &rows[ix], opened.as_ref(), &owner, cx))
                        .collect()
                })
                .size_full()
                .track_scroll(&tab.changes_scroll),
            )
            .child(Scrollbar::vertical(&tab.changes_scroll));
        self.render_files(list.into_any_element(), cx)
    }

    /// Pindahkan submodule ke commit yang dicatat repo terpilih.
    fn update_submodules(
        &mut self,
        paths: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(parent) = self.navigation.repo().cloned() else {
            return;
        };
        for path in paths {
            let action = Action::UpdateSubmodule {
                parent: parent.clone(),
                path: path.clone(),
            };
            // Yang berubah adalah isi submodule, jadi mengantre di sana.
            self.act(parent.join(path), action, window, cx);
        }
    }

    /// Pindahkan perubahan ke sisi lain area stage.
    fn toggle_stage(
        &mut self,
        area: Area,
        changes: Vec<Change>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(repo) = self.navigation.repo().cloned() {
            let action = match area {
                Area::Staged => Action::Unstage(changes),
                Area::Conflicts | Area::Unstaged => Action::Stage(changes),
            };
            self.act(repo, action, window, cx);
        }
    }

    fn toggle_all(&mut self, area: Area, window: &mut Window, cx: &mut Context<Self>) {
        let changes = self
            .selected_repo()
            .and_then(|repo| repo.status())
            .map(|status| status.changes(area).to_vec())
            .unwrap_or_default();
        self.toggle_stage(area, changes, window, cx);
    }
}

fn render_row(
    ix: usize,
    row: &Row,
    opened: Option<&(Source, PathBuf)>,
    owner: &WeakEntity<Gitok>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let (hover, press) = (theme.list_hover, theme.border);
    match row {
        Row::Group {
            area,
            count,
            outdated,
            can_discard,
        } => {
            let (area, owner) = (*area, owner.clone());
            let (submodules, updater) = (outdated.clone(), owner.clone());
            let discarder = owner.clone();
            let (title, all) = match area {
                Area::Conflicts => ("Conflicts", None),
                Area::Staged => ("Staged", Some("Unstage all")),
                Area::Unstaged => ("Changes", Some("Stage all")),
            };
            h_flex()
                .w_full()
                .h(px(ROW))
                .items_end()
                .justify_between()
                .pl_3()
                .pr_2()
                .pb_1()
                .text_size(px(11.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if area == Area::Conflicts {
                    theme.danger
                } else {
                    theme.muted_foreground
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(format!("{title} ({count})")),
                )
                .when(!submodules.is_empty(), |this| {
                    let update =
                        link("update", "Update submodules", cx).on_click(move |_, window, cx| {
                            let _ = updater.update(cx, |this, cx| {
                                this.update_submodules(&submodules, window, cx);
                            });
                        });
                    this.child(hint(
                        update,
                        "Move submodules that are behind to the commits recorded here",
                    ))
                })
                .when(*can_discard, |this| {
                    this.child(
                        link("discard", "Discard all", cx).on_click(move |_, window, cx| {
                            let _ = discarder.update(cx, |this, cx| this.discard_all(window, cx));
                        }),
                    )
                })
                // Konflik diselesaikan satu per satu, supaya tidak ada yang
                // terlewat dengan penanda konflik masih di dalamnya.
                .children(all.map(|label| {
                    link(label, label, cx).on_click(move |_, window, cx| {
                        let _ = owner.update(cx, |this, cx| this.toggle_all(area, window, cx));
                    })
                }))
                .into_any_element()
        }
        Row::File { area, change } => {
            let active = opened.is_some_and(|(source, path)| {
                *source == Source::Area(*area) && *path == change.path
            });
            let discard = (*area == Area::Unstaged && change.can_discard())
                .then(|| discard_button(change, owner, cx));
            let toggle = stage_button(*area, change, owner, cx);
            let (owner, area, target) = (owner.clone(), *area, change.clone());
            let line = change_line(ix, change, cx)
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .active(move |style| style.bg(press))
                .when(active, |this| this.bg(theme.muted))
                .pressable(describe(change), cx)
                .child(h_flex().flex_none().children(discard).child(toggle))
                .on_click(move |_, _, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        this.toggle_file(Source::Area(area), target.clone(), cx);
                    });
                });
            line.into_any_element()
        }
        Row::Submodule {
            area,
            change,
            repo,
            note,
            can_update,
        } => {
            let toggle = stage_button(*area, change, owner, cx);
            let update = can_update.then(|| update_button(change, owner, cx));
            let (owner, repo) = (owner.clone(), repo.clone());
            let line = change_line(ix, change, cx)
                .cursor_pointer()
                .hover(move |style| style.bg(hover))
                .active(move |style| style.bg(press))
                .pressable(format!("{}, {note}", describe(change)), cx)
                .child(
                    h_flex()
                        .flex_none()
                        .gap_1()
                        .text_size(px(11.))
                        .text_color(theme.muted_foreground)
                        .child(note.clone())
                        .child(Icon::new(IconName::ChevronRight).size(px(12.))),
                )
                .children(update)
                .child(toggle)
                .on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        // Submodule yang dihapus tidak lagi punya node.
                        if this
                            .project
                            .workspace()
                            .is_some_and(|workspace| workspace.find(&repo).is_some())
                        {
                            this.select(repo.clone(), window, cx);
                        }
                    });
                });
            line.into_any_element()
        }
    }
}

fn update_button(change: &Change, owner: &WeakEntity<Gitok>, cx: &App) -> gpui_kit::Stateful<Div> {
    let (owner, path) = (owner.clone(), change.path.clone());
    icon_button(
        "update",
        IconName::FolderSync,
        "Move to the commit recorded here",
        cx,
    )
    .on_click(move |_, window, cx| {
        // Barisnya sendiri juga bisa ditekan.
        cx.stop_propagation();
        let _ = owner.update(cx, |this, cx| {
            this.update_submodules(std::slice::from_ref(&path), window, cx);
        });
    })
}

fn discard_button(change: &Change, owner: &WeakEntity<Gitok>, cx: &App) -> gpui_kit::Stateful<Div> {
    let label = match change.kind {
        ChangeKind::Deleted => "Bring this file back",
        _ => "Discard changes",
    };
    let (owner, change) = (owner.clone(), change.clone());
    // Ditandai dengan artinya: saat daftar bergeser, tooltip tombol lama tidak
    // boleh menempel pada baris yang kini ada di tempatnya.
    icon_button(label, IconName::Undo2, label, cx).on_click(move |_, window, cx| {
        // Barisnya sendiri juga bisa ditekan.
        cx.stop_propagation();
        let _ = owner.update(cx, |this, cx| this.discard_file(&change, window, cx));
    })
}

fn stage_button(
    area: Area,
    change: &Change,
    owner: &WeakEntity<Gitok>,
    cx: &App,
) -> gpui_kit::Stateful<Div> {
    let (icon, label) = match area {
        Area::Conflicts => (IconName::Check, "Mark as resolved"),
        Area::Staged => (IconName::Minus, "Unstage"),
        Area::Unstaged => (IconName::Plus, "Stage"),
    };
    let (owner, change) = (owner.clone(), change.clone());
    icon_button(label, icon, label, cx).on_click(move |_, window, cx| {
        // Barisnya sendiri juga bisa ditekan.
        cx.stop_propagation();
        let _ = owner.update(cx, |this, cx| {
            this.toggle_stage(area, vec![change.clone()], window, cx);
        });
    })
}

/// Huruf status, lalu path dengan nama filenya ditebalkan.
pub(crate) fn change_line(ix: usize, change: &Change, cx: &App) -> gpui_kit::Stateful<Div> {
    let (letter, color) = badge(change.kind, cx);
    h_flex()
        .id(ix)
        .w_full()
        .h(px(ROW))
        .pl_3()
        .pr_2()
        .gap_3()
        .rounded_lg()
        .child(row_hint(describe(change)))
        .child(
            div()
                .flex_none()
                .w(px(8.))
                .text_size(px(11.5))
                .font_family(cx.theme().mono_font_family.clone())
                .text_color(color)
                .child(letter),
        )
        .child(components::path(
            &change.path,
            change.kind == ChangeKind::Deleted,
            cx,
        ))
}

/// Path lengkap dan apa yang terjadi padanya.
pub(crate) fn describe(change: &Change) -> String {
    let kind = match change.kind {
        ChangeKind::Added => "added",
        ChangeKind::Modified => "modified",
        ChangeKind::Deleted => "deleted",
        ChangeKind::Renamed => "renamed",
        ChangeKind::Copied => "copied",
        ChangeKind::TypeChanged => "file type changed",
        ChangeKind::Untracked => "untracked",
        ChangeKind::Conflicted => "in conflict",
    };
    let path = change.path.display();
    match &change.original {
        Some(original) => format!("{path} · {kind} from {}", original.display()),
        None => format!("{path} · {kind}"),
    }
}

/// Huruf status yang sama dengan VS Code.
fn badge(kind: ChangeKind, cx: &App) -> (&'static str, Hsla) {
    let theme = cx.theme();
    match kind {
        ChangeKind::Added => ("A", theme.green),
        ChangeKind::Modified => ("M", theme.yellow),
        ChangeKind::Deleted => ("D", theme.red),
        ChangeKind::Renamed => ("R", theme.blue),
        ChangeKind::Copied => ("C", theme.blue),
        ChangeKind::TypeChanged => ("T", theme.yellow),
        ChangeKind::Untracked => ("U", theme.green),
        ChangeKind::Conflicted => ("!", theme.red),
    }
}
