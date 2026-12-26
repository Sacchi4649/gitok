//! Pintasan keyboard, menu, dan petunjuknya di tombol. Semuanya memakai daftar
//! yang sama, supaya yang tertulis selalu yang berlaku.

use gpui_kit::{App, KeyBinding, Keystroke, Menu, MenuItem, component::kbd::Kbd};

use crate::channel;

gpui_kit::actions!(
    gitok,
    [
        OpenPalette,
        OpenFolder,
        Refresh,
        Commit,
        Back,
        SelectNext,
        SelectPrevious,
        OpenSettings,
        Quit
    ]
);

/// Tempat pintasan selain Quit berlaku, yaitu di luar dialog.
pub(crate) const CONTEXT: &str = "Gitok";
/// Tombol panah milik kotak teks dan diff tetap untuk mereka.
const LISTS: &str = "Gitok && !Input && !Diff";

pub(crate) const PALETTE: &str = key("cmd-k", "ctrl-k");
pub(crate) const OPEN_FOLDER: &str = key("cmd-o", "ctrl-o");
pub(crate) const REFRESH: &str = key("cmd-r", "ctrl-r");
pub(crate) const COMMIT: &str = key("cmd-enter", "ctrl-enter");
pub(crate) const BACK: &str = "escape";
pub(crate) const SETTINGS: &str = key("cmd-,", "ctrl-,");

const fn key(mac: &'static str, other: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        mac
    } else {
        other
    }
}

fn bindings() -> [KeyBinding; 10] {
    [
        KeyBinding::new(PALETTE, OpenPalette, Some(CONTEXT)),
        KeyBinding::new(OPEN_FOLDER, OpenFolder, Some(CONTEXT)),
        KeyBinding::new(REFRESH, Refresh, Some(CONTEXT)),
        KeyBinding::new(COMMIT, Commit, Some(CONTEXT)),
        KeyBinding::new(BACK, Back, Some(CONTEXT)),
        KeyBinding::new("down", SelectNext, Some(LISTS)),
        KeyBinding::new("up", SelectPrevious, Some(LISTS)),
        KeyBinding::new(SETTINGS, OpenSettings, Some(CONTEXT)),
        KeyBinding::new(key("cmd-q", "ctrl-q"), Quit, None),
        KeyBinding::new(key("cmd-w", "ctrl-w"), Quit, None),
    ]
}

pub(crate) fn install(cx: &mut App) {
    cx.bind_keys(bindings());
    cx.set_menus([
        Menu::new(channel::NAME).items([
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::separator(),
            MenuItem::action(format!("Quit {}", channel::NAME), Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("Command Palette…", OpenPalette),
            MenuItem::action("Open Folder…", OpenFolder),
            MenuItem::action("Refresh", Refresh),
        ]),
        Menu::new("Repository").items([MenuItem::action("Commit", Commit)]),
    ]);
}

/// Sebutan `key` di sistem ini, misalnya "⌘R" atau "Ctrl+R".
pub(crate) fn label(key: &'static str) -> String {
    match key {
        // Simbolnya di macOS, "⎋", jarang dikenal.
        BACK => "Esc".into(),
        _ => match Keystroke::parse(key) {
            Ok(stroke) => Kbd::format(&stroke),
            Err(_) => key.into(),
        },
    }
}

/// Petunjuk tombol yang juga punya pintasan, misalnya "Close (Esc)".
pub(crate) fn with_key(text: &str, key: &'static str) -> String {
    format!("{text} ({})", label(key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_named_as_on_this_system() {
        let (refresh, commit) = if cfg!(target_os = "macos") {
            ("⌘R", "⌘⏎")
        } else {
            ("Ctrl+R", "Ctrl+Enter")
        };
        assert_eq!(
            label(PALETTE),
            if cfg!(target_os = "macos") {
                "⌘K"
            } else {
                "Ctrl+K"
            }
        );
        assert_eq!(label(REFRESH), refresh);
        assert_eq!(label(COMMIT), commit);
        assert_eq!(with_key("Close", BACK), "Close (Esc)");
        // Nama tombol yang salah baru ketahuan saat daftarnya dibuat.
        bindings();
    }
}
