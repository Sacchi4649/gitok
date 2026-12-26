//! Bentuk jendela, yang berbeda di setiap sistem.

use gpui_kit::{App, Pixels, TitlebarOptions, WindowBounds, WindowOptions, px, size};

use crate::channel;

/// Di macOS isi jendela sampai ke tepi atas, di belakang tombol jendela. Di
/// tempat lain itu akan menghilangkan tombolnya, karena yang menggambar tombol
/// adalah baris judul milik sistem.
const FILLS_TITLE_BAR: bool = cfg!(target_os = "macos");

/// Ruang kosong di atas sidebar: melewati tombol jendela, atau sejajar dengan
/// judul halaman.
pub(crate) const SIDEBAR_TOP: Pixels = if FILLS_TITLE_BAR { px(38.) } else { px(26.) };

pub(crate) fn options(cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::centered(None, size(px(900.), px(540.)), cx)),
        window_min_size: Some(size(px(800.), px(480.))),
        titlebar: Some(TitlebarOptions {
            title: Some(channel::NAME.into()),
            appears_transparent: FILLS_TITLE_BAR,
            traffic_light_position: None,
        }),
        app_id: Some(channel::BUNDLE_ID.into()),
        ..Default::default()
    }
}
