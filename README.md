<p align="center">
  <img src="assets/logo256.png" width="120" alt="Speed Download Manager">
</p>

<h1 align="center">Speed Download Manager</h1>

<p align="center">
  Download manager gratis untuk Windows — cepat, multi-koneksi, dengan ekstensi browser.<br>
  Dibuat oleh <b>Muhammad Khairil</b> · Instagram <a href="https://instagram.com/karfeedd">@karfeedd</a> ·
  <a href="https://saweria.co/kardebleach">☕ Traktir kopi di Saweria</a>
</p>

---

## ⬇️ Download

Ambil versi terbaru di halaman **[Releases](../../releases)** → unduh `Speed Download Manager v1.1.zip`, ekstrak, lalu jalankan `SpeedDownloadManager.exe`.
Panduan lengkap ada di file `CARA PASANG.txt` di dalam zip.

## ✨ Fitur

- **Unduh multi-koneksi** (1–32 koneksi) dengan pembagian segmen dinamis — koneksi yang sudah selesai otomatis membantu bagian yang tersisa
- **Jeda & lanjutkan**, tetap bisa dilanjutkan setelah internet putus atau PC restart
- **Ekstensi browser** (Chrome / Edge / Brave / Opera): unduhan otomatis ditangkap, menu klik kanan, deteksi video & audio di halaman
- **Jalan di latar belakang** dengan ikon di tray (pojok kanan bawah taskbar)
- **Jendela progres per unduhan** lengkap dengan bar per koneksi, batas kecepatan, dan opsi saat selesai
- **Kategori otomatis** + sub-folder (Arsip, Dokumen, Musik, Video, Program, Lainnya)
- **Antrean & penjadwal**, matikan PC otomatis setelah selesai
- Batas kecepatan, pencarian, tema terang/gelap, Bahasa Indonesia / English
- Satu file `.exe` (~6 MB), tanpa instalasi

## 🖼️ Tampilan

![Tampilan utama](docs/tampilan-utama.png)
![Jendela progres](docs/jendela-progres.png)

## 🧩 Memasang ekstensi browser

1. Buka `chrome://extensions` (Edge: `edge://extensions`)
2. Nyalakan **Developer mode**
3. Klik **Load unpacked** → pilih folder `Ekstensi Browser` (di dalam zip release) atau folder `extension` di repo ini

<img src="docs/ekstensi-popup.png" width="300" alt="Popup ekstensi">

> Video dari YouTube, Netflix, Spotify, Vidio, dan layanan streaming sejenis sengaja tidak dideteksi karena layanan tersebut melarang pengunduhan.

## 🛠️ Build dari source

Butuh [Rust](https://rustup.rs) (stable).

```bash
# di Windows
cargo build --release
# hasil: target/release/SpeedDownloadManager.exe

# cross-compile dari Linux
rustup target add x86_64-pc-windows-gnu
sudo apt install gcc-mingw-w64-x86-64
cargo build --release --target x86_64-pc-windows-gnu
```

Struktur kode:

| File | Isi |
|---|---|
| `src/engine.rs` | Mesin unduh: segmen, resume, retry, batas kecepatan, antrean, penjadwal |
| `src/app.rs` | Tampilan (egui): jendela utama, popup, opsi |
| `src/server.rs` | Jembatan lokal `127.0.0.1:47321` untuk ekstensi browser |
| `src/tray.rs` | Ikon tray Windows |
| `extension/` | Ekstensi Chrome/Edge (Manifest V3) |

## ❤️ Dukung developer

Aplikasi ini gratis. Kalau bermanfaat, traktir kopi lewat **[Saweria](https://saweria.co/kardebleach)** dan follow **[@karfeedd](https://instagram.com/karfeedd)**.
