//! Identitas aplikasi: Gitok yang terpasang atau Gitok Dev dari build lokal.
//!
//! Ditentukan saat kompilasi, bukan dari nama atau letak file, jadi memindahkan
//! aplikasi tidak mengubahnya. Build biasa, termasuk `--release`, selalu Dev;
//! hanya `scripts/package-macos.sh` yang menyalakan fitur `production`.

pub(crate) const PRODUCTION: bool = cfg!(feature = "production");

pub(crate) const NAME: &str = if PRODUCTION { "Gitok" } else { "Gitok Dev" };

/// Harus sama dengan bundle ID di `build-app.sh`.
pub(crate) const BUNDLE_ID: &str = if PRODUCTION {
    "local.gitok"
} else {
    "local.gitok.dev"
};
