// Pembaca WhatsApp Web untuk Laporan IT. Disuntikkan panel.js ke tab web.whatsapp.com.
// Alamat elemen dan teks tombol datang dari hub (`konfigurasi`), tidak ditulis di sini, supaya
// perubahan tampilan WhatsApp cukup diperbaiki di hub. Hanya chat yang diminta yang dibuka dan
// dibaca; daftar chat hanya mengambil nama, waktu terakhir, dan tanda belum dibaca. Dokumen di
// rentang diambil lewat menu Download pesan; filenya ditangkap waweb-tangkap.js di dunia halaman.
(() => {
  // Naik setiap fungsi atau tampilan pembaca berubah, supaya tab yang masih memuat versi lama
  // (sebelum extension diperbarui) memakai yang baru.
  const VERSI = 11;
  if (globalThis.appWa?.versi === VERSI) return;

  const MAKS_GAMBAR = 10 * 1024 * 1024;
  const MAKS_GAMBAR_CHAT = 80;
  const BATAS_CHAT_MS = 4 * 60 * 1000;
  /** Waktu untuk semua dokumen satu chat, di luar batas membaca chat. */
  const BATAS_DOKUMEN_MS = 3 * 60 * 1000;
  /** File lama bisa perlu diunggah ulang dari HP sebelum WhatsApp Web bisa mengambilnya. */
  const TUNGGU_UNDUH_MS = 60 * 1000;
  const TUNGGU_SIMPAN_MS = 20 * 1000;
  /** Lama tab berhenti menangkap dokumen sesudah unduhan yang tidak pasti. Disimpan
   * di dunia extension tab ini, jadi tidak hilang oleh tarikan baru dan tidak bisa diubah halaman. */
  const JEDA_TANGKAP_MS = 5 * 60 * 1000;
  /** Keterangan di bawah nama dokumen: "14 pages • PPTX • 88 kB" atau "MP4 • 19 MB". Di teks DOM
   * tidak ada spasi di sekitar titik (jaraknya dari CSS) dan ada titik lagi di ujung:
   * "14 pages•PPTX•88 kB•". */
  const META_DOKUMEN =
    /(?:\d+\s+\S+?\s*[•·]\s*)?[A-Za-z0-9]{1,6}\s*[•·]\s*\d+(?:[.,]\d+)?\s?(?:B|[kK]B|MB|GB)(?:\s*[•·])?\s*$/;
  const UKURAN = /(\d+(?:[.,]\d+)?)\s?(B|[kK]B|MB|GB)(?![A-Za-z])/g;
  const SAYA = "Saya";
  const URUTAN = [["day", "month", "year"], ["month", "day", "year"], ["year", "month", "day"]];
  const ARAH_TEKS = /[\u200e\u200f\u202a-\u202e\u2066-\u2069\ufeff]/g;
  const TANGGAL_ANGKA = /\d{1,4}[./-]\d{1,2}[./-]\d{1,4}/;
  /** Angka acak di antara `min` dan `max`. Jeda dan langkah gulir dibuat tidak seragam supaya
   * ritme membaca mirip orang, bukan mesin. */
  const acak = (min, max) => min + Math.random() * (max - min);
  // Tunggu hanya diperpanjang (1–1,5×), tidak pernah diperpendek: sebagian tunggu adalah batas
  // pemeriksaan (dialog, riwayat yang belum termuat) yang sudah diukur.
  const tidur = (ms, batas = Infinity) => new Promise((r) =>
    setTimeout(r, Math.max(0, Math.min(batas - Date.now(), Math.round(ms * acak(1, 1.5))))));

  class GagalWa extends Error {
    constructor(kode, pesan) {
      super(pesan);
      this.kode = kode;
    }
  }

  function iso(d) {
    return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
  }

  function geser(tanggal, hari) {
    const [y, m, d] = tanggal.split("-").map(Number);
    return iso(new Date(y, m - 1, d + hari));
  }

  function bahasa() {
    const daftar = [...(navigator.languages ?? []), navigator.language, "id", "en"].filter(Boolean);
    return [...new Set(daftar)];
  }

  /** Urutan hari, bulan, dan tahun pada tanggal angka di bahasa browser. */
  function urutanTanggal(locale) {
    try {
      return new Intl.DateTimeFormat(locale, { day: "numeric", month: "numeric", year: "numeric" })
        .formatToParts(new Date(2026, 10, 30))
        .filter((p) => p.type === "day" || p.type === "month" || p.type === "year")
        .map((p) => p.type);
    } catch {
      return ["day", "month", "year"];
    }
  }

  function urutanSah(u) {
    return Array.isArray(u) && URUTAN.some((x) => x.join() === u.join());
  }

  /** Calon urutan, bahasa browser lebih dulu. */
  function calonUrutan(locale) {
    const lokal = urutanTanggal(locale);
    return [lokal, ...URUTAN.filter((u) => u.join() !== lokal.join())];
  }

  function bersih(teks) {
    return String(teks ?? "").replace(ARAH_TEKS, "").trim();
  }

  /** Teks memuat salah satu pola (huruf kecil) dari konfigurasi. */
  function memuat(teks, pola) {
    const kecil = bersih(teks).toLowerCase();
    return Array.isArray(pola) && pola.some((p) => typeof p === "string" && p && kecil.includes(p.toLowerCase()));
  }

  /** Tanggal angka (misalnya 30/11/2026) menjadi YYYY-MM-DD menurut urutan yang diberikan. */
  function tanggalAngka(teks, urutan) {
    const m = String(teks).match(/(\d{1,4})[./-](\d{1,2})[./-](\d{1,4})/);
    if (!m) return null;
    const nilai = {};
    urutan.forEach((jenis, i) => {
      nilai[jenis] = Number(m[i + 1]);
    });
    let { day, month, year } = nilai;
    if (year < 100) year += 2000;
    if (!(month >= 1 && month <= 12 && day >= 1 && day <= 31 && year >= 2000 && year <= 2100)) return null;
    const d = new Date(year, month - 1, day);
    return d.getMonth() === month - 1 ? iso(d) : null;
  }

  function sama(a, b) {
    return a.localeCompare(b, undefined, { sensitivity: "base" }) === 0;
  }

  /** Label yang menunjuk tanggal pasti tanpa angka: jam (hari ini), "Hari ini", "Kemarin", atau
   * nama hari dalam seminggu terakhir. Selain itu null. */
  function labelRelatif(label, hariIni) {
    const teks = bersih(label);
    if (!teks) return null;
    if (/^\d{1,2}[:.]\d{2}(\s?[AaPp]\.?\s?[Mm]\.?)?$/.test(teks)) return hariIni;
    const [y, m, d] = hariIni.split("-").map(Number);
    for (const lang of bahasa()) {
      try {
        const relatif = new Intl.RelativeTimeFormat(lang, { numeric: "auto" });
        if (sama(teks, relatif.format(0, "day"))) return hariIni;
        if (sama(teks, relatif.format(-1, "day"))) return geser(hariIni, -1);
        const namaHari = new Intl.DateTimeFormat(lang, { weekday: "long" });
        for (let k = 0; k < 7; k += 1) {
          if (sama(teks, namaHari.format(new Date(y, m - 1, d - k)))) return geser(hariIni, -k);
        }
      } catch {
        // Bahasa yang tidak dikenal browser dilewati.
      }
    }
    return null;
  }

  /** Label pemisah hari: label relatif, atau berpola tanggal angka. */
  function labelTanggal(label, hariIni) {
    const teks = bersih(label);
    return !!teks && teks.length <= 40 && (!!labelRelatif(teks, hariIni) || TANGGAL_ANGKA.test(teks));
  }

  /** Label waktu di daftar chat atau pemisah hari: label relatif, atau tanggal angka. */
  function labelKeTanggal(label, hariIni, urutan) {
    return labelRelatif(label, hariIni) ?? (urutan ? tanggalAngka(bersih(label), urutan) : null);
  }

  /** Atribut kepala pesan, misalnya "[14:05, 30/11/2026] Nama: ". */
  function bacaKepala(teks) {
    const m = bersih(teks).match(/^\[([^\]]+)\]\s?([\s\S]*?):\s?$/);
    if (!m) return null;
    const koma = m[1].indexOf(",");
    if (koma < 0) return null;
    const jam = bacaJam(m[1].slice(0, koma));
    const tanggalTeks = m[1].slice(koma + 1).trim();
    if (!jam || !tanggalTeks) return null;
    return { jam, tanggalTeks, dari: m[2].trim() };
  }

  function bacaJam(teks) {
    const m = String(teks ?? "").match(/(\d{1,2})[:.](\d{2})(?:\s*([AaPp])\.?\s?[Mm]\.?)?/);
    if (!m) return null;
    let jam = Number(m[1]);
    const menit = Number(m[2]);
    if (m[3]) {
      const pm = m[3].toLowerCase() === "p";
      if (jam === 12) jam = pm ? 12 : 0;
      else if (pm) jam += 12;
    }
    if (jam > 23 || menit > 59) return null;
    return `${String(jam).padStart(2, "0")}:${String(menit).padStart(2, "0")}`;
  }

  /** Urutan tanggal angka di daftar chat. Bahasa WhatsApp bisa berbeda dari bahasa browser, jadi
   * urutan dipilih dari labelnya: semua tanggal angka harus sah dan lebih tua dari seminggu
   * (yang lebih baru ditulis "Kemarin" atau nama hari). `yakin` kalau hanya satu urutan yang
   * lolos, atau semua yang lolos memberi tanggal yang sama. `lolos` untuk saringan yang tidak
   * boleh membuang chat selama urutan belum pasti. */
  function urutanDaftar(label, locale, hariIni) {
    if (!label.length) return { urutan: null, yakin: false, lolos: URUTAN };
    const batas = geser(hariIni, -6);
    const lolos = calonUrutan(locale).filter((u) => label.every((t) => {
      const tanggal = tanggalAngka(t, u);
      return tanggal && tanggal < batas;
    }));
    if (!lolos.length) return { urutan: null, yakin: false, lolos: URUTAN };
    const sama = lolos.every((u) => label.every((t) => tanggalAngka(t, u) === tanggalAngka(t, lolos[0])));
    return { urutan: lolos[0], yakin: lolos.length === 1 || sama, lolos };
  }

  /** Tanggal label daftar chat yang paling baru menurut semua urutan yang masih mungkin. */
  function terakhirPalingBaru(label, hariIni, lolos) {
    const relatif = labelRelatif(label, hariIni);
    if (relatif) return relatif;
    const hasil = lolos.map((u) => tanggalAngka(bersih(label), u)).filter(Boolean).sort();
    return hasil.at(-1) ?? null;
  }

  /** Urutan tanggal kepala pesan di satu chat: semua sah, tidak menurun, dan cocok dengan pemisah
   * hari relatif ("Kemarin", nama hari). Kalau `diberi` (dari daftar chat), hanya itu yang diuji. */
  function pilihUrutan(pesan, locale, hariIni, diberi) {
    const calon = urutanSah(diberi) ? [diberi] : calonUrutan(locale);
    const berkepala = pesan.filter((p) => p.kepala);
    const lolos = calon.filter((u) => {
      const hasil = berkepala.map((p) => tanggalAngka(p.kepala.tanggalTeks, u));
      if (!hasil.every(Boolean) || !hasil.every((t, i) => i === 0 || t >= hasil[i - 1])) return false;
      let pasti = null;
      for (const p of pesan) {
        if (p.pemisah) pasti = labelRelatif(p.pemisah, hariIni);
        if (p.kepala) {
          if (pasti && tanggalAngka(p.kepala.tanggalTeks, u) !== pasti) return false;
          pasti = null;
        }
      }
      return true;
    });
    if (!lolos.length) return null;
    const satuHasil = lolos.every((u) => berkepala.every((p) => tanggalAngka(p.kepala.tanggalTeks, u) === tanggalAngka(p.kepala.tanggalTeks, lolos[0])));
    return lolos.length === 1 || satuHasil ? lolos[0] : null;
  }

  /** Tanggal tiap pesan dalam urutan tampil. Pesan tanpa kepala (misalnya foto tanpa keterangan)
   * memakai pemisah hari di atasnya, atau tanggal pesan sebelumnya. */
  function tentukanTanggal(pesan, urutan, hariIni) {
    let kini = null;
    return pesan.map((p) => {
      if (p.pemisah) kini = labelKeTanggal(p.pemisah, hariIni, urutan) ?? kini;
      if (p.kepala) kini = tanggalAngka(p.kepala.tanggalTeks, urutan);
      return kini;
    });
  }

  /** Teks pesan seperti di ekspor HP: emoji dari alt gambar, dan tanda format WhatsApp. */
  function teksPesan(el) {
    if (!el) return "";
    const tanda = { STRONG: "*", B: "*", EM: "_", I: "_", DEL: "~", S: "~" };
    let out = "";
    const jalan = (n) => {
      if (n.nodeType === 3) out += n.data;
      else if (n.nodeType === 1) {
        if (n.tagName === "IMG") out += n.getAttribute("alt") ?? "";
        else if (n.tagName === "BR") out += "\n";
        else {
          const t = tanda[n.tagName] ?? "";
          out += t;
          for (const anak of n.childNodes) jalan(anak);
          out += t;
        }
      }
    };
    jalan(el);
    return out.replace(ARAH_TEKS, "").trim();
  }

  function penggulir(el) {
    if (!el) return null;
    if (el.scrollHeight > el.clientHeight + 5) return el;
    for (const anak of el.querySelectorAll("div")) {
      const gaya = getComputedStyle(anak).overflowY;
      if ((gaya === "auto" || gaya === "scroll") && anak.scrollHeight > anak.clientHeight + 5) return anak;
    }
    return el;
  }

  function cekBatal() {
    if (globalThis.__appWaBatal) throw new GagalWa("batal", "Tarikan dibatalkan.");
  }

  function klik(el) {
    for (const jenis of ["mousedown", "mouseup", "click"]) {
      el.dispatchEvent(new MouseEvent(jenis, { bubbles: true, cancelable: true, view: window }));
    }
  }

  async function tungguSampai(cek, sampai) {
    for (;;) {
      cekBatal();
      const sisa = sampai - Date.now();
      if (sisa <= 0) return null;
      const hasil = cek();
      if (hasil) return hasil;
      await new Promise((r) => setTimeout(r, Math.min(250, sisa)));
    }
  }

  function judulBaris(k, baris) {
    return bersih(baris.querySelector(k.judulChat)?.getAttribute("title"));
  }

  /** Menelusuri daftar chat dari atas. `tiapLangkah` menerima semua baris yang tampil sekaligus;
   * `tiapBaris` per baris, berhenti kalau mengembalikan false. */
  async function telusuriDaftar(k, tiapBaris, tiapLangkah = () => {}) {
    pastikanPencarianKosong(k);
    const wadah = document.querySelector(k.daftarChat);
    if (!wadah) throw new GagalWa("daftar-chat", "Daftar chat WhatsApp Web tidak ditemukan. Pastikan sudah login.");
    const gulir = penggulir(wadah);
    gulir.scrollTop = 0;
    await tidur(400);
    for (let langkah = 0; langkah < 400; langkah += 1) {
      cekBatal();
      // Baris yang baru masuk tampilan kadang belum berisi nama; ditunggu sebentar supaya tidak
      // terlewat.
      for (let tunggu = 0; tunggu < 5 && [...wadah.querySelectorAll(k.barisChat)].some((b) => !judulBaris(k, b)); tunggu += 1) {
        await tidur(200);
      }
      const baris = [...wadah.querySelectorAll(k.barisChat)];
      tiapLangkah(baris);
      for (const b of baris) {
        if (tiapBaris(b) === false) return;
      }
      const sebelum = gulir.scrollTop;
      gulir.scrollTop = sebelum + Math.max(200, gulir.clientHeight * acak(0.55, 0.8));
      await tidur(300);
      if (gulir.scrollTop === sebelum) return;
    }
  }

  async function daftar(k, dari) {
    if (!document.getElementById("app-wa-lapisan")) globalThis.__appWaBatal = false;
    try {
      const hariIni = iso(new Date());
      const terlihat = new Map();
      const ganda = new Set();
      const angka = [];
      let tuaBeruntun = 0;
      await telusuriDaftar(
        k,
        (baris) => {
          const nama = judulBaris(k, baris);
          if (!nama) return true;
          const label = bersih(baris.querySelector(k.jamChat)?.textContent);
          const lama = terlihat.get(nama);
          if (lama) {
            // Label bisa terisi belakangan, atau berubah karena pesan baru masuk.
            if (label) lama.label = label;
            return true;
          }
          if (TANGGAL_ANGKA.test(label)) angka.push(label);
          terlihat.set(nama, { nama, label, belumDibaca: !!baris.querySelector(k.belumDibaca) });
          const { lolos } = urutanDaftar(angka, navigator.language, hariIni);
          const terakhir = terakhirPalingBaru(label, hariIni, lolos);
          // Chat disematkan bisa lama; berhenti setelah beberapa chat berturut-turut lebih tua
          // menurut semua urutan yang masih mungkin.
          tuaBeruntun = terakhir && terakhir < dari ? tuaBeruntun + 1 : 0;
          return tuaBeruntun < 8;
        },
        // Dua baris bernama sama yang tampil bersamaan berarti dua chat yang berbeda.
        (baris) => {
          const nama = baris.map((b) => judulBaris(k, b)).filter(Boolean);
          for (const n of nama) if (nama.indexOf(n) !== nama.lastIndexOf(n)) ganda.add(n);
        },
      );
      const wadah = document.querySelector(k.daftarChat);
      if (wadah) penggulir(wadah).scrollTop = 0;
      const { urutan, yakin, lolos } = urutanDaftar(angka, navigator.language, hariIni);
      const chats = [...terlihat.values()]
        .filter((c) => !ganda.has(c.nama))
        .map((c) => ({
          nama: c.nama,
          terakhir: yakin ? labelKeTanggal(c.label, hariIni, urutan) : terakhirPalingBaru(c.label, hariIni, lolos),
          belumDibaca: c.belumDibaca,
        }))
        .filter((c) => !c.terakhir || c.terakhir >= dari);
      return { chats, urutan: yakin ? urutan : null, ganda: ganda.size };
    } catch (e) {
      return gagal(e);
    }
  }

  function pastikanPencarianKosong(k) {
    if (!k.kotakCariChat) return;
    const kotak = [...document.querySelectorAll(k.kotakCariChat)].filter(tampil);
    if (kotak.length === 1 && bersih(kotak[0].value ?? kotak[0].textContent)) {
      throw new GagalWa("cari-chat", "Kosongkan kotak cari WhatsApp dulu, lalu ulangi.");
    }
  }

  async function bukaChat(k, nama) {
    // Berhenti di temuan pertama: baris daftar dipakai ulang saat digulir, jadi elemen yang
    // disimpan bisa berisi chat lain kalau penelusuran diteruskan. Nama ganda sudah disaring di
    // daftar, dan judul percakapan dicek setelah dibuka.
    let ketemu = null;
    await telusuriDaftar(k, (baris) => {
      if (judulBaris(k, baris) !== nama) return true;
      ketemu = baris;
      return false;
    });
    if (!ketemu) throw new GagalWa("chat-tidak-ketemu", `Chat "${nama}" tidak ditemukan di daftar WhatsApp Web.`);
    klik(ketemu.querySelector(k.klikChat) ?? ketemu);
    for (let i = 0; i < 40; i += 1) {
      await tidur(250);
      const judul = document.querySelector(k.judulPercakapan);
      const teks = bersih(judul?.querySelector("[title]")?.getAttribute("title") ?? judul?.textContent);
      if (teks === nama && document.querySelector(k.panelPesan)) return;
    }
    throw new GagalWa("buka-chat", `Chat "${nama}" tidak terbuka.`);
  }

  /** Label pemisah hari di atas pesan, kalau ada. Pesan pertama suatu hari ada di baris pertama
   * kelompok hari, dan pemisahnya saudara kelompok itu; jadi pencarian naik selama belum ada pesan
   * lain di atasnya. Teks lain (misalnya "3 pesan belum dibaca") dilewati. */
  function pemisahSebelum(k, el, hariIni) {
    let node = el.closest(k.barisPesan) ?? el;
    for (let naik = 0; naik < 3 && node; naik += 1) {
      for (let s = node.previousElementSibling, i = 0; s && i < 4; s = s.previousElementSibling, i += 1) {
        if (s.matches(k.pesan) || s.querySelector(k.pesan)) return null;
        if (labelTanggal(s.textContent, hariIni)) return bersih(s.textContent);
      }
      node = node.parentElement;
      if (!node || node.matches(k.panelPesan)) return null;
    }
    return null;
  }

  /** Tombol WhatsApp di atas pesan pertama yang memuat pesan lama dari HP: hanya yang teksnya
   * sesuai konfigurasi, supaya tombol lain (misalnya Blokir di kartu nomor tak dikenal) tidak
   * pernah terklik. */
  function tombolRiwayat(k, panel) {
    const pertama = panel.querySelector(k.pesan);
    if (!pertama || !k.teksTombolRiwayat) return null;
    return [...panel.querySelectorAll("button, [role='button']")].find((t) => {
      if (t.closest(k.pesan) || !(t.compareDocumentPosition(pertama) & Node.DOCUMENT_POSITION_FOLLOWING)) return false;
      // Tombol bertulisan harus cocok dengan tulisannya sendiri; teks di sekitarnya hanya untuk
      // tombol ikon, supaya tautan lain di pemberitahuan yang sama (misalnya "Pelajari") tidak
      // ikut terklik.
      if (bersih(t.textContent)) return memuat(t.textContent, k.teksTombolRiwayat);
      const wadah = t.parentElement?.parentElement ?? t;
      return memuat(wadah.textContent, k.teksTombolRiwayat);
    }) ?? null;
  }

  /** Membuka pesan panjang yang dipotong ("Baca selengkapnya") sebelum teksnya dibaca. Hanya
   * tombol di dalam wadah teks pesan (bukan tombol pesan bisnis di bawahnya), paling banyak tiga
   * kali. Mengembalikan true kalau teksnya masih terpotong. */
  async function bukaSelengkapnya(k, el) {
    if (!k.teksBacaSelengkapnya) return false;
    const cariDi = (akar) => [...akar.querySelectorAll("button, [role='button']")].find((t) =>
      !(k.kutipanPesan && t.closest(k.kutipanPesan))
      && bersih(t.textContent).length <= 30
      && memuat(t.textContent, k.teksBacaSelengkapnya));
    const wadah = el.querySelector(k.kepalaPesan);
    // Tombol "baca selengkapnya" di luar wadah teks tidak diklik (bisa tombol pesan bisnis);
    // teksnya cukup ditandai terpotong.
    if (!wadah || !cariDi(wadah)) return !!cariDi(el);
    const cari = () => cariDi(wadah);
    for (let i = 0; i < 3; i += 1) {
      const tombol = cari();
      if (!tombol) return false;
      tombol.click();
      await tolakDialog();
      await tidur(150);
    }
    return !!cari();
  }

  /** Satu pesan yang sedang tampil, atau null kalau elemennya belum dirender. Pesan sistem
   * (pemberitahuan enkripsi, anggota masuk, dan sejenisnya) dan elemen yang tidak dikenal ditandai;
   * yang tidak dikenal membuat tarikan gagal kalau letaknya di dalam rentang. */
  function bacaPesan(k, el, kotak, hariIni) {
    if (k.pesanVirtual && (el.matches(k.pesanVirtual) || el.querySelector(k.pesanVirtual))) return null;
    const pemisah = pemisahSebelum(k, el, hariIni);
    const wadah = el.querySelector(k.wadahPesan);
    if (!wadah) {
      if (k.pesanSistem && el.querySelector(k.pesanSistem)) {
        return { sistem: true, pemisah, awal: memuat(el.textContent, k.teksAwalChat) };
      }
      return { aneh: true, pemisah };
    }
    const kepalaEl = el.querySelector(k.kepalaPesan);
    const kepala = kepalaEl ? bacaKepala(kepalaEl.getAttribute(k.atributKepala)) : null;
    const meta = el.querySelector(k.metaPesan);
    const jam = kepala?.jam ?? bacaJam(meta?.textContent);
    const r = wadah.getBoundingClientRect();
    const milikku = r.left - kotak.left > kotak.right - r.right;
    // Isi pesan, bukan kutipan pesan yang dibalas atau pratinjau tautan.
    const calon = [...el.querySelectorAll(k.teksPesan)].filter((t) => !(k.kutipanPesan && t.closest(k.kutipanPesan)));
    const teksEl = calon.find((t) => kepalaEl?.contains(t)) ?? calon.at(-1);
    const teks = teksPesan(teksEl);
    // Gambar bisa punya beberapa <img> (pratinjau kosong dan gambar yang sudah termuat).
    const sumber = [...el.querySelectorAll(k.gambarPesan)]
      .filter((g) => !(k.kutipanPesan && g.closest(k.kutipanPesan)))
      .map((g) => g.getAttribute("src") ?? "");
    const dokumen = infoDokumen(k, el);
    return {
      kepala,
      jam,
      milikku,
      dari: kepala?.dari || bersih(el.querySelector(k.pengirimPesan)?.textContent) || null,
      teks,
      gambar: sumber.find((s) => s.startsWith("blob:")) ?? null,
      dokumen,
      media: sumber.length > 0 || !!dokumen || (!teks && !kepala && !!meta),
      pemisah,
    };
  }

  /** Ukuran dari keterangan dokumen ("88 kB", "1,2 MB"), dalam byte. WhatsApp memakai 1 kB = 1024
   * byte. Null kalau tidak ada. */
  function ukuranTeks(teks) {
    const m = [...bersih(teks).matchAll(UKURAN)].at(-1);
    if (!m) return null;
    const kali = { B: 1, KB: 1024, MB: 1024 ** 2, GB: 1024 ** 3 }[m[2].toUpperCase()];
    return Math.round(Number(m[1].replace(",", ".")) * kali);
  }

  /** Ketelitian tulisan ukuran, dalam byte: satu satuan angka terakhirnya. WhatsApp menulis
   * angka bulat ("1 MB" untuk file 1,4 MB), jadi "1 MB" berarti ±1 MB dan "1,2 MB" ±0,1 MB. */
  function langkahUkuran(teks) {
    const m = [...bersih(teks).matchAll(UKURAN)].at(-1);
    if (!m) return 0;
    const kali = { B: 1, KB: 1024, MB: 1024 ** 2, GB: 1024 ** 3 }[m[2].toUpperCase()];
    const desimal = m[1].split(/[.,]/)[1]?.length ?? 0;
    return Math.round(kali / 10 ** desimal);
  }

  /** Jenis yang diizinkan (`daftar`) dari label huruf besar yang ditulis WhatsApp di depan ukuran
   * ("14 pages • PPTX • 88 kB"). Label bisa menempel ke nama file ("….xlsxXLSX · 1,5 MB"), jadi
   * yang dicari label di ujung, yang terpanjang dulu (PPTX sebelum PPT). Huruf besar tepat di depan
   * label berarti labelnya lain ("GZIP" bukan "ZIP"), kecuali nama file huruf besar berakhiran sama
   * ("LAPORAN.PDFPDF"). Null kalau tidak ada label jenis yang diizinkan; jenisnya lalu diambil dari
   * ikon atau nama file seperti sebelumnya. */
  function jenisDariLabel(teks, daftar) {
    const m = /([A-Za-z0-9]{1,12})\s*[•·]\s*\d+(?:[.,]\d+)?\s?(?:B|[kK]B|MB|GB)(?:\s*[•·])?\s*$/.exec(bersih(teks));
    if (!m) return null;
    const ujung = m[1];
    return (
      [...(daftar ?? [])]
        .sort((a, b) => b.length - a.length)
        .find((j) => {
          const label = j.toUpperCase();
          if (!ujung.endsWith(label)) return false;
          const depan = ujung.slice(0, -label.length);
          return !/[A-Z]$/.test(depan) || depan.endsWith(label);
        }) ?? null
    );
  }

  /** Nama file dokumen: teks kotak dokumen tanpa keterangan jenis dan ukuran di belakangnya. Kalau
   * jenisnya sudah diketahui dari ikon, keterangan dicari dari label jenis itu ("MP4 • 19 MB"),
   * karena nama file bisa berakhiran huruf dan angka yang menempel ke label ("….mp4MP4"). */
  function namaDokumen(teks, jenis) {
    const t = bersih(teks);
    let awal = -1;
    if (jenis) {
      const label = jenis.toUpperCase().replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
      awal = new RegExp(`${label}\\s*[•·]\\s*\\d+(?:[.,]\\d+)?\\s?(?:B|[kK]B|MB|GB)(?:\\s*[•·])?\\s*$`).exec(t)?.index ?? -1;
    } else {
      awal = t.match(META_DOKUMEN)?.index ?? -1;
    }
    // Keterangan jumlah halaman ("14 pages • ") di depan label jenis ikut dibuang.
    const nama = awal >= 0 ? t.slice(0, awal).replace(/\d+\s+\S+?\s*[•·]\s*$/, "").trim() : "";
    return nama && nama.length <= 200 ? nama : null;
  }

  /** Jenis dokumen (akhiran huruf kecil) dari nama ikon WhatsApp (`document-PDF-icon`), atau dari
   * akhiran nama file. */
  function jenisDokumen(ikon, nama, pola) {
    let dariIkon = null;
    try {
      dariIkon = pola ? ikon.map((i) => new RegExp(pola).exec(i)?.[1]).find(Boolean) : null;
    } catch {
      dariIkon = null;
    }
    const jenis = dariIkon ?? nama?.match(/\.([A-Za-z0-9]{1,5})$/)?.[1] ?? "";
    return jenis.toLowerCase() || null;
  }

  function kotakDokumen(k, el) {
    if (!k.dokumenPesan) return null;
    return [...el.querySelectorAll(k.dokumenPesan)].find((d) => !(k.kutipanPesan && d.closest(k.kutipanPesan))) ?? null;
  }

  /** Teks elemen di `kotak` yang cocok dengan selektor dari konfigurasi, di luar kutipan balasan.
   * Null kalau tidak ada selektor, selektornya rusak, atau elemennya tidak ada atau lebih dari
   * satu (tidak jelas mana yang milik dokumen ini), supaya pembacaan kembali ke teks kotak. */
  function teksBagian(kotak, selektor, kutipan) {
    if (typeof selektor !== "string" || !selektor) return null;
    try {
      const cocok = [...kotak.querySelectorAll(selektor)].filter((e) => !(kutipan && e.closest(kutipan)));
      return cocok.length === 1 ? cocok[0].textContent : null;
    } catch {
      return null;
    }
  }

  /** Kotak dokumen di pesan (bukan di kutipan balasan): jenis, ukuran tertulis, ketelitian
   * tulisan ukuran, dan nama file. */
  function infoDokumen(k, el) {
    const kotak = kotakDokumen(k, el);
    if (!kotak) return null;
    const teks = kotak.textContent;
    const ikon = [...kotak.querySelectorAll("[data-icon]")].map((e) => e.getAttribute("data-icon") ?? "");
    const daftar = aturanDokumen(k).jenis;
    const dariIkon = jenisDokumen(ikon, null, k.polaIkonDokumen);
    return infoDariTeks(teks, dariIkon, daftar, {
      label: teksBagian(kotak, k.labelJenisDokumen, k.kutipanPesan),
      nama: teksBagian(kotak, k.namaFileDokumen, k.kutipanPesan),
    });
  }

  /** Bagian `infoDokumen` yang tidak butuh DOM. `bagian`: teks elemen label jenis ("PPTX") dan
   * nama file dari kotak dokumen, kalau selektornya ada di konfigurasi. Label dari elemennya
   * dipakai apa adanya, juga yang tidak diizinkan ("MP4"), supaya ditolak sebagai jenis lain.
   * Tanpa elemen itu, jenis dari label di teks ("• PPTX •"), lalu dari ikon (ikon PowerPoint
   * bernama `document-P-icon`, jadi tidak bisa diandalkan), lalu dari akhiran nama file. Teks
   * kotak juga memuat teks ikon, jadi nama dari elemennya lebih tepat daripada dari teks. */
  function infoDariTeks(teks, dariIkon, daftar, bagian = {}) {
    const label = bersih(bagian.label);
    const dariElemen = /^[A-Za-z0-9]{1,8}$/.test(label) ? label.toLowerCase() : null;
    const dariLabel = dariElemen ?? jenisDariLabel(teks, daftar);
    const namaElemen = bersih(bagian.nama);
    const nama = namaElemen && namaElemen.length <= 200 ? namaElemen : namaDokumen(teks, dariLabel ?? dariIkon);
    const jenis = dariLabel ?? dariIkon ?? jenisDokumen([], nama, null);
    return { jenis, ukuran: ukuranTeks(teks), langkah: langkahUkuran(teks), nama };
  }

  /** Aturan dokumen dari konfigurasi hub. Tanpa konfigurasi lengkap (hub lama), dokumen tidak diambil. */
  function aturanDokumen(k) {
    const jenis = Array.isArray(k.jenisDokumen)
      ? k.jenisDokumen.filter((j) => typeof j === "string" && j).map((j) => j.toLowerCase())
      : [];
    const maksByte = Number(k.maksByteDokumen) > 0 ? Number(k.maksByteDokumen) : 0;
    const maksChat = Number.isInteger(k.maksDokumenChat) && k.maksDokumenChat > 0 ? k.maksDokumenChat : 0;
    return { jenis, maksByte, maksChat, aktif: !!k.dokumenPesan && jenis.length > 0 && maksByte > 0 && maksChat > 0 };
  }

  /** Alasan dokumen tidak diambil, atau null kalau boleh diambil. `sudah`: dokumen yang sudah
   * dipilih di chat ini. Ukuran tertulis dicek di sini supaya file besar tidak diunduh sama sekali. */
  function tolakDokumen(info, aturan, sudah) {
    if (!info.jenis || !aturan.jenis.includes(info.jenis)) return "jenis";
    if (info.ukuran !== null && info.ukuran > aturan.maksByte) return "besar";
    if (sudah >= aturan.maksChat) return "batas";
    return null;
  }

  /** Teks item menu sama persis dengan salah satu teks Download/Unduh dari konfigurasi. */
  function teksUnduh(teks, daftar) {
    const kecil = bersih(teks).toLowerCase();
    return !!kecil && Array.isArray(daftar) && daftar.some((t) => typeof t === "string" && t.toLowerCase() === kecil);
  }

  /** Panah unduh di pesan: dokumen yang belum diambil WhatsApp Web dari servernya. */
  function tombolUnduh(k, el) {
    if (!el || !k.ikonUnduh) return null;
    const ikon = [...el.querySelectorAll("[data-icon]")].find((e) =>
      (e.getAttribute("data-icon") ?? "").includes(k.ikonUnduh) && !(k.kutipanPesan && e.closest(k.kutipanPesan)));
    return ikon ? ikon.closest("button, [role='button']") ?? ikon : null;
  }

  /** Item Download/Unduh di menu pesan yang sedang terbuka. */
  function itemUnduh(k, sebelum) {
    const item = itemMenuTampil(k).find((i) => !sebelum.has(i) && (
      teksUnduh(i.innerText ?? i.textContent, k.teksMenuUnduh) || teksUnduh(i.getAttribute("aria-label"), k.teksMenuUnduh)));
    return item ? item.querySelector("button, [role='button']") ?? item : null;
  }

  /** Elemen yang cocok dengan selektor item menu dan sedang tampil. */
  function itemMenuTampil(k) {
    if (typeof k.itemMenu !== "string" || !k.itemMenu) return [];
    try {
      return [...document.querySelectorAll(k.itemMenu)].filter((i) => i.getClientRects().length > 0);
    } catch {
      return [];
    }
  }

  /** Menu pesan yang dibuka Bakase masih terbuka: ada item menu tampil yang belum ada di `sebelum`
   * (item yang sudah tampil sebelum menu dibuka). Elemen lain di halaman yang kebetulan cocok dengan
   * selektor tidak dihitung, begitu juga kotak menu yang sedang menghilang sesudah item diklik (di
   * WhatsApp Web masih ber-role dialog sebentar, tanpa item). */
  function menuTerbuka(k, sebelum) {
    return itemMenuTampil(k).some((i) => !sebelum?.has(i));
  }

  /** Escape hanya kalau menu pesan masih terbuka: tanpa menu, Escape menutup chat yang sedang
   * dibuka, dan dokumen berikutnya di chat itu tidak ketemu lagi. */
  function tutupMenu(k, sebelum) {
    if (!menuTerbuka(k, sebelum)) return;
    tekanEscape(document);
  }

  function tekanEscape(el) {
    el.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", keyCode: 27, bubbles: true }));
  }

  function tampil(el) {
    return el.getClientRects().length > 0;
  }

  function dialogTampil(k) {
    return k.dialogUnduh ? [...document.querySelectorAll(k.dialogUnduh)].filter(tampil) : [];
  }

  function kandidatPeringatan(k) {
    return dialogTampil(k).filter((dialog) => memuat(dialog.innerText ?? dialog.textContent, k.teksPeringatanUnduh));
  }

  function peringatanUnduh(k) {
    return kandidatPeringatan(k)[0];
  }

  async function tutupPeringatanUnduh(k, dialog, batas) {
    const label = (el) => bersih(el.innerText ?? el.textContent) || el.getAttribute("aria-label");
    const pesan = [...dialog.querySelectorAll("*")].some((el) =>
      tampil(el) && !el.closest(k.tombolDialogUnduh) && !el.querySelector(k.tombolDialogUnduh) &&
      teksUnduh(el.innerText ?? el.textContent, k.teksPeringatanUnduh));
    const aksi = [...dialog.querySelectorAll(k.tombolDialogUnduh)].filter(tampil);
    const batal = aksi.filter((tombol) => teksUnduh(label(tombol), k.teksBatalUnduh));
    const lanjut = aksi.filter((tombol) => teksUnduh(label(tombol), k.teksLanjutUnduh));
    const kandidat = kandidatPeringatan(k);
    if (Date.now() < batas && pesan && kandidat.length === 1 && kandidat[0] === dialog &&
        batal.length === 1 && lanjut.length === 1 && batal[0] !== lanjut[0]) {
      klik(batal[0]);
      if (await tungguSampai(() => !dialogTampil(k).includes(dialog), Math.min(batas, Date.now() + 1500))) return { gagal: "peringatan-wa" };
    }
    throw new GagalWa("peringatan-wa", "Tutup peringatan unduhan di WhatsApp Web sebelum menarik lagi.");
  }

  /** Klik item Download/Unduh, lalu tunggu menunya menutup sendiri, supaya `tutupMenu` sesudahnya
   * tidak mengirim Escape ke chat. */
  async function pilihItem(k, item, pasang, sebelum, cekDialog, batas) {
    pasang();
    klik(item);
    await tungguSampai(() => cekDialog() || !menuTerbuka(k, sebelum), Math.min(batas, Date.now() + 1500));
  }

  /** Buka menu pesan (tombol panah kecil di pesan, atau klik kanan) lalu pilih Download/Unduh.
   * Hanya item yang teksnya persis Download/Unduh yang diklik, jadi item lain (Hapus, Teruskan)
   * tidak pernah terklik. `pasang` dipanggil tepat sebelum item diklik. `cari` mencari ulang pesannya
   * setiap kali sesudah menunggu, karena WhatsApp bisa melepasnya dari daftar. `sebelum`: item menu
   * yang sudah tampil sebelum menu dibuka. Mengembalikan true, atau kode kalau pesan, menu, atau
   * itemnya tidak ketemu. */
  async function unduhLewatMenu(k, cari, pasang, sebelum, cekDialog, batas) {
    const tungguItem = () => tungguSampai(() => cekDialog() || itemUnduh(k, sebelum), Math.min(batas, Date.now() + 1500));
    if (!k.itemMenu || !Array.isArray(k.teksMenuUnduh)) return "menu";
    const tempat = (el) => {
      const wadah = el.querySelector(k.wadahPesan) ?? el;
      const r = wadah.getBoundingClientRect();
      return { wadah, posisi: { clientX: r.left + r.width / 2, clientY: r.top + Math.min(r.height / 2, 20) } };
    };
    let el = cari();
    if (!el) return "hilang";
    const { wadah, posisi } = tempat(el);
    for (const jenis of ["mouseover", "mouseenter", "mousemove"]) {
      wadah.dispatchEvent(new MouseEvent(jenis, { bubbles: jenis !== "mouseenter", view: window, ...posisi }));
    }
    await tidur(300, batas);
    cekBatal();
    if (cekDialog()) return "peringatan-wa";
    if (Date.now() >= batas) return "waktu-habis";
    el = cari();
    if (!el) return "hilang";
    const tombol = k.tombolMenuPesan
      ? [...el.querySelectorAll(k.tombolMenuPesan)].find((t) => !(k.kutipanPesan && t.closest(k.kutipanPesan)))
      : null;
    if (tombol) {
      klik(tombol.closest("button, [role='button']") ?? tombol);
      const item = await tungguItem();
      if (cekDialog()) return "peringatan-wa";
      if (Date.now() >= batas) return "waktu-habis";
      if (item) {
        await pilihItem(k, item, pasang, sebelum, cekDialog, batas);
        return true;
      }
      tutupMenu(k, sebelum);
      await tidur(200, batas);
      cekBatal();
      if (cekDialog()) return "peringatan-wa";
      if (Date.now() >= batas) return "waktu-habis";
      el = cari();
      if (!el) return "hilang";
    }
    // Cadangan: klik kanan pada pesan membuka menu yang sama.
    const cadangan = tempat(el);
    cadangan.wadah.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, view: window, button: 2, ...cadangan.posisi }));
    const item = await tungguItem();
    if (cekDialog()) return "peringatan-wa";
    if (Date.now() >= batas) return "waktu-habis";
    if (item) {
      await pilihItem(k, item, pasang, sebelum, cekDialog, batas);
      return true;
    }
    tutupMenu(k, sebelum);
    return tombol ? "menu-unduh" : "menu";
  }

  /** Satu dokumen: minta WhatsApp Web mengambilnya dari server (panah unduh), lalu pilih Download.
   * Penyadap di waweb-tangkap.js (dunia halaman) membatalkan unduhan browser dan menitipkan alamat
   * blob-nya ke lapisan Bakase. `cari` mencari ulang elemen pesannya, karena WhatsApp bisa menggambar
   * ulang pesan setelah file terambil. */
  async function ambilDokumen(k, cari, info, maksByte, batas) {
    const lapisan = document.getElementById("app-wa-lapisan");
    if (!lapisan) return { gagal: "lapisan" };
    // Sesudah file yang disimpan tidak datang (atau datang dengan ukuran lain), unduhannya bisa
    // menyusul kapan saja. Supaya tidak tertangkap sebagai dokumen pesan berikutnya, tab ini tidak
    // menangkap dokumen dulu selama `JEDA_TANGKAP_MS`, juga di tarikan berikutnya.
    if (tangkapDitahan(globalThis.__appTangkapMati, performance.now())) return { gagal: "berhenti" };
    if (dialogTampil(k).length) {
      throw new GagalWa("peringatan-wa", "Tutup dialog di WhatsApp Web sebelum menarik lagi.");
    }
    delete lapisan.dataset.berkasUrl;
    delete lapisan.dataset.berkasNama;
    let dialog;
    const cekDialog = () => (dialog ??= peringatanUnduh(k));
    // Penyadap dipasang tepat sebelum klik yang menyimpan file, supaya jendela tangkapnya sesempit
    // mungkin dan unduhan lain tidak ikut tertangkap.
    let mulaiUnduh = false;
    let simpan = false;
    let pasti = false;
    const pasang = () => {
      simpan = true;
      document.dispatchEvent(new CustomEvent("app-tangkap-pasang"));
    };
    // Item menu yang sudah tampil sebelum menu pesan dibuka bukan bagian menu itu.
    const sebelum = new Set(itemMenuTampil(k));
    try {
      cekBatal();
      if (Date.now() >= batas) return { gagal: "waktu-habis" };
      const panah = tombolUnduh(k, cari());
      let lewatMenu;
      if (panah) {
        mulaiUnduh = true;
        klik(panah);
        const siap = await tungguSampai(() => {
          const el = cari();
          return cekDialog() || (el && !tombolUnduh(k, el));
        }, Math.min(batas, Date.now() + TUNGGU_UNDUH_MS));
        if (!cekDialog()) {
          if (!siap) return { gagal: Date.now() >= batas ? "waktu-habis" : "tidak-tersedia" };
          await tidur(300, batas);
        }
      }
      cekBatal();
      if (!cekDialog() && Date.now() < batas) {
        lewatMenu = await unduhLewatMenu(k, cari, pasang, sebelum, cekDialog, batas);
      }
      if (cekDialog()) {
        const hasil = await tutupPeringatanUnduh(k, dialog, batas);
        pasti = true;
        return hasil;
      }
      if (Date.now() >= batas) return { gagal: "waktu-habis" };
      if (lewatMenu === "hilang") return { gagal: "hilang" };
      if (lewatMenu !== true) {
        // Kotak PDF membuka pratinjau kalau diklik, jadi PDF hanya lewat menu.
        const el = cari();
        if (!el) return { gagal: "hilang" };
        const kotak = info.jenis === "pdf" ? null : kotakDokumen(k, el);
        if (!kotak) return { gagal: lewatMenu };
        pasang();
        klik(kotak);
      }
      const url = await tungguSampai(() => cekDialog() || lapisan.dataset.berkasUrl, Math.min(batas, Date.now() + TUNGGU_SIMPAN_MS));
      if (dialog) {
        const hasil = await tutupPeringatanUnduh(k, dialog, batas);
        pasti = true;
        return hasil;
      }
      // Nama diambil bersamaan dengan alamatnya, sebelum menunggu blob dibaca.
      const namaUnduh = lapisan.dataset.berkasNama;
      if (Date.now() >= batas) return { gagal: "waktu-habis" };
      if (!url) return { gagal: "simpan" };
      // Atribut lapisan bisa ditulis halaman: hanya blob buatan WhatsApp Web sendiri yang dibaca.
      if (!urlBlobWa(url, location.origin)) return { gagal: "url" };
      const namaSama = namaBerkasSama(info, namaUnduh);
      const batasIdentifikasi = namaSama && info.ukuran > 0
        ? info.ukuran + Math.max(1024, info.ukuran * 0.1, Number(info.langkah) || 0)
        : maksByte;
      const isi = await bacaBlob(url, maksByte, Math.min(TUNGGU_SIMPAN_MS, batas - Date.now()), fetch, batasIdentifikasi);
      if (isi.gagal) {
        if (isi.gagal === "besar" && namaSama && info.ukuran > 0 && isi.ukuran &&
            cocokBerkas(isi.ukuran, info, namaUnduh)) pasti = true;
        return { gagal: isi.gagal };
      }
      // File yang tertangkap harus seukuran yang tertulis di pesan, supaya unduhan lain yang
      // kebetulan lewat tidak terpasang ke pesan ini.
      if (!cocokBerkas(isi.bytes.byteLength, info, namaUnduh)) return { gagal: "beda" };
      pasti = true;
      return { base64: keBase64(isi.bytes), jenis: info.jenis };
    } catch (e) {
      if (e instanceof GagalWa) throw e;
      return { gagal: "baca" };
    } finally {
      if ((mulaiUnduh || simpan) && !pasti) globalThis.__appTangkapMati = performance.now();
      if (simpan) document.dispatchEvent(new CustomEvent("app-tangkap-lepas"));
      delete lapisan.dataset.berkasUrl;
      delete lapisan.dataset.berkasNama;
      if (!dialog && !peringatanUnduh(k)) tutupMenu(k, sebelum);
    }
  }

  /** Penangkapan masih ditahan: ada simpan yang tidak pasti kurang dari `JEDA_TANGKAP_MS` lalu. */
  function tangkapDitahan(sejak, kini) {
    return typeof sejak === "number" && kini - sejak < JEDA_TANGKAP_MS;
  }

  /** Alamat blob dari halaman WhatsApp Web sendiri (`blob:https://web.whatsapp.com/…`). */
  function urlBlobWa(url, origin) {
    return typeof url === "string" && !!origin && origin !== "null" && url.startsWith(`blob:${origin}/`);
  }

  /** Ukuran file sama dengan yang tertulis di pesan. Tulisan WhatsApp dibulatkan ("88 kB",
   * "1,2 MB"), jadi selisih sampai 10% (paling sedikit 1 kB) masih dianggap sama. Angka bulat
   * besar ("1 MB") bisa dibulatkan atau dipotong, jadi `langkah` (satu satuan angka terakhir)
   * menambah kelonggaran: ke bawah setengah langkah, ke atas satu langkah. Tanpa tulisan ukuran,
   * tidak bisa dicek. */
  function cocokUkuran(byte, tertulis, langkah = 0) {
    if (tertulis === null || tertulis === undefined) return true;
    const longgar = Math.max(1024, tertulis * 0.1);
    const l = Number(langkah) > 0 ? Number(langkah) : 0;
    return byte >= tertulis - Math.max(longgar, l / 2) && byte <= tertulis + Math.max(longgar, l);
  }

  /** File yang tertangkap memang dokumen pesan ini. Kelonggaran angka bulat ("1 MB" = 0,5–2 MB)
   * hanya dipakai kalau nama file unduhan WhatsApp (`<a download>`) sama dengan nama di pesan;
   * tanpa nama, atau dengan nama lain, hanya selisih 10% yang diterima, supaya unduhan lain yang
   * kebetulan tertangkap tidak lolos karena kelonggaran itu. Nama di pesan tanpa akhiran boleh
   * cocok dengan nama unduhan yang diberi akhiran jenisnya. */
  function cocokBerkas(byte, info, namaUnduh) {
    return cocokUkuran(byte, info.ukuran, namaBerkasSama(info, namaUnduh) ? info.langkah : 0);
  }

  function namaBerkasSama(info, namaUnduh) {
    const unduh = intiNama(namaUnduh);
    const pesan = intiNama(info.nama);
    const tanpaAkhiran = typeof info.nama === "string" && !/\.[A-Za-z0-9]{1,5}$/.test(info.nama.trim());
    return !!unduh && !!pesan && (unduh === pesan || (tanpaAkhiran && !!info.jenis && unduh === `${pesan} ${intiNama(info.jenis)}`));
  }

  /** Nama file untuk dibandingkan: huruf kecil, dan setiap deretan tanda baca atau spasi jadi satu
   * spasi, karena tanda baca bisa diganti saat disimpan ("a:b" → "a_b"). Batasnya tetap ada, jadi
   * "A-B.pdf" tidak sama dengan "AB.pdf". */
  function intiNama(nama) {
    return typeof nama === "string"
      ? nama.normalize("NFC").toLowerCase().replace(/[^\p{L}\p{N}]+/gu, " ").trim()
      : "";
  }

  /** Baca blob sedikit demi sedikit: berhenti begitu lebih dari `maksByte`, saat waktu `ms` habis,
   * atau saat tarikan dibatalkan. */
  async function bacaBlob(url, maksByte, ms, ambil = fetch, batasIdentifikasi = maksByte) {
    const kendali = new AbortController();
    const timer = setTimeout(() => kendali.abort(), ms);
    const jaga = setInterval(() => {
      if (globalThis.__appWaBatal) kendali.abort();
    }, 250);
    try {
      const jawab = await ambil(url, { signal: kendali.signal });
      const ukuran = Number(jawab.headers.get("content-length"));
      if (ukuran > maksByte) return { gagal: "besar", ukuran };
      if (!jawab.body) return { gagal: "baca" };
      const pembaca = jawab.body.getReader();
      const potongan = [];
      let total = 0;
      for (;;) {
        const { done, value } = await pembaca.read();
        if (done) break;
        total += value.byteLength;
        if (total > Math.max(maksByte, batasIdentifikasi)) return { gagal: "besar" };
        if (total <= maksByte) potongan.push(value);
      }
      if (!total) return { gagal: "kosong" };
      // Batal yang datang di antara dua pemeriksaan tetap menghentikan tarikan.
      cekBatal();
      if (total > maksByte) return { gagal: "besar", ukuran: total };
      const bytes = new Uint8Array(total);
      let posisi = 0;
      for (const p of potongan) {
        bytes.set(p, posisi);
        posisi += p.byteLength;
      }
      return { bytes };
    } catch (e) {
      cekBatal();
      if (kendali.signal.aborted) return { gagal: "waktu-habis" };
      throw e;
    } finally {
      clearTimeout(timer);
      clearInterval(jaga);
      kendali.abort();
    }
  }

  function idPesan(el) {
    return el.getAttribute("data-testid") ?? el.getAttribute("data-id");
  }

  /** Tahap 3: gulir lagi dari atas dan ambil dokumen `target` (id pesan → info) saat tampil.
   * Semua dokumen satu chat dibatasi `BATAS_DOKUMEN_MS`; sisanya dicatat waktu habis. */
  async function ambilDokumenChat(k, panel, gulir, target, maksByte) {
    const hasil = new Map();
    /** Pesan yang hilang dari tampilan saat akan diambil (daftar WhatsApp digambar ulang). */
    const hilang = new Map();
    const batas = Date.now() + BATAS_DOKUMEN_MS;
    gulir.scrollTop = 0;
    await tidur(600, batas);
    for (let langkah = 0; langkah < 5000 && hasil.size < target.size && Date.now() < batas; langkah += 1) {
      cekBatal();
      const kotak = gulir.getBoundingClientRect();
      // Satu dokumen per pindaian: menengahkan pesan menggeser tampilan dan bisa melepas pesan
      // lain dari daftar WhatsApp, jadi sisanya dipindai lagi dari posisi yang baru.
      const id = [...panel.querySelectorAll(k.pesan)]
        .filter((el) => target.has(idPesan(el)) && !hasil.has(idPesan(el)) && dalamTampilan(el, kotak))
        .map(idPesan)[0];
      if (id) {
        const cari = () => [...panel.querySelectorAll(k.pesan)].find((el) => idPesan(el) === id) ?? null;
        cari()?.scrollIntoView({ block: "center" });
        await tidur(400, batas);
        const dok = await ambilDokumen(k, cari, target.get(id), maksByte, batas);
        // Pesan yang lepas dari daftar tetap dicoba lagi saat tampil, paling banyak dua kali.
        const coba = (hilang.get(id) ?? 0) + 1;
        if (dok.gagal === "hilang" && coba < 3) hilang.set(id, coba);
        else hasil.set(id, dok);
        await tidur(800, batas);
        continue;
      }
      if (gulir.scrollTop + gulir.clientHeight >= gulir.scrollHeight - 4) break;
      gulir.scrollTop += Math.max(200, gulir.clientHeight * acak(0.45, 0.7));
      await tidur(350, batas);
    }
    for (const id of target.keys()) if (!hasil.has(id)) hasil.set(id, { gagal: "waktu-habis" });
    return hasil;
  }

  /** Teks pesan dokumen: nama file aslinya, lalu keterangan kalau ada. */
  function teksDokumen(nama, teks) {
    if (!nama || teks.includes(nama)) return teks;
    return teks ? `${nama}\n${teks}` : nama;
  }

  function dalamTampilan(el, kotak) {
    const r = el.getBoundingClientRect();
    return r.bottom > kotak.top && r.top < kotak.bottom;
  }

  function keBase64(bytes) {
    let biner = "";
    for (let i = 0; i < bytes.length; i += 0x8000) biner += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    return btoa(biner);
  }

  async function base64(blobUrl, batas) {
    const ms = Math.min(TUNGGU_SIMPAN_MS, batas - Date.now());
    if (ms <= 0) return null;
    const isi = await bacaBlob(blobUrl, MAKS_GAMBAR, ms);
    return isi.bytes ? keBase64(isi.bytes) : null;
  }

  /** Dialog yang terbuka setelah klik (seharusnya tidak pernah) ditutup, lalu tarikan gagal. */
  async function tolakDialog() {
    await tidur(400);
    if (!document.querySelector("[role='dialog']")) return;
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", code: "Escape", keyCode: 27, bubbles: true }));
    throw new GagalWa("dialog", "WhatsApp Web membuka dialog yang tidak terduga. Tarikan dihentikan; periksa tab WhatsApp.");
  }

  async function tarik(k, nama, dari, sampai, urutanDaftarChat) {
    const mulai = Date.now();
    const waktuHabis = () => {
      if (Date.now() - mulai > BATAS_CHAT_MS) throw new GagalWa("waktu-habis", `Chat "${nama}" terlalu lama dibaca.`);
    };
    try {
      cekBatal();
      await bukaChat(k, nama);
      const panel = document.querySelector(k.panelPesan);
      const gulir = penggulir(panel);
      const hariIni = iso(new Date());
      const urutanAwal = urutanSah(urutanDaftarChat) ? urutanDaftarChat : null;

      // Tahap 1: gulir ke atas sampai pesan sebelum `dari` termuat, atau riwayat habis.
      let tinggi = -1;
      let diam = 0;
      let riwayatHabis = false;
      let klikRiwayat = 0;
      for (let langkah = 0; ; langkah += 1) {
        cekBatal();
        waktuHabis();
        // Berhenti kalau pesan teratas sudah sebelum `dari`. Tanpa urutan yang pasti, harus
        // sebelum `dari` menurut semua urutan yang mungkin.
        const kepalaTeratas = [...panel.querySelectorAll(k.kepalaPesan)]
          .map((e) => bacaKepala(e.getAttribute(k.atributKepala)))
          .find(Boolean);
        if (kepalaTeratas) {
          const mungkin = (urutanAwal ? [urutanAwal] : URUTAN)
            .map((u) => tanggalAngka(kepalaTeratas.tanggalTeks, u))
            .filter(Boolean);
          if (mungkin.length && mungkin.every((t) => t < dari)) break;
        }
        gulir.scrollTop = 0;
        await tidur(1000);
        if (gulir.scrollHeight === tinggi) {
          diam += 1;
          // Riwayat di WhatsApp Web berhenti: minta pesan lama dari HP (paling banyak 3 kali).
          const tombol = diam >= 2 && klikRiwayat < 3 ? tombolRiwayat(k, panel) : null;
          if (tombol) {
            klikRiwayat += 1;
            tombol.click();
            await tolakDialog();
            diam = 0;
            await tidur(2500);
            continue;
          }
          if (diam >= 6) {
            riwayatHabis = true;
            break;
          }
        } else {
          diam = 0;
          tinggi = gulir.scrollHeight;
        }
        if (langkah > 400) throw new GagalWa("terlalu-panjang", `Riwayat chat "${nama}" terlalu panjang untuk rentang ini.`);
      }
      const masihAdaRiwayat = !!tombolRiwayat(k, panel);

      // Tahap 2: dari atas ke bawah, kumpulkan pesan berurutan.
      gulir.scrollTop = 0;
      await tidur(600);
      const terkumpul = [];
      const sudah = new Set();
      let teratas = null;
      for (let langkah = 0; langkah < 5000; langkah += 1) {
        cekBatal();
        waktuHabis();
        const kotak = gulir.getBoundingClientRect();
        let belumDirender = false;
        for (const el of panel.querySelectorAll(k.pesan)) {
          if (!dalamTampilan(el, kotak)) continue;
          const id = el.getAttribute("data-testid") ?? el.getAttribute("data-id");
          if (!id || sudah.has(id)) continue;
          const terpotong = await bukaSelengkapnya(k, el);
          const p = bacaPesan(k, el, kotak, hariIni);
          if (!p) {
            belumDirender = true;
            break;
          }
          if (terpotong && p.teks) p.teks += " … (terpotong)";
          p.id = id;
          sudah.add(id);
          teratas ??= p;
          terkumpul.push(p);
        }
        if (belumDirender) {
          await tidur(300);
          continue;
        }
        if (gulir.scrollTop + gulir.clientHeight >= gulir.scrollHeight - 4) break;
        gulir.scrollTop += Math.max(200, gulir.clientHeight * acak(0.45, 0.7));
        await tidur(350);
      }
      // Awal chat: riwayat habis, tombol pesan lama sudah tidak ada, dan yang teratas
      // pemberitahuan enkripsi. Pesan sistem lain juga muncul di tengah riwayat.
      const awalChat = riwayatHabis && !masihAdaRiwayat && !!teratas?.sistem && !!teratas.awal;

      // Urutan hari/bulan: dari daftar chat kalau pasti, dicocokkan dengan pemisah hari relatif di
      // chat ini. Kalau tidak bisa dipastikan, gagal; menebak bisa memindahkan pesan ke bulan lain.
      const pesanBiasa = terkumpul.filter((p) => !p.sistem && !p.aneh);
      const urutan = pesanBiasa.some((p) => p.kepala)
        ? pilihUrutan(terkumpul, navigator.language, hariIni, urutanAwal)
        : urutanAwal ?? urutanTanggal(navigator.language);
      if (!urutan) {
        throw new GagalWa("format-tanggal", "Urutan tanggal WhatsApp Web tidak bisa dipastikan. Sementara pakai ekspor chat.");
      }
      const tanggal = tentukanTanggal(terkumpul, urutan, hariIni);
      const awal = tanggal.findIndex(Boolean);
      // Hari pertama yang termuat bisa terpotong kalau riwayat WhatsApp Web berhenti di tengah hari,
      // kecuali yang termuat memang sudah awal chat.
      const riwayatSejak = riwayatHabis && !awalChat && awal >= 0 ? tanggal[awal] : null;

      // Cek mandiri: setiap elemen sejak yang bertanggal pertama punya tanggal, tanggal pesan biasa
      // tidak mundur (pesan sistem tidak selalu ikut urutan waktu), dan di dalam rentang tidak ada
      // elemen yang tidak dikenal atau pesan tanpa jam.
      let tanggalSebelumnya = null;
      for (let i = Math.max(awal, 0); i < terkumpul.length; i += 1) {
        const p = terkumpul[i];
        if (!tanggal[i]) throw new GagalWa("struktur", "WhatsApp Web berubah: ada pesan tanpa tanggal.");
        if (!p.sistem && !p.aneh) {
          if (tanggalSebelumnya && tanggal[i] < tanggalSebelumnya) {
            throw new GagalWa("urutan", "WhatsApp Web berubah: urutan tanggal pesan tidak masuk akal.");
          }
          tanggalSebelumnya = tanggal[i];
        }
        const diRentang = tanggal[i] >= dari && tanggal[i] <= sampai;
        if (diRentang && p.aneh) throw new GagalWa("struktur", "WhatsApp Web berubah: ada pesan yang tidak dikenali.");
        if (diRentang && !p.sistem && !p.jam) throw new GagalWa("struktur", "WhatsApp Web berubah: ada pesan tanpa jam.");
      }

      // Tahap 3: dokumen di rentang (PDF, Office, dan sejenisnya) diambil satu per satu. Yang
      // dilewati atau gagal dihitung per alasan, tanpa nama file, untuk laporan ke server.
      const aturan = aturanDokumen(k);
      const dokumenGagal = {};
      const catatGagal = (kode) => {
        dokumenGagal[kode] = (dokumenGagal[kode] ?? 0) + 1;
      };
      const target = new Map();
      for (let i = Math.max(awal, 0); i < terkumpul.length && aturan.aktif; i += 1) {
        const p = terkumpul[i];
        if (!p.dokumen || p.sistem || p.aneh || tanggal[i] < dari || tanggal[i] > sampai) continue;
        const alasan = tolakDokumen(p.dokumen, aturan, target.size);
        if (alasan) catatGagal(alasan);
        else target.set(p.id, p.dokumen);
      }
      // Pengambilan dokumen punya tenggat sendiri; jatah waktu gambar disimpan sebelum itu.
      const sisaBaca = Math.max(0, mulai + BATAS_CHAT_MS - Date.now());
      const diambil = target.size ? await ambilDokumenChat(k, panel, gulir, target, aturan.maksByte) : new Map();
      const batasGambar = Date.now() + sisaBaca;

      const pesan = [];
      const gambar = [];
      const dokumen = [];
      let pengirimMasuk = null;
      for (let i = Math.max(awal, 0); i < terkumpul.length; i += 1) {
        const p = terkumpul[i];
        if (p.sistem || p.aneh) continue;
        // Kontak yang namanya kebetulan "Saya" tidak boleh terbaca sebagai pesan sendiri.
        const dariMasuk = p.dari === SAYA ? `${SAYA} (kontak)` : p.dari;
        if (!p.milikku && dariMasuk) pengirimMasuk = dariMasuk;
        if (tanggal[i] < dari || tanggal[i] > sampai) continue;
        const dariSiapa = p.milikku ? SAYA : dariMasuk || pengirimMasuk || nama;
        let berkas = null;
        let hilang = false;
        const dok = p.dokumen ? diambil.get(p.id) : null;
        if (dok?.gagal) catatGagal(dok.gagal);
        if (dok?.base64) {
          berkas = `DOC-${tanggal[i].replaceAll("-", "")}-WA${String(dokumen.length + 1).padStart(4, "0")}.${dok.jenis}`;
          dokumen.push({ nama: berkas, base64: dok.base64 });
        } else if (p.gambar && gambar.length < MAKS_GAMBAR_CHAT) {
          // Foto, termasuk pratinjau halaman pertama dokumen yang tidak terambil.
          const isi = await base64(p.gambar, batasGambar).catch(() => {
            cekBatal();
            return null;
          });
          if (isi) {
            berkas = `IMG-${tanggal[i].replaceAll("-", "")}-WA${String(gambar.length + 1).padStart(4, "0")}.jpg`;
            gambar.push({ nama: berkas, base64: isi });
          } else hilang = true;
        } else if (p.media) hilang = true;
        const teks = p.dokumen ? teksDokumen(p.dokumen.nama, p.teks) : p.teks;
        pesan.push({ tanggal: tanggal[i], jam: p.jam, dari: dariSiapa, teks, berkas, mediaHilang: hilang });
      }
      cekBatal();
      return { nama, pesan, gambar, dokumen, dokumenGagal, riwayatSejak, dibaca: pesanBiasa.length };
    } catch (e) {
      return gagal(e);
    }
  }

  function gagal(e) {
    if (e instanceof GagalWa) return { gagal: e.kode, pesan: e.message };
    return { gagal: "tidak-dikenal", pesan: "WhatsApp Web tidak bisa dibaca. Sementara pakai ekspor chat." };
  }

  function tahanTutup(e) {
    e.preventDefault();
    e.returnValue = "";
  }

  /** Latar CSS (`rgb()`/`rgba()`) gelap atau terang; null kalau transparan atau formatnya lain. */
  function latarGelap(warna) {
    const angka = /^rgba?\(/.test(warna ?? "") ? warna.match(/[\d.]+/g)?.map(Number) : null;
    if (!angka || angka.length < 3 || (angka[3] ?? 1) === 0) return null;
    return 0.299 * angka[0] + 0.587 * angka[1] + 0.114 * angka[2] < 128;
  }

  /** WhatsApp Web sedang bertema gelap: dari latar elemen di tengah layar ke atas. */
  function temaGelap() {
    if (document.body?.classList.contains("dark")) return true;
    for (let el = document.elementFromPoint(innerWidth / 2, innerHeight / 2); el; el = el.parentElement) {
      const gelap = latarGelap(getComputedStyle(el).backgroundColor);
      if (gelap !== null) return gelap;
    }
    return matchMedia("(prefers-color-scheme: dark)").matches;
  }

  // Sama dengan tanda sibuk saat mengambil tabel app (`BUSY_CSS` di src/pointer.js); dijaga tes.
  const GLOW = "inset 0 0 0 2px #365a77, inset 0 0 26px 6px #365a7799, inset 0 0 80px 18px #365a7733";

  function pasangLapisan(teks) {
    globalThis.__appWaBatal = false;
    let lapisan = document.getElementById("app-wa-lapisan");
    if (lapisan && lapisan.dataset.versi !== String(VERSI)) {
      lapisan.remove();
      lapisan = null;
    }
    if (!lapisan) {
      // Layar diredupkan dan diberi tepi merah: tab ini sedang dipakai Bakase, jadi jangan diklik.
      const warna = temaGelap()
        ? { kartu: "#233138", teks: "#e9edef", garis: "#3b4a54" }
        : { kartu: "#fff", teks: "#0d0d0d", garis: "#d9d9d9" };
      lapisan = document.createElement("div");
      lapisan.id = "app-wa-lapisan";
      lapisan.setAttribute("role", "status");
      lapisan.dataset.versi = String(VERSI);
      lapisan.style.cssText =
        "position:fixed;inset:0;z-index:2147483647;background:rgba(0,0,0,.35);display:flex;align-items:center;justify-content:center;font:14px 'Segoe UI',system-ui,sans-serif";
      // Tepi merah di elemen sendiri dan yang berdenyut hanya opacity-nya, supaya halaman WhatsApp
      // tidak digambar ulang tiap frame selama tarikan.
      const tepi = document.createElement("div");
      tepi.style.cssText = `position:absolute;inset:0;pointer-events:none;box-shadow:${GLOW}`;
      if (!matchMedia("(prefers-reduced-motion: reduce)").matches) {
        tepi.animate([{ opacity: 0.55 }, { opacity: 1 }], {
          duration: 1400,
          iterations: Infinity,
          direction: "alternate",
        });
      }
      lapisan.append(tepi);
      const kartu = document.createElement("div");
      kartu.style.cssText =
        `background:${warna.kartu};color:${warna.teks};border-radius:12px;padding:16px 18px;max-width:320px;box-shadow:0 8px 24px rgba(0,0,0,.3);text-align:center`;
      const tulisan = document.createElement("p");
      tulisan.id = "app-wa-teks";
      tulisan.style.cssText = "margin:0 0 12px;line-height:1.45";
      const tombol = document.createElement("button");
      tombol.type = "button";
      tombol.textContent = "Batal";
      tombol.style.cssText = `border:1px solid ${warna.garis};background:transparent;color:inherit;border-radius:8px;padding:7px 16px;font:inherit;cursor:pointer`;
      tombol.addEventListener("click", () => {
        globalThis.__appWaBatal = true;
        tulisan.textContent = "Membatalkan…";
      });
      kartu.style.position = "relative";
      kartu.append(tulisan, tombol);
      lapisan.append(kartu);
      document.body.append(lapisan);
      window.addEventListener("beforeunload", tahanTutup);
    }
    ubahLapisan(teks);
    return true;
  }

  function ubahLapisan(teks) {
    const tulisan = document.getElementById("app-wa-teks");
    if (tulisan && !globalThis.__appWaBatal) tulisan.textContent = teks;
    return true;
  }

  function lepasLapisan() {
    document.getElementById("app-wa-lapisan")?.remove();
    window.removeEventListener("beforeunload", tahanTutup);
    return true;
  }

  function batal() {
    globalThis.__appWaBatal = true;
    return true;
  }

  /** Jeda antar-chat selama `ms` (paling lama 10 detik), berhenti kalau tarikan dibatalkan. */
  async function jeda(ms) {
    const sampai = Date.now() + Math.min(Math.max(0, Number(ms) || 0), 10_000);
    while (Date.now() < sampai) {
      if (globalThis.__appWaBatal) return gagal(new GagalWa("batal", "Tarikan dibatalkan."));
      await new Promise((r) => setTimeout(r, Math.min(200, sampai - Date.now())));
    }
    return { selesai: true };
  }

  globalThis.appWa = {
    versi: VERSI,
    daftar,
    tarik,
    jeda,
    pasangLapisan,
    ubahLapisan,
    lepasLapisan,
    batal,
    _uji: {
      ukuranTeks,
      langkahUkuran,
      jenisDariLabel,
      infoDariTeks,
      teksBagian,
      namaDokumen,
      jenisDokumen,
      aturanDokumen,
      tolakDokumen,
      teksUnduh,
      menuTerbuka,
      tutupMenu,
      ambilDokumen,
      teksDokumen,
      urlBlobWa,
      cocokUkuran,
      cocokBerkas,
      tangkapDitahan,
      bacaBlob,
      base64,
      latarGelap,
      urutanTanggal,
      urutanDaftar,
      terakhirPalingBaru,
      tanggalAngka,
      labelRelatif,
      labelTanggal,
      labelKeTanggal,
      bacaKepala,
      bacaJam,
      pilihUrutan,
      tentukanTanggal,
      teksPesan,
      memuat,
      geser,
    },
  };
})();
