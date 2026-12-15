// Bentuk data tarikan WhatsApp Web dan pemeriksaannya. Tanpa DOM, supaya bisa diuji di Node.

import { extensionUpdateAvailable } from "./extensionVersion.ts";

export type KonfigurasiWa = Record<string, unknown>;
export interface ChatWa { nama: string; terakhir: string | null; belumDibaca: boolean }
export interface PesanWa { tanggal: string; jam: string; dari: string; teks: string; berkas: string | null; mediaHilang: boolean }
export interface GambarWa { nama: string; bytes: ArrayBuffer }
/** Dokumen (PDF, Office, dan sejenisnya) dari extension 0.5.3 ke atas. */
export type DokumenWa = GambarWa;
export interface HasilChatWa {
  nama: string;
  pesan: PesanWa[];
  gambar: GambarWa[];
  dokumen: DokumenWa[];
  /** Dokumen yang tidak terambil per alasan (misalnya `menu`, `besar`), tanpa nama file. */
  dokumenGagal: Record<string, number>;
  riwayatSejak: string | null;
  dibaca: number;
}

/** Gagal dari extension, dengan kode singkat untuk laporan ke server (tanpa isi chat). */
export class GagalWa extends Error {
  readonly kode: string;
  constructor(message: string, kode: string) {
    super(message);
    this.kode = kode;
  }
}

const TANGGAL = /^\d{4}-\d{2}-\d{2}$/;
const JAM = /^\d{2}:\d{2}$/;

/** Versi extension paling rendah untuk tarik WhatsApp: 0.5.2 memberi tepi merah di tab WhatsApp dan jeda acak antar-chat. */
export const VERSI_EXTENSION_WA = "0.5.2";

/** Versi extension dari alamat panel (`?v=0.5.2`) cukup untuk tarik WhatsApp. */
export function extensionMendukungWa(search: string): boolean {
  return !extensionUpdateAvailable(new URLSearchParams(search).get("v"), VERSI_EXTENSION_WA);
}

/** Nasib pekerjaan dari tarikan sebelumnya saat chat yang sama ditarik lagi di rentang yang sama. */
export type NasibLama = "diganti" | "terkirim" | "sibuk" | "gagal";

/** Pekerjaan lama hanya diganti (dihapus) kalau belum ada tiket yang terkirim dan tidak sedang
 * diproses atau dikirim. Yang sudah mengirim tiket tetap ada sebagai riwayat; pekerjaan baru
 * melewati hari yang sudah dilaporkan. Unggahan lama yang terputus boleh diganti. */
export function nasibPekerjaanLama(job: { status: string; mengirim: boolean; terkirim: number }): NasibLama {
  if (job.terkirim > 0 || job.status === "terkirim") return "terkirim";
  if (job.mengirim || job.status === "diproses") return "sibuk";
  return "diganti";
}

export const CATATAN_LAMA: Record<NasibLama, string> = {
  diganti: "menggantikan tarikan sebelumnya",
  terkirim: "tarikan sebelumnya tetap ada karena sudah mengirim tiket; hari yang sudah dilaporkan dilewati",
  sibuk: "tarikan sebelumnya masih diproses; hapus dari daftar setelah selesai",
  gagal: "tarikan sebelumnya tetap ada",
};

/** Tanggal pendek (`19 Nov`) dari YYYY-MM-DD. */
export function labelTanggal(iso: string | null): string {
  if (!iso) return "";
  const [y, m, d] = iso.split("-").map(Number);
  return new Date(y, m - 1, d).toLocaleDateString("id-ID", { day: "numeric", month: "short" });
}

/** Rentang pendek: `19 Nov`, `19–20 Nov`, atau `30 Nov–2 Des`. */
export function labelRentang(dari: string, sampai: string): string {
  if (dari === sampai) return labelTanggal(dari);
  if (dari.slice(0, 7) === sampai.slice(0, 7)) return `${Number(dari.slice(8, 10))}–${labelTanggal(sampai)}`;
  return `${labelTanggal(dari)}–${labelTanggal(sampai)}`;
}

/** Satu chat di hasil tarikan. */
export interface HasilTarik { nama: string; pesan: number; foto: number; dokumen: number; catatan?: string }

/** Catatan dokumen yang tidak terambil, misalnya "1 dokumen tidak terambil". Jenis di luar daftar
 * (video, voice note) sengaja dilewati dan tidak dihitung. `maksByte`: batas lampiran GLPI dari
 * konfigurasi hub. */
export function catatanDokumen(gagal: Record<string, number>, maksByte: unknown): string | undefined {
  const besar = gagal.besar ?? 0;
  // "berhenti": extension menahan pengambilan dokumen 5 menit sesudah simpan yang tidak pasti.
  const ditahan = gagal.berhenti ?? 0;
  const peringatan = gagal["peringatan-wa"] ?? 0;
  const lain = Object.entries(gagal).reduce((n, [kode, jumlah]) => (["jenis", "besar", "berhenti", "peringatan-wa"].includes(kode) ? n : n + jumlah), 0);
  const batas = typeof maksByte === "number" && maksByte > 0
    ? `lebih dari ${Number((maksByte / 1024 / 1024).toFixed(1)).toLocaleString("id-ID")} MB`
    : "terlalu besar";
  return [
    besar ? `${besar} dokumen ${batas} dilewati` : "",
    lain ? `${lain} dokumen tidak terambil` : "",
    peringatan ? `${peringatan} dokumen ditahan peringatan WhatsApp (ambil manual)` : "",
    ditahan ? `${ditahan} dokumen ditunda, tarik ulang 5 menit lagi` : "",
  ].filter(Boolean).join("; ") || undefined;
}

/** Ringkasan satu chat di hasil tarikan: "12 pesan · 2 foto · 1 dokumen · catatan". */
export function ringkasTarik(h: HasilTarik): string {
  const isi = h.pesan
    ? [`${h.pesan} pesan`, h.foto ? `${h.foto} foto` : "", h.dokumen ? `${h.dokumen} dokumen` : ""].filter(Boolean).join(" · ")
    : "";
  return [isi, h.catatan ?? ""].filter(Boolean).join(" · ");
}

export function teks(nilai: unknown, maks: number): string {
  return typeof nilai === "string" ? nilai.slice(0, maks) : "";
}

const URUTAN = ["day,month,year", "month,day,year", "year,month,day"];

/** Urutan hari/bulan/tahun tanggal WhatsApp Web dari daftar chat, kalau pasti. */
export function bacaUrutan(data: unknown): string[] | null {
  return Array.isArray(data) && data.every((x) => typeof x === "string") && URUTAN.includes(data.join()) ? data : null;
}

/** Tanggal sesudah `tanggal` (YYYY-MM-DD). */
export function besok(tanggal: string): string {
  const [y, m, d] = tanggal.split("-").map(Number);
  const t = new Date(Date.UTC(y, m - 1, d + 1));
  return t.toISOString().slice(0, 10);
}

/** Tanggal mulai unggahan: hari pertama yang termuat dilewati kalau riwayat WhatsApp Web berhenti
 * di hari itu, karena hari itu bisa terpotong. Null kalau rentang tidak tersisa. */
export function mulaiUnggah(dari: string, sampai: string, riwayatSejak: string | null): string | null {
  const mulai = riwayatSejak && riwayatSejak >= dari ? besok(riwayatSejak) : dari;
  return mulai <= sampai ? mulai : null;
}

export function bacaChats(data: unknown): ChatWa[] {
  if (!Array.isArray(data)) return [];
  return data.slice(0, 2000).flatMap((c) => {
    const nama = teks(c?.nama, 200).trim();
    if (!nama) return [];
    const terakhir = typeof c?.terakhir === "string" && TANGGAL.test(c.terakhir) ? c.terakhir : null;
    return [{ nama, terakhir, belumDibaca: c?.belumDibaca === true }];
  });
}

const NAMA_GAMBAR = /^IMG-\d{8}-WA\d{4}\.jpg$/;
/** Sama dengan `jenisDokumen` di konfigurasi hub (server/src/laporan/aplikasi/waweb.json). HTML
 * dibungkus .zip oleh hub sebelum dilampirkan ke tiket. */
const NAMA_DOKUMEN = /^DOC-\d{8}-WA\d{4}\.(pdf|docx?|xlsx?|pptx?|txt|csv|zip|html?)$/;
/** Batas wajar dari extension; batas lampiran GLPI yang sebenarnya dicek extension dan server. */
const MAKS_DOKUMEN_BYTE = 25 * 1024 * 1024;
const KODE = /^[a-z][a-z-]{0,29}$/;

/** Hitungan per alasan dari extension: hanya kode pendek dan angka bulat. */
export function bacaHitungan(data: unknown): Record<string, number> {
  if (!data || typeof data !== "object" || Array.isArray(data)) return {};
  return Object.fromEntries(Object.entries(data as Record<string, unknown>)
    .filter((e): e is [string, number] => KODE.test(e[0]) && typeof e[1] === "number" && Number.isInteger(e[1]) && e[1] > 0)
    .slice(0, 20));
}

export function bacaHasil(data: Record<string, unknown>): HasilChatWa {
  const pesan = Array.isArray(data.pesan) ? data.pesan : [];
  const berkas = new Set<string>();
  const daftarBerkas = (isi: unknown, pola: RegExp, maks: number) => (Array.isArray(isi) ? isi : []).flatMap((g) => {
    const nama = teks(g?.nama, 80);
    if (!pola.test(nama) || berkas.has(nama) || !(g?.bytes instanceof ArrayBuffer) || g.bytes.byteLength > maks) return [];
    berkas.add(nama);
    return [{ nama, bytes: g.bytes as ArrayBuffer }];
  });
  const hasil: HasilChatWa = {
    nama: teks(data.nama, 200),
    pesan: [],
    gambar: daftarBerkas(data.gambar, NAMA_GAMBAR, Infinity),
    dokumen: daftarBerkas(data.dokumen, NAMA_DOKUMEN, MAKS_DOKUMEN_BYTE),
    dokumenGagal: bacaHitungan(data.dokumenGagal),
    riwayatSejak: typeof data.riwayatSejak === "string" && TANGGAL.test(data.riwayatSejak) ? data.riwayatSejak : null,
    dibaca: typeof data.dibaca === "number" ? data.dibaca : 0,
  };
  for (const p of pesan.slice(0, 20000)) {
    if (!TANGGAL.test(p?.tanggal) || !JAM.test(p?.jam)) throw new GagalWa("Data WhatsApp Web tidak lengkap.", "data");
    const namaBerkas = typeof p.berkas === "string" && berkas.has(p.berkas) ? p.berkas : null;
    hasil.pesan.push({
      tanggal: p.tanggal,
      jam: p.jam,
      dari: teks(p.dari, 120) || "Tanpa nama",
      teks: teks(p.teks, 20000),
      berkas: namaBerkas,
      mediaHilang: p.mediaHilang === true || (typeof p.berkas === "string" && !namaBerkas),
    });
  }
  return hasil;
}
