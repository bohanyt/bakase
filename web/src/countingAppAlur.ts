import { pengaturanAwal } from "./countingAppApi";
import type { CountingResult, Issue, Preview, Settings, Summary } from "./countingAppApi";

/** Tiga langkah Counting app, satu layar per langkah. */
export type Layar = "file" | "pengaturan" | "hasil";

type Sesi = { id: string; preview: Preview };

export type Alur = {
  layar: Layar;
  files: File[];
  session: Sesi | null;
  settings: Settings | null;
  hasil: CountingResult | null;
  error: string;
};

export type AksiAlur =
  | { type: "files"; files: File[] }
  | { type: "mulai" }
  | { type: "terunggah"; session: Sesi }
  | { type: "pengaturan"; settings: Settings }
  | { type: "terhitung"; hasil: CountingResult }
  | { type: "gagal"; error: string; sesiHilang: boolean }
  | { type: "layar"; layar: Layar }
  | { type: "ulang" };

export const ALUR_AWAL: Alur = { layar: "file", files: [], session: null, settings: null, hasil: null, error: "" };

/** Tabel dan periode lengkap, jadi pengaturan bisa diisi. */
export function sesiLengkap(session: Sesi, settings: Settings) {
  return !session.preview.missing.length && !!settings.period;
}

/**
 * Pengaturan untuk tabel yang baru diperiksa. Pengaturan sebelumnya dipakai lagi kalau periodenya masih
 * ada dan semua Warehouse LEGACY periode itu sudah dipetakan; selain itu pengaturan awal.
 */
export function pengaturanUlang(preview: Preview, lama: Settings | null): Settings {
  const awal = pengaturanAwal(preview);
  const codes = preview.periods.find(({ period }) => period === lama?.period)?.warehouses;
  if (!lama || !codes?.every((code) => Object.hasOwn(lama.warehouses, code))) return awal;
  const warehouses = Object.fromEntries(Object.entries(awal.warehouses).map(([code, tujuan]) =>
    [code, Object.hasOwn(lama.warehouses, code) ? lama.warehouses[code] : tujuan]));
  return { ...lama, warehouses };
}

/**
 * Perpindahan antarlayar. Sesi di server ditutup oleh pemanggil sebelum `files` dan `ulang`.
 * Pengaturan terakhir disimpan sampai file berikutnya diperiksa.
 */
export function alurCounting(alur: Alur, aksi: AksiAlur): Alur {
  switch (aksi.type) {
    case "files":
      return { ...ALUR_AWAL, files: aksi.files, settings: alur.settings };
    case "mulai":
      return { ...alur, error: "" };
    case "terunggah": {
      const settings = pengaturanUlang(aksi.session.preview, alur.settings);
      return {
        ...alur, session: aksi.session, settings, hasil: null, error: "",
        layar: sesiLengkap(aksi.session, settings) ? "pengaturan" : "file",
      };
    }
    case "pengaturan":
      return { ...alur, settings: aksi.settings, hasil: null };
    case "terhitung":
      return { ...alur, hasil: aksi.hasil, error: "", layar: "hasil" };
    case "gagal":
      return aksi.sesiHilang
        ? { ...alur, session: null, hasil: null, error: aksi.error, layar: "file" }
        : { ...alur, error: aksi.error };
    case "layar":
      return { ...alur, layar: aksi.layar, error: "" };
    case "ulang":
      return { ...ALUR_AWAL, settings: alur.settings };
  }
}

/** File baru masuk ke daftar; file dengan nama yang sama diganti yang terakhir dipilih. */
export function tambahFile(lama: File[], baru: File[]) {
  const unik = baru.filter((file, index) => !baru.slice(index + 1).some(({ name }) => name === file.name));
  return [...lama.filter((file) => !unik.some(({ name }) => name === file.name)), ...unik];
}

const BULAN = new Intl.DateTimeFormat("id-ID", { month: "long", year: "numeric", timeZone: "UTC" });

/** Periode LEGACY `202612` atau `2026-12` sebagai "Desember 2026"; bentuk lain ditampilkan apa adanya. */
export function namaPeriode(period: string) {
  const cocok = /^(\d{4})-?(\d{2})$/.exec(period.trim());
  const bulan = Number(cocok?.[2]);
  return cocok && bulan >= 1 && bulan <= 12 ? BULAN.format(Date.UTC(Number(cocok[1]), bulan - 1, 1)) : period;
}

export type Kemajuan = { terkirim: number; total: number } | "menghitung";

export function teksKemajuan(kemajuan: Kemajuan) {
  if (kemajuan === "menghitung") return "Menghitung…";
  if (kemajuan.terkirim >= kemajuan.total) return "Memeriksa tabel…";
  return `Mengunggah ${kemajuan.terkirim + 1} dari ${kemajuan.total} file`;
}

export type TabHasil = Exclude<keyof Summary["status_counts"], "matched"> | "galat";

const TAB_HASIL: [TabHasil, string][] = [
  ["qty_difference", "Selisih qty"],
  ["legacy_only", "Hanya di LEGACY"],
  ["app_only", "Hanya di app"],
  ["galat", "Kesalahan"],
];

/** Tab rincian hasil yang berisi; tab kosong tidak ditampilkan. */
export function tabHasil(summary: Summary, errors: Issue[]) {
  return TAB_HASIL
    .map(([id, label]) => ({ id, label, jumlah: id === "galat" ? errors.length : summary.status_counts[id] }))
    .filter(({ jumlah }) => jumlah > 0);
}
