import assert from "node:assert/strict";
import { test } from "node:test";
import {
  barisInfo,
  bukaInfo,
  fokusPerluKembali,
  gagalDilihat,
  hasilDilihat,
  kelompokkan,
  letakInfo,
  perluMuatUlang,
  urutanInfo,
  subjudul,
  tanggalPendek,
  tutupInfo,
  type InfoEntri,
  type InfoState,
  type InfoUpdate,
} from "./infoUpdateState.ts";

const entri = (id: string, grup: InfoEntri["grup"], tanggal: string, baru = true): InfoEntri => ({
  id,
  grup,
  tanggal,
  judul: id,
  teks: "Teks uji.",
  contoh: [],
  baru,
});

const tiga: InfoUpdate = {
  baru: 3,
  entri: [entri("a", "sumber", "2026-12-15"), entri("b", "chat", "2026-12-15"), entri("c", "aplikasi", "2026-12-14")],
};

test("baris sidebar hilang setelah popup ditutup dan tidak kembali karena jawaban yang terlambat", () => {
  let state: InfoState = { info: tiga, open: null };
  assert.equal(barisInfo(state, false), 3);
  state = bukaInfo(state);
  assert.deepEqual(state.open, { baru: 3, baris: 3 });
  // Selama popup terbuka barisnya masih ada di belakangnya.
  assert.equal(barisInfo(state, false), 3);
  state = hasilDilihat(state, tiga);
  assert.deepEqual(state.open, { baru: 3, baris: 3 });
  state = tutupInfo(state);
  assert.equal(state.open, null);
  assert.equal(barisInfo(state, false), null);
  assert.ok(state.info!.entri.every((e) => !e.baru));
  // Jawaban POST yang datang sesudah popup ditutup tidak memunculkan baris lagi.
  state = hasilDilihat(state, tiga);
  assert.equal(barisInfo(state, false), null);
  assert.equal(state.open, null);
});

test("selama popup terbuka baris sidebar tetap ada walau server sudah menjawab 0", () => {
  const nol: InfoUpdate = { baru: 0, entri: tiga.entri.map((e) => ({ ...e, baru: false })) };
  // Sudah dibaca di tab lain: POST menjawab 0, popupnya tetap menempel ke baris.
  let state = hasilDilihat(bukaInfo({ info: tiga, open: null }), nol);
  assert.equal(barisInfo(state, false), 3);
  assert.equal(subjudul(state.open!.baru), "Yang baru di Bakase, 30 hari terakhir");
  // Daftar diambil ulang saat tab dibuka lagi.
  state = { ...bukaInfo({ info: tiga, open: null }), info: nol };
  assert.equal(barisInfo(state, false), 3);
  assert.equal(barisInfo(tutupInfo(state), false), null);
  // Dibuka dari menu Bantuan sebelum daftar datang: baris tetap tidak ada sampai ditutup.
  state = hasilDilihat(bukaInfo({ info: null, open: null }), tiga);
  assert.equal(barisInfo(state, false), null);
  assert.equal(barisInfo(state, true), null);
});

test("fokus kembali ke pembuka kecuali user mengklik elemen lain", () => {
  const el = (localName: string, kelas = "") => ({ localName, classList: { contains: (k: string) => kelas.split(" ").includes(k) } });
  const tutup = el("button", "info-close");
  const pop = { contains: (e: unknown) => e === tutup };
  assert.equal(fokusPerluKembali(null, pop), true);
  assert.equal(fokusPerluKembali(el("body"), pop), true);
  assert.equal(fokusPerluKembali(tutup, pop), true);
  assert.equal(fokusPerluKembali(el("button", "side-row info-row"), pop), true);
  assert.equal(fokusPerluKembali(el("button", "side-row user-btn"), pop), false);
  assert.equal(fokusPerluKembali(el("textarea", "composer-input"), pop), false);
});

test("panel Edge dan keadaan tanpa kabar baru tidak punya baris", () => {
  assert.equal(barisInfo({ info: tiga, open: null }, true), null);
  assert.equal(barisInfo({ info: { baru: 0, entri: tiga.entri }, open: null }, false), null);
  assert.equal(barisInfo({ info: null, open: null }, false), null);
});

test("dibuka dari menu Bantuan sebelum daftar datang: subjudul netral, lalu angka dari server", () => {
  let state = bukaInfo({ info: null, open: null });
  assert.deepEqual(state.open, { baru: 0, baris: 0 });
  assert.equal(subjudul(state.open!.baru), "Yang baru di Bakase, 30 hari terakhir");
  assert.deepEqual(gagalDilihat(state).open, { baru: 0, baris: 0, gagal: true });
  state = hasilDilihat(state, tiga);
  assert.equal(subjudul(state.open!.baru), "3 hal baru sejak kamu terakhir cek");
  // Gagal sesudah popup ditutup tidak membuka apa pun.
  assert.equal(gagalDilihat(tutupInfo(state)).open, null);
});

test("kelompok mengikuti urutan sidebar, entri terbaru dulu, kelompok kosong tidak ikut", () => {
  const list = [
    entri("chat-lama", "chat", "2026-12-01"),
    entri("sumber-1", "sumber", "2026-12-10"),
    entri("file", "file-saya", "2026-12-12"),
    entri("admin", "admin", "2026-12-16"),
    entri("chat-baru", "chat", "2026-12-15"),
    entri("sumber-2", "sumber", "2026-12-14"),
  ];
  const kelompok = kelompokkan(list);
  assert.deepEqual(
    kelompok.map((k) => [k.label, k.entri.map((e) => e.id)]),
    [
      ["Sumber Data", ["sumber-2", "sumber-1"]],
      ["Chat", ["chat-baru", "chat-lama"]],
      ["File Saya", ["file"]],
      ["Admin", ["admin"]],
    ],
  );
  assert.equal(kelompokkan(tiga.entri)[0].label, "Aplikasi");
  assert.deepEqual(kelompokkan([]), []);
});

test("tanggal pendek seperti 15 Des, dengan tahun kalau beda tahun", () => {
  const now = new Date(2026, 11, 20);
  assert.equal(tanggalPendek("2026-12-15", now), "15 Des");
  assert.equal(tanggalPendek("2025-12-31", now), "31 Des 2025");
  assert.equal(tanggalPendek("bukan-tanggal", now), "bukan-tanggal");
});

test("di desktop popup menempel ke pembukanya, selebar 340 px, dan tingginya muat di layar", () => {
  const layar = { width: 1440, height: 900 };
  // Di atas baris sidebar, rata kiri dengan isi sidebar dan boleh melewati sidebar 260 px.
  const atas = letakInfo("atas", { left: 8, top: 804, right: 252, bottom: 840 }, layar);
  assert.deepEqual(atas, { left: 8, bottom: 102, width: 340, maxHeight: 786 });
  assert.ok(atas.left! + atas.width > 260);
  // Sidebar ciut: di samping ikon, rata bawah dengan barisnya.
  assert.deepEqual(letakInfo("samping", { left: 8, top: 800, right: 44, bottom: 836 }, layar), { left: 56, bottom: 64, width: 340, maxHeight: 824 });
  // Di bawah tombol Bantuan, di tempat menu Bantuan sendiri muncul (48 px dari atas, 12 px dari kanan).
  assert.deepEqual(letakInfo("bawah", { left: 1394, top: 8, right: 1428, bottom: 42 }, layar), { right: 12, top: 48, width: 340, maxHeight: 840 });
  // Layar pendek atau sempit: tinggi dan lebar mengecil, daftar bergulir di dalam.
  assert.equal(letakInfo("atas", { left: 8, top: 300, right: 252, bottom: 336 }, { width: 1440, height: 400 }).maxHeight, 282);
  assert.equal(letakInfo("bawah", { left: 820, top: 8, right: 854, bottom: 42 }, { width: 866, height: 600 }).width, 340);
  assert.equal(letakInfo("atas", { left: 8, top: 804, right: 252, bottom: 840 }, { width: 330, height: 900 }).width, 310);
});

test("daftar dari GET yang mulai sebelum atau selama POST /dilihat dibuang", () => {
  const urutan = urutanInfo();
  // GET saat halaman dimuat masih berjalan ketika popup dibuka.
  const getAwal = urutan.mulaiDaftar();
  urutan.tandai(); // POST mulai
  const getSelamaPost = urutan.mulaiDaftar(); // tab kembali dibuka selagi POST berjalan
  urutan.tandai(); // POST selesai
  assert.equal(getAwal(), false);
  assert.equal(getSelamaPost(), false);
  // GET sesudah POST selesai membawa keadaan server yang sudah ditandai: dipakai.
  const getSesudah = urutan.mulaiDaftar();
  assert.equal(getSesudah(), true);
  // Tanpa POST sama sekali, GET dipakai.
  assert.equal(urutanInfo().mulaiDaftar()(), true);
});

test("baris tidak muncul lagi karena GET lama, tapi muncul untuk update yang benar-benar baru", () => {
  const urutan = urutanInfo();
  let state: InfoState = { info: null, open: null };
  const terima = (berlaku: () => boolean, info: InfoUpdate) => {
    if (berlaku()) state = { ...state, info };
  };
  const getAwal = urutan.mulaiDaftar();
  // Dibuka dari menu Bantuan sebelum daftar pertama datang.
  state = bukaInfo(state);
  urutan.tandai();
  urutan.tandai();
  state = tutupInfo(hasilDilihat(state, tiga));
  terima(getAwal, tiga);
  assert.equal(barisInfo(state, false), null);
  // Satu jam kemudian tab dibuka lagi; ingest mencatat sumber baru.
  const getLagi = urutan.mulaiDaftar();
  terima(getLagi, { baru: 1, entri: [entri("d", "sumber", "2026-12-16"), ...tiga.entri.map((e) => ({ ...e, baru: false }))] });
  assert.equal(barisInfo(state, false), 1);
});

test("daftar diambil ulang saat tab dibuka lagi paling sering sekali per menit", () => {
  assert.equal(perluMuatUlang(0, 1_000), false);
  assert.equal(perluMuatUlang(1_000, 61_000), false);
  assert.equal(perluMuatUlang(1_000, 61_001), true);
});
