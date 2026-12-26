# Panduan development

## Persiapan

Pasang [Rust](https://rustup.rs) 1.100 atau lebih baru dan
[Git](https://git-scm.com), lalu peralatan build untuk OS Anda.

**macOS.** Cukup Command Line Tools. Xcode lengkap tidak diperlukan, karena
shader dikompilasi saat aplikasi berjalan.

```sh
xcode-select --install
```

**Windows.** Pasang [Visual Studio Build
Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) dengan
komponen *Desktop development with C++*, dan
[Git for Windows](https://git-scm.com/download/win).

**Linux.** Contoh untuk Ubuntu dan Debian:

```sh
sudo apt install build-essential cmake pkg-config \
  libxkbcommon-dev libxkbcommon-x11-dev libfontconfig-dev libfreetype-dev
```

CI membangun dan menguji Gitok dari checkout bersih di ketiga OS. Runner Windows
sudah membawa Build Tools, jadi hanya pemasangannya yang belum dicoba.

## Perintah harian

```sh
cargo run -p gitok-app -- /path/ke/proyek   # jalankan
cargo test --workspace                      # semua tes
cargo test -p gitok-core --test parts       # satu berkas tes
./build-app.sh                              # Gitok Dev.app, khusus macOS
```

Kompilasi pertama membangun seluruh GPUI, jadi butuh beberapa menit dan beberapa
GB. Sesudahnya hanya crate Gitok yang dikompilasi ulang.

## Sebelum commit

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy --workspace --all-targets --all-features --locked -- -D warnings
cargo test --workspace --locked
cargo test -p gitok-app --features production --test channel --locked
```

Clippy dijalankan dua kali karena Gitok Dev dan Gitok production adalah varian
yang berbeda. Jalankan kedua perintah tes berurutan: keduanya menulis program ke
tempat yang sama, dan tes kanal akan gagal bila tertimpa varian lain.

CI menjalankan pemeriksaan yang sama di macOS, Windows, dan Linux. CI juga
memindahkan file ke Trash dan membuka jendela sungguhan di masing-masing OS. Untuk
mencoba jendelanya sendiri:

```sh
cargo run -p gitok-app -- --check-window /path/ke/proyek
```

## Susunan kode

| Folder | Isi |
| --- | --- |
| `crates/gitok-core` | Operasi Git, tanpa UI |
| `crates/gitok-core/tests` | Tes terhadap repo Git sementara |
| `crates/gitok-app` | Jendela, interaksi, antrean, dan integrasi OS |
| `scripts` | Pembuatan paket rilis |

Alasan di balik susunan ini ada di [keputusan arsitektur](keputusan.md). Beberapa
hal hanya boleh ditulis di satu tempat:

- Kode khusus OS di core: `paths.rs` untuk nama file dan `environment.rs` untuk
  menjalankan proses. Di aplikasi: `window.rs`, `shortcuts.rs`, `termination.rs`,
  dan `trash.rs`.
- Alasan sebuah tindakan ditolak: `rules.rs` menurut keadaan repo, dan `queue.rs`
  menurut tindakan lain yang belum selesai.
- Repo dan tab yang sedang dilihat: `navigation.rs`. Isi tab ikut dibuang saat
  berpindah, jadi simpan yang hanya berlaku di satu tab di dalam `Tab`.

Teks antarmuka dan pesan galat ditulis dalam bahasa Inggris. Komentar kode dan
dokumentasi ditulis dalam bahasa Indonesia.

## Dev dan production

Build biasa, termasuk `--release`, selalu menjadi **Gitok Dev**. Hanya
`scripts/package-macos.sh` yang menyalakan fitur `production`. Periksa varian
sebuah program dengan:

```sh
cargo run -p gitok-app -- --version
```

Gitok Dev tidak mengecek versi baru. Untuk mencoba penandanya, arahkan ke repo
yang punya tag seperti `v9.9.9`:

```sh
GITOK_UPDATE_REPOSITORY=/path/ke/repo cargo run -p gitok-app
```

## Masalah umum

**`rustc` terlalu lama.** Jalankan `rustup update stable`.

**Kompilasi gagal karena disk penuh.** Folder `target` bisa mencapai puluhan GB
setelah beberapa kali ganti target. `cargo clean` aman dijalankan.

**macOS: Git LFS atau hook gagal, padahal di terminal berhasil.** Aplikasi yang
dibuka dari Finder tidak mewarisi `PATH` terminal, jadi Gitok menanyakannya pada
shell Anda. Pastikan `PATH` diatur di berkas yang dibaca shell login, dan shell
itu selesai dimuat dalam lima detik.

**Fetch atau push gagal tanpa meminta password.** Gitok tidak punya terminal untuk
bertanya. Siapkan SSH agent atau credential helper lebih dulu.

**Windows: `link.exe` tidak ditemukan.** Komponen *Desktop development with C++* di
Visual Studio Build Tools belum terpasang.

**Windows: `Filename too long`.** Git membatasi path sampai 260 karakter kecuali
diizinkan: `git config --global core.longpaths true`.

**Linux: galat `xkbcommon` atau `fontconfig` saat menautkan.** Paket `-dev` di
bagian [persiapan](#persiapan) belum terpasang.
