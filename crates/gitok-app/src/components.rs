//! Bagian kecil yang dipakai di beberapa tempat, sepadan dengan milik Togok.
//! Tidak tahu apa-apa tentang keadaan aplikasi.

use std::path::Path;

use gpui_kit::{
    AnyElement, App, Div, ElementId, Entity, FontWeight, Hsla, InteractiveElement as _,
    IntoElement, ParentElement as _, Role, SharedString, Stateful, StatefulInteractiveElement,
    Styled, UniformListScrollHandle,
    assets::IconName,
    component::{
        ActiveTheme as _, Icon, h_flex,
        input::{Input, InputState},
        scroll::Scrollbar,
        tooltip::Tooltip,
    },
    div,
    prelude::FluentBuilder as _,
    px, uniform_list, white,
};

/// Tinggi baris di sidebar dan daftar.
pub(crate) const ROW: f32 = 26.;

/// Bisa ditekan dengan mouse maupun keyboard. Garis fokus hanya muncul saat
/// berpindah dengan Tab.
pub(crate) trait Pressable: StatefulInteractiveElement {
    fn pressable(self, label: impl Into<SharedString>, cx: &App) -> Self {
        let ring = cx.theme().ring;
        self.role(Role::Button)
            .aria_label(label)
            .tab_index(0)
            .focus_visible(move |style| style.border_1().border_color(ring))
    }

    /// Seperti [`Self::pressable`], untuk [`row`] yang bisa dibuka.
    fn pressable_row(self, label: impl Into<SharedString>, cx: &App) -> Self
    where
        Self: Styled,
    {
        let press = cx.theme().border;
        self.cursor_pointer()
            .active(move |style| style.bg(press))
            .pressable(label, cx)
    }
}

impl<E: StatefulInteractiveElement> Pressable for E {}

/// Bentuk [`button`] dan [`choice`], tanpa warna.
fn small_button(id: impl Into<ElementId>, label: SharedString) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .px_2()
        .py(px(2.))
        .rounded_md()
        .border_1()
        .text_size(px(11.5))
        .whitespace_nowrap()
        .child(label)
}

/// Tombol biasa.
pub(crate) fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    enabled: bool,
    cx: &App,
) -> Stateful<Div> {
    let label = label.into();
    let theme = cx.theme();
    let (fill, line) = (theme.secondary, theme.border);
    let button = small_button(id, label.clone()).bg(fill).border_color(fill);
    if enabled {
        button
            .cursor_pointer()
            .hover(move |style| style.border_color(line).bg(line))
            .active(|style| style.opacity(0.65))
            .pressable(label, cx)
    } else {
        button.opacity(0.45)
    }
}

/// Satu dari beberapa pilihan yang berdampingan. Yang terpilih tetap berwarna
/// saat ditunjuk.
pub(crate) fn choice(label: &'static str, is_chosen: bool, cx: &App) -> Stateful<Div> {
    if !is_chosen {
        return button(label, label, true, cx).aria_selected(false);
    }
    let theme = cx.theme();
    let ring = theme.foreground;
    small_button(label, label.into())
        .bg(theme.primary)
        .border_color(theme.primary)
        .text_color(theme.primary_foreground)
        .cursor_pointer()
        .pressable(label, cx)
        .focus_visible(move |style| style.border_color(ring))
        .aria_selected(true)
}

/// Tombol untuk tindakan utama sebuah halaman.
pub(crate) fn primary_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    enabled: bool,
    cx: &App,
) -> Stateful<Div> {
    let label = label.into();
    let theme = cx.theme();
    let button = div()
        .id(id)
        .flex_none()
        .px_3()
        .py(px(3.))
        .rounded_md()
        .border_1()
        .border_color(theme.primary)
        .bg(theme.primary)
        .text_sm()
        .text_color(theme.primary_foreground)
        .font_weight(FontWeight::SEMIBOLD)
        .whitespace_nowrap();
    if enabled {
        let ring = theme.foreground;
        button
            .cursor_pointer()
            .hover(|style| style.opacity(0.88))
            .active(|style| style.opacity(0.75))
            .pressable(label.clone(), cx)
            .focus_visible(move |style| style.border_color(ring))
            .child(label)
    } else {
        button.opacity(0.4).child(label)
    }
}

pub(crate) fn hint(element: Stateful<Div>, text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    element.tooltip(move |window, cx| Tooltip::new(text.clone()).build(window, cx))
}

/// Daftar panjang beserta scrollbar-nya. Hanya baris yang terlihat yang dibuat.
pub(crate) fn list(
    id: &'static str,
    count: usize,
    scroll: &UniformListScrollHandle,
    row: impl Fn(usize, &App) -> AnyElement + 'static,
) -> AnyElement {
    div()
        .relative()
        .size_full()
        .px(px(12.))
        .child(
            uniform_list(id, count, move |range, _, cx| {
                range.map(|ix| row(ix, cx)).collect()
            })
            .size_full()
            .track_scroll(scroll),
        )
        .child(Scrollbar::vertical(scroll))
        .into_any_element()
}

/// Judul kelompok di dalam daftar.
pub(crate) fn group(title: impl Into<SharedString>, cx: &App) -> Div {
    h_flex()
        .w_full()
        .h(px(ROW))
        .items_end()
        .pl_3()
        .pr_2()
        .pb_1()
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(cx.theme().muted_foreground)
        .child(div().flex_1().min_w_0().truncate().child(title.into()))
}

/// Kerangka baris daftar.
pub(crate) fn row(ix: usize, cx: &App) -> Stateful<Div> {
    let hover = cx.theme().list_hover;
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
}

pub(crate) fn row_icon(icon: IconName, color: Hsla) -> Icon {
    Icon::new(icon).size(px(13.)).flex_none().text_color(color)
}

pub(crate) fn row_name(name: impl Into<SharedString>) -> Div {
    div()
        .flex_none()
        .max_w_1_2()
        .truncate()
        .font_weight(FontWeight::MEDIUM)
        .child(name.into())
}

/// Keterangan setelah nama, yang mengisi sisa baris.
pub(crate) fn row_facts(facts: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .truncate()
        .text_size(px(11.))
        .text_color(cx.theme().muted_foreground)
        .child(facts.into())
}

/// Kotak isian dan tombol yang memakai isinya, di atas sebuah daftar.
pub(crate) fn entry(
    input: &Entity<InputState>,
    label: &'static str,
    button: impl IntoElement,
) -> Div {
    h_flex()
        .flex_none()
        .px_6()
        .gap_2()
        .child(
            div().flex_1().min_w_0().child(
                Input::new(input)
                    .cleanable(true)
                    .text_sm()
                    .aria_label(label),
            ),
        )
        .child(button)
}

/// Tooltip untuk baris daftar, dipasang sebagai isi pertamanya.
///
/// Baris ditandai dengan posisinya supaya fokus keyboard bertahan saat daftar
/// bergeser. Tooltipnya ditandai dengan isinya, supaya tidak menempel pada
/// baris lain yang kini ada di tempat itu.
pub(crate) fn row_hint(text: impl Into<SharedString>) -> Stateful<Div> {
    let text = text.into();
    hint(div().id(text.clone()).absolute().inset_0(), text)
}

/// Tambahkan jumlah yang akan kena ke tombol utama, misalnya "Commit 3".
pub(crate) fn counted(button: Stateful<Div>, count: usize) -> Stateful<Div> {
    button
        .flex()
        .items_center()
        .gap(px(6.))
        .when(count > 0, |this| {
            this.child(
                div()
                    .flex_none()
                    .min_w(px(16.))
                    .px(px(4.))
                    .rounded_full()
                    .bg(white().opacity(0.24))
                    .text_center()
                    .text_size(px(10.))
                    .line_height(px(15.))
                    .child(count.to_string()),
            )
        })
}

/// Tombol ikon di ujung baris. Redup sampai disorot, supaya daftar yang
/// panjang tetap mudah dibaca.
pub(crate) fn icon_button(
    id: impl Into<ElementId>,
    icon: IconName,
    label: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let label = label.into();
    let theme = cx.theme();
    let (fill, bright) = (theme.border, theme.foreground);
    let button = div()
        .id(id)
        .flex_none()
        .p(px(2.))
        .rounded_md()
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .text_color(theme.muted_foreground)
        .cursor_pointer()
        .hover(move |style| style.bg(fill).text_color(bright))
        .active(|style| style.opacity(0.65))
        .pressable(label.clone(), cx)
        .child(Icon::new(icon).size(px(14.)));
    hint(button, label)
}

/// Tindakan kecil berupa tulisan saja.
pub(crate) fn link(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    cx: &App,
) -> Stateful<Div> {
    let label = label.into();
    let theme = cx.theme();
    let bright = theme.foreground;
    div()
        .id(id)
        .flex_none()
        .px_1()
        .rounded_sm()
        .text_size(px(11.))
        .font_weight(FontWeight::NORMAL)
        .text_color(theme.muted_foreground)
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |style| style.text_color(bright))
        .pressable(label.clone(), cx)
        .child(label)
}

/// Kotak pesan di bawah judul halaman. Pesan git bisa panjang, jadi isinya
/// bergulir daripada mendorong daftar keluar layar.
pub(crate) fn message(
    id: impl Into<ElementId>,
    icon: impl IntoElement,
    text: impl Into<SharedString>,
    color: Hsla,
    cx: &App,
) -> AnyElement {
    message_with(id, icon, text, color, None, cx)
}

/// Seperti [`message`], dengan tombol di ujungnya.
pub(crate) fn message_with(
    id: impl Into<ElementId>,
    icon: impl IntoElement,
    text: impl Into<SharedString>,
    color: Hsla,
    end: Option<AnyElement>,
    cx: &App,
) -> AnyElement {
    let text = text.into();
    h_flex()
        .flex_none()
        .items_start()
        .mx_6()
        .mb_2()
        .px_3()
        .py_2()
        .gap_2()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .text_sm()
        .child(div().flex_none().pt(px(2.)).text_color(color).child(icon))
        .child(
            div()
                .id(id)
                .role(Role::Alert)
                .aria_label(text.clone())
                .flex_1()
                .min_w_0()
                .max_h(px(140.))
                .overflow_y_scroll()
                .child(text),
        )
        .children(end)
        .into_any_element()
}

/// Keterangan di tengah halaman yang tidak punya isi.
pub(crate) fn blank(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .w_full()
        .px_6()
        .py_12()
        .text_center()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

/// Path dengan nama terakhir ditebalkan. Bila sempit, foldernya yang
/// dipotong, bukan namanya.
pub(crate) fn path(path: &Path, struck: bool, cx: &App) -> Div {
    let name = path
        .file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned();
    let folder = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(|parent| format!("{}/", parent.display()));
    h_flex()
        .flex_1()
        .min_w_0()
        .text_sm()
        .when_some(folder, |this, folder| {
            this.child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .child(folder),
            )
        })
        .child(
            div()
                .flex_none()
                .max_w_full()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .when(struck, |this| this.line_through())
                .child(name),
        )
}
