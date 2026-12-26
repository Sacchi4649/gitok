# Keputusan arsitektur

Setiap keputusan mencatat apa yang dipilih, alasannya, dan akibatnya. Bila
sebuah keputusan diganti, tulis keputusan baru dan tandai yang lama sebagai
digantikan, supaya alasannya tidak hilang.

## 1. Dua crate: `gitok-core` dan `gitok-app`

**Keputusan.** `gitok-core` berisi semua operasi Git dan tidak mengenal GPUI.
`gitok-app` berisi jendela, interaksi, antrean operasi, dan integrasi OS.

**Alasan.** Aturan yang melindungi pekerjaan pengguna ada di operasi Git. Tanpa
UI, aturan itu bisa diuji langsung terhadap repo sungguhan, dan tesnya selesai
dalam hitungan detik.

**Akibat.**

- Fungsi di `gitok-core` memblokir. `gitok-app` wajib memanggilnya dari thread
  latar belakang.
- Yang membutuhkan OS diberikan dari luar. Contohnya `discard`, yang menerima
  fungsi pemindah ke Trash alih-alih mengenal Trash sendiri.
- Belum ada crate ketiga. Pecah lagi hanya bila ada pemakai lain.

## 2. Memanggil Git CLI, bukan pustaka Git

**Keputusan.** Semua operasi menjalankan program `git` milik pengguna dan membaca
keluaran yang dirancang untuk mesin, seperti `--porcelain=v2 -z`.

**Alasan.** SSH, credential helper, hook, Git LFS, dan tanda tangan commit
langsung berlaku seperti di terminal. Pustaka seperti libgit2 harus meniru
semuanya satu per satu, dan perbedaannya baru terasa saat ada yang rusak.

**Akibat.**

- Git harus terpasang, dan versinya berbeda-beda di tiap komputer.
- Path dibaca sebagai byte dan dikirim dengan `--literal-pathspecs`, karena nama
  file bisa berisi spasi, tanda bintang, atau baris baru.
- Konfigurasi pengguna yang mengubah bentuk keluaran harus ditimpa di setiap
  perintah, misalnya `--no-ext-diff`.
- Perintah yang hanya membaca memakai `GIT_OPTIONAL_LOCKS=0`, supaya tidak
  mengganggu Git yang sedang dipakai di terminal.
- Tidak ada terminal untuk menjawab pertanyaan, jadi Git diminta gagal daripada
  menunggu.

## 3. Integrasi OS ada di tepi

**Keputusan.** Kode khusus OS hanya boleh ada di dua tempat: batas proses dan
filesystem di `gitok-core` (`git.rs`, `environment.rs`), dan fungsi kecil per
kemampuan di `gitok-app` (misalnya `trash.rs`). Dependensinya dipasang per target
di `Cargo.toml`. Pengecualiannya hanya pintasan keyboard dan teks yang
menyebutnya.

**Alasan.** Aturan Git harus sama di semua OS. Bila tersebar, perbaikan di satu
OS mudah terlewat di OS lain.

**Akibat.**

- Tidak ada satu interface besar yang mewakili seluruh OS.
- Kemampuan yang belum tersedia harus menolak dengan alasan yang jelas. Jangan
  menggantinya dengan perilaku yang lebih berisiko, misalnya menghapus permanen
  karena tidak ada Trash.

## 4. Memeriksa ulang sebelum merusak

**Keputusan.** Operasi yang bisa menghilangkan pekerjaan membaca ulang keadaan
repo tepat sebelum dijalankan, lalu berhenti bila berbeda dari yang disetujui
pengguna.

**Alasan.** Repo bisa berubah dari editor atau terminal selama dialog terbuka.

**Akibat.** Setiap operasi seperti ini butuh tes yang mengubah repo di antara
persetujuan dan eksekusi.

## 5. Crate `trash` untuk Windows dan Linux

**Keputusan.** File baru yang dibuang dipindahkan dengan crate `trash`, dikunci di
versi 5.4.2. Di macOS, Gitok memanggil Foundation langsung.

**Alasan.** Cara yang umum di Windows, `IFileOperation::DeleteItem`, menghapus
permanen tanpa bertanya bila filenya tidak bisa didaur ulang. Crate ini memakai
`RecycleItem`, yang membiarkan file di tempatnya dan menyebut alasannya. Di Linux,
ia mengikuti spesifikasi FreeDesktop, termasuk untuk disk lain.

**Akibat.**

- Versi 5.4.2 adalah rilis terakhirnya. Tidak akan ada perbaikan bug maupun
  keamanan dari pembuatnya.
- Hanya `crates/gitok-app/src/trash.rs` yang mengenal crate ini, jadi menggantinya
  tidak menyentuh aturan discard di `gitok-core`.
- Penggantinya wajib memenuhi syarat yang sama: gagal, bukan menghapus.
