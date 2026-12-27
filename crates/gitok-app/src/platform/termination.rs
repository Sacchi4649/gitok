//! Permintaan keluar dari luar aplikasi: Quit di Dock, logout, dan mematikan
//! Mac. macOS tidak mengirimnya sebagai aksi menu, dan GPUI tidak punya cara
//! menolaknya, sehingga aplikasi akan mati di tengah pekerjaan.

pub(crate) use system::{ask_first, install};

/// Di sistem lain, permintaan keluar sampai sebagai penutupan jendela.
#[cfg(not(target_os = "macos"))]
mod system {
    use gpui_kit::App;

    pub(crate) fn install() {}

    pub(crate) fn ask_first(_: &App, _: impl Fn(&mut App) -> bool + 'static) {}
}

#[cfg(target_os = "macos")]
mod system {
    use std::{cell::OnceCell, mem, ptr};

    use gpui_kit::App;
    use objc2::{
        ffi,
        runtime::{AnyClass, AnyObject, Imp, Sel},
        sel,
    };

    /// Milik GPUI, didaftarkan saat program dimuat.
    const DELEGATE: &std::ffi::CStr = c"GPUIApplicationDelegate";

    thread_local! {
        static MAY_QUIT: OnceCell<Box<dyn Fn() -> bool>> = const { OnceCell::new() };
    }

    /// Dipanggil sebelum aplikasinya dibuat, karena macOS mencatat kemampuan
    /// delegate satu kali saja.
    pub(crate) fn install() {
        let installed = try_install();
        debug_assert!(installed, "Could not defer Quit from the Dock");
    }

    fn try_install() -> bool {
        type Method = extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> usize;
        let Some(class) = AnyClass::get(DELEGATE) else {
            return false;
        };
        // SAFETY: tanda tangan `should_terminate` sama dengan yang tertulis di
        // "Q@:@", yaitu yang diminta `applicationShouldTerminate:`. Kelasnya
        // tidak pernah dilepas.
        unsafe {
            let method = mem::transmute::<Method, Imp>(should_terminate);
            ffi::class_addMethod(
                ptr::from_ref(class).cast_mut(),
                sel!(applicationShouldTerminate:),
                method,
                c"Q@:@".as_ptr(),
            )
            .as_bool()
        }
    }

    /// `may_quit` menjawab setiap permintaan sesudah ini.
    pub(crate) fn ask_first(cx: &App, may_quit: impl Fn(&mut App) -> bool + 'static) {
        let cx = cx.to_async();
        let ask = Box::new(move || cx.update(&may_quit));
        MAY_QUIT.with(|slot| drop(slot.set(ask)));
    }

    extern "C-unwind" fn should_terminate(_: &AnyObject, _: Sel, _: *mut AnyObject) -> usize {
        /// `NSTerminateCancel` dan `NSTerminateNow`.
        const REPLIES: [usize; 2] = [0, 1];
        let may_quit = MAY_QUIT.with(|slot| slot.get().is_none_or(|ask| ask()));
        REPLIES[usize::from(may_quit)]
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// Nama kelasnya bisa berubah saat GPUI diperbarui.
        #[test]
        fn the_delegate_can_refuse_to_quit() {
            assert!(try_install());
            let class = AnyClass::get(DELEGATE).unwrap();
            assert!(class.responds_to(sel!(applicationShouldTerminate:)));
        }
    }
}
