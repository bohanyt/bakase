import { api, uploadBlob, uploadParts } from "./api";

export const LAPORAN_IT = "/api/laporan-it";
export const PEKERJAAN = LAPORAN_IT + "/pekerjaan";

export type StatusPekerjaan = "mengunggah" | "diproses" | "perlu_pilih_nama" | "siap_dicek" | "terkirim" | "tersimpan" | "gagal";
export type JenisPekerjaan = "zip" | "txt" | "rekaman" | "vtt";

export interface Pekerjaan {
  id: string;
  jenis: JenisPekerjaan;
  nama: string;
  status: StatusPekerjaan;
  mengirim: boolean;
  ukuran: number;
  diterima: number;
  jumlah: number;
  ragu: number;
  terkirim: number;
  dibuang: number;
  alasan: string | null;
  langkah: string | null;
  dibuat: number;
  diperbarui: number;
}

export interface KartuTiket {
  id: string;
  tanggal: string;
  judul: string;
  mulai: string;
  selesai: string;
  kategori: string;
  status: "selesai" | "proses" | "belum";
  ragu: boolean;
  alasan_ragu?: string;
  foto: boolean;
  link: number;
  /** Dokumen tarikan WhatsApp Web yang ikut dilampirkan. Tidak ada di tinjauan lama. */
  dokumen?: number;
}

export interface HasilKirim {
  tiket: Record<string, number>;
  dibuang: number;
  ditolak: number;
  tertunda: number;
  dilewati: number;
  foto: number;
  link: number;
  lampiran_gagal: number;
}

export type JenisKartu = "keputusan" | "cara_kerja" | "masalah_solusi" | "istilah" | "tugas" | "info";

export interface KartuRapat {
  id: string;
  jenis: JenisKartu;
  judul: string;
  isi: string;
  menit_mulai: number;
  menit_selesai: number;
  ragu: boolean;
  alasan_ragu: string;
  sensitif: boolean;
}

export interface HasilRapat {
  ringkasan: string[];
  kartu: KartuRapat[];
  tidak_jelas: Array<{ menit_mulai: number; menit_selesai: number }>;
  sumber: string[];
  durasi: number | null;
  audio: boolean;
}

export interface DetailPekerjaan {
  pekerjaan: Pekerjaan;
  pengirim: string[];
  pilihan_awal: string | null;
  kartu: KartuTiket[];
  buang: string[] | null;
  hasil: HasilKirim | null;
  bisa_diulang: boolean;
  rapat: HasilRapat | null;
  hari_terkirim?: number;
  hari_nama_sama?: number;
  hari_media_hilang?: number;
  ditunda?: string | null;
  mulai_tanggal?: string | null;
  sampai_tanggal?: string | null;
}

export interface SambunganGlpi {
  terhubung: boolean;
  nama: string | null;
}

export const STATUS_PEKERJAAN: Record<StatusPekerjaan, string> = {
  mengunggah: "Mengunggah",
  diproses: "Diproses",
  perlu_pilih_nama: "Perlu pilih nama",
  siap_dicek: "Siap dicek",
  terkirim: "Terkirim",
  tersimpan: "Tersimpan",
  gagal: "Gagal",
};

export const JENIS_KARTU: Record<JenisKartu, string> = {
  keputusan: "Keputusan",
  cara_kerja: "Cara kerja",
  masalah_solusi: "Masalah & solusi",
  istilah: "Penjelasan istilah",
  tugas: "Tindak lanjut",
  info: "Info",
};

const REKAMAN = ["mp4", "mkv", "m4a", "mp3", "wav", "webm", "mov"];
const MB = 1024 * 1024;

/** Rekaman rapat dan transkrip Teams menjadi kartu ilmu, bukan tiket GLPI. */
export function pekerjaanRapat(job: Pick<Pekerjaan, "jenis">) {
  return job.jenis === "rekaman" || job.jenis === "vtt";
}

export function labelJenis(job: Pick<Pekerjaan, "jenis">) {
  if (job.jenis === "rekaman") return "Rekaman rapat";
  if (job.jenis === "vtt") return "Transkrip Teams";
  return "Ekspor WhatsApp ." + job.jenis;
}

export function masalahFile(nama: string, ukuran: number): string | null {
  const ext = nama.includes(".") ? nama.split(".").pop()!.toLowerCase() : "";
  if (ext === "docx") return "Transkrip Teams .docx belum didukung. Unduh transkripnya dari Teams sebagai .vtt.";
  const maks = ext === "zip" ? 512 * MB : ext === "txt" || ext === "vtt" ? 32 * MB : REKAMAN.includes(ext) ? 8 * 1024 * MB : 0;
  if (!maks) return "Pilih ekspor WhatsApp (.zip, .txt), rekaman rapat (.mp4, .mkv, .m4a), atau transkrip Teams (.vtt).";
  if (ukuran === 0) return "File kosong. Pilih file yang berisi pesan atau rekaman.";
  if (ukuran > maks) return "Ukuran file melebihi " + (maks >= 1024 * MB ? maks / 1024 / MB + " GB." : maks / MB + " MB.");
  return null;
}

/** "menit 3" atau "menit 3–5". */
export function rentangMenit(mulai: number, selesai: number) {
  return selesai > mulai ? `menit ${mulai}–${selesai}` : `menit ${mulai}`;
}

export async function unggahLaporan(
  file: File,
  keterangan: string,
  onPekerjaan: (pekerjaan: Pekerjaan) => void,
  onProgress: (id: string, byte: number) => void,
  mulaiTanggal = "",
  opsi: { sampai?: string; pemilik?: string } = {},
): Promise<Pekerjaan> {
  let job = await api<Pekerjaan>(PEKERJAAN, {
    body: {
      nama_file: file.name,
      keterangan,
      ukuran: file.size,
      ...(mulaiTanggal ? { mulai_tanggal: mulaiTanggal } : {}),
      ...(opsi.sampai ? { sampai_tanggal: opsi.sampai } : {}),
      ...(opsi.pemilik ? { pemilik_chat: opsi.pemilik } : {}),
    },
  });
  onPekerjaan(job);
  for (const [awal, akhir] of uploadParts(file.size)) {
    const upload = uploadBlob<Pekerjaan>(
      PEKERJAAN + "/" + job.id + "/parts",
      file.slice(awal, akhir),
      { "X-Upload-Offset": String(awal) },
      (fraction) => onProgress(job.id, awal + (akhir - awal) * fraction),
    );
    job = await upload.done;
    onPekerjaan(job);
  }
  return job;
}

export function urlTiket(nomor: number) {
  return "https://glpi.example.com/front/ticket.form.php?id=" + nomor;
}

/** Pekerjaan yang menunggu tindakan user; hanya ini yang diberi titik kuning di daftar. */
export function menungguKamu(job: Pekerjaan) {
  return (job.status === "siap_dicek" && !job.mengirim) || job.status === "perlu_pilih_nama";
}

/** Daftar yang dibuang setelah tombol Buang ditekan atau dibatalkan. */
export function ubahPilihan(sebelum: string[], id: string, dibuang: boolean) {
  return dibuang ? [...sebelum, id] : sebelum.filter((kunci) => kunci !== id);
}
