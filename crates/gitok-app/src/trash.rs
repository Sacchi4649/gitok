//! Trash milik sistem, supaya file baru yang dibuang masih bisa diambil lagi.

use std::path::Path;

#[cfg(target_os = "macos")]
pub(crate) fn move_to_trash(path: &Path) -> Result<(), String> {
    use objc2_foundation::{NSFileManager, NSURL};

    // Untuk symlink, yang dipindahkan adalah symlink itu sendiri.
    let url = NSURL::from_file_path(path).ok_or("The path is not valid.")?;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|error| error.localizedDescription().to_string())
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn move_to_trash(_: &Path) -> Result<(), String> {
    Err("Moving files to the Trash is only supported on macOS.".into())
}
