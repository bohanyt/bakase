// Kepadatan piksel halaman PDF di preview. Gambar pertama dibuat cepat dengan kepadatan layar
// (maks 2×) untuk lebar 720 px, lalu diperbesar atau diperkecil browser sesuai panel dan zoom;
// teksnya jadi buram. Lapisan tajam merender ulang halaman tepat seukuran piksel layar yang
// dipakainya, lalu menggantikan gambar pertama.

/** Batas piksel gambar pertama, supaya halaman besar tetap cepat tampil. */
const PIKSEL_DASAR = 8_000_000;
/** Batas piksel lapisan tajam (±64 MB memori kanvas). */
const PIKSEL_TAJAM = 16_000_000;

/** Kepadatan gambar pertama: kepadatan layar, maks 2×, dalam batas piksel. */
export function kepadatanDasar(lebar: number, tinggi: number, dpr: number): number {
  return Math.min(dpr || 1, 2, Math.sqrt(PIKSEL_DASAR / (lebar * tinggi)));
}

/** Kepadatan lapisan tajam untuk halaman `lebar` × `tinggi` (px CSS sebelum diskalakan) yang
 * tampil `skala` kali, atau null kalau gambar pertama (kepadatan `dasar`) sudah pas dengan layar. */
export function kepadatanTajam(lebar: number, tinggi: number, skala: number, dpr: number, dasar = kepadatanDasar(lebar, tinggi, dpr)): number | null {
  const target = Math.min(skala * (dpr || 1), Math.sqrt(PIKSEL_TAJAM / (lebar * tinggi)));
  return beda(target, dasar) ? target : null;
}

/** Apakah lapisan tajam yang terpasang perlu dirender ulang untuk kepadatan `target`. */
export function perluRenderUlang(target: number, terpasang: number | null): boolean {
  return terpasang === null || beda(target, terpasang);
}

/** Selisih skala di bawah 5% tidak kelihatan; tidak perlu render ulang. */
function beda(a: number, b: number): boolean {
  return Math.abs(a / b - 1) > 0.05;
}

/** Waktu maksimal lapisan tajam boleh datang tanpa efek scan: lebih cepat dari ini, gambar
 * pertama belum sempat terlihat buram. */
export const TANPA_SCAN_MS = 150;

/** Apakah lapisan tajam pertama sebuah halaman dipasang dengan sapuan atas ke bawah. */
export function sapuan(lamaRenderMs: number): boolean {
  return lamaRenderMs > TANPA_SCAN_MS;
}
