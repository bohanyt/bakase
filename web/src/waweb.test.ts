import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { createContext, runInContext } from "node:vm";

// Bagian pembaca WhatsApp Web (extension/lib/waweb.js) yang tidak butuh halaman: tanggal, jam,
// label waktu, urutan tanggal, dan teks pesan. Struktur halamannya diuji langsung di WhatsApp Web.
const sumber = readFileSync(new URL("../../extension/lib/waweb.js", import.meta.url), "utf8");
const konfigurasi = JSON.parse(readFileSync(new URL("../../server/src/laporan/aplikasi/waweb.json", import.meta.url), "utf8"));

type Pesan = { pemisah?: string | null; kepala?: { tanggalTeks: string } | null; sistem?: boolean };
type Uji = {
  urutanTanggal: (locale: string) => string[];
  urutanDaftar: (label: string[], locale: string, hariIni: string) => { urutan: string[] | null; yakin: boolean; lolos: string[][] };
  terakhirPalingBaru: (label: string, hariIni: string, lolos: string[][]) => string | null;
  tanggalAngka: (teks: string, urutan: string[]) => string | null;
  labelRelatif: (label: string, hariIni: string) => string | null;
  labelTanggal: (label: string, hariIni: string) => boolean;
  labelKeTanggal: (label: string, hariIni: string, urutan: string[] | null) => string | null;
  bacaKepala: (teks: string) => { jam: string; tanggalTeks: string; dari: string } | null;
  bacaJam: (teks: string) => string | null;
  pilihUrutan: (pesan: Pesan[], locale: string, hariIni: string, diberi: string[] | null) => string[] | null;
  tentukanTanggal: (pesan: Pesan[], urutan: string[], hariIni: string) => (string | null)[];
  teksPesan: (el: unknown) => string;
  memuat: (teks: string, pola: unknown) => boolean;
  latarGelap: (warna: string | null) => boolean | null;
  ukuranTeks: (teks: string) => number | null;
  langkahUkuran: (teks: string) => number;
  jenisDariLabel: (teks: string, daftar: string[]) => string | null;
  infoDariTeks: (
    teks: string,
    dariIkon: string | null,
    daftar: string[],
    bagian?: { label?: string | null; nama?: string | null },
  ) => { jenis: string | null; ukuran: number | null; langkah: number; nama: string | null };
  teksBagian: (kotak: unknown, selektor: unknown, kutipan: string | undefined) => string | null;
  namaDokumen: (teks: string, jenis: string | null) => string | null;
  jenisDokumen: (ikon: string[], nama: string | null, pola: string | undefined) => string | null;
  aturanDokumen: (k: Record<string, unknown>) => { jenis: string[]; maksByte: number; maksChat: number; aktif: boolean };
  tolakDokumen: (info: { jenis: string | null; ukuran: number | null }, aturan: { jenis: string[]; maksByte: number; maksChat: number }, sudah: number) => string | null;
  teksUnduh: (teks: string | null, daftar: unknown) => boolean;
  menuTerbuka: (k: Record<string, unknown>, sebelum?: Set<unknown>) => boolean;
  tutupMenu: (k: Record<string, unknown>, sebelum?: Set<unknown>) => void;
  ambilDokumen: (k: Record<string, unknown>, cari: () => unknown, info: { jenis: string }, maksByte: number, batas: number) => Promise<{ gagal?: string }>;
  teksDokumen: (nama: string | null, teks: string) => string;
  urlBlobWa: (url: unknown, origin: string) => boolean;
  cocokUkuran: (byte: number, tertulis: number | null, langkah?: number) => boolean;
  cocokBerkas: (
    byte: number,
    info: { jenis: string | null; ukuran: number | null; langkah: number; nama: string | null },
    namaUnduh: string | undefined,
  ) => boolean;
  tangkapDitahan: (sejak: unknown, kini: number) => boolean;
  bacaBlob: (
    url: string,
    maksByte: number,
    ms: number,
    ambil: (url: string, opsi: { signal: AbortSignal }) => Promise<Response>,
  ) => Promise<{ bytes?: Uint8Array; gagal?: string }>;
};

function pembaca(language = "id-ID", tambahan: Record<string, unknown> = {}): Uji {
  const konteks = createContext({ navigator: { language, languages: [language] }, Intl, Date, console, ...tambahan });
  runInContext(sumber, konteks);
  return (konteks as unknown as { appWa: { _uji: Uji } }).appWa._uji;
}

class Acara {
  type: string;
  opsi?: { key?: string };

  constructor(type: string, opsi?: { key?: string }) {
    this.type = type;
    this.opsi = opsi;
  }
}

for (const jalur of ["panah", "menu", "kotak", "dialog lama", "PDF tertunda", "dialog baru ambigu", "nama mirip peringatan", "pesan paragraf", "pesan strong", "menu kehabisan waktu", "dialog kehabisan waktu"]) {
  test(`penanganan peringatan unduhan: ${jalur}`, async () => {
    const k = konfigurasi;
    let tampil = jalur === "dialog lama";
    let panah = !["menu", "kotak", "menu kehabisan waktu"].includes(jalur);
    let munculkan = Infinity;
    let menu = false;
    const tindakan: string[] = [];
    const kotak = {
      closest: () => null,
      dispatchEvent: (e: Acara) => { if (e.type === "click") tampil = true; },
    };
    const tombol = {
      ...kotak,
      getAttribute: () => "download",
      dispatchEvent: (e: Acara) => {
        if (e.type !== "click") return;
        tindakan.push("panah");
        if (jalur === "PDF tertunda") {
          panah = false;
          munculkan = waktu + 650;
        } else tampil = true;
      },
    };
    const menuPesan = {
      closest: () => null,
      dispatchEvent: (e: Acara) => { if (e.type === "click") { tindakan.push("menu"); menu = jalur === "menu"; } },
    };
    const item = {
      innerText: "Download",
      querySelector: () => null,
      getClientRects: () => [1],
      dispatchEvent: (e: Acara) => {
        if (e.type === "click") { menu = false; tampil = true; }
      },
    };
    const pesan = {
      querySelectorAll: (s: string) => {
        if (s === "[data-icon]" && panah) return [tombol];
        if (s === k.tombolMenuPesan && ["menu", "PDF tertunda"].includes(jalur)) return [menuPesan];
        return s === k.dokumenPesan ? [kotak] : [];
      },
      querySelector: () => null,
      getBoundingClientRect: () => ({ left: 0, top: 0, width: 10, height: 10 }),
      dispatchEvent: (e: Acara) => { if (e.type === "contextmenu") tindakan.push("menu cadangan"); },
    };
    const aksi = (innerText: string) => ({
      innerText,
      closest: () => null,
      querySelector: () => null,
      getClientRects: () => [1],
      dispatchEvent: (e: Acara) => {
        if (e.type === "click") { tindakan.push(innerText); tampil = jalur === "dialog kehabisan waktu"; }
      },
    });
    const ambigu = () => jalur === "dialog baru ambigu" || (jalur === "dialog lama" && !tindakan.includes("panah"));
    const tagPesan = jalur === "pesan paragraf" ? "p" : jalur === "pesan strong" ? "strong" : "h2";
    const dialog = {
      getAttribute: () => null,
      get innerText() {
        if (jalur === "nama mirip peringatan") return "This file may be harmful.pdf Cancel Continue";
        return ambigu() ? "Forward This file may be harmful.pdf Cancel" : "This file may be harmful";
      },
      getClientRects: () => [1],
      querySelectorAll: (s: string) => {
        if (s === k.tombolDialogUnduh) {
          return [aksi(ambigu() ? "Forward" : "Continue"), aksi(jalur === "menu" ? "Batal" : "Cancel")];
        }
        if (s === "*" || s.split(", ").includes(tagPesan)) {
          if (jalur === "nama mirip peringatan") return [aksi("This file may be harmful.pdf")];
          return [aksi(ambigu() ? "Forward" : "This file may be harmful")];
        }
        return [];
      },
      dispatchEvent: (e: Acara) => {
        if (e.opsi?.key === "Escape") { tindakan.push("Escape"); tampil = false; }
      },
    };
    const lapisan = { dataset: {} };
    const dasar = Date.now();
    let waktu = dasar;
    class Waktu extends Date { static now() { return waktu; } }
    const u = pembaca("id-ID", {
      Date: Waktu,
      performance: { now: () => waktu - dasar },
      Math: Object.assign(Object.create(Math), { random: () => 0 }),
      window: {},
      MouseEvent: Acara,
      KeyboardEvent: Acara,
      CustomEvent: Acara,
      setTimeout: (f: () => void, ms: number) => {
        waktu += ms;
        if (waktu >= munculkan) { tampil = true; munculkan = Infinity; }
        f();
      },
      document: {
        getElementById: () => lapisan,
        querySelectorAll: (s: string) => {
          if (s === k.dialogUnduh) return tampil ? [dialog] : [];
          return s === k.itemMenu && menu ? [item] : [];
        },
        dispatchEvent: (e: Acara) => tindakan.push(e.type),
      },
    });
    const unduh = () => u.ambilDokumen(k, () => pesan, { jenis: jalur === "PDF tertunda" ? "pdf" : "html" }, 100, waktu + 60_000);
    if (jalur.endsWith("kehabisan waktu")) {
      const batas = waktu + 1;
      const selesai = u.ambilDokumen(k, () => pesan, { jenis: "pdf" }, 100, batas);
      if (jalur === "dialog kehabisan waktu") {
        await assert.rejects(selesai, /Tutup peringatan/);
        assert.deepEqual(tindakan, ["panah", "Cancel"]);
      } else {
        assert.equal((await selesai).gagal, "waktu-habis");
        assert.deepEqual(tindakan, []);
      }
      assert.equal(waktu, batas);
      return;
    }
    if (jalur === "dialog lama") {
      await assert.rejects(unduh, /Tutup dialog/);
      assert.deepEqual(tindakan, []);
      tampil = false;
      assert.equal((await unduh()).gagal, "peringatan-wa");
      assert.deepEqual(tindakan, ["panah", "Cancel"]);
      return;
    }
    if (jalur === "dialog baru ambigu" || jalur === "nama mirip peringatan") {
      await assert.rejects(unduh, /Tutup peringatan/);
      tampil = false;
      assert.equal((await unduh()).gagal, "berhenti");
      assert.deepEqual(tindakan, ["panah"]);
      return;
    }
    const harapan = {
      panah: ["panah", "Cancel"],
      menu: ["menu", "app-tangkap-pasang", "Batal", "app-tangkap-lepas"],
      "pesan paragraf": ["panah", "Cancel"],
      "pesan strong": ["panah", "Cancel"],
      kotak: ["menu cadangan", "app-tangkap-pasang", "Cancel", "app-tangkap-lepas"],
      "PDF tertunda": ["panah", "menu", "Cancel"],
    }[jalur];
    assert.equal((await unduh()).gagal, "peringatan-wa");
    assert.equal(tampil, false);
    assert.deepEqual(tindakan, harapan);
    if (jalur !== "PDF tertunda") assert.equal((await unduh()).gagal, "peringatan-wa");
  });
}

function unduhUji({ batalDiPanah = false, namaUnduhan = "uji.pdf" } = {}) {
  const k = konfigurasi;
  const origin = "https://web.whatsapp.com";
  const lapisan = { dataset: {} as Record<string, string> };
  const tindakan: string[] = [];
  const dasar = Date.now();
  let waktu = dasar;
  let panah = batalDiPanah;
  let menu = false;
  let ukuran = 10;
  let nama = namaUnduhan;
  const el = {
    querySelector: () => null,
    getBoundingClientRect: () => ({ left: 0, top: 0, width: 10, height: 10 }),
    querySelectorAll: (s: string) => {
      if (s !== "[data-icon]" || !panah) return [];
      return [{
        getAttribute: () => "download",
        closest: () => null,
        dispatchEvent: (e: Acara) => { if (e.type === "click") tindakan.push("panah"); },
      }];
    },
    dispatchEvent: (e: Acara) => { if (e.type === "contextmenu") menu = true; },
  };
  const item = {
    innerText: "Download",
    querySelector: () => null,
    getClientRects: () => [1],
    dispatchEvent: (e: Acara) => {
      if (e.type !== "click") return;
      menu = false;
      tindakan.push("simpan");
      lapisan.dataset.berkasUrl = `blob:${origin}/uji`;
      lapisan.dataset.berkasNama = nama;
    },
  };
  class Waktu extends Date { static now() { return waktu; } }
  const konteks = createContext({
    location: { origin },
    Date: Waktu,
    performance: { now: () => waktu - dasar },
    window: {},
    CustomEvent: Acara,
    MouseEvent: Acara,
    KeyboardEvent: Acara,
    AbortController,
    btoa,
    fetch: async () => new Response(new Uint8Array(ukuran)),
    setInterval: () => 0,
    clearInterval: () => {},
    clearTimeout: () => {},
    setTimeout: (f: () => void, ms: number) => {
      if (ms > 1000) return;
      waktu += ms;
      if (panah && ms === 250) konteks.__appWaBatal = true;
      f();
    },
    document: {
      getElementById: () => lapisan,
      querySelectorAll: (s: string) => s === k.itemMenu && menu ? [item] : [],
      dispatchEvent: () => {},
    },
  });
  runInContext(sumber, konteks);
  const ambil = (nama: string, ukuran: number) => konteks.appWa._uji.ambilDokumen(
    k, () => el, { jenis: "pdf", nama, ukuran, langkah: 0 }, 5, waktu + 60_000,
  );
  return {
    ambil,
    tindakan,
    berikutnya: () => {
      panah = false;
      konteks.__appWaBatal = false;
      ukuran = 4;
      nama = "berikut.pdf";
      return ambil("berikut.pdf", 4);
    },
  };
}

test("batal pada pemeriksaan pertama panah menahan tangkapan berikutnya", async () => {
  const uji = unduhUji({ batalDiPanah: true });
  await assert.rejects(uji.ambil("uji.pdf", 10), { kode: "batal" });
  assert.equal((await uji.berikutnya()).gagal, "berhenti");
  assert.deepEqual(uji.tindakan, ["panah"]);
});

test("blob besar yang cocok dengan nama dan ukuran tidak menahan dokumen berikutnya", async () => {
  const uji = unduhUji();
  assert.equal((await uji.ambil("uji.pdf", 10)).gagal, "besar");
  assert.equal((await uji.berikutnya()).base64, "AAAAAA==");
});

test("blob besar yang namanya berbeda tetap menahan dokumen berikutnya", async () => {
  const uji = unduhUji({ namaUnduhan: "lain.pdf" });
  assert.equal((await uji.ambil("uji.pdf", 10)).gagal, "besar");
  assert.equal((await uji.berikutnya()).gagal, "berhenti");
});

for (const alasan of ["batas waktu", "batal"]) {
  test(`pengambilan gambar menghormati ${alasan}`, async () => {
    let hentikan!: () => void;
    let tenggat: number | undefined;
    let sinyal: AbortSignal | undefined;
    const waktu = Date.now();
    class Waktu extends Date { static now() { return waktu; } }
    const konteks = createContext({
      Date: Waktu,
      AbortController,
      setTimeout: (f: () => void, ms: number) => { tenggat = ms; if (alasan === "batas waktu") hentikan = f; },
      setInterval: (f: () => void) => { if (alasan === "batal") hentikan = f; },
      clearTimeout: () => {},
      clearInterval: () => {},
      fetch: (_url: string, opsi?: { signal: AbortSignal }) => {
        sinyal = opsi?.signal;
        if (!sinyal) return Promise.resolve(new Response());
        return new Promise((_resolve, reject) => sinyal?.addEventListener("abort", () => reject(sinyal?.reason)));
      },
      btoa,
    });
    runInContext(sumber, konteks);
    const gambar = konteks.appWa._uji.base64("blob:uji", waktu + 1000);
    assert.equal(tenggat, 1000);
    assert.ok(sinyal);
    if (alasan === "batal") konteks.__appWaBatal = true;
    hentikan();
    if (alasan === "batal") await assert.rejects(gambar, { kode: "batal" });
    else assert.equal(await gambar, null);
    assert.ok(sinyal.aborted);
  });
}

function sidebarUji() {
  const tindakan: string[] = [];
  const judul = { getAttribute: () => "Chat uji" };
  const baris = {
    getClientRects: () => [1],
    querySelector: (s: string) => s === konfigurasi.judulChat ? judul : null,
    dispatchEvent: () => tindakan.push("klik chat"),
  };
  const pane = {
    getAttribute: () => null,
    scrollHeight: 200,
    clientHeight: 100,
    get scrollTop() { return 0; },
    set scrollTop(_posisi: number) { tindakan.push("gulir"); },
    querySelectorAll: (s: string) => s === konfigurasi.barisChat ? [baris] : [],
  };
  return { tindakan, pane };
}

function pencarianUji(isi: { teks: string; tersembunyi?: boolean; input?: boolean }[], batalSaatJalan = false) {
  const k = konfigurasi;
  const { tindakan, pane } = sidebarUji();
  const hapus = {
    closest: () => hapus,
    getClientRects: () => [1],
    dispatchEvent: () => tindakan.push("hapus pencarian"),
  };
  const kontrol = { querySelectorAll: () => [hapus], contains: () => true };
  const kotak = isi.map(({ teks, tersembunyi, input }) => ({
    textContent: input ? "" : teks,
    value: input ? teks : undefined,
    getClientRects: () => tersembunyi ? [] : [1],
    closest: () => kontrol,
  }));
  let batalkan = batalSaatJalan;
  let waktu = Date.now();
  class Waktu extends Date { static now() { return waktu; } }
  const konteks = createContext({
    Date: Waktu,
    navigator: { language: "id-ID" },
    MouseEvent: Acara,
    window: {},
    setTimeout: (f: () => void, ms: number) => {
      waktu += ms;
      if (batalkan) { batalkan = false; konteks.appWa.batal(); }
      f();
    },
    document: {
      getElementById: () => null,
      querySelectorAll: (s: string) => s === k.kotakCariChat ? kotak : [],
      querySelector: (s: string) => s === k.daftarChat ? pane : null,
    },
  });
  runInContext(sumber, konteks);
  return {
    daftar: () => konteks.appWa.daftar(k, "2026-01-01"),
    tarik: () => konteks.appWa.tarik(k, "Chat lain", "2026-01-01", "2026-01-02"),
    tindakan,
  };
}

test("batal saat membaca daftar menghentikan tarikan itu, dan daftar berikutnya bisa dibaca", async () => {
  const { daftar } = pencarianUji([], true);
  assert.equal((await daftar()).gagal, "batal");
  assert.equal((await daftar()).chats[0].nama, "Chat uji");
});

test("pencarian berisi teks menghentikan daftar dan tarik sebelum klik atau gulir", async () => {
  for (const input of [false, true]) {
    const { daftar, tarik, tindakan } = pencarianUji([{ teks: "filter uji", input }, { teks: "tersembunyi", tersembunyi: true }]);
    const gagal = { gagal: "cari-chat", pesan: "Kosongkan kotak cari WhatsApp dulu, lalu ulangi." };
    assert.deepEqual(j(await daftar()), gagal);
    assert.deepEqual(j(await tarik()), gagal);
    assert.deepEqual(tindakan, []);
  }
});

test("pencarian ambigu membiarkan daftar dan kegagalan chat biasa berjalan", async () => {
  const { daftar, tarik, tindakan } = pencarianUji([{ teks: "filter uji" }, { teks: "" }]);
  assert.equal((await daftar()).chats[0].nama, "Chat uji");
  assert.equal((await tarik()).gagal, "chat-tidak-ketemu");
  assert.ok(tindakan.length > 0 && tindakan.every((aksi) => aksi === "gulir"));
});

test("pencarian kosong atau tersembunyi membiarkan daftar berjalan", async () => {
  const { daftar } = pencarianUji([{ teks: "   " }, { teks: "filter lama", tersembunyi: true }]);
  assert.equal((await daftar()).chats[0].nama, "Chat uji");
});

test("gambar masih bisa dibaca sesudah tenggat dokumen terpakai", async () => {
  const k = { ...konfigurasi, maksByteDokumen: 2048 };
  const { pane } = sidebarUji();
  const mulai = Date.parse("2026-12-03T12:00:00Z");
  let waktu = mulai;
  const kotak = { left: 0, right: 100, top: 0, bottom: 100 };
  const kepala = (tanggal: string) => ({ getAttribute: () => `[08:00, ${tanggal}] Uji: `, querySelectorAll: () => [] });
  const dok = { textContent: "uji.pdf \u2022 PDF \u2022 1 kB", closest: () => null, querySelectorAll: () => [] };
  const img = { getAttribute: () => "blob:foto-uji", closest: () => null };
  let adaDokumen = false;
  const pesan = {
    getAttribute: () => "conv-msg-uji",
    getBoundingClientRect: () => kotak,
    closest: () => null,
    matches: () => false,
    querySelector: (s: string) => {
      if (s === k.kepalaPesan) return kepala("01/12/2026");
      return s === k.wadahPesan ? pesan : null;
    },
    querySelectorAll: (s: string) => {
      if (s === k.dokumenPesan) return [dok];
      return s === k.gambarPesan ? [img] : [];
    },
    scrollIntoView: () => { adaDokumen = true; waktu += 179_000; },
  };
  const panel = {
    scrollTop: 0,
    scrollHeight: 100,
    clientHeight: 100,
    getBoundingClientRect: () => kotak,
    querySelector: (s: string) => s === k.pesan ? pesan : null,
    querySelectorAll: (s: string) => {
      if (s === k.kepalaPesan) return [kepala("30/11/2026")];
      return s === k.pesan ? [pesan] : [];
    },
  };
  const lapisan = { dataset: {} };
  const diminta: string[] = [];
  let batasFetch: number | undefined;
  class Waktu extends Date { static now() { return waktu; } }
  const konteks = createContext({
    Date: Waktu,
    navigator: { language: "id-ID" },
    performance: { now: () => waktu - mulai },
    Math: Object.assign(Object.create(Math), { random: () => 0 }),
    MouseEvent: Acara,
    AbortController,
    btoa,
    window: {},
    setInterval: () => 0,
    clearInterval: () => {},
    clearTimeout: () => {},
    setTimeout: (f: () => void, ms: number) => {
      if (adaDokumen && ms > 1000) { batasFetch = ms; return; }
      if (waktu === mulai) waktu += 230_000;
      waktu += ms;
      f();
    },
    fetch: async (url: string) => { diminta.push(url); return new Response(new Uint8Array([1])); },
    document: {
      getElementById: () => lapisan,
      querySelectorAll: () => [],
      querySelector: (s: string) => {
        if (s === k.daftarChat) return pane;
        if (s === k.panelPesan) return panel;
        if (s === k.judulPercakapan) return { textContent: "Chat uji", querySelector: () => null };
        return null;
      },
    },
  });
  runInContext(sumber, konteks);
  const hasil = await konteks.appWa.tarik(k, "Chat uji", "2026-12-01", "2026-12-01", ["day", "month", "year"]);
  assert.equal(hasil.gagal, undefined);
  assert.equal(hasil.dokumenGagal["waktu-habis"], 1);
  assert.deepEqual(diminta, ["blob:foto-uji"]);
  assert.equal(batasFetch, 8750);
  assert.equal(hasil.gambar[0].base64, "AQ==");
});

/** Nilai dari konteks vm punya prototipe lain; disamakan dulu supaya bisa dibandingkan. */
const j = (v: unknown) => JSON.parse(JSON.stringify(v));
/** Tanda arah teks, ditulis dari kode karakternya supaya terlihat jelas di sumber tes. */
const LRM = String.fromCharCode(0x200e);
const FSI = String.fromCharCode(0x2068);
const PDI = String.fromCharCode(0x2069);

const DMY = ["day", "month", "year"];
const MDY = ["month", "day", "year"];
const HARI_INI = "2026-12-01"; // Selasa

test("kepala pesan dibaca jadi jam, tanggal, dan pengirim", () => {
  const u = pembaca();
  assert.deepEqual(j(u.bacaKepala("[14:05, 30/11/2026] Akun B: ")), { jam: "14:05", tanggalTeks: "30/11/2026", dari: "Akun B" });
  assert.deepEqual(j(u.bacaKepala("[2:05 PM, 11/30/2026] Akun: B: ")), { jam: "14:05", tanggalTeks: "11/30/2026", dari: "Akun: B" });
  assert.deepEqual(j(u.bacaKepala(`${LRM}[09.15, 1/12/2026] ${FSI}+62 800${PDI}: `)), { jam: "09:15", tanggalTeks: "1/12/2026", dari: "+62 800" });
  assert.equal(u.bacaKepala("tanpa kurung"), null);
  assert.equal(u.bacaJam("12:30 AM"), "00:30");
  assert.equal(u.bacaJam("12:30 p.m."), "12:30");
  assert.equal(u.bacaJam("25:00"), null);
});

test("tanggal angka mengikuti urutan", () => {
  const u = pembaca();
  assert.deepEqual(j(u.urutanTanggal("id-ID")), DMY);
  assert.deepEqual(j(u.urutanTanggal("en-US")), MDY);
  assert.equal(u.tanggalAngka("30/11/2026", DMY), "2026-11-30");
  assert.equal(u.tanggalAngka("11/30/26", MDY), "2026-11-30");
  assert.equal(u.tanggalAngka("31/11/2026", DMY), null);
  assert.equal(u.tanggalAngka("30/11/2026", MDY), null);
});

test("label waktu relatif, dan label yang dianggap pemisah hari", () => {
  const u = pembaca("id-ID");
  assert.equal(u.labelRelatif("14:05", HARI_INI), HARI_INI);
  assert.equal(u.labelRelatif("Kemarin", HARI_INI), "2026-11-30");
  assert.equal(u.labelRelatif("Yesterday", HARI_INI), "2026-11-30");
  assert.equal(u.labelRelatif("Hari ini", HARI_INI), HARI_INI);
  assert.equal(u.labelRelatif("Jumat", HARI_INI), "2026-11-27");
  assert.equal(u.labelRelatif(`${FSI}Friday${PDI}`, HARI_INI), "2026-11-27");
  assert.equal(u.labelRelatif("24/11/2026", HARI_INI), null);
  assert.equal(u.labelKeTanggal("24/11/2026", HARI_INI, DMY), "2026-11-24");
  assert.equal(u.labelKeTanggal("24/11/2026", HARI_INI, null), null);
  assert.equal(u.labelTanggal("Yesterday", HARI_INI), true);
  assert.equal(u.labelTanggal("24/11/2026", HARI_INI), true);
  // Pembatas "pesan belum dibaca" bukan pemisah hari.
  assert.equal(u.labelTanggal("3 unread messages", HARI_INI), false);
  assert.equal(u.labelTanggal("3 pesan belum dibaca", HARI_INI), false);
});

test("urutan di daftar chat dipilih dari label, termasuk aturan seminggu terakhir", () => {
  const u = pembaca("id-ID");
  const hasil = (label: string[], locale: string) => {
    const r = u.urutanDaftar(label, locale, HARI_INI);
    return { urutan: j(r.urutan), yakin: r.yakin };
  };
  // WhatsApp berbahasa Inggris (bulan/hari) di browser berbahasa Indonesia.
  assert.deepEqual(hasil(["11/24/2026", "11/20/2026", "11/3/2026"], "id-ID"), { urutan: MDY, yakin: true });
  assert.deepEqual(hasil(["24/11/2026", "20/11/2026"], "en-US"), { urutan: DMY, yakin: true });
  // "1/12/2026" sebagai 1 Des belum seminggu (WhatsApp akan menulis nama hari), jadi d/m salah.
  assert.deepEqual(hasil(["1/12/2026", "3/11/2026"], "id-ID"), { urutan: MDY, yakin: true });
  // Sama-sama mungkin dan hasilnya berbeda: tidak yakin.
  assert.equal(hasil(["3/11/2026", "2/11/2026"], "id-ID").yakin, false);
  assert.deepEqual(hasil([], "id-ID"), { urutan: null, yakin: false });
});

test("selama urutan belum pasti, daftar chat memakai tanggal paling baru yang mungkin", () => {
  const u = pembaca("id-ID");
  const { lolos } = u.urutanDaftar(["3/11/2026", "2/11/2026"], "id-ID", HARI_INI);
  // 3 Nov (d/m) atau 11 Mar (m/d): yang dipakai 3 Nov, supaya chat tidak terbuang dari rentang.
  assert.equal(u.terakhirPalingBaru("3/11/2026", HARI_INI, lolos), "2026-11-03");
  assert.equal(u.terakhirPalingBaru("Kemarin", HARI_INI, lolos), "2026-11-30");
  assert.equal(u.terakhirPalingBaru("", HARI_INI, lolos), null);
});

test("urutan di chat harus cocok dengan pemisah hari relatif, dan tidak menebak", () => {
  const u = pembaca("en-US");
  const kepala = (t: string) => ({ kepala: { tanggalTeks: t } });
  // Bahasa browser m/d, tapi pemisah "Yesterday" (30 Nov) di atas "30/11/2026" membuktikan d/m.
  const pesan = [kepala("27/11/2026"), { pemisah: "Yesterday", ...kepala("30/11/2026") }, kepala("30/11/2026")];
  assert.deepEqual(j(u.pilihUrutan(pesan, "en-US", HARI_INI, null)), DMY);
  // Pemisah di atas pesan sistem diteruskan ke pesan berikutnya.
  const lewatSistem = [kepala("27/11/2026"), { pemisah: "Yesterday", sistem: true }, kepala("30/11/2026")];
  assert.deepEqual(j(u.pilihUrutan(lewatSistem, "en-US", HARI_INI, null)), DMY);
  // Ambigu (semua hari ≤ 12) tanpa bukti: gagal, tidak memilih bahasa browser.
  const ambigu = [kepala("3/11/2026"), kepala("4/11/2026")];
  assert.equal(u.pilihUrutan(ambigu, "en-US", HARI_INI, null), null);
  // Urutan dari daftar chat dipakai, tapi tetap dicek dengan bukti di chat ini.
  assert.deepEqual(j(u.pilihUrutan(ambigu, "en-US", HARI_INI, DMY)), DMY);
  assert.equal(u.pilihUrutan(pesan, "en-US", HARI_INI, MDY), null);
});

test("pesan tanpa kepala memakai pemisah hari, termasuk yang ada di atas pesan sistem", () => {
  const u = pembaca();
  assert.deepEqual(
    j(u.tentukanTanggal(
      [
        { kepala: { tanggalTeks: "28/11/2026" } },
        { kepala: null },
        { pemisah: "Kemarin", sistem: true },
        { kepala: null },
        { kepala: { tanggalTeks: "30/11/2026" } },
        { pemisah: "Hari ini", kepala: null },
      ],
      DMY,
      HARI_INI,
    )),
    ["2026-11-28", "2026-11-28", "2026-11-30", "2026-11-30", "2026-11-30", "2026-12-01"],
  );
});

test("teks pesan membawa emoji dan tanda format seperti ekspor HP", () => {
  const u = pembaca();
  const teks = (data: string) => ({ nodeType: 3, data });
  const el = (tagName: string, childNodes: unknown[] = [], alt?: string) => ({
    nodeType: 1,
    tagName,
    childNodes,
    getAttribute: (n: string) => (n === "alt" ? alt ?? null : null),
  });
  const pesan = el("SPAN", [
    teks("Printer "),
    el("STRONG", [teks("mati")]),
    teks(" lagi "),
    el("IMG", [], "😭"),
    el("BR"),
    el("EM", [teks("sudah dicek")]),
    teks(LRM),
  ]);
  assert.equal(u.teksPesan(pesan), "Printer *mati* lagi 😭\n_sudah dicek_");
  assert.equal(u.teksPesan(null), "");
});

test("tombol dikenali dari teks konfigurasi, bukan sembarang tombol", () => {
  const u = pembaca();
  const pola = ["older messages", "pesan lama"];
  assert.equal(u.memuat("Click here to get older messages from your phone.", pola), true);
  assert.equal(u.memuat("Klik di sini untuk mendapatkan pesan lama dari telepon Anda.", pola), true);
  assert.equal(u.memuat("Block", pola), false);
  assert.equal(u.memuat("Blokir", pola), false);
  assert.equal(u.memuat("Block", null), false);
});

test("tema kartu mengikuti latar WhatsApp Web", () => {
  const u = pembaca();
  assert.equal(u.latarGelap("rgb(17, 27, 33)"), true);
  assert.equal(u.latarGelap("rgb(255 255 255)"), false);
  assert.equal(u.latarGelap("rgba(240, 242, 245, 1)"), false);
  assert.equal(u.latarGelap("rgba(0, 0, 0, 0)"), null);
  assert.equal(u.latarGelap("oklch(0.2 0.01 250)"), null);
  assert.equal(u.latarGelap(""), null);
  assert.equal(u.latarGelap(null), null);
});

test("jeda antar-chat berhenti saat dibatalkan", async () => {
  const konteks = createContext({ navigator: { language: "id-ID", languages: ["id-ID"] }, Intl, Date, console, setTimeout });
  runInContext(sumber, konteks);
  const g = konteks as unknown as { appWa: { jeda: (ms: number) => Promise<unknown> }; __appWaBatal?: boolean };
  assert.deepEqual(j(await g.appWa.jeda(0)), { selesai: true });
  const mulai = Date.now();
  setTimeout(() => {
    g.__appWaBatal = true;
  }, 50);
  assert.deepEqual(j(await g.appWa.jeda(5000)), { gagal: "batal", pesan: "Tarikan dibatalkan." });
  assert.ok(Date.now() - mulai < 1000);
});

test("pembaca versi baru menggantikan versi lama yang masih ada di tab", () => {
  const konteks = createContext({ navigator: { language: "id-ID", languages: ["id-ID"] }, Intl, Date, console, appWa: { lama: true } });
  runInContext(sumber, konteks);
  const g = konteks as unknown as { appWa: { versi?: number; lama?: boolean; jeda?: unknown } };
  assert.equal(g.appWa.lama, undefined);
  assert.equal(typeof g.appWa.jeda, "function");
  const sekarang = g.appWa;
  runInContext(sumber, konteks);
  assert.equal(g.appWa, sekarang);
});

test("keterangan kotak dokumen dibaca jadi nama, jenis, dan ukuran", () => {
  const u = pembaca();
  assert.equal(u.ukuranTeks("Laporan uji 4.pptx14 pages • PPTX • 88 kB"), 88 * 1024);
  assert.equal(u.ukuranTeks("Rekaman uji.mp4MP4 • 19 MB"), 19 * 1024 * 1024);
  assert.equal(u.ukuranTeks("Data uji.xlsxXLSX · 1,5 MB"), 1.5 * 1024 * 1024);
  assert.equal(u.ukuranTeks("Catatan 5MB.txtTXT • 512 B"), 512);
  assert.equal(u.ukuranTeks("tanpa ukuran"), null);
  assert.equal(u.namaDokumen("Laporan uji 4.pptx14 pages • PPTX • 88 kB", "pptx"), "Laporan uji 4.pptx");
  assert.equal(u.namaDokumen("Laporan uji 4.pptx14 pages • PPTX • 88 kB", null), "Laporan uji 4.pptx");
  assert.equal(u.namaDokumen(`${LRM}Rekaman uji 102.m4a.mp4MP4 • 19 MB`, "mp4"), "Rekaman uji 102.m4a.mp4");
  assert.equal(u.namaDokumen("VIDEO UJI.MP4MP4 • 19 MB", "mp4"), "VIDEO UJI.MP4");
  assert.equal(u.namaDokumen("Laporan 2024.pdf3 pages • PDF • 1 MB", "pdf"), "Laporan 2024.pdf");
  assert.equal(u.namaDokumen("88 kB", "pdf"), null);
  assert.equal(u.namaDokumen("88 kB", null), null);
  const pola = "^document-([A-Za-z0-9]+)-icon$";
  assert.equal(u.jenisDokumen(["msg-dblcheck", "document-PPTX-icon"], "Laporan uji.pptx", pola), "pptx");
  assert.equal(u.jenisDokumen(["msg-dblcheck"], "Laporan uji.PDF", pola), "pdf");
  assert.equal(u.jenisDokumen([], null, pola), null);
  // Pola rusak dari konfigurasi tidak menggagalkan tarikan.
  assert.equal(u.jenisDokumen(["document-PDF-icon"], "Laporan uji.docx", "("), "docx");
});

test("jenis dokumen diambil dari label WhatsApp, bukan dari nama ikon", () => {
  const u = pembaca();
  const daftar = ["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "csv", "zip"];
  assert.equal(u.jenisDariLabel("Laporan uji 4.pptx14 pages • PPTX • 88 kB", daftar), "pptx");
  assert.equal(u.jenisDariLabel("Data uji.xlsxXLSX · 1,5 MB", daftar), "xlsx");
  assert.equal(u.jenisDariLabel("Catatan lama.pptPPT • 300 kB", daftar), "ppt");
  assert.equal(u.jenisDariLabel("Laporan bulanan tanpa akhiranPDF • 1 MB", daftar), "pdf");
  assert.equal(u.jenisDariLabel("Rekaman uji.mp4MP4 • 19 MB", daftar), null);
  assert.equal(u.jenisDariLabel("Rekaman uji • MP4 • 19 MB", daftar), null);
  assert.equal(u.jenisDariLabel("Laporan uji.pdf", daftar), null);
  // Label lain yang berakhiran jenis yang diizinkan tidak ikut lolos; nama huruf besar tetap bisa.
  assert.equal(u.jenisDariLabel("Arsip uji • GZIP • 1 MB", daftar), null);
  assert.equal(u.jenisDariLabel("Arsip uji.gzGZIP • 1 MB", daftar), null);
  assert.equal(u.jenisDariLabel("LAPORAN UJI.PDFPDF • 1 MB", daftar), "pdf");
  // WhatsApp menulis label huruf besar; label huruf kecil tidak dipakai.
  assert.equal(u.jenisDariLabel("Laporan uji • pdf • 1 MB", daftar), null);
  const kB = 1024;
  const MB = 1024 * kB;
  // Ikon PowerPoint yang namanya bukan akhiran file tidak lagi menolak PPTX.
  assert.deepEqual(j(u.infoDariTeks("Laporan uji 4.pptx14 pages • PPTX • 88 kB", "powerpoint", daftar)), {
    jenis: "pptx",
    ukuran: 88 * kB,
    langkah: kB,
    nama: "Laporan uji 4.pptx",
  });
  assert.deepEqual(j(u.infoDariTeks("Laporan 2024.pdf3 pages • PDF • 1 MB", "pdf", daftar)), {
    jenis: "pdf",
    ukuran: MB,
    langkah: MB,
    nama: "Laporan 2024.pdf",
  });
  // Tanpa label jenis yang diizinkan, jenis tetap dari ikon, jadi video tetap ditolak.
  assert.deepEqual(j(u.infoDariTeks("Rekaman uji.mp4MP4 • 19 MB", "mp4", daftar)), {
    jenis: "mp4",
    ukuran: 19 * MB,
    langkah: MB,
    nama: "Rekaman uji.mp4",
  });
  assert.equal(u.infoDariTeks("tanpa keterangan", null, daftar).jenis, null);
  assert.equal(u.langkahUkuran("Data uji.xlsxXLSX · 1,5 MB"), Math.round(MB / 10));
  assert.equal(u.langkahUkuran("Catatan.txtTXT • 512 B"), 1);
  assert.equal(u.langkahUkuran("tanpa ukuran"), 0);
});

test("kotak dokumen seperti di DOM WhatsApp Web: tanpa spasi di sekitar titik dan ada teks ikon", () => {
  const u = pembaca();
  const daftar = ["pdf", "doc", "docx", "xls", "xlsx", "ppt", "pptx", "txt", "csv", "zip"];
  const kB = 1024;
  const MB = 1024 * kB;
  // Bentuk teks DOM yang terlihat di WhatsApp Web: jarak antar-keterangan dari CSS, bukan spasi,
  // titik lagi di ujung, dan teks ikon (judul SVG lalu huruf ikon) di depan nama file.
  const pptx = "document-P-iconPLaporan uji 4.pptx14 pages•PPTX•88 kB•";
  const pdf = "document-PDF-iconPDFPanduan uji 2024.pdf15 pages•PDF•1 MB•";
  assert.equal(u.jenisDariLabel(pptx, daftar), "pptx");
  assert.equal(u.jenisDariLabel(pdf, daftar), "pdf");
  assert.equal(u.ukuranTeks(pptx), 88 * kB);
  assert.equal(u.langkahUkuran(pdf), MB);
  assert.equal(u.namaDokumen("Laporan uji 4.pptx14 pages•PPTX•88 kB•", "pptx"), "Laporan uji 4.pptx");
  assert.equal(u.namaDokumen("Laporan uji 4.pptx14 pages•PPTX•88 kB•", null), "Laporan uji 4.pptx");
  // Elemen label dan nama file dari konfigurasi didahulukan: ikon PowerPoint bernama
  // `document-P-icon`, dan nama dari teks kotak ikut memuat teks ikon.
  assert.deepEqual(j(u.infoDariTeks(pptx, "p", daftar, { label: "PPTX", nama: "Laporan uji 4.pptx" })), {
    jenis: "pptx",
    ukuran: 88 * kB,
    langkah: kB,
    nama: "Laporan uji 4.pptx",
  });
  assert.deepEqual(j(u.infoDariTeks(pdf, "pdf", daftar, { label: "PDF", nama: "Panduan uji 2024.pdf" })), {
    jenis: "pdf",
    ukuran: MB,
    langkah: MB,
    nama: "Panduan uji 2024.pdf",
  });
  // Label dari elemen dipakai apa adanya, jadi jenis lain tetap ditolak.
  assert.equal(u.infoDariTeks("Rekaman uji.mp4MP4•19 MB•", "mp4", daftar, { label: "MP4", nama: "Rekaman uji.mp4" }).jenis, "mp4");
  // Hub lama tanpa selektor elemen: tetap terbaca dari teks, tanpa spasi pun.
  assert.equal(u.infoDariTeks(pptx, "p", daftar).jenis, "pptx");
  assert.equal(u.infoDariTeks(pptx, "p", daftar, { label: null, nama: null }).jenis, "pptx");
  // Isi elemen yang bukan label jenis diabaikan.
  assert.equal(u.infoDariTeks(pptx, "p", daftar, { label: "14 pages", nama: "" }).jenis, "pptx");
  // PDF 1,44 MB yang ditulis "1 MB": diterima karena nama unduhannya sama dengan nama di pesan.
  const info = u.infoDariTeks(pdf, "pdf", daftar, { label: "PDF", nama: "Panduan uji 2024.pdf" });
  assert.equal(u.cocokBerkas(1509874, info, "Panduan uji 2024.pdf"), true);
  assert.equal(u.cocokBerkas(1509874, info, "Lampiran lain.pdf"), false);
  // Elemen di dalam kutipan balasan tidak dipakai; lebih dari satu kecocokan = tidak jelas.
  const elemen = (teks: string, diKutipan = false) => ({ textContent: teks, closest: (s: string) => (diKutipan && s === "Q" ? {} : null) });
  const kotak = (isi: unknown[]) => ({ querySelectorAll: () => isi });
  assert.equal(u.teksBagian(kotak([elemen("Lama.pdf", true), elemen("Baru.pdf")]), "span", "Q"), "Baru.pdf");
  assert.equal(u.teksBagian(kotak([elemen("A.pdf"), elemen("B.pdf")]), "span", "Q"), null);
  assert.equal(u.teksBagian(kotak([]), "span", "Q"), null);
  assert.equal(u.teksBagian(kotak([elemen("A.pdf")]), "", "Q"), null);
  assert.equal(u.teksBagian({ querySelectorAll: () => { throw new Error("selektor rusak"); } }, "[", "Q"), null);
});

test("dokumen dipilih menurut jenis, ukuran tertulis, dan batas per chat dari konfigurasi", () => {
  const u = pembaca();
  const aturan = u.aturanDokumen({ dokumenPesan: "[data-testid='document-thumb']", jenisDokumen: ["PDF", "pptx", 3], maksByteDokumen: 2097152, maksDokumenChat: 2 });
  assert.deepEqual(j(aturan), { jenis: ["pdf", "pptx"], maksByte: 2097152, maksChat: 2, aktif: true });
  assert.equal(u.tolakDokumen({ jenis: "pdf", ukuran: 90122 }, aturan, 0), null);
  assert.equal(u.tolakDokumen({ jenis: "pdf", ukuran: null }, aturan, 1), null);
  assert.equal(u.tolakDokumen({ jenis: "mp4", ukuran: 10 }, aturan, 0), "jenis");
  assert.equal(u.tolakDokumen({ jenis: null, ukuran: 10 }, aturan, 0), "jenis");
  assert.equal(u.tolakDokumen({ jenis: "pptx", ukuran: 2097153 }, aturan, 0), "besar");
  assert.equal(u.tolakDokumen({ jenis: "pptx", ukuran: 10 }, aturan, 2), "batas");
  // Hub lama tanpa konfigurasi dokumen: dokumen tidak diambil sama sekali.
  assert.equal(u.aturanDokumen({}).aktif, false);
  assert.equal(u.aturanDokumen({ dokumenPesan: "x", jenisDokumen: ["pdf"], maksDokumenChat: 10 }).aktif, false);
});

test("item menu yang diklik harus persis Download atau Unduh", () => {
  const u = pembaca();
  const daftar = ["download", "unduh"];
  assert.equal(u.teksUnduh("Download", daftar), true);
  assert.equal(u.teksUnduh(` Unduh ${LRM}`, daftar), true);
  assert.equal(u.teksUnduh("Download all", daftar), false);
  assert.equal(u.teksUnduh("Delete", daftar), false);
  assert.equal(u.teksUnduh("", daftar), false);
  assert.equal(u.teksUnduh(null, daftar), false);
  assert.equal(u.teksUnduh("Download", null), false);
});

test("Escape hanya dikirim saat menu pesan yang dibuka Bakase masih terbuka", () => {
  const terkirim: string[] = [];
  const elemen = (tampak: boolean) => ({ getClientRects: () => (tampak ? [{}] : []) });
  let item: ReturnType<typeof elemen>[] = [];
  const document = {
    querySelectorAll: (selektor: string) => {
      assert.equal(selektor, "[role='menuitem']");
      return item;
    },
    // Sisa kotak menu yang sedang menghilang (role dialog, tanpa item) selalu ada di halaman.
    querySelector: (selektor: string) => (selektor === "[role='dialog']" ? {} : null),
    dispatchEvent: (e: { key: string }) => {
      terkirim.push(e.key);
      return true;
    },
  };
  class KeyboardEvent {
    key: string;
    constructor(_jenis: string, opsi: { key: string }) {
      this.key = opsi.key;
    }
  }
  const u = pembaca("id-ID", { document, KeyboardEvent });
  const k = { itemMenu: "[role='menuitem']" };

  // Sesudah Download diklik menunya sudah tertutup: Escape di sini akan menutup chat.
  assert.equal(u.menuTerbuka(k), false);
  u.tutupMenu(k);
  item = [elemen(false)];
  assert.equal(u.menuTerbuka(k), false);
  u.tutupMenu(k);
  assert.deepEqual(terkirim, []);

  // Elemen lain di halaman yang cocok dengan selektor, sudah tampil sebelum menu dibuka.
  const lain = elemen(true);
  item = [lain];
  const sebelum = new Set<unknown>([lain]);
  assert.equal(u.menuTerbuka(k, sebelum), false);
  u.tutupMenu(k, sebelum);
  assert.deepEqual(terkirim, []);

  // Menu pesan terbuka (misalnya tanpa item Download): ditutup dengan Escape.
  item = [lain, elemen(false), elemen(true)];
  assert.equal(u.menuTerbuka(k, sebelum), true);
  u.tutupMenu(k, sebelum);
  assert.deepEqual(terkirim, ["Escape"]);

  assert.equal(u.menuTerbuka({}), false);
  assert.equal(u.menuTerbuka({ itemMenu: 5 }), false);
});

test("pesan dokumen membawa nama file aslinya", () => {
  const u = pembaca();
  assert.equal(u.teksDokumen("Laporan uji.pdf", ""), "Laporan uji.pdf");
  assert.equal(u.teksDokumen("Laporan uji.pdf", "tolong dicek"), "Laporan uji.pdf\ntolong dicek");
  assert.equal(u.teksDokumen("Laporan uji.pdf", "Laporan uji.pdf"), "Laporan uji.pdf");
  assert.equal(u.teksDokumen(null, "tolong dicek"), "tolong dicek");
});

test("hanya blob WhatsApp Web seukuran tulisan pesan yang dipakai", () => {
  const u = pembaca();
  const wa = "https://web.whatsapp.com";
  assert.equal(u.urlBlobWa(`blob:${wa}/1a2b`, wa), true);
  for (const url of ["blob:https://contoh.invalid/1a2b", `${wa}/1a2b`, `blob:${wa}.contoh.invalid/1a2b`, null]) {
    assert.equal(u.urlBlobWa(url, wa), false, String(url));
  }
  assert.equal(u.urlBlobWa("blob:null/1a2b", "null"), false);
  const kB = 1024;
  const MB = 1024 * kB;
  assert.equal(u.cocokUkuran(88 * kB + 400, 88 * kB), true);
  assert.equal(u.cocokUkuran(19.4 * MB, 19 * MB), true);
  assert.equal(u.cocokUkuran(1500, 512), true);
  assert.equal(u.cocokUkuran(200 * kB, 88 * kB), false);
  assert.equal(u.cocokUkuran(25 * MB, 19 * MB), false);
  assert.equal(u.cocokUkuran(5, null), true);
  // "1 MB" ditulis bulat: file 1,4 MB atau 1,99 MB tetap cocok, gambar kecil atau file 2,1 MB tidak.
  assert.equal(u.cocokUkuran(1.4 * MB, MB), false);
  assert.equal(u.cocokUkuran(1.4 * MB, MB, MB), true);
  assert.equal(u.cocokUkuran(1.99 * MB, MB, MB), true);
  assert.equal(u.cocokUkuran(0.6 * MB, MB, MB), true);
  assert.equal(u.cocokUkuran(50 * kB, MB, MB), false);
  assert.equal(u.cocokUkuran(2.1 * MB, MB, MB), false);
  // Satu angka di belakang koma: kelonggaran 10% tetap yang dipakai.
  assert.equal(u.cocokUkuran(1.62 * MB, 1.5 * MB, MB / 10), true);
  assert.equal(u.cocokUkuran(1.7 * MB, 1.5 * MB, MB / 10), false);
  assert.equal(u.cocokUkuran(200 * kB, 88 * kB, kB), false);
  // Kelonggaran angka bulat hanya kalau nama file unduhan sama dengan nama di pesan.
  const pdf = { jenis: "pdf", ukuran: MB, langkah: MB, nama: "Laporan uji 2024.pdf" };
  assert.equal(u.cocokBerkas(1.4 * MB, pdf, "Laporan uji 2024.pdf"), true);
  assert.equal(u.cocokBerkas(1.4 * MB, pdf, "Laporan_uji_2024.pdf"), true);
  assert.equal(u.cocokBerkas(1.4 * MB, { ...pdf, nama: "Laporan uji 2024" }, "Laporan uji 2024.pdf"), true);
  // Dua unduhan bersaing: unduhan lain seukuran 1,95 MB tidak diterima sebagai "1 MB".
  assert.equal(u.cocokBerkas(1.95 * MB, pdf, "Lampiran lain.pdf"), false);
  assert.equal(u.cocokBerkas(1.95 * MB, pdf, undefined), false);
  assert.equal(u.cocokBerkas(1.95 * MB, pdf, ""), false);
  assert.equal(u.cocokBerkas(1.95 * MB, { ...pdf, nama: null }, "Laporan uji 2024.pdf"), false);
  // Batas antar-kata tetap dihitung, dan akhiran hanya ditambahkan ke nama pesan yang tidak punya.
  assert.equal(u.cocokBerkas(1.95 * MB, { ...pdf, nama: "A-B.pdf" }, "AB.pdf"), false);
  assert.equal(u.cocokBerkas(1.95 * MB, { ...pdf, nama: "A-B.pdf" }, "A_B.pdf"), true);
  assert.equal(u.cocokBerkas(1.95 * MB, pdf, "Laporan uji 2024.pdf.pdf"), false);
  // Tanpa kecocokan nama, aturan 10% lama tetap berlaku.
  assert.equal(u.cocokBerkas(1.05 * MB, pdf, "Lampiran lain.pdf"), true);
  // Sesudah simpan yang tidak pasti, tab menahan pengambilan dokumen 5 menit.
  const t = 1_000_000;
  assert.equal(u.tangkapDitahan(undefined, t), false);
  assert.equal(u.tangkapDitahan(t, t + 4 * 60_000), true);
  assert.equal(u.tangkapDitahan(t, t + 5 * 60_000), false);
  assert.equal(u.tangkapDitahan("1", t), false);
});

test("blob dibaca bertahap dan berhenti di batas byte, waktu, atau batal", async () => {
  const konteks: Record<string, unknown> = { AbortController, setTimeout, clearTimeout, setInterval, clearInterval };
  const u = pembaca("id-ID", konteks);
  const jawab = (isi: Uint8Array<ArrayBuffer>) => async () => new Response(isi);
  const ok = await u.bacaBlob("blob:x", 5, 1000, jawab(new Uint8Array([1, 2, 3])));
  assert.deepEqual([...(ok.bytes ?? [])], [1, 2, 3]);
  assert.equal((await u.bacaBlob("blob:x", 5, 1000, jawab(new Uint8Array(10)))).gagal, "besar");
  const kepalaBesar = async () => ({ headers: new Headers({ "content-length": "99" }), body: null }) as unknown as Response;
  assert.equal((await u.bacaBlob("blob:x", 5, 1000, kepalaBesar)).gagal, "besar");
  const kosong = async () => new Response(new ReadableStream({ start: (c) => c.close() }));
  assert.equal((await u.bacaBlob("blob:x", 5, 1000, kosong)).gagal, "kosong");
  const macet = (_: string, opsi: { signal: AbortSignal }) =>
    new Promise<Response>((_, tolak) => opsi.signal.addEventListener("abort", () => tolak(new Error("berhenti"))));
  assert.equal((await u.bacaBlob("blob:x", 5, 50, macet)).gagal, "waktu-habis");
  konteks.__appWaBatal = true;
  const batal = pembaca("id-ID", konteks);
  await assert.rejects(batal.bacaBlob("blob:x", 5, 10_000, macet), (e: { kode?: string }) => e.kode === "batal");
  // Bacaan yang selesai sebelum pemeriksaan berkala tetap tidak dipakai kalau sudah dibatalkan.
  await assert.rejects(batal.bacaBlob("blob:x", 5, 10_000, jawab(new Uint8Array([1]))), (e: { kode?: string }) => e.kode === "batal");
});

test("glow saat menarik WhatsApp sama dengan glow saat mengambil tabel app", () => {
  const penunjuk = readFileSync(new URL("../../extension/src/pointer.js", import.meta.url), "utf8");
  // Spasi, koma penutup, dan nol di depan desimal diabaikan supaya format ulang tidak memecah tes.
  const rata = (s: string) => s.replace(/\s+/g, " ").replace(/,\s*([}\]])/g, " $1").replace(/\b0\./g, ".");
  const animasi = (src: string, el: string) =>
    rata(src).match(new RegExp(String.raw`${el}\.animate\((\[[^\]]+\]), (\{[^}]+\})\)`))?.slice(1);
  const merah = penunjuk.match(/const RED = "([^"]+)";/)?.[1];
  const tepi = penunjuk.match(/\.tepi \{[^}]*box-shadow:([^;]+);/)?.[1];
  const app = animasi(penunjuk, "edge");
  const wa = animasi(sumber, "tepi");
  assert.ok(merah && tepi && app && wa, "tanda sibuk app atau tepi WhatsApp tidak ketemu");
  assert.equal(sumber.match(/const GLOW = "([^"]+)";/)?.[1], rata(tepi).trim().replaceAll("${RED}", merah));
  assert.deepEqual(wa, app);
  assert.match(sumber, /box-shadow:\$\{GLOW\}/);
  assert.match(rata(sumber), /reduced-motion: reduce\)"\)\.matches\) \{ tepi\.animate/);
});
