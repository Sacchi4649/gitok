//! Tampilan Gitok mengikuti Togok: palet, ukuran teks, dan jaraknya sama.
//!
//! Paletnya dipasang sebagai tema gpui-kit, jadi komponen bawaan seperti
//! scrollbar dan diff ikut memakai warna yang sama.

use std::rc::Rc;

use gpui_kit::{
    App, Window,
    component::{Theme, ThemeRegistry},
};

const THEMES: &str = include_str!("../themes/gitok.json");

pub(crate) fn init(cx: &mut App) {
    let registry = ThemeRegistry::global_mut(cx);
    registry
        .load_themes_from_str(THEMES)
        .expect("themes/gitok.json harus valid");
    let theme = |name: &str| Rc::clone(&registry.themes()[name]);
    let (light, dark) = (theme("Gitok Light"), theme("Gitok Dark"));
    Theme::update(cx, |theme| {
        theme.light_theme = light;
        theme.dark_theme = dark;
    });
}

/// Ikuti mode terang atau gelap dari sistem.
pub(crate) fn follow_system(window: &mut Window, cx: &mut App) {
    Theme::sync_system_appearance(Some(window), cx);
}
