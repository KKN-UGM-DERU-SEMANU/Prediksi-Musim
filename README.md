# Website Untuk Prediksi Musim dan Harga Hasil Tani dan Bahan Pangan

Website prakiraan musim hujan dan kemarau 12 bulan untuk Padukuhan Wediutah, Ngeposari, Semanu, Gunungkidul. Dibuat dengan Rust oleh tim KKN-PPM UGM Semanu 2026.

## Isi website

- Peluang bulan basah atau kering (model LSTM)
- Perkiraan jumlah hari hujan (minimal 5 mm per hari)
- Saran tanam mengikuti prakiraan musim
- Perkiraan arah harga hasil tanaman dan bahan pokok

## Menjalankan

```bash
cargo run --release
```

Buka http://127.0.0.1:8080. Halaman juga disimpan di `site/index.html`.

## Data

- Cuaca: [Open-Meteo](https://open-meteo.com)
- ENSO dan Indian Ocean Dipole: NOAA
- Harga: WFP (HDX), Badan Pangan Nasional, dan BPS. File BPS, Badan Pangan, dan `logo.png` diletakkan di folder `data/`.

## Memperbarui

1. Ubah `END` di `src/main.rs` ke hari terakhir bulan lalu.
2. Hapus `data/weather.csv`, `data/oni.txt`, dan `data/dmi.txt`.
3. Jalankan `cargo run --release`.
4. Salin `site/index.html` ke `docs/index.html`, lalu commit dan push.

## Keterbatasan

Prakiraan ini bukan pengganti informasi BMKG. Untuk jangka panjang, model sering tidak lebih baik daripada pola musim biasa. Perkiraan harga bukan kepastian, dan saran tanam perlu dicek dengan BPP Semanu atau kelompok tani.
