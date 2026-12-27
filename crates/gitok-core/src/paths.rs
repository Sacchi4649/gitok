//! Perbedaan sistem file antar-OS, supaya aturan git di modul lain tidak perlu
//! mengenalnya.

use std::path::{Path, PathBuf};

use crate::git::GitError;

/// `path` persis seperti yang dikenal git, untuk dikirim kembali kepadanya.
#[cfg(unix)]
pub(crate) fn path_bytes(path: &Path) -> Result<Vec<u8>, GitError> {
    use std::os::unix::ffi::OsStrExt as _;
    Ok(path.as_os_str().as_bytes().to_vec())
}

#[cfg(not(unix))]
pub(crate) fn path_bytes(path: &Path) -> Result<Vec<u8>, GitError> {
    exact_text(path)
}

/// Di luar Unix, nama yang bukan UTF-8 dibaca [`path_from_bytes`] dengan
/// karakter pengganti. Itu cukup untuk ditampilkan, tetapi bila dikirim kembali
/// bisa menunjuk ke file yang salah.
#[cfg(any(not(unix), test))]
fn exact_text(path: &Path) -> Result<Vec<u8>, GitError> {
    match path.to_str() {
        Some(text) if !text.contains(char::REPLACEMENT_CHARACTER) => Ok(text.into()),
        _ => Err(GitError::Failed(format!(
            "The name of {} cannot be represented on this system, so nothing was changed.",
            path.display()
        ))),
    }
}

#[cfg(unix)]
pub(crate) fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt as _};
    PathBuf::from(OsStr::from_bytes(bytes))
}

#[cfg(not(unix))]
pub(crate) fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

/// Folder yang sudah tidak ada dianggap bisa ditulisi: git akan membuatnya.
#[cfg(unix)]
pub(crate) fn is_read_only(folder: &Path) -> bool {
    use rustix::fs::{Access, access};
    folder.is_dir() && access(folder, Access::WRITE_OK).is_err()
}

/// Di Windows, tanda "hanya baca" pada folder tidak mencegah isinya diubah.
#[cfg(not(unix))]
pub(crate) fn is_read_only(_: &Path) -> bool {
    false
}

/// `name` sebagai nama folder yang boleh dipakai di sistem ini.
pub(crate) fn allowed_name(name: String) -> String {
    if cfg!(windows) && is_device(&name) {
        format!("branch-{name}")
    } else {
        name
    }
}

/// Nama yang disediakan Windows untuk perangkat, dengan akhiran apa pun.
fn is_device(name: &str) -> bool {
    let name = name.split('.').next().unwrap_or_default().trim_end();
    let name = name.to_ascii_uppercase();
    matches!(name.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|port| {
            name.strip_prefix(port)
                .is_some_and(|number| matches!(number.as_bytes(), [b'1'..=b'9']))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_that_lost_information_are_never_sent_back() {
        assert_eq!(exact_text("é/a b".as_ref()), Ok("é/a b".into()));
        let lossy = String::from_utf8_lossy(b"caf\xe9.txt").into_owned();
        assert!(exact_text(lossy.as_ref()).is_err());
    }

    #[test]
    fn windows_device_names_are_recognized() {
        for name in ["con", "NUL", "aux.fix", "com1", "LPT9.txt"] {
            assert!(is_device(name), "{name}");
        }
        for name in ["connect", "com", "com0", "com10", "feature-nul", "main"] {
            assert!(!is_device(name), "{name}");
        }
    }
}
