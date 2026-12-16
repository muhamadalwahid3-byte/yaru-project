# Yaru Monitor

Pemantau sistem sangat ringan bergaya Ubuntu (Yaru) untuk Windows. Ditulis dengan Rust,
Win32 + GDI murni: tanpa framework UI, tanpa GPU, tanpa runtime tambahan.

## Cara build `.exe`

Di Windows (perlu Rust dari https://rustup.rs):

```
cargo build --release
```

Hasil: `target\release\yaru-monitor.exe`

Agar tidak bergantung pada VC++ runtime, build dengan:

```
set RUSTFLAGS=-C target-feature=+crt-static
cargo build --release
```

Alternatif tanpa memasang apa pun: push folder ini ke GitHub, workflow
`.github/workflows/build.yml` akan membangun `.exe` dan menyediakannya di tab Actions > Artifacts.

## Kenapa ringan

- Event-driven: `GetMessageW` memblokir, sehingga CPU 0% saat idle.
- Timer 1 detik hanya aktif saat jendela tidak diminimalkan; dimatikan total saat minimize.
- Repaint hanya jika nilai statistik berubah.
- Working set dikosongkan saat start, saat minimize, dan tiap 30 detik (`EmptyWorkingSet`).
- Profil release: `opt-level = "z"`, LTO, `panic = "abort"`, `strip`.
- Satu-satunya dependensi: `windows-sys` (hanya deklarasi FFI, tanpa kode runtime).

## Fitur

- Ringkasan: memori sistem, CPU, dan memori aplikasi ini.
- Memori: detail total/terpakai/tersedia.
- Tampilan: tema Terang/Gelap ala Ubuntu Settings.
- Font Ubuntu dipakai jika terpasang, selain itu Segoe UI.
- Mendukung DPI tinggi.
