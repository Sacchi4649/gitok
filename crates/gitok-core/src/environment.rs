//! PATH milik shell pengguna.
//!
//! Aplikasi yang dibuka dari Finder atau Dock hanya mendapat PATH bawaan
//! sistem. Git LFS, GPG, dan program yang dipanggil hook biasanya terpasang di
//! luar itu, sehingga git gagal padahal di terminal berjalan. PATH yang benar
//! hanya diketahui oleh shell login pengguna.

use std::{
    ffi::{OsStr, OsString},
    io::Read as _,
    process::{Command, Stdio},
    sync::{OnceLock, mpsc},
    thread,
    time::Duration,
};

/// Shell yang macet tidak boleh menahan aplikasi.
const TIMEOUT: Duration = Duration::from_secs(5);
/// Pembatas, karena file konfigurasi shell boleh mencetak apa saja.
const MARKER: &str = "__GITOK_PATH__";

static PATH: OnceLock<Option<OsString>> = OnceLock::new();

/// Mulai mencari PATH di latar belakang, supaya sudah siap saat dibutuhkan.
pub fn prepare() {
    thread::spawn(path);
}

/// Aplikasi yang dibuka dari Finder atau Dock tidak mendapat `TERM`.
pub(crate) fn in_terminal() -> bool {
    std::env::var_os("TERM").is_some()
}

/// `None` bila PATH proses ini sudah benar atau shell tidak bisa ditanya.
pub(crate) fn path() -> Option<&'static OsStr> {
    PATH.get_or_init(|| {
        // Dari terminal, PATH-nya sudah ikut.
        if cfg!(not(unix)) || in_terminal() {
            return None;
        }
        login_path(&std::env::var_os("SHELL")?, TIMEOUT)
    })
    .as_deref()
}

fn login_path(shell: &OsStr, timeout: Duration) -> Option<OsString> {
    let mut child = Command::new(shell)
        // Interaktif, karena banyak alat menambah PATH di .zshrc atau .bashrc.
        .args(["-l", "-i", "-c"])
        .arg(format!("echo {MARKER}; printenv PATH; echo {MARKER}"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut output = String::new();
        let _ = stdout.read_to_string(&mut output);
        let _ = sender.send(output);
    });
    let output = receiver.recv_timeout(timeout);
    if output.is_err() {
        let _ = child.kill();
    }
    let _ = child.wait();
    let output = output.ok()?;
    let path = output.split(MARKER).nth(1)?.trim();
    (!path.is_empty()).then(|| path.into())
}

#[cfg(all(test, unix))]
mod tests {
    use std::{fs, os::unix::fs::PermissionsExt as _, time::Instant};

    use super::*;

    fn shell(body: &str) -> (tempfile::TempDir, OsString) {
        let temp = tempfile::TempDir::new().unwrap();
        let file = temp.path().join("shell");
        fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        (temp, file.into_os_string())
    }

    #[test]
    fn path_is_found_between_shell_noise() {
        // Argumen keempat adalah perintahnya, seperti pada `sh -l -i -c`.
        let (_temp, shell) = shell("echo Selamat datang; PATH=/khusus:/usr/bin:/bin; eval \"$4\"");
        assert_eq!(
            login_path(&shell, TIMEOUT),
            Some("/khusus:/usr/bin:/bin".into())
        );
    }

    #[test]
    fn a_stuck_or_missing_shell_is_ignored() {
        let (_temp, shell) = shell("exec sleep 30");
        let start = Instant::now();
        assert_eq!(login_path(&shell, Duration::from_millis(200)), None);
        assert!(start.elapsed() < Duration::from_secs(5));
        assert_eq!(login_path("/tidak/ada".as_ref(), TIMEOUT), None);
    }
}
