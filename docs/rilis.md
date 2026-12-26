# Prosedur rilis

Saat ini hanya macOS yang punya paket. Paketnya ditandatangani secara ad hoc,
belum dengan Developer ID dan belum melalui notarization, sehingga macOS akan
memperingatkan orang yang mengunduhnya.

## Penentuan versi

Gitok memakai [Semantic Versioning](https://semver.org/lang/id/). Selama masih
`0.x`, fitur baru menaikkan angka tengah dan perbaikan menaikkan angka terakhir.

Nomornya hanya ada di satu tempat, yaitu `version` di `[workspace.package]` pada
`Cargo.toml`. Tag selalu berbentuk `vX.Y.Z`.

Gitok yang terpasang menawarkan update begitu tag seperti itu muncul di GitHub.
Tag dengan akhiran, misalnya `v1.0.0-rc.1`, tidak pernah ditawarkan. **Jangan
push tag sendiri.** Biarkan tag dibuat bersama rilisnya, supaya penanda update
tidak membuka halaman kosong.

## Langkah

1. Pastikan semua [pemeriksaan sebelum commit](pengembangan.md#sebelum-commit)
   lulus.
2. Naikkan `version` di `Cargo.toml`, lalu jalankan `cargo check` agar
   `Cargo.lock` ikut berubah.
3. Di `CHANGELOG.md`, ubah **Belum dirilis** menjadi nomor versi dan tanggal, lalu
   buat bagian kosong yang baru.
4. Commit dengan pesan `Rilis vX.Y.Z`.
5. Buat paketnya:

   ```sh
   ./scripts/package-macos.sh
   ```

   Hasilnya `dist/Gitok-X.Y.Z-macos-universal.zip`. Skrip ini berhenti dengan galat
   bila tanda tangan, kanal, atau nomor versi di dalam paket tidak cocok.
6. Buka paketnya di folder lain, jalankan aplikasinya, lalu coba buka repo, stage,
   dan commit.
7. Push commit-nya, lalu terbitkan. Perintah kedua mengunggah paket dan sekaligus
   membuat tag di commit yang baru di-push:

   ```sh
   git push origin main
   gh release create vX.Y.Z dist/Gitok-X.Y.Z-macos-universal.zip \
     --title vX.Y.Z --target "$(git rev-parse HEAD)"
   git fetch --tags origin
   ```

8. Buka Gitok versi sebelumnya dan pastikan penanda update muncul serta mengarah
   ke halaman rilis yang benar.

## Bila rilis bermasalah

Jangan mengganti isi versi yang sudah terbit. Orang yang sudah mengunduhnya tidak
akan tahu bahwa paketnya berbeda.

- **Belum sempat diunduh orang.** Hapus rilis dan tag-nya di GitHub. Penanda update
  hilang saat Gitok mengecek lagi, paling lambat sehari kemudian atau setelah
  aplikasi dibuka ulang.
- **Sudah beredar.** Tulis peringatan di halaman rilisnya, perbaiki, lalu terbitkan
  versi berikutnya, misalnya `v0.2.1` setelah `v0.2.0`.
- **Perbaikannya lama.** Kembalikan kode ke versi yang baik terakhir, lalu
  terbitkan sebagai versi baru. Gitok tidak pernah menawarkan versi yang lebih
  rendah.
