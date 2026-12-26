// Makro GPUI menyebut crate `gpui`, yang di sini disediakan oleh gpui-kit.
extern crate gpui_kit as gpui;

mod app;
mod branches;
mod changes;
mod channel;
mod check;
mod components;
mod dialog;
mod diff;
mod discard;
mod history;
mod listing;
mod operations;
mod page;
mod repositories;
mod stashes;
mod theme;
mod trash;
mod updates;
mod worktrees;

use std::path::PathBuf;

use gpui_kit::{
    AppContext as _, KeyBinding, Menu, MenuItem, QuitMode, TaskExt as _, TitlebarOptions,
    WindowBounds, WindowOptions, px, size,
};

use app::{Back, Gitok, OpenFolder, Quit, Refresh};

const USAGE: &str = "Usage: gitok [folder]";

fn main() {
    let mut arguments = std::env::args_os().skip(1).peekable();
    let checking = arguments
        .next_if(|argument| argument == check::ARGUMENT)
        .is_some();
    if checking {
        check::start();
    }
    let folder = arguments.next();
    match folder.as_ref().and_then(|argument| argument.to_str()) {
        Some("--help" | "-h") => {
            println!("{USAGE}");
            return;
        }
        Some("--version" | "-V") => {
            println!(
                "{} {} ({})",
                channel::NAME,
                env!("CARGO_PKG_VERSION"),
                channel::BUNDLE_ID
            );
            return;
        }
        _ => {}
    }
    if arguments.next().is_some() {
        eprintln!("{USAGE}");
        std::process::exit(2);
    }
    // Path absolut, supaya tidak bergantung pada direktori kerja. Bukan
    // `canonicalize`: di Windows hasilnya berawalan yang tidak dikenal git.
    let folder = folder
        .map(PathBuf::from)
        .map(|path| std::path::absolute(&path).unwrap_or(path));

    // Lebih awal dari jendela, karena bertanya pada shell butuh waktu.
    gitok_core::prepare_environment();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        // Belum ada cara membuka jendela baru, jadi aplikasi tanpa jendela
        // tidak ada gunanya dibiarkan hidup di Dock.
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::init(cx);
            let mac = cfg!(target_os = "macos");
            cx.bind_keys([
                KeyBinding::new(
                    if mac { "cmd-o" } else { "ctrl-o" },
                    OpenFolder,
                    Some("Gitok"),
                ),
                KeyBinding::new(if mac { "cmd-r" } else { "ctrl-r" }, Refresh, Some("Gitok")),
                KeyBinding::new("escape", Back, Some("Gitok")),
                KeyBinding::new(if mac { "cmd-q" } else { "ctrl-q" }, Quit, None),
                KeyBinding::new(if mac { "cmd-w" } else { "ctrl-w" }, Quit, None),
            ]);
            cx.on_action(|_: &Quit, cx| cx.quit());
            cx.set_menus([
                Menu::new(channel::NAME)
                    .items([MenuItem::action(format!("Quit {}", channel::NAME), Quit)]),
                Menu::new("File").items([
                    MenuItem::action("Open Folder…", OpenFolder),
                    MenuItem::action("Refresh", Refresh),
                ]),
            ]);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(None, size(px(900.), px(540.)), cx)),
                window_min_size: Some(size(px(800.), px(480.))),
                titlebar: Some(TitlebarOptions {
                    title: Some(channel::NAME.into()),
                    // Sidebar mengisi sampai ke atas, di belakang tombol jendela.
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                app_id: Some(channel::BUNDLE_ID.into()),
                ..Default::default()
            };
            let window = gpui_kit::open_window(options, cx, move |window, cx| {
                if checking {
                    check::watch(window);
                }
                cx.new(|cx| Gitok::new(folder, window, cx))
            });
            // Jendela yang tertutup penuh oleh aplikasi lain tidak digambar.
            cx.activate(true);
            if checking {
                cx.spawn(async move |_| {
                    if let Err(error) = window.await {
                        check::fail(error);
                    }
                })
                .detach();
            } else {
                window.detach_and_log_err(cx);
            }
        });
}
