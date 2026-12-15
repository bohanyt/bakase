import { isImageKind } from "./attachment.ts";
import { calendarDate, fullDateTime, longDate } from "./time.ts";

export function isSourceImage(kind: string) {
  return isImageKind(kind) || kind === "bmp";
}

export function sourcePreviewPage(stored: number | null, indexed?: number | null) {
  return indexed ?? stored;
}

/** Kode server untuk potongan yang sudah berganti padahal dokumennya masih boleh dibaca. */
export const CHUNK_GONE = 410;

/** Halaman Microsoft Learn untuk potongan docs resmi Business Central; alamat lain diabaikan. */
export function learnLink(link: string | null | undefined): string | null {
  return typeof link === "string" && link.startsWith("https://learn.microsoft.com/") ? link : null;
}

/** Lisensi docs resmi Microsoft yang disadur sumber rujukan. */
export const CC_BY_LICENSE = "https://creativecommons.org/licenses/by/4.0/";

/** Atribusi untuk potongan dari sumber rujukan (`rujukan` dari server): selalu tampil, dengan
 * tautan Learn kalau ada. `null` untuk sumber biasa. */
export function referenceNote(rujukan: boolean | undefined, tautan: string | null | undefined): { learn: string | null } | null {
  return rujukan === true ? { learn: learnLink(tautan) } : null;
}

/** Catatan di atas PDF asli saat potongan yang dikutip gagal dimuat. Potongan yang sudah
 * berganti berarti halaman yang tampil berasal dari file terbaru, jadi tidak boleh terbaca
 * sebagai bukti jawaban lama. Galat tanpa kode (jaringan) diberi pesan sendiri. */
export function pdfCitationNote(status: number | null, message: string): string {
  if (status === CHUNK_GONE) {
    return "Potongan yang dikutip sudah tidak ada; dokumennya mungkin sudah diperbarui. Halaman di bawah berasal dari file terbaru dan bisa berbeda dari bukti jawaban ini.";
  }
  return status === null ? "Potongan yang dikutip belum bisa dimuat. Periksa koneksi, lalu coba lagi." : message;
}

/** PDF asli hanya ditampilkan di bawah galat potongan kalau dokumennya masih bisa dibuka:
 * 404 berarti dokumennya tidak ada atau tidak boleh dibaca, jadi cukup pesan server. */
export function showPdfAfterChunkError(status: number | null): boolean {
  return status !== 404;
}

/** Judul tingkat dua dari pembaca spreadsheet berawalan nama sheet, lalu label tabel. */
export function sourcePreviewText(text: string, kind: string, status: string, sheetCount?: number) {
  if (status !== "ok" || (sheetCount ?? 1) > 1 || !["xls", "xlsx", "xlsm", "ods"].includes(kind)) return text;
  return text.replace(/^##[ \t]+([^\r\n]*)/gm, (_heading, title: string) => {
    const separator = title.indexOf(" › ");
    return separator < 0 ? "" : `## ${title.slice(separator + 3)}`;
  });
}

/** Satu file di halaman Sumber Data. */
export type DocumentItem = {
  id: number;
  title: string;
  display_title: string;
  source: string;
  /** Folder di dalam sumber, kosong kalau di akar. */
  folder: string;
  kind: string;
  status: string;
  /** Milidetik sejak epoch. */
  modified: number;
  /** Tanggal dokumen `YYYY-MM-DD` dari judul, isi, atau metadata file, kalau diketahui. */
  doc_date: string | null;
  /** Asal tanggal dokumen: `judul`, `isi`, atau `metadata`. */
  doc_date_from: string | null;
  size: number;
  pages: number;
  sheet_count?: number;
  chunks: number;
  /** File asli bisa diunduh. */
  available: boolean;
  /** Status `salinan`: judul file yang isinya sama dan ikut dicari. */
  copy_of?: string | null;
};

const DATE_FROM: Record<string, string> = {
  judul: "dari judul",
  isi: "dari isi",
  metadata: "dari metadata file",
  archive: "dari tanggal upload ARCHIVE",
};

/** Tanggal dokumen kalau diketahui (asalnya di tooltip); kalau tidak, tanggal file diubah. */
export function rowDate(doc: DocumentItem): { text: string; tip: string } | null {
  const date = calendarDate(doc.doc_date);
  if (date) {
    const text = longDate(date);
    const from = doc.doc_date_from ? DATE_FROM[doc.doc_date_from] : undefined;
    return { text, tip: [`Tanggal dokumen ${text}`, from].filter(Boolean).join(" · ") };
  }
  const seconds = Math.floor(doc.modified / 1000);
  if (seconds <= 0) return null;
  return { text: `diubah ${longDate(new Date(seconds * 1000))}`, tip: `Diubah ${fullDateTime(seconds)}` };
}

export type DocumentList = {
  documents: DocumentItem[];
  total: number;
  offset: number;
  limit: number;
  sources: { name: string; total: number }[];
  statuses: Record<string, number>;
};

const WAITING = ["scan", "gambar"];
const UNREADABLE = ["gagal", "tidak_didukung", "terlalu_besar", "kosong"];
const WAITING_LABEL = "Menunggu dibaca";
const UNREADABLE_LABEL = "Tidak bisa dibaca";

export const UNSEARCHABLE_STATUSES = [...WAITING, ...UNREADABLE];

export function attentionStatus(status: string) {
  if (WAITING.includes(status)) return { label: WAITING_LABEL, tone: "wait" };
  if (UNREADABLE.includes(status)) return { label: UNREADABLE_LABEL, tone: "bad" };
  return undefined;
}

export function unsearchableSummary(statuses: DocumentList["statuses"]): string | null {
  const waiting = WAITING.reduce((total, status) => total + (statuses[status] ?? 0), 0);
  const unreadable = UNREADABLE.reduce((total, status) => total + (statuses[status] ?? 0), 0);
  if (waiting + unreadable === 0) return null;
  const counts = [
    waiting > 0 ? `${waiting} ${WAITING_LABEL.toLowerCase()}` : null,
    unreadable > 0 ? `${unreadable} ${UNREADABLE_LABEL.toLowerCase()}` : null,
  ].filter(Boolean);
  return `${waiting + unreadable} file belum bisa dicari Bakase: ${counts.join(", ")}.`;
}

/** Penjelasan untuk file yang isinya belum bisa ditampilkan. */
export function statusNote(status: string): string {
  switch (status) {
    case "scan":
    case "gambar":
      return "Ini foto atau hasil scan yang teksnya belum dibaca, jadi Bakase belum bisa memakai isinya. Teksnya ikut terbaca setelah admin menjalankan pembacaan scan.";
    case "gagal":
      return "File ini gagal dibaca saat diindeks. Mungkin filenya rusak atau dikunci password.";
    case "tidak_didukung":
      return "Format file ini belum didukung Bakase.";
    case "terlalu_besar":
      return "File ini terlalu besar untuk dibaca (lebih dari 150 MB).";
    case "kosong":
      return "File ini tidak berisi teks yang bisa dibaca.";
    case "salinan":
      return "Isinya sama persis dengan file lain di sumber ini. Bakase mencari isinya dari file itu, jadi isinya tidak muncul dua kali.";
    default:
      return "Teks file ini belum tersedia.";
  }
}
