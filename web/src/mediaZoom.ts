// Zoom tampilan sumber (PDF, gambar): tombol − / + dan Ctrl + scroll di atas halaman.

export const ZOOM_MIN = 75;
export const ZOOM_MAKS = 200;
const LANGKAH = 25;

/** Zoom `langkah` langkah 25% (negatif memperkecil), dalam batas 75–200%. */
export function langkahZoom(zoom: number, langkah: number): number {
  return Math.min(ZOOM_MAKS, Math.max(ZOOM_MIN, zoom + langkah * LANGKAH));
}

/** Satu klik roda mouse dalam piksel. */
const KLIK_RODA = 100;
/** Jarak untuk satu langkah. Pinch touchpad dikirim browser sebagai Ctrl + scroll dengan jarak
 * total ±100·ln(skala jari) (dibagi kepadatan layar), jadi jari direnggangkan 1,25× ≈ 18–22 px:
 * satu langkah. Satu klik roda tetap satu langkah karena sisanya dibuang. */
const JARAK_LANGKAH = 15;
/** Jeda yang menandai gerakan baru: sisa jarak gerakan sebelumnya dibuang. */
export const JEDA_GERAKAN_MS = 300;

/** Jarak scroll dalam piksel. Roda yang melapor per baris (3 baris per klik) atau per layar
 * dianggap satu klik per laporan. */
export function jarakRoda(deltaY: number, mode: number): number {
  if (mode === 0) return deltaY;
  return mode === 1 ? (deltaY * KLIK_RODA) / 3 : deltaY * KLIK_RODA;
}

/** Mengumpulkan scroll Ctrl: `sisa` jarak yang belum jadi langkah, `langkah` yang diambil
 * sekarang (positif memperbesar, karena scroll ke atas memperbesar). Satu klik roda satu langkah;
 * klik yang digabung browser saat sibuk tetap dihitung semua. */
export function rodaZoom(sisa: number, jarak: number): { sisa: number; langkah: number } {
  const total = sisa + jarak;
  if (Math.abs(total) < JARAK_LANGKAH) return { sisa: total, langkah: 0 };
  const banyak = Math.max(1, Math.round(Math.abs(total) / KLIK_RODA));
  return { sisa: 0, langkah: total < 0 ? banyak : -banyak };
}

export type Kotak = { left: number; top: number; width: number; height: number };
/** Titik di bawah kursor: posisi layar dan posisinya sebagai pecahan halaman. */
export type Jangkar = { x: number; y: number; fx: number; fy: number };

export function jangkar(x: number, y: number, kotak: Kotak): Jangkar {
  return { x, y, fx: (x - kotak.left) / kotak.width, fy: (y - kotak.top) / kotak.height };
}

/** Geser scroll supaya titik halaman yang tadi di bawah kursor kembali ke bawah kursor setelah
 * halaman berubah ukuran menjadi `kotak`. */
export function geserJangkar(j: Jangkar, kotak: Kotak): { dx: number; dy: number } {
  return { dx: kotak.left + j.fx * kotak.width - j.x, dy: kotak.top + j.fy * kotak.height - j.y };
}
