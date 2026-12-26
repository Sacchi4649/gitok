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
filesystem di `gitok-core` (`environment.rs`, `paths.rs`), dan fungsi kecil per
kemampuan di `gitok-app/src/platform`, termasuk pintasan keyboard dan teks yang
menyebutnya. Dependensinya dipasang per target di `Cargo.toml`.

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
- Hanya `crates/gitok-app/src/platform/trash.rs` yang mengenal crate ini, jadi menggantinya
  tidak menyentuh aturan discard di `gitok-core`.
- Penggantinya wajib memenuhi syarat yang sama: gagal, bukan menghapus.

## 6. Tanpa batas waktu otomatis untuk Git

**Keputusan.** Gitok tidak menghentikan Git hanya karena terlalu lama. Lama
berjalannya ditampilkan setelah sepuluh detik, dan pengguna sendiri yang
membatalkan.

**Alasan.** Hook yang menjalankan tes dan push yang besar bisa berjalan
bermenit-menit dengan benar. Batas berapa pun akan menggagalkan salah satunya.

**Akibat.**

- Yang bisa dibatalkan hanya yang aman dihentikan kapan saja: fetch, push, commit,
  dan pull sebelum file berubah. Commit di Windows belum bisa.
- Checkout, stash, discard, serta init dan update submodule selalu diselesaikan,
  karena menghentikannya bisa meninggalkan file setengah jadi.
- Push yang dibatalkan mungkin sudah diterima remote. Pesannya meminta fetch dulu,
  dan Gitok tidak pernah mengulanginya sendiri.
- Hook yang mengabaikan permintaan berhenti dipaksa setelah lima detik.
- Auto Fetch adalah pengecualian dan dihentikan setelah sepuluh menit. Tidak ada
  pengguna yang menunggunya, jadi tidak ada pula yang akan membatalkannya.

## 7. Masukan untuk Git harus lengkap lebih dulu

**Keputusan.** Daftar file, patch, dan pesan commit ditulis ke file sementara, baru
diberikan ke Git sebagai masukannya. Jangan memakai pipa.

**Alasan.** Bila Gitok mati di tengah pengiriman lewat pipa, Git menganggap potongan
yang diterimanya sudah lengkap. Path `src/data/a.txt` yang terpotong menjadi
`src/data` membuat seluruh isi folder itu ikut dibuang.

**Akibat.** Tes `a_discard_never_reaches_files_that_were_not_chosen` mematikan Gitok
di saat itu dan harus tetap ada.

## 8. Agent hanya menulis teks

**Keputusan.** Auto Commit memakai program agent yang sudah dipasang pengguna,
beserta akun dan modelnya. Agent menerima diff lewat stdin dan mengembalikan pesan.
Ia berjalan di folder sementara yang kosong, dengan semua alatnya dimatikan. Hanya
Gitok yang menjalankan Git.

**Alasan.** Diff bisa berisi tulisan orang lain, termasuk perintah untuk agent.
Tanpa alat, yang terburuk hanyalah pesan commit yang keliru.

**Akibat.**

- Cara mematikan alat berbeda di setiap agent dan bisa berubah di versi barunya.
  Periksa lagi dengan [agent sungguhan](pengembangan.md#agent-sungguhan) sebelum
  merilis. Di Hermes, daftar alat yang kosong justru menyalakan semuanya.
- Berbeda dari Git, agent dihentikan setelah 120 detik. Bila tidak bisa tersambung,
  ketiganya terus mencoba, dan menghentikannya tidak merusak apa pun.
- Agent yang gagal tidak pernah diganti diam-diam. Pengguna memilih sendiri antara
  mencoba lagi dan pesan tanpa AI.
- Diff yang besar dipotong sebelum dikirim, dan isi file biner tidak ikut.

## 9. Auto Commit hanya mengisi pesan

**Keputusan.** Auto Commit mengisi kotak pesan, lalu berhenti. Pengguna membaca
pesannya dan menekan Commit sendiri. Sebelumnya, satu klik langsung membuat commit.

**Alasan.** Pesan yang ditulis agent bisa keliru, dan commit yang sudah dibuat lebih
sulit diperbaiki daripada teks di sebuah kotak. Dengan ini hanya ada satu jalan untuk
membuat commit, yaitu tombol Commit.

**Akibat.**

- Repo hanya dibaca. Isi commit dihitung memakai salinan area stage, jadi tidak ada
  yang perlu dikembalikan saat gagal atau dibatalkan.
- Yang dijelaskan adalah yang di-stage. Bila kosong, semua perubahan kecuali file baru
  dan pointer submodule. Pengguna tetap harus men-stage sendiri sebelum commit.
- Pesannya tidak diperbarui bila perubahannya bertambah sesudah itu. Menekan Auto
  Commit lagi menulis ulang.
- Agent hanya menerima cakupan yang tertulis di bawah kotak pesan. Bila cakupannya
  sudah berbeda saat dibaca, tidak ada yang dikirim.

## 10. Mengawasi file, bukan memeriksa berkala

**Keputusan.** Perubahan dari luar diketahui dari sistem operasi lewat `notify`,
yang sudah dipakai GPUI. Git baru dijalankan bila ada yang berubah, dan hanya bila
file itu tidak diabaikan Git.

**Alasan.** `git status` di repo besar tidak murah. Memeriksanya setiap beberapa
detik menghabiskan baterai saat tidak ada yang terjadi, dan tetap terasa terlambat
saat ada.

**Akibat.**

- macOS dan Windows mengawasi seluruh isi folder sekaligus. Linux harus mengawasi
  setiap folder dan membatasi jumlahnya, jadi folder yang diabaikan tidak ikut.
- Bila batas itu tercapai, atau foldernya tidak bisa diawasi, petunjuk tombol
  **Refresh** mengatakannya. Proyek tetap dibaca ulang saat jendelanya aktif lagi.
- Perubahan di folder jaringan yang dibuat komputer lain mungkin tidak terdengar.

## 11. Auto Fetch tidak bertanya dan selalu mengalah

**Keputusan.** Auto Fetch mati sampai pengguna menyalakannya. Repo diambil satu per
satu. Bila perlu kata sandi atau konfirmasi, fetch itu gagal tanpa bertanya. Bila
pengguna menghubungi remote yang sama, Auto Fetch dihentikan lebih dulu.

**Alasan.** Jendela kata sandi yang muncul tiba-tiba mengganggu, dan membiasakan
pengguna mengisinya tanpa tahu siapa yang meminta. Dua Git di satu repo juga saling
mengunci, sehingga push yang diminta pengguna bisa gagal karenanya.

**Akibat.**

- Semua cara Git dan SSH untuk bertanya dimatikan, termasuk Git Credential Manager.
  Yang tidak bisa dicegah adalah persetujuan dari agent SSH sendiri, misalnya yang
  meminta sidik jari setiap kali kuncinya dipakai.
- Kegagalan, termasuk saat offline, hanya disebut di petunjuk tombol **Fetch** dan
  di Settings. Percobaan berikutnya mengikuti jeda biasa.
- `FETCH_HEAD` tidak ditimpa, karena bisa sedang dipakai di terminal. Ini
  membutuhkan Git 2.29 (2020) atau yang lebih baru.
