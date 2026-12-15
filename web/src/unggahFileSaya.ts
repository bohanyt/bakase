/** Antrean upload langsung ke File Saya. Hidup di luar halaman, jadi file yang sudah
 * dipilih tetap tersimpan walau user pindah ke chat. Tanpa React supaya bisa dites dengan
 * `node --test`. */

import { ApiError } from "./api.ts";
import { MAX_UPLOAD_SEKALIGUS } from "./myFiles.ts";

export type Unggahan = {
  key: number;
  file: File;
  progress: number;
  status: "antre" | "jalan" | "gagal";
  error: string | null;
  /** Gagal karena jaringan, server sibuk, atau antrean penuh, jadi masuk akal dicoba lagi. */
  bisaUlang: boolean;
};

/** Upload yang berjalan bersamaan. Server membatasi lampiran yang belum tersimpan per user
 * (termasuk yang sedang dilampirkan di chat), jadi jangan semuanya sekaligus. */
export const BERSAMAAN = 3;

type Deps = {
  /** Pemeriksaan sebelum upload (jenis dan ukuran), seperti lampiran chat. */
  cek: (name: string, size: number) => string | null;
  upload: (file: File, onProgress: (fraction: number) => void) => { done: Promise<{ id: string }>; abort: () => void };
  simpan: (id: string) => Promise<void>;
  buang: (id: string) => void;
  /** Menghapus file yang sudah tersimpan dari File Saya. */
  hapus: (id: string) => void;
};

/** Pesan untuk user dan apakah tombol Coba lagi perlu muncul. */
export function gagalUpload(e: unknown): { error: string; bisaUlang: boolean } {
  if (!(e instanceof ApiError)) return { error: "Upload gagal. Coba lagi.", bisaUlang: true };
  if (e.status === 429) {
    return { error: "Terlalu banyak file yang sedang diupload atau dilampirkan. Tunggu sebentar lalu coba lagi.", bisaUlang: true };
  }
  return { error: e.message, bisaUlang: e.status === 0 || e.status >= 500 };
}

export function antrean(deps: Deps) {
  let list: Unggahan[] = [];
  let nextKey = 0;
  /** Upload yang masih berjalan; yang dibatalkan dihapus dari sini lebih dulu. */
  const aborts = new Map<number, () => void>();
  const listeners = new Set<() => void>();
  const savedListeners = new Set<() => void>();

  const set = (next: Unggahan[]) => {
    list = next;
    for (const l of listeners) l();
  };
  const ubah = (key: number, patch: Partial<Unggahan>) =>
    set(list.map((u) => (u.key === key ? { ...u, ...patch } : u)));
  const buangDariDaftar = (key: number) => set(list.filter((u) => u.key !== key));

  function mulai(u: Unggahan) {
    const job = deps.upload(u.file, (progress) => ubah(u.key, { progress }));
    aborts.set(u.key, job.abort);
    ubah(u.key, { status: "jalan", progress: 0, error: null, bisaUlang: false });
    job.done
      .then(async (ref) => {
        // Dibatalkan setelah semua byte terkirim: jangan disimpan.
        if (!aborts.has(u.key)) {
          deps.buang(ref.id);
          return false;
        }
        try {
          await deps.simpan(ref.id);
        } catch (e) {
          deps.buang(ref.id);
          throw e;
        }
        // Dibatalkan saat sedang disimpan: hapus lagi supaya tidak muncul di File Saya.
        if (!aborts.has(u.key)) {
          deps.hapus(ref.id);
          return false;
        }
        return true;
      })
      .then(
        (saved) => {
          if (saved) {
            aborts.delete(u.key);
            buangDariDaftar(u.key);
            for (const l of savedListeners) l();
          }
        },
        (e: unknown) => {
          if (aborts.delete(u.key)) ubah(u.key, { status: "gagal", ...gagalUpload(e) });
        },
      )
      .finally(pompa);
  }

  function pompa() {
    let jalan = list.filter((u) => u.status === "jalan").length;
    for (const u of list) {
      if (jalan >= BERSAMAAN) break;
      if (u.status === "antre") {
        jalan++;
        mulai(u);
      }
    }
  }

  return {
    daftar: () => list,
    subscribe(l: () => void) {
      listeners.add(l);
      return () => {
        listeners.delete(l);
      };
    },
    /** Dipanggil setiap ada file yang selesai tersimpan, supaya daftar File Saya dimuat ulang. */
    onSaved(l: () => void) {
      savedListeners.add(l);
      return () => {
        savedListeners.delete(l);
      };
    },
    tambah(files: readonly File[]) {
      const baru = files.map((file, i): Unggahan => {
        const error = i >= MAX_UPLOAD_SEKALIGUS
          ? `Upload paling banyak ${MAX_UPLOAD_SEKALIGUS} file sekaligus.`
          : deps.cek(file.name, file.size);
        return { key: nextKey++, file, progress: 0, status: error ? "gagal" : "antre", error, bisaUlang: false };
      });
      set([...baru, ...list]);
      pompa();
    },
    ulang(key: number) {
      ubah(key, { status: "antre", error: null, bisaUlang: false, progress: 0 });
      pompa();
    },
    /** Menghentikan semua upload dan mengosongkan daftar, saat user keluar atau akun di tab
     * ini berganti, supaya file user sebelumnya tidak terkirim dengan sesi user berikutnya. */
    hentikan() {
      const berjalan = [...aborts.values()];
      aborts.clear();
      for (const abort of berjalan) abort();
      set([]);
    },
    /** Membatalkan upload yang berjalan atau menutup baris yang gagal. */
    tutup(key: number) {
      const abort = aborts.get(key);
      aborts.delete(key);
      abort?.();
      buangDariDaftar(key);
      pompa();
    },
  };
}

export type Antrean = ReturnType<typeof antrean>;
