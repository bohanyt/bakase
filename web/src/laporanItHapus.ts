import type { Confirmation } from "./ConfirmDialog";

/** Konfirmasi hapus pekerjaan di dialog aplikasi, menggantikan `window.confirm`. */
export function konfirmasiHapus(tombol: HTMLElement, jalankan: () => void): Confirmation {
  return {
    anchor: tombol,
    title: "Hapus pekerjaan ini?",
    description: "File dan draf di Bakase akan dihapus.",
    label: "Hapus",
    danger: true,
    run: jalankan,
  };
}

/** Tombol buka di baris sesudah tombol hapus ini. Baris yang dihapus ikut hilang bersama
 * tombolnya, jadi fokus pindah ke sini, atau ke judul daftar kalau hasilnya `null`. */
export function barisBerikutnya(tombol: HTMLElement): HTMLElement | null {
  return tombol.closest("li")?.nextElementSibling?.querySelector<HTMLElement>(".laporan-job-buka") ?? null;
}
