import type { MyFile } from "./api.ts";
import { shortDate } from "./time.ts";

export type FilesTab = "hasil" | "upload";

/** Satu hasil pencarian File Saya (`POST /api/files/search`), terbaik dulu. */
export type FileHit = Omit<MyFile, "upload"> & {
  /** Potongan isi di sekitar kata kunci, atau awal isinya; kosong untuk gambar. */
  snippet: string;
};

/** File yang bisa diupload sekaligus ke File Saya, sama dengan batas server. */
export const MAX_UPLOAD_SEKALIGUS = 20;

/** File di satu tab File Saya: buatan Bakase atau lampiran user. Urutan dari server tetap. */
export function filesOf(files: readonly MyFile[], tab: FilesTab): MyFile[] {
  return files.filter((f) => f.upload === (tab === "upload"));
}

/** "hari ini 09.12", "kemarin 16.40", atau "20 Nov" (ditambah tahun kalau beda tahun). */
export function fileDate(unixSeconds: number, now = new Date()): string {
  const day = shortDate(unixSeconds, now);
  if (day !== "Hari ini" && day !== "Kemarin") return day;
  const d = new Date(unixSeconds * 1000);
  const time = `${String(d.getHours()).padStart(2, "0")}.${String(d.getMinutes()).padStart(2, "0")}`;
  return `${day.toLowerCase()} ${time}`;
}

/** Tujuan fokus setelah sebuah baris File Saya dihapus: tombol atau tautan pertama di baris sesudahnya,
 * lalu sebelumnya. `null` kalau tidak ada; pemanggil lalu memakai judul halaman. */
export function fokusTetangga(baris: Element): HTMLElement | null {
  for (const arah of ["nextElementSibling", "previousElementSibling"] as const) {
    for (let li = baris[arah]; li; li = li[arah]) {
      const tujuan = li.querySelector<HTMLElement>("button:not(:disabled), a[href]");
      if (tujuan) return tujuan;
    }
  }
  return null;
}
