//! Panel di sebelah daftar changes yang menampilkan isi perubahan satu file.

use std::{cell::Cell, rc::Rc};

use gitok_core::{Area, Change, Commit, Diff as Patch, GitError, Hunk};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Pixels, SharedString, Size,
    StatefulInteractiveElement as _, Styled as _, Task, Window,
    assets::IconName,
    component::{
        ActiveTheme as _, ElementExt as _,
        diff::{Diff, DiffAnnotation, DiffFile, DiffLinePosition, DiffSide, DiffState},
        h_flex,
        resizable::{h_resizable, resizable_panel},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};

use super::{Gitok, queue::Action};
use crate::{
    components::{self, ROW, blank, icon_button, link},
    platform::shortcuts,
    theme,
};

/// Asal perubahan yang diff-nya dibuka.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Source {
    Area(Area),
    Commit(Commit),
}

/// File yang diff-nya sedang dibuka, selalu milik repo terpilih.
pub(super) struct OpenedFile {
    pub(super) source: Source,
    pub(super) change: Change,
    view: Entity<DiffState>,
    /// Ukuran panel saat terakhir digambar.
    size: Rc<Cell<Size<Pixels>>>,
    /// Yang sedang tampil; `None` sampai pembacaan pertama selesai.
    shown: Option<Result<Patch, GitError>>,
    /// Bagian yang bisa di-stage atau dibuang satu per satu. `None` untuk yang
    /// baru saja ditekan, sampai isinya dibaca ulang.
    pub(super) parts: Vec<Option<Hunk>>,
    /// Alasan tidak ada diff yang bisa ditampilkan.
    note: Option<SharedString>,
    load: Task<()>,
}

fn parse(patch: &Result<Patch, GitError>) -> Result<Vec<DiffFile>, String> {
    match patch {
        Ok(Patch::Patch(patch)) => {
            let files = DiffFile::parse(patch)
                .map_err(|error| format!("This change could not be displayed. {error}"))?;
            if files.is_empty() {
                return Err("The content is the same.".into());
            }
            Ok(files)
        }
        Ok(Patch::TooLarge) => Err("This change is too large to display.".into()),
        Err(error) => Err(error.to_string()),
    }
}

impl Gitok {
    /// Buka diff sebuah file, atau tutup bila sudah terbuka.
    pub(super) fn toggle_file(&mut self, source: Source, change: Change, cx: &mut Context<Self>) {
        let shown = self.navigation.tab().file.as_ref();
        if shown.is_some_and(|opened| opened.source == source && opened.change.path == change.path)
        {
            self.close_file(cx);
            return;
        }
        self.navigation.open_file(OpenedFile {
            source,
            change,
            view: cx.new(|cx| DiffState::new([], cx)),
            size: Rc::default(),
            shown: None,
            parts: Vec::new(),
            note: None,
            load: Task::ready(()),
        });
        self.load_file(cx);
        cx.notify();
    }

    pub(super) fn close_file(&mut self, cx: &mut Context<Self>) {
        if self.navigation.close_file() {
            cx.notify();
        }
    }

    /// Cocokkan dengan status terbaru: ikuti file yang pindah antara Staged dan
    /// Changes, dan tutup bila perubahannya sudah tidak ada.
    pub(super) fn follow_file(&mut self, cx: &mut Context<Self>) {
        let Some(opened) = &self.navigation.tab().file else {
            return;
        };
        // Isi commit tidak pernah berubah.
        let Source::Area(area) = opened.source else {
            return;
        };
        let found = self
            .selected_repo()
            .and_then(|repo| repo.status())
            .and_then(|status| {
                [area, Area::Staged, Area::Unstaged, Area::Conflicts]
                    .into_iter()
                    .find_map(|area| {
                        let change = status
                            .changes(area)
                            .iter()
                            .find(|change| change.path == opened.change.path)?;
                        Some((area, change.clone()))
                    })
            });
        match (found, self.navigation.file_mut()) {
            (Some((area, change)), Some(opened)) => {
                let source = Source::Area(area);
                if opened.source != source {
                    // Bagian yang tampil masih milik sisi yang lama.
                    opened.parts.clear();
                    opened.source = source;
                }
                opened.change = change;
                self.load_file(cx);
            }
            _ => {
                self.navigation.close_file();
            }
        }
    }

    fn load_file(&mut self, cx: &mut Context<Self>) {
        let repo = self.navigation.repo().cloned();
        let (Some(repo), Some(opened)) = (repo, self.navigation.file_mut()) else {
            return;
        };
        let (source, change) = (opened.source.clone(), opened.change.clone());
        opened.load = cx.spawn(async move |this, cx| {
            let (patch, files, parts) = cx
                .background_spawn(async move {
                    let patch = match &source {
                        Source::Area(area) => gitok_core::diff(&repo, *area, &change),
                        Source::Commit(commit) => gitok_core::commit_diff(&repo, commit, &change),
                    };
                    let files = parse(&patch);
                    let parts = match (&source, &patch) {
                        (Source::Area(area), Ok(Patch::Patch(patch))) => {
                            gitok_core::hunks(*area, &change, patch)
                        }
                        _ => Vec::new(),
                    };
                    (patch, files, parts)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                if let Some(opened) = this.navigation.file_mut() {
                    opened.parts = parts.into_iter().map(Some).collect();
                    opened.show(patch, files, cx);
                    cx.notify();
                }
            });
        });
    }
}

impl OpenedFile {
    fn show(
        &mut self,
        patch: Result<Patch, GitError>,
        files: Result<Vec<DiffFile>, String>,
        cx: &mut App,
    ) {
        // Dibaca ulang setiap kali jendela aktif; bila isinya sama, posisi
        // gulir dan teks yang dipilih tidak boleh hilang.
        if self.shown.as_ref() == Some(&patch) {
            return;
        }
        self.shown = Some(patch);
        let files = match files {
            Ok(files) => {
                self.note = None;
                files
            }
            Err(note) => {
                self.note = Some(note.into());
                Vec::new()
            }
        };
        self.view.update(cx, |view, cx| {
            let line = view.top_visible_line(DiffSide::Modified);
            view.set_files(files, cx);
            if let Some(line) = line {
                view.scroll_to_line(line, cx);
            }
        });
    }
}

/// Tindakan untuk satu bagian diff.
#[derive(Clone, Copy)]
pub(super) enum PartAction {
    /// Pindahkan ke sisi lain area stage.
    Toggle,
    Discard,
}

impl Gitok {
    pub(super) fn act_on_part(
        &mut self,
        ix: usize,
        action: PartAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let repo = self.navigation.repo().cloned();
        let (Some(repo), Some(opened)) = (repo, self.navigation.file_mut()) else {
            return;
        };
        let (Source::Area(area), Some(part)) = (&opened.source, opened.parts.get_mut(ix)) else {
            return;
        };
        let change = opened.change.clone();
        let action = match (action, area) {
            (PartAction::Discard, _) => {
                if let Some(hunk) = part.clone() {
                    self.discard_part(&change, hunk, window, cx);
                }
                return;
            }
            (PartAction::Toggle, Area::Staged) => Action::UnstageHunk,
            (PartAction::Toggle, _) => Action::StageHunk,
        };
        // Diff yang baru datang sesaat kemudian; klik ganda jangan sampai
        // mengulanginya.
        if let Some(hunk) = part.take() {
            self.act(repo, action(change, hunk), window, cx);
        }
    }

    /// Diff dengan tombol di bawah setiap bagiannya.
    fn render_diff(&self, opened: &OpenedFile, cx: &Context<Self>) -> Diff {
        let files = opened.view.read(cx).files();
        let path = files.first().map(|file| file.path().clone());
        let bars = opened.parts.iter().enumerate().filter_map(|(ix, part)| {
            let part = part.as_ref()?;
            let (side, span) = if part.ends_with_deletion() {
                (DiffSide::Original, part.old)
            } else {
                (DiffSide::Modified, part.new)
            };
            let line = DiffLinePosition::new(path.clone()?, side, span.start + span.count - 1);
            Some(DiffAnnotation::line(ix, line))
        });
        let toggle = match opened.source {
            Source::Area(Area::Staged) => "Unstage this part",
            _ => "Stage this part",
        };
        let can_discard = opened.source == Source::Area(Area::Unstaged);
        let owner = cx.entity().downgrade();
        Diff::new(&opened.view)
            .header_visible(false)
            .sticky_header(false)
            // Panelnya sering sempit; baris panjang lebih baik dilipat daripada
            // digulir ke samping.
            .soft_wrap(true)
            .size_full()
            .annotations(bars.collect::<Vec<_>>())
            .render_annotation(move |bar, _, cx| {
                let ix = match bar.id() {
                    ElementId::Integer(ix) => *ix as usize,
                    _ => usize::MAX,
                };
                let button = |label: &'static str, action: PartAction| {
                    let owner = owner.clone();
                    link(label, label, cx).on_click(move |_, window, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            this.act_on_part(ix, action, window, cx);
                        });
                    })
                };
                h_flex()
                    // Tanpa ini klik di sini dianggap awal seleksi teks, dan
                    // diff merebut fokus dari dialog yang baru dibuka.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    // Komponen diff memberi jarak untuk komentar yang panjang;
                    // di sini cukup setinggi satu baris daftar.
                    .my(px(-9.))
                    .justify_end()
                    .gap_2()
                    .when(can_discard, |this| {
                        this.child(button("Discard this part", PartAction::Discard))
                    })
                    .child(button(toggle, PartAction::Toggle))
            })
    }

    /// Daftar file, dan diff di sebelahnya bila ada yang dibuka.
    pub(super) fn render_files(&self, list: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        let Some(opened) = &self.navigation.tab().file else {
            return list;
        };
        h_resizable("file")
            .child(
                resizable_panel()
                    .size(px(250.))
                    .size_range(px(160.)..px(600.))
                    .child(list),
            )
            .child(resizable_panel().child(self.render_file(opened, cx)))
            .into_any_element()
    }

    fn render_file(&self, opened: &OpenedFile, cx: &mut Context<Self>) -> AnyElement {
        let files = opened.view.read(cx).files();
        let count = |lines: fn(&DiffFile) -> usize| files.iter().map(lines).sum::<usize>();
        let (additions, deletions) = (count(DiffFile::additions), count(DiffFile::deletions));
        let theme = cx.theme();
        let content = match (&opened.note, &opened.shown) {
            (Some(note), _) => blank(note.clone(), cx).into_any_element(),
            // Hampir selalu selesai dalam sekejap; tulisan sementara hanya
            // akan berkedip.
            (None, None) => div().into_any_element(),
            (None, Some(_)) => {
                let size = opened.size.clone();
                div()
                    .size_full()
                    .child(self.render_diff(opened, cx))
                    // Diff melipat baris memakai lebar dari gambar sebelumnya,
                    // lalu minta digambar ulang selagi menggambar, dan
                    // permintaan itu dibuang GPUI. Tanpa ini diff tampak kosong
                    // sampai ada hal lain yang berubah.
                    .on_prepaint(move |bounds, window, _| {
                        if size.replace(bounds.size) != bounds.size {
                            window.on_next_frame(|window, _| window.refresh());
                        }
                    })
                    .into_any_element()
            }
        };
        v_flex()
            .size_full()
            .min_w_0()
            .border_l_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .flex_none()
                    .h(px(ROW + 6.))
                    .pl_3()
                    .pr_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(components::path(&opened.change.path, false, cx))
                    .child(
                        h_flex()
                            .flex_none()
                            .gap_1()
                            .text_size(theme::SMALL)
                            .when(additions > 0, |this| {
                                this.child(
                                    div()
                                        .text_color(theme.success)
                                        .child(format!("+{additions}")),
                                )
                            })
                            .when(deletions > 0, |this| {
                                this.child(
                                    div()
                                        .text_color(theme.danger)
                                        .child(format!("−{deletions}")),
                                )
                            }),
                    )
                    .child(
                        icon_button(
                            "close",
                            IconName::X,
                            shortcuts::with_key("Close", shortcuts::BACK),
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.close_file(cx))),
                    ),
            )
            .child(div().id("diff").flex_1().min_h_0().child(content))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::{fs, process::Command};

    use gitok_core::Workspace;

    use super::*;

    /// Ditulis git dengan kutip dan kode. Windows menolak kutip dan tab.
    #[cfg(not(windows))]
    const ODD_NAME: &str = "é \"kutip\"\t.txt";
    #[cfg(windows)]
    const ODD_NAME: &str = "é 'kutip' &.txt";

    /// Yang dihasilkan git harus bisa dibaca komponen diff, juga setelah
    /// gpui-kit dinaikkan versinya.
    #[test]
    fn patches_from_git_can_be_displayed() {
        let temp = tempfile::TempDir::new().unwrap();
        let dir = temp.path();
        let init = Command::new("git")
            .args(["init", "-q"])
            .arg(dir)
            .status()
            .unwrap();
        assert!(init.success());
        let files: [(&str, &[u8]); 7] = [
            ("biasa.txt", b"satu\ndua\n"),
            ("tanpa baris akhir.txt", b"satu"),
            ("kosong", b""),
            ("biner", &[0, 159, 146, 150]),
            ("bukan-utf8.txt", &[b'a', 0xff, b'\n']),
            (ODD_NAME, b"x\r\ny\r\n"),
            ("-u", b"--- a/x\n+++ b/x\n@@ -1 +1 @@\n"),
        ];
        for (name, content) in files {
            fs::write(dir.join(name), content).unwrap();
        }
        let workspace = Workspace::open(dir).unwrap();
        let changes = &workspace.root().status().unwrap().unstaged;
        assert_eq!(changes.len(), files.len());
        for change in changes {
            let patch = gitok_core::diff(dir, Area::Unstaged, change);
            let files = parse(&patch).unwrap_or_else(|note| panic!("{change:?}: {note}"));
            assert_eq!(files.len(), 1, "{change:?}");
            assert_eq!(files[0].deletions(), 0);
            let lines = match change.path.to_str().unwrap() {
                "kosong" | "biner" => 0,
                "-u" => 3,
                "biasa.txt" | ODD_NAME => 2,
                _ => 1,
            };
            assert_eq!(files[0].additions(), lines, "{change:?}");
        }
    }
}
