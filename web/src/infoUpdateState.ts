// Info Update: yang baru di Bakase dalam 30 hari terakhir. Daftar dan hak aksesnya dari
// server; di sini hanya pengelompokan, teks, dan kapan baris di sidebar tampil.
import { calendarDate, dayMonth } from "./time.ts";

export type InfoGrup = "aplikasi" | "sumber" | "chat" | "file-saya" | "admin";

/** Satu entri dari `GET /api/info-update`. */
export type InfoEntri = {
  id: string;
  grup: InfoGrup;
  /** `YYYY-MM-DD` (WIB). */
  tanggal: string;
  judul: string;
  teks: string;
  /** Contoh judul dokumen (Sumber Data). */
  contoh: string[];
  baru: boolean;
};

export type InfoUpdate = { baru: number; entri: InfoEntri[] };

/** Urutan kelompok sama dengan urutan yang dikenal user di sidebar; Admin (hanya untuk admin,
 * disaring server) di akhir, seperti di menu akun. */
export const GRUP_INFO: Array<{ id: InfoGrup; label: string }> = [
  { id: "aplikasi", label: "Aplikasi" },
  { id: "sumber", label: "Sumber Data" },
  { id: "chat", label: "Chat" },
  { id: "file-saya", label: "File Saya" },
  { id: "admin", label: "Admin" },
];

export type KelompokInfo = { id: InfoGrup; label: string; entri: InfoEntri[] };

/** Entri per kelompok, terbaru dulu. Kelompok tanpa entri tidak ikut. */
export function kelompokkan(entri: InfoEntri[]): KelompokInfo[] {
  return GRUP_INFO.map(({ id, label }) => ({
    id,
    label,
    // Urutan dari server dipertahankan untuk tanggal yang sama.
    entri: entri.filter((e) => e.grup === id).sort((a, b) => b.tanggal.localeCompare(a.tanggal)),
  })).filter((k) => k.entri.length > 0);
}

/** "15 Des" dari `YYYY-MM-DD`. */
export function tanggalPendek(tanggal: string, now = new Date()): string {
  const d = calendarDate(tanggal);
  return d ? dayMonth(d, now) : tanggal;
}

export function subjudul(baru: number): string {
  return baru > 0 ? `${baru} hal baru sejak kamu terakhir cek` : "Yang baru di Bakase, 30 hari terakhir";
}

export const KOSONG = "Belum ada update dalam 30 hari terakhir.";

/** Keadaan Info Update di satu tab: daftar terakhir dan popup yang sedang terbuka. `baru` di
 * popup adalah jumlah yang baru menurut server, untuk subjudulnya; `baris` adalah angka baris
 * sidebar saat popup dibuka, dipertahankan sampai popup ditutup; `gagal` kalau daftarnya belum
 * bisa diambil. */
export type InfoState = { info: InfoUpdate | null; open: { baru: number; baris: number; gagal?: boolean } | null };

function dilihat(info: InfoUpdate): InfoUpdate {
  return { baru: 0, entri: info.entri.map((e) => (e.baru ? { ...e, baru: false } : e)) };
}

export function bukaInfo(state: InfoState): InfoState {
  const baru = state.info?.baru ?? 0;
  return { ...state, open: { baru, baris: baru } };
}

/** Jawaban `POST /api/info-update/dilihat`: daftar seperti sebelum ditandai. Kalau popup sudah
 * ditutup, semuanya langsung dianggap dilihat. */
export function hasilDilihat(state: InfoState, info: InfoUpdate): InfoState {
  return state.open ? { info, open: { baru: info.baru, baris: state.open.baris } } : { info: dilihat(info), open: null };
}

export function gagalDilihat(state: InfoState): InfoState {
  return state.open ? { ...state, open: { ...state.open, gagal: true } } : state;
}

export const GAGAL = "Info Update belum bisa dimuat. Coba lagi sebentar lagi.";

/** Popup ditutup: server sudah mencatatnya, jadi tidak ada lagi yang baru. */
export function tutupInfo(state: InfoState): InfoState {
  return { info: state.info && dilihat(state.info), open: null };
}

/** Bagian elemen yang dipakai `fokusPerluKembali`, supaya bisa diuji tanpa DOM. */
export type ElemenFokus = { localName: string; classList: { contains(nama: string): boolean } };

/** Saat popup desktop ditutup: kembalikan fokus ke pembukanya kalau fokus ada di dalam popup,
 * tidak di mana-mana, atau di baris "Info Update" sidebar (barisnya hilang setelah popup
 * tertutup). Kalau user mengklik elemen lain, fokus dibiarkan di sana. */
export function fokusPerluKembali<E extends ElemenFokus>(aktif: E | null, pop: { contains(el: NoInfer<E>): boolean }): boolean {
  return !aktif || aktif.localName === "body" || aktif.classList.contains("info-row") || pop.contains(aktif);
}

/** Jarak terpendek antar pengambilan ulang daftar saat tab kembali dibuka, sama dengan
 * pemeriksaan sesi. */
export const INFO_MUAT_ULANG_MS = 60_000;

export function perluMuatUlang(terakhir: number, sekarang: number): boolean {
  return sekarang - terakhir > INFO_MUAT_ULANG_MS;
}

/** Urutan GET daftar dan POST `/dilihat` di satu tab. Angkanya naik saat POST mulai dan saat
 * selesai. GET yang angkanya berubah selama berjalan bisa membawa daftar dari sebelum ditandai,
 * jadi hasilnya dibuang supaya baris sidebar tidak muncul lagi. */
export function urutanInfo() {
  let tanda = 0;
  return {
    /** Dipanggil saat GET mulai; fungsi yang dikembalikan memberi tahu apakah hasilnya masih
     * boleh dipakai. */
    mulaiDaftar(): () => boolean {
      const awal = tanda;
      return () => tanda === awal;
    },
    /** Dipanggil saat POST `/dilihat` mulai dan saat selesai (berhasil atau gagal). */
    tandai(): void {
      tanda += 1;
    },
  };
}

/** Jumlah di baris "Info Update" sidebar, atau null kalau barisnya tidak tampil. Panel Edge
 * tidak punya baris ini. Selama popup terbuka angkanya tetap seperti saat dibuka, walau server
 * sudah menjawab 0 (dibaca di tab lain, atau daftar diambil ulang saat tab dibuka lagi): baris
 * itu patokan letak popup, dan kalau hilang popupnya tertinggal mengambang. */
export function barisInfo(state: InfoState, panel: boolean): number | null {
  const baru = state.open ? state.open.baris : (state.info?.baru ?? 0);
  return !panel && baru > 0 ? baru : null;
}

/** Letak popup di desktop terhadap pembukanya: di atas baris sidebar, di samping ikon sidebar
 * yang ciut, atau di bawah tombol Bantuan. Di HP popup jadi dialog selebar layar. */
export type InfoTempat = "atas" | "samping" | "bawah";

export type Kotak = { left: number; top: number; right: number; bottom: number };

/** Posisi `position: fixed` dalam px; sisi yang tidak ada dibiarkan `auto`. */
export type LetakInfo = { left?: number; right?: number; top?: number; bottom?: number; width: number; maxHeight: number };

const LEBAR_INFO = 340;
const JARAK_INFO = 6;
const TEPI_INFO = 12;

/** Popup selebar ±340 px boleh melewati sidebar 260 px. Tingginya dibatasi layar; daftarnya
 * bergulir di dalam. */
export function letakInfo(tempat: InfoTempat, anchor: Kotak, layar: { width: number; height: number }): LetakInfo {
  if (tempat === "bawah") {
    const right = Math.max(TEPI_INFO, layar.width - anchor.right);
    const top = anchor.bottom + JARAK_INFO;
    return {
      right,
      top,
      width: Math.min(LEBAR_INFO, layar.width - right - TEPI_INFO),
      maxHeight: Math.max(0, layar.height - top - TEPI_INFO),
    };
  }
  const left = tempat === "samping" ? anchor.right + 2 * JARAK_INFO : anchor.left;
  const bottom = layar.height - (tempat === "samping" ? anchor.bottom : anchor.top - JARAK_INFO);
  return {
    left,
    bottom,
    width: Math.min(LEBAR_INFO, layar.width - left - TEPI_INFO),
    maxHeight: Math.max(0, layar.height - bottom - TEPI_INFO),
  };
}
