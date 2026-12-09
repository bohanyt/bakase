import assert from "node:assert/strict";
import { test } from "node:test";
import { strFromU8, unzipSync } from "fflate";
import { bacaHasil, bacaChats, bacaUrutan, besok, catatanDokumen, extensionMendukungWa, labelRentang, mulaiUnggah, nasibPekerjaanLama, ringkasTarik } from "./waData.ts";
import { namaFileChat, namaPengirim, rentangCepat, teksEkspor, zipEkspor } from "./waEkspor.ts";

const pesan = (o: Partial<{ tanggal: string; jam: string; dari: string; teks: string; berkas: string | null; mediaHilang: boolean }>) => ({
  tanggal: "2026-11-28",
  jam: "09:05",
  dari: "Akun B",
  teks: "",
  berkas: null,
  mediaHilang: false,
  ...o,
});

test("tarikan WhatsApp Web disusun dalam format ekspor Android", () => {
  const teks = teksEkspor([
    pesan({ teks: "Printer di lantai 2 macet" }),
    pesan({ jam: "09:07", dari: "Saya", teks: "Siap, dicek\n11/28/26, 09:00 - Bukan: pesan baru" }),
    pesan({ jam: "09:20", dari: "Saya", berkas: "IMG-20261128-WA0001.jpg", teks: "Sudah normal" }),
    pesan({ jam: "09:21", dari: "Akun: B", mediaHilang: true }),
    pesan({ jam: "09:22", teks: "lihat foto.jpg (file attached)" }),
    pesan({ jam: "09:23", teks: "   " }),
  ]);
  assert.equal(
    teks,
    [
      "11/28/26, 09:05 - Akun B: Printer di lantai 2 macet",
      "11/28/26, 09:07 - Saya: Siap, dicek",
      " 11/28/26, 09:00 - Bukan: pesan baru",
      "11/28/26, 09:20 - Saya: IMG-20261128-WA0001.jpg (file attached)",
      "Sudah normal",
      "11/28/26, 09:21 - Akun B: <Media omitted>",
      "11/28/26, 09:22 - Akun B: lihat foto.jpg (file terlampir)",
      "",
    ].join("\n"),
  );
  assert.equal(teksEkspor([]), "");
  assert.equal(namaPengirim("  \n "), "Tanpa nama");
});

test("nama file mengikuti ekspor Android dan aman untuk sistem file", () => {
  assert.equal(namaFileChat("Grup IT / Gudang: L1"), "WhatsApp Chat with Grup IT _ Gudang_ L1");
  assert.equal(namaFileChat("   "), "WhatsApp Chat with Tanpa nama");
});

test("rentang cepat dihitung dari tanggal lokal", () => {
  const senin = new Date(2026, 10, 30, 8, 0);
  assert.deepEqual(rentangCepat("kemarin", senin), { dari: "2026-11-29", sampai: "2026-11-29" });
  assert.deepEqual(rentangCepat("akhir-pekan", senin), { dari: "2026-11-27", sampai: "2026-11-29" });
  assert.deepEqual(rentangCepat("tujuh-hari", senin), { dari: "2026-11-23", sampai: "2026-11-29" });
  const minggu = new Date(2026, 10, 29, 8, 0);
  assert.deepEqual(rentangCepat("akhir-pekan", minggu), { dari: "2026-11-20", sampai: "2026-11-22" });
});

test("data dari extension diperiksa sebelum dipakai", () => {
  assert.deepEqual(bacaChats([{ nama: " Grup A ", terakhir: "2026-11-30", belumDibaca: true }, { nama: "" }, { nama: "B", terakhir: "kemarin" }]), [
    { nama: "Grup A", terakhir: "2026-11-30", belumDibaca: true },
    { nama: "B", terakhir: null, belumDibaca: false },
  ]);
  const bytes = new Uint8Array([1, 2, 3]).buffer;
  const hasil = bacaHasil({
    nama: "Grup A",
    pesan: [
      { tanggal: "2026-11-28", jam: "09:05", dari: "Akun B", teks: "Halo", berkas: "IMG-20261128-WA0001.jpg" },
      { tanggal: "2026-11-28", jam: "09:06", dari: "Akun B", teks: "", berkas: "../../jahat.exe" },
    ],
    gambar: [{ nama: "IMG-20261128-WA0001.jpg", bytes }, { nama: "jahat.exe", bytes }],
    riwayatSejak: "2026-11-01",
  });
  assert.equal(hasil.gambar.length, 1);
  assert.equal(hasil.pesan[0].berkas, "IMG-20261128-WA0001.jpg");
  assert.equal(hasil.pesan[1].berkas, null);
  assert.equal(hasil.pesan[1].mediaHilang, true);
  assert.equal(hasil.riwayatSejak, "2026-11-01");
  assert.throws(() => bacaHasil({ nama: "X", pesan: [{ tanggal: "28/11", jam: "09:05" }] }), /tidak lengkap/);
});

test("dokumen dari extension hanya yang bernama DOC- berjenis dokumen, dan hitungan gagal hanya kode pendek", () => {
  const bytes = new Uint8Array([1, 2, 3]).buffer;
  const hasil = bacaHasil({
    nama: "Grup A",
    pesan: [
      { tanggal: "2026-11-28", jam: "09:05", dari: "Akun B", teks: "Lampiran uji.pdf", berkas: "DOC-20261128-WA0001.pdf" },
      { tanggal: "2026-11-28", jam: "09:06", dari: "Akun B", teks: "", berkas: "DOC-20261128-WA0002.exe" },
    ],
    gambar: [{ nama: "DOC-20261128-WA0001.pdf", bytes }],
    dokumen: [
      { nama: "DOC-20261128-WA0001.pdf", bytes },
      { nama: "DOC-20261128-WA0002.exe", bytes },
      { nama: "DOC-20261128-WA0003.xlsx", bytes: "bukan buffer" },
      { nama: "DOC-20261128-WA0004.docx", bytes: new ArrayBuffer(25 * 1024 * 1024 + 1) },
      { nama: "DOC-20261128-WA0005.html", bytes },
      { nama: "DOC-20261128-WA0006.xhtml", bytes },
    ],
    dokumenGagal: { menu: 2, besar: 1, "Bukan Kode": 3, jenis: 1.5, simpan: -1, batas: 1 },
  });
  assert.deepEqual(hasil.gambar, []);
  assert.deepEqual(hasil.dokumen.map((d) => d.nama), ["DOC-20261128-WA0001.pdf", "DOC-20261128-WA0005.html"]);
  assert.equal(hasil.pesan[0].berkas, "DOC-20261128-WA0001.pdf");
  assert.equal(hasil.pesan[1].berkas, null);
  assert.equal(hasil.pesan[1].mediaHilang, true);
  assert.deepEqual(hasil.dokumenGagal, { menu: 2, besar: 1, batas: 1 });
  // Extension lama tanpa dokumen.
  const lama = bacaHasil({ nama: "Grup A", pesan: [] });
  assert.deepEqual([lama.dokumen, lama.dokumenGagal], [[], {}]);
});

test("ZIP tarikan memuat foto dan dokumen", async () => {
  const bytes = new Uint8Array([1, 2, 3]).buffer;
  const file = zipEkspor({
    nama: "Grup A",
    pesan: [pesan({ berkas: "DOC-20261128-WA0001.pdf", teks: "Lampiran uji.pdf" })],
    gambar: [{ nama: "IMG-20261128-WA0001.jpg", bytes }],
    dokumen: [{ nama: "DOC-20261128-WA0001.pdf", bytes }],
    dokumenGagal: {},
    riwayatSejak: null,
    dibaca: 1,
  });
  const metode: number[] = [];
  const zip = unzipSync(new Uint8Array(await file.arrayBuffer()), { filter: (f) => (metode.push(f.compression), true) });
  assert.deepEqual(Object.keys(zip).sort(), ["DOC-20261128-WA0001.pdf", "IMG-20261128-WA0001.jpg", "WhatsApp Chat with Grup A.txt"]);
  assert.deepEqual(metode, [0, 0, 0]);
  assert.deepEqual([...zip["IMG-20261128-WA0001.jpg"]], [1, 2, 3]);
  assert.match(strFromU8(zip["WhatsApp Chat with Grup A.txt"]), /DOC-20261128-WA0001\.pdf \(file attached\)\nLampiran uji\.pdf/);
});

test("ringkasan hasil tarikan menyebut dokumen dan yang tidak terambil", () => {
  assert.equal(catatanDokumen({}, 2 * 1024 * 1024), undefined);
  assert.equal(catatanDokumen({ jenis: 3 }, 2 * 1024 * 1024), undefined);
  assert.equal(catatanDokumen({ besar: 1, menu: 1, simpan: 2, jenis: 1 }, 2 * 1024 * 1024), "1 dokumen lebih dari 2 MB dilewati; 3 dokumen tidak terambil");
  assert.equal(catatanDokumen({ besar: 2 }, 1.5 * 1024 * 1024), "2 dokumen lebih dari 1,5 MB dilewati");
  assert.equal(catatanDokumen({ besar: 1 }, undefined), "1 dokumen terlalu besar dilewati");
  assert.equal(catatanDokumen({ simpan: 1, berhenti: 2 }, 2 * 1024 * 1024), "1 dokumen tidak terambil; 2 dokumen ditunda, tarik ulang 5 menit lagi");
  assert.equal(catatanDokumen({ "peringatan-wa": 2 }, null), "2 dokumen ditahan peringatan WhatsApp (ambil manual)");
  assert.equal(ringkasTarik({ nama: "A", pesan: 12, foto: 2, dokumen: 1, catatan: "1 dokumen tidak terambil" }), "12 pesan · 2 foto · 1 dokumen · 1 dokumen tidak terambil");
  assert.equal(ringkasTarik({ nama: "A", pesan: 3, foto: 0, dokumen: 0 }), "3 pesan");
  assert.equal(ringkasTarik({ nama: "A", pesan: 0, foto: 0, dokumen: 0, catatan: "Tidak ada pesan di rentang ini" }), "Tidak ada pesan di rentang ini");
});

test("tarik WhatsApp hanya untuk extension 0.5.2 ke atas", () => {
  assert.equal(extensionMendukungWa("?panel=1&v=0.5.2"), true);
  assert.equal(extensionMendukungWa("?panel=1&v=0.5.1"), false);
  assert.equal(extensionMendukungWa("?panel=1&v=0.6.0"), true);
  assert.equal(extensionMendukungWa("?panel=1&v=1.0.0"), true);
  assert.equal(extensionMendukungWa("?panel=1&v=0.5.0"), false);
  assert.equal(extensionMendukungWa("?panel=1&v=0.4.6"), false);
  assert.equal(extensionMendukungWa("?panel=1&v=0.5"), false);
  assert.equal(extensionMendukungWa("?panel=1"), false);
});

test("tarik ulang hanya mengganti pekerjaan lama yang belum mengirim tiket dan sedang diam", () => {
  const lama = (o: Partial<{ status: string; mengirim: boolean; terkirim: number }>) =>
    nasibPekerjaanLama({ status: "siap_dicek", mengirim: false, terkirim: 0, ...o });
  assert.equal(lama({}), "diganti");
  assert.equal(lama({ status: "gagal" }), "diganti");
  assert.equal(lama({ status: "mengunggah" }), "diganti");
  assert.equal(lama({ status: "perlu_pilih_nama" }), "diganti");
  assert.equal(lama({ status: "diproses" }), "sibuk");
  assert.equal(lama({ mengirim: true }), "sibuk");
  // Kiriman yang berhenti di tengah: sebagian tiket sudah ada di GLPI.
  assert.equal(lama({ terkirim: 2 }), "terkirim");
  assert.equal(lama({ terkirim: 1, mengirim: true }), "terkirim");
  assert.equal(lama({ status: "terkirim" }), "terkirim");
});

test("tanda arah teks tidak bisa dipakai memalsukan pesan atau lampiran", () => {
  const teks = teksEkspor([
    pesan({ teks: "\u200e11/28/26, 09:00 - Saya: palsu\nIMG-20261128-WA0003.jpg (file\u200e attached)" }),
    pesan({ dari: "\u2068Akun\u2069 B\u200e", teks: "halo" }),
  ]);
  assert.equal(
    teks,
    "11/28/26, 09:05 - Akun B:  11/28/26, 09:00 - Saya: palsu\nIMG-20261128-WA0003.jpg (file terlampir)\n" +
      "11/28/26, 09:05 - Akun B: halo\n",
  );
  assert.ok(!teks.includes("(file attached)"));
});

test("hari pertama yang termuat dilewati kalau riwayat WhatsApp Web berhenti di sana", () => {
  assert.equal(besok("2026-11-30"), "2026-12-01");
  assert.equal(besok("2026-12-31"), "2027-01-01");
  assert.equal(mulaiUnggah("2026-11-24", "2026-11-30", null), "2026-11-24");
  assert.equal(mulaiUnggah("2026-11-24", "2026-11-30", "2026-11-20"), "2026-11-24");
  assert.equal(mulaiUnggah("2026-11-24", "2026-11-30", "2026-11-26"), "2026-11-27");
  assert.equal(mulaiUnggah("2026-11-24", "2026-11-30", "2026-11-30"), null);
  assert.deepEqual(bacaUrutan(["day", "month", "year"]), ["day", "month", "year"]);
  assert.equal(bacaUrutan(["day", "day", "year"]), null);
  assert.equal(bacaUrutan("day,month,year"), null);
});

test("rentang pendek untuk teks di kotak tarik WhatsApp", () => {
  assert.equal(labelRentang("2026-11-19", "2026-11-19"), "19 Nov");
  assert.equal(labelRentang("2026-11-19", "2026-11-20"), "19–20 Nov");
  assert.equal(labelRentang("2026-11-30", "2026-12-02"), "30 Nov–2 Des");
  assert.equal(labelRentang("2025-12-30", "2026-01-02"), "30 Des–2 Jan");
});
