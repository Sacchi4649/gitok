# Gitok

Git client desktop untuk proyek dengan banyak submodule, ditulis dengan Rust dan
[GPUI](https://github.com/zed-industries/gpui). Buka satu proyek, dan semua
submodule-nya langsung terlihat di sidebar beserta jumlah perubahannya.

Yang sudah bisa dilakukan:

- melihat perubahan induk dan setiap submodule, termasuk yang bertingkat;
- stage, unstage, atau discard per file maupun per bagian, lalu commit;
- Auto Commit: satu klik mengisi pesan commit untuk Anda periksa, disusun Gitok
  sendiri atau oleh Claude, OpenCode, atau Hermes yang sudah terpasang;
- fetch, pull, push, sync, dan push semua repo dengan submodule lebih dulu;
- menelusuri riwayat commit, mengganti atau membuat branch;
- memakai worktree dan stash.

Bawaannya, Auto Commit tidak memakai AI dan tidak mengirim apa pun. Bila Anda memilih
agent di **Settings**, nama dan diff file yang dijelaskan dikirim ke agent itu.

Gitok menjalankan `git` yang sudah terpasang di komputer Anda. SSH, credential
helper, hook, dan tanda tangan commit berlaku sama seperti di terminal.

> Gitok belum dirilis. Untuk mencobanya, jalankan dari kode sumber.

## Menjalankan dari kode sumber

Yang dibutuhkan:

- [Rust](https://rustup.rs) 1.100 atau lebih baru
- [Git](https://git-scm.com)
- peralatan build untuk OS Anda, lihat [panduan development](docs/pengembangan.md#persiapan)

```sh
git clone https://github.com/srctool/gitok
cd gitok
cargo run -p gitok-app -- /path/ke/proyek
```

Tanpa path, Gitok membuka proyek terakhir. Bila belum ada, pilih lewat **Open folder**.
Di macOS, `./build-app.sh` membuat `Gitok Dev.app` yang bisa dibuka dari Finder.

Build lokal selalu bernama **Gitok Dev** dan terpisah dari Gitok yang terpasang.

## Status platform

| Platform | Kompilasi | Tes | Aplikasi |
| --- | --- | --- | --- |
| macOS Apple Silicon | Lulus | Lulus | Dipakai dan diuji |
| macOS Intel | Lulus | Belum dijalankan | Belum diuji |
| Windows x64 | Lulus | Lulus | Jendela terbuka di CI, belum dipakai sehari-hari |
| Linux x64 | Lulus | Lulus | Jendela terbuka di CI (X11 dan Wayland), belum dipakai sehari-hari |

## Dokumentasi

- [Panduan development](docs/pengembangan.md) — persiapan, tes, dan masalah umum
- [Arsitektur](docs/arsitektur.md) — pemilik keadaan, aturan antrean, dan cara menambah operasi
- [Keputusan arsitektur](docs/keputusan.md) — pilihan utama beserta alasannya
- [Prosedur rilis](docs/rilis.md) — versi, paket, dan publikasi
- [Perubahan](CHANGELOG.md)
- [Roadmap](NEXT.md) — yang sedang dan akan dikerjakan

## Lisensi

[Apache-2.0](LICENSE)
