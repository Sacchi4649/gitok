# Arsitektur

Halaman ini menjelaskan siapa memiliki apa, dan cara menambah operasi baru.
Alasan di balik pilihannya ada di [keputusan arsitektur](keputusan.md).

## Batas kedua crate

| | `gitok-core` | `gitok-app` |
| --- | --- | --- |
| Tahu tentang | Git, repo, dan file | Jendela, pengguna, dan antrean |
| Tidak tahu tentang | GPUI, antrean, repo yang sedang dilihat | Perintah Git dan bentuk keluarannya |
| Melindungi pekerjaan dengan | Pemeriksaan ulang tepat sebelum bertindak | Menolak tindakan yang belum boleh |

Fungsi di core memblokir, jadi aplikasi selalu memanggilnya dari thread latar
belakang. Yang membutuhkan OS diberikan dari luar, seperti pemindah ke Trash.

Kode khusus OS di core hanya ada di [paths.rs](../crates/gitok-core/src/paths.rs)
untuk nama file dan [environment.rs](../crates/gitok-core/src/environment.rs)
untuk menjalankan proses. Di aplikasi, semuanya ada di
[platform](../crates/gitok-app/src/platform).

## Pemilik keadaan

`Gitok` di [app.rs](../crates/gitok-app/src/app.rs) menyatukan bagian-bagian ini.
Isinya hanya terlihat oleh modul di bawah `app`, dan setiap bagian hanya bisa
diubah lewat fungsinya sendiri.

| Bagian | Isi |
| --- | --- |
| [project.rs](../crates/gitok-app/src/app/project.rs) | Folder yang dibuka, dan status semua repo di dalamnya |
| [navigation.rs](../crates/gitok-app/src/app/navigation.rs) | Repo dan tab yang dilihat, beserta daftar, diff, dan commit yang terbuka |
| [drafts.rs](../crates/gitok-app/src/app/drafts.rs) | Pesan commit yang sedang ditulis di setiap repo |
| [queue.rs](../crates/gitok-app/src/app/queue.rs) | Tindakan yang berjalan dan yang menunggu |
| [watching.rs](../crates/gitok-app/src/app/watching.rs) | Pengawas proyek, yang membaca ulang saat ada yang berubah dari luar |
| [fetching.rs](../crates/gitok-app/src/app/fetching.rs) | Auto Fetch: repo yang sedang diambil, dan yang terakhir gagal |
| [settings.rs](../crates/gitok-app/src/settings.rs) | Pilihan pengguna, disimpan di folder konfigurasi milik kanalnya |
| [projects.rs](../crates/gitok-app/src/projects.rs) | Proyek terakhir dan favorit, di file terpisah di folder yang sama. Tampil di [chooser.rs](../crates/gitok-app/src/app/chooser.rs) |
| [outside.rs](../crates/gitok-app/src/app/outside.rs) | Terminal dan editor yang terpasang. Cara membukanya di setiap OS ada di [programs.rs](../crates/gitok-app/src/platform/programs.rs) |
| [notice.rs](../crates/gitok-app/src/app/notice.rs) | Masalah atau hasil terakhir, beserta pilihan untuk melanjutkan |

**Isi tab ikut dibuang saat berpindah.** Yang hanya berlaku di satu tab disimpan
di dalam `Tab`, termasuk task yang membacanya. GPUI tidak melanjutkan task yang
sudah dibuang, jadi hasil yang terlambat tidak pernah muncul di tempat lain.
Jangan memakai `detach` untuk pembacaan yang hasilnya ditampilkan di tab.

## Perjalanan sebuah tindakan

1. Tombol atau pintasan membuat sebuah `Action` dan memanggil `act`.
2. `refusal_of` mencari alasan untuk menolak. Tombol memanggil fungsi yang sama
   saat digambar, jadi tombol yang redup dan tindakan yang ditolak selalu sepakat.
3. Antrean menaruhnya di satu jalur. Bila jalurnya kosong, ia langsung berjalan.
4. Core memeriksa ulang keadaan repo, lalu menjalankan Git.
5. `finish` memperbarui antrean, lalu membereskan masukan, menampilkan hasil atau
   masalahnya, dan membaca ulang proyek.

Keterangan proses baru muncul setelah `QUIET`, supaya yang selesai dalam sekejap
tidak berkedip. Hasilnya menggantikan keterangan itu di tempat yang sama.

Alasan penolakan datang dari dua tempat:
[queue.rs](../crates/gitok-app/src/app/queue.rs) untuk tindakan lain yang belum
selesai, dan [rules.rs](../crates/gitok-app/src/app/rules.rs) untuk keadaan repo
dan isi tindakannya.

## Aturan antrean

Setiap repo punya empat jalur. Dalam satu jalur, tindakan berjalan satu per satu
sesuai urutan klik. Jalur dan repo yang berbeda tidak saling menunggu.

| Jalur | Tindakan |
| --- | --- |
| `Files` | Stage, unstage, discard, commit, ganti branch, submodule, stash, pull |
| `Remote` | Fetch dan push |
| `Worktrees` | Membuat dan menghapus worktree |
| `Message` | Menulis pesan untuk Auto Commit |

- Yang bergantung pada HEAD menunggu sampai HEAD berhenti berpindah. Misalnya,
  push ditolak selama commit berjalan, dan sesudahnya sampai repo itu selesai
  dibaca ulang.
- Sebuah tindakan bisa menghasilkan langkah berikutnya (`Finished::then`), seperti
  push setelah pull pada Sync. Langkah itu mewarisi waktu mulai permintaannya.
- Bila satu tindakan gagal, yang menunggunya di jalur `Files` dibatalkan dan
  disebutkan. Commit tidak boleh berjalan setelah stage yang gagal.
- Push All mencatat branch dan commit setiap repo saat ditekan, mengirim
  submodule terdalam lebih dulu, dan berhenti bila ada yang gagal atau berubah.
- Hanya tindakan yang aman dihentikan yang bisa dibatalkan: fetch, push, pull
  sebelum file berubah, dan commit di macOS dan Linux.

Semua aturan bergantung pada `Kind`, bukan pada tindakannya satu per satu.

## Yang berjalan sendiri

Pengawas dan Auto Fetch tidak diminta pengguna, jadi keduanya tidak boleh terasa.

- Pembacaan ulangnya memakai `refresh_quietly`: tanpa keterangan, tidak menghapus
  pesan yang sedang dibaca, dan tidak menggambar ulang bila hasilnya sama. Bila
  gagal, data lama tetap tampil. Alasannya baru muncul bila percobaan berikutnya
  juga gagal.
- Pengawas menunggu sampai tidak ada tindakan di jalur `Files` dan tidak ada Git
  lain yang memegang `index.lock`. Yang terbaca di tengahnya hanya akan berkedip.
- Perubahan beruntun digabung, dan jeda sesudahnya mengikuti lamanya membaca. Repo
  yang lambat tidak membuat komputer terus sibuk.
- Auto Fetch berada di luar antrean, supaya tombol tidak ikut redup. Tindakan yang
  menghubungi remote (`Action::exchanges`) menghentikannya lebih dulu di `make_way`.

Skenario alur mematikan pengawas, supaya urutannya pasti. Yang mengujinya
menyalakannya sendiri.

## Auto Commit

Satu klik menyusun pesan dan memasukkannya ke kotak pesan repo itu. Yang menjalankan
commit tetap pengguna.

1. `Proposal::new` di [proposal.rs](../crates/gitok-core/src/proposal.rs) menghitung
   isi commit-nya tanpa mengubah area stage.
2. Pesannya disusun dari isi itu, oleh Gitok sendiri atau oleh
   [agent](../crates/gitok-core/src/agent.rs).
3. `Drafts::fill` di [drafts.rs](../crates/gitok-app/src/app/drafts.rs) mengganti isi
   kotaknya. Yang diganti bisa dikembalikan dengan Undo. Bila kotaknya berubah selagi
   pesan disusun, tulisan pengguna yang dipertahankan.

Dua langkah pertama adalah satu `Action` di jalur `Message`, jadi stage dan diff tetap
bisa dipakai. Hanya commit di repo yang sama yang menunggu.

Agent yang gagal menghasilkan pemberitahuan dengan dua pilihan: mencoba lagi atau
memakai pesan tanpa AI. Alasannya ada di [keputusan 8 dan 9](keputusan.md).

## Kelancaran

- Gerak baru dibuat di [motion.rs](../crates/gitok-app/src/motion.rs), supaya
  berhenti sendiri dan mengikuti pilihan **Settings → Motion**. Jangan meminta
  gambar baru bila tidak ada yang bergerak.
- Semua yang berjalan saat menggambar atau saat status diterima menahan jendela.
  Status bisa berisi ribuan file, jadi cari lewat indeks, bukan dengan
  mencocokkan setiap file dengan semua file lain.

## Menambah operasi

1. **Core.** Tulis fungsinya di modul yang sesuai di `gitok-core/src`. Periksa
   ulang keadaan yang dilihat pengguna sebelum mengubah apa pun, dan gagal dengan
   pesan yang menyebut langkah berikutnya.
2. **Tes core.** Tambahkan ke `gitok-core/tests` dengan repo Git sementara.
   Sertakan saat gagal di tengah jalan, dan saat repo berubah dari luar.
3. **Antrean.** Tambahkan varian `Action`. Compiler menunjukkan yang harus diisi:
   golongannya (`kind`), cara menjalankannya (`run`), dan sebutannya. Buat `Kind`
   baru hanya bila tidak ada golongan yang aturannya cocok.
4. **Aturan.** Bila bisa ditolak karena keadaan repo atau isinya, tambahkan
   alasannya di `rules.rs` beserta tesnya.
5. **Tampilan.** Buat tombolnya dengan `refusal_of`, dan jalankan lewat `act`.
   Yang tidak bisa dibatalkan harus lewat `confirm`.
6. **Setelah berhasil.** Bila ada masukan yang perlu dikosongkan, tambahkan ke
   `settle` di [operations.rs](../crates/gitok-app/src/app/operations.rs). Bila
   hasilnya tidak langsung terlihat di halaman, sebutkan di `Job::success`.
7. **Alur.** Bila hasilnya bergantung pada urutan klik atau pada repo yang sedang
   dilihat, tambahkan skenario di [flows.rs](../crates/gitok-app/src/app/flows.rs).
   Panggil `draw` untuk setiap tampilan baru. Sebagian galat GPUI, seperti dua gaya
   `hover` pada satu tombol, baru muncul saat jendelanya digambar.
