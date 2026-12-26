// Makro GPUI menyebut crate `gpui`, yang di sini disediakan oleh gpui-kit.
extern crate gpui_kit as gpui;

mod app;
mod branches;
mod changes;
mod channel;
mod check;
mod closing;
mod components;
mod dialog;
mod diff;
mod discard;
mod drafts;
mod history;
mod listing;
mod navigation;
mod operations;
mod page;
mod project;
mod queue;
mod repositories;
mod rules;
mod shortcuts;
mod stashes;
mod termination;
mod theme;
mod trash;
mod updates;
mod window;
mod worktrees;

use std::path::PathBuf;

use gpui_kit::{App, AppContext as _, QuitMode, TaskExt as _, Window};

use app::Gitok;
use shortcuts::Quit;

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
    termination::install();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        // Belum ada cara membuka jendela baru, jadi aplikasi tanpa jendela
        // tidak ada gunanya dibiarkan hidup di Dock.
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx| {
            gpui_kit::init(cx);
            theme::init(cx);
            shortcuts::install(cx);
            let window = gpui_kit::open_window(window::options(cx), cx, move |window, cx| {
                if checking {
                    check::watch(window);
                }
                let gitok = cx.new(|cx| Gitok::new(folder, window, cx));
                let owner = gitok.downgrade();
                let may_close = move |window: &mut Window, cx: &mut App| {
                    let answer = owner.update(cx, |this, cx| this.may_close(window, cx));
                    answer.unwrap_or(true)
                };
                window.on_window_should_close(cx, may_close.clone());
                let handle = window.window_handle();
                let may_quit = move |cx: &mut App| {
                    let answer = handle.update(cx, |_, window, cx| may_close(window, cx));
                    answer.unwrap_or(true)
                };
                termination::ask_first(cx, may_quit.clone());
                cx.on_action(move |_: &Quit, cx| {
                    let may_quit = may_quit.clone();
                    // Jendelanya sendiri mungkin sedang mengirim aksi ini.
                    cx.defer(move |cx| {
                        if may_quit(cx) {
                            cx.quit();
                        }
                    });
                });
                gitok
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
