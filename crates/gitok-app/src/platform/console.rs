//! Konsol induk, supaya `--version` dan `--help` tetap terlihat di terminal.
//!
//! Executable Windows memakai subsystem GUI agar tidak muncul jendela hitam.
//! Tanpa menempel ke konsol induk, keluaran CLI hilang bila dijalankan dari
//! cmd atau PowerShell tanpa pengalihan.

#[cfg(windows)]
pub(crate) fn attach_parent() {
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};

    // Gagal bila induk tidak punya konsol, misalnya saat dibuka dari Explorer.
    let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

#[cfg(not(windows))]
pub(crate) fn attach_parent() {}
