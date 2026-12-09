// Hasil tarikan WhatsApp Web disusun persis seperti ekspor chat Android ("M/D/YY, HH:MM - Nama:
// pesan", lampiran "NAMA (file attached)"), supaya server memakai alur Laporan IT yang sama:
// pemotongan hari, pengecekan hari yang sudah dilaporkan, foto, draf, dan kiriman GLPI.
import { strToU8, zipSync, type Zippable } from "fflate";
import type { HasilChatWa, PesanWa } from "./waData.ts";

/** Nama yang menandai pesan user sendiri; dikirim ke server sebagai pemilik chat. */
export const PEMILIK_WA = "Saya";

const KEPALA = /^\d{1,2}\/\d{1,2}\/\d{2}, \d{1,2}:\d{2} - /;
/** Tanda arah teks; server membuangnya sebelum membaca baris, jadi harus dibuang dulu di sini
 * supaya pemeriksaan kepala pesan dan lampiran tidak bisa dilewati. */
const ARAH_TEKS = /[\u200e\u200f\u202a-\u202e\u2066-\u2069\ufeff]/g;

function kepala(tanggal: string, jam: string): string {
  const [y, m, d] = tanggal.split("-");
  return `${Number(m)}/${Number(d)}/${y.slice(2)}, ${jam}`;
}

/** Nama pengirim tanpa titik dua dan baris baru (keduanya memotong baris ekspor). */
export function namaPengirim(nama: string): string {
  return nama.replace(ARAH_TEKS, "").replace(/[\r\n:]/g, " ").replace(/\s+/g, " ").trim().slice(0, 80) || "Tanpa nama";
}

/** Baris isi pesan. Baris yang mirip kepala pesan diberi spasi supaya tidak terbaca sebagai pesan
 * baru, dan tulisan "(file attached)" di teks tidak terbaca sebagai lampiran. */
function barisIsi(teks: string): string[] {
  return teks
    .replace(ARAH_TEKS, "")
    .replace(/\(file attached\)/gi, "(file terlampir)")
    .split(/\r?\n/)
    .map((b) => (KEPALA.test(b) ? " " + b : b));
}

export function teksEkspor(pesan: readonly PesanWa[]): string {
  const out: string[] = [];
  for (const p of pesan) {
    const awal = `${kepala(p.tanggal, p.jam)} - ${namaPengirim(p.dari)}: `;
    const isi = barisIsi(p.teks.trim());
    const adaIsi = isi.some((b) => b.trim());
    if (p.berkas) {
      out.push(`${awal}${p.berkas} (file attached)`);
      if (adaIsi) out.push(...isi);
    } else if (p.mediaHilang) {
      out.push(`${awal}<Media omitted>`);
      if (adaIsi) out.push(...isi);
    } else if (adaIsi) {
      out.push(awal + isi[0], ...isi.slice(1));
    }
  }
  return out.length ? out.join("\n") + "\n" : "";
}

/** Nama file seperti ekspor Android, supaya server mengenali chat yang sama dari tarikan ke tarikan. */
export function namaFileChat(nama: string): string {
  // eslint-disable-next-line no-control-regex
  const aman = nama.replace(/[\\/:*?"<>|\u0000-\u001f]/g, "_").replace(/\s+/g, " ").trim().slice(0, 120);
  return `WhatsApp Chat with ${aman || "Tanpa nama"}`;
}

export function zipEkspor(hasil: HasilChatWa): File {
  const dasar = namaFileChat(hasil.nama);
  const isi: Zippable = { [`${dasar}.txt`]: strToU8(teksEkspor(hasil.pesan)) };
  for (const g of [...hasil.gambar, ...hasil.dokumen]) isi[g.nama] = new Uint8Array(g.bytes);
  return new File([zipSync(isi, { level: 0 })], `${dasar}.zip`, { type: "application/zip" });
}

function tanggalLokal(d: Date): string {
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
}

/** Rentang cepat. "Jumat–Minggu" = akhir pekan terakhir yang sudah lewat. */
export function rentangCepat(jenis: "kemarin" | "akhir-pekan" | "tujuh-hari", kini = new Date()): { dari: string; sampai: string } {
  const hari = (geser: number) => new Date(kini.getFullYear(), kini.getMonth(), kini.getDate() + geser);
  if (jenis === "kemarin") return { dari: tanggalLokal(hari(-1)), sampai: tanggalLokal(hari(-1)) };
  if (jenis === "tujuh-hari") return { dari: tanggalLokal(hari(-7)), sampai: tanggalLokal(hari(-1)) };
  // Minggu terakhir yang sudah lewat (hari ini Minggu berarti minggu lalu).
  const keMinggu = kini.getDay() === 0 ? 7 : kini.getDay();
  return { dari: tanggalLokal(hari(-keMinggu - 2)), sampai: tanggalLokal(hari(-keMinggu)) };
}
