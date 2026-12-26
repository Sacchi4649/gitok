//! `gitok --check-window`: buka jendela sungguhan, tunggu sampai isinya benar-
//! benar tergambar, lalu keluar. Dipakai CI untuk membuktikan bahwa tampilan
//! berjalan di tiap OS, yang tidak terlihat dari kompilasi.

use std::{process, thread, time::Duration};

use gpui_kit::Window;

pub(crate) const ARGUMENT: &str = "--check-window";

/// Frame pertama bisa selesai sebelum font dan ikon dimuat.
const FRAMES: usize = 5;
const TIMEOUT: Duration = Duration::from_secs(60);

/// Jendela yang tidak pernah tergambar tidak memberi galat, jadi dibatasi.
pub(crate) fn start() {
    thread::spawn(|| {
        thread::sleep(TIMEOUT);
        fail(format_args!("nothing was drawn in {TIMEOUT:?}"));
    });
}

pub(crate) fn fail(reason: impl std::fmt::Display) -> ! {
    eprintln!("Window check failed: {reason}");
    process::exit(1);
}

pub(crate) fn watch(window: &Window) {
    wait(FRAMES, window);
}

fn wait(frames: usize, window: &Window) {
    window.on_next_frame(move |window, cx| {
        if frames > 1 {
            window.refresh();
            return wait(frames - 1, window);
        }
        // Keduanya hanya diketahui di Linux.
        let graphics = window.gpu_specs().map_or_else(
            || "unknown".into(),
            |gpu| {
                format!(
                    "{} ({}, software: {})",
                    gpu.device_name, gpu.driver_info, gpu.is_software_emulated
                )
            },
        );
        println!(
            "Window drawn. Display server: {:?}. Graphics: {graphics}",
            cx.compositor_name()
        );
        cx.quit();
    });
}
