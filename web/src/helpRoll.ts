// Ikon Bantuan yang bergulir: isi menu (WhatsApp IT, pasang extension) bergantian tiap 2 detik
// selama 3 putaran, lalu berganti ke tanda tanya dan diam 1 menit, lalu bergulir lagi.

export const ROLL_STEP_MS = 2000;
export const ROLL_REST_MS = 60_000;
export const ROLL_ROUNDS = 3;

/** `index` = posisi ikon di pita (pita berisi ikon berulang `ROLL_ROUNDS` kali plus ikon pertama
 * sekali lagi di ujung, supaya akhir putaran sama dengan awalnya). */
export type Roll = { index: number; resting: boolean };

export const START: Roll = { index: 0, resting: false };

/** Keadaan berikutnya. Saat mulai istirahat, posisi langsung kembali ke awal tanpa animasi: ikon di
 * ujung pita sama dengan ikon pertama, jadi tidak terlihat melompat. */
export function nextRoll(roll: Roll, icons: number): Roll {
  if (roll.resting) return START;
  if (roll.index < icons * ROLL_ROUNDS) return { index: roll.index + 1, resting: false };
  return { index: 0, resting: true };
}

/** Lama keadaan ini ditampilkan sebelum pindah ke keadaan berikutnya. */
export function rollDelay(roll: Roll): number {
  return roll.resting ? ROLL_REST_MS : ROLL_STEP_MS;
}
