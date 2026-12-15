import assert from "node:assert/strict";
import { test } from "node:test";
import { rangeBounds } from "./quote.ts";
import {
  arrowExtend,
  clickExtend,
  clipboardTable,
  distinctValues,
  dragTo,
  EMPTY_LABEL,
  filterChoiceRange,
  focusSheet,
  headerSelect,
  headerTap,
  rangeCells,
  selectedHeads,
  selectionRange,
  visibleRows,
  type Cell,
  type SheetSelection,
  type ViewColumn,
} from "./sheetView.ts";

const columns: ViewColumn[] = [{ header: "Status" }, { header: "Mesin" }, { header: "Jumlah" }, { header: "Tanggal", format: "tanggal" }];
const rows: Cell[][] = [
  ["SELESAI", "M-06", 9, "2026-06-02"],
  ["KOREKSI", "M-06", 1, "2026-06-03"],
  ["KOREKSI", "M-07", 12, null],
  [null, "M-07", 3, "2026-06-01"],
  ["PROSES", "M-06", 2.5, "2026-06-04"],
];

test("filter per kolom bisa memilih teks dan sel kosong", () => {
  const koreksi = new Map([[0, new Set(["KOREKSI"])]]);
  assert.deepEqual(visibleRows(rows, koreksi, null), [1, 2]);
  const blankOrM07 = new Map([[0, new Set([null, "KOREKSI"])], [1, new Set(["M-07"])]]);
  assert.deepEqual(visibleRows(rows, blankOrM07, null), [2, 3]);
  assert.equal(EMPTY_LABEL, "(Kosong)");
});

test("urutan ala Excel: angka menurut nilai, sel kosong selalu di bawah", () => {
  const none = new Map();
  assert.deepEqual(visibleRows(rows, none, { col: 2, dir: "asc" }), [1, 4, 3, 0, 2]);
  assert.deepEqual(visibleRows(rows, none, { col: 2, dir: "desc" }), [2, 0, 3, 4, 1]);
  assert.deepEqual(visibleRows(rows, none, { col: 0, dir: "asc" }), [1, 2, 4, 0, 3]);
  assert.deepEqual(visibleRows(rows, none, { col: 0, dir: "desc" }), [0, 4, 1, 2, 3]);
});

test("daftar nilai filter dihitung dari baris yang lolos filter kolom lain", () => {
  assert.deepEqual(distinctValues(rows, columns, 0, new Map()), [
    { value: "KOREKSI", label: "KOREKSI", count: 2 },
    { value: "PROSES", label: "PROSES", count: 1 },
    { value: "SELESAI", label: "SELESAI", count: 1 },
    { value: null, label: EMPTY_LABEL, count: 1 },
  ]);
  // Filter di kolom itu sendiri tidak mengurangi daftarnya (supaya bisa dicentang lagi).
  const m06 = new Map([[1, new Set(["M-06"])], [0, new Set(["SELESAI"])]]);
  assert.deepEqual(distinctValues(rows, columns, 0, m06), [
    { value: "KOREKSI", label: "KOREKSI", count: 1 },
    { value: "PROSES", label: "PROSES", count: 1 },
    { value: "SELESAI", label: "SELESAI", count: 1 },
  ]);
  assert.deepEqual(distinctValues(rows, columns, 2, new Map()).map((d) => d.label), ["1", "2,5", "3", "9", "12"]);
});

test("filter membedakan angka yang tampilan selnya sama", () => {
  const columns = [{ header: "Ukuran" }];
  const rows: Cell[][] = [[1.2341], [1.2342], [1.2341], ["1,234"]];
  const choices = distinctValues(rows, columns, 0, new Map());
  assert.deepEqual(choices, [
    { value: 1.2341, label: "1,234 (1,2341)", count: 2 },
    { value: 1.2342, label: "1,234 (1,2342)", count: 1 },
    { value: "1,234", label: "1,234 (teks)", count: 1 },
  ]);
  assert.deepEqual(visibleRows(rows, new Map([[0, new Set([choices[0].value])]]), null), [0, 2]);
  assert.deepEqual(visibleRows(rows, new Map([[0, new Set([choices[1].value])]]), null), [1]);
  assert.deepEqual(visibleRows(rows, new Map([[0, new Set([choices[2].value])]]), null), [3]);
});

test("rentang pilihan filter mengikuti gulir dan batas daftar", () => {
  assert.deepEqual(filterChoiceRange(500, 0, 240), { start: 0, end: 13 });
  assert.deepEqual(filterChoiceRange(500, 2400, 240), { start: 95, end: 113 });
  assert.deepEqual(filterChoiceRange(500, 11800, 240), { start: 486, end: 500 });
  assert.deepEqual(filterChoiceRange(3, 0, 240), { start: 0, end: 3 });
  assert.deepEqual(filterChoiceRange(0, 120, 240), { start: 0, end: 0 });
});

test("isi clipboard: angka tetap angka, teks tetap teks, tanggal jadi tanggal di Excel", () => {
  const copy = clipboardTable(["Status", "Jumlah", "Tanggal"], [["00123", 1234.5, "2026-06-02"], ["=1+1", 0.25, null]], [
    { header: "Status" },
    { header: "Jumlah" },
    { header: "Tanggal", format: "tanggal" },
  ]);
  assert.equal(copy.text, "Status\tJumlah\tTanggal\r\n00123\t1.234,5\t2026-06-02\r\n=1+1\t0,25\t");
  assert.match(copy.html, /xmlns:x="urn:schemas-microsoft-com:office:excel"/);
  assert.match(copy.html, /<td x:str>00123<\/td><td x:num="1234.5">1.234,5<\/td>/);
  assert.match(copy.html, /<td x:num="46175" style="mso-number-format:'yyyy\\-mm\\-dd'">2026-06-02<\/td>/);
  assert.match(copy.html, /<td x:str>=1\+1<\/td><td x:num="0.25">0,25<\/td><td><\/td>/);
  // Isi sel di-escape, tidak pernah jadi HTML.
  const hostile = clipboardTable(null, [["<img src=x onerror=alert(1)>"]], [{ header: "A" }]);
  assert.match(hostile.html, /&lt;img src=x onerror=alert\(1\)&gt;/);
  assert.doesNotMatch(hostile.html, /<img/);
});

test("sheet dari catatan fokus Baca halaman", () => {
  assert.equal(focusSheet('sheet aktif "Line 2"; sel dipilih D260'), "Line 2");
  assert.equal(focusSheet('sheet aktif "Kode \\"A\\""'), 'Kode "A"');
  assert.equal(focusSheet('tab aktif "Ringkasan"'), null);
  assert.equal(focusSheet(undefined), null);
});

// Tabel contoh di atas: baris tampilan 1 = judul, 2..6 = lima baris data; kolom 0..3.
const LAST_ROW = 6;
const LAST_COL = 3;
const bounds = (s: SheetSelection) => rangeBounds(s.anchor, s.focus);

test("nomor baris memilih seluruh baris; seret ke atas atau ke bawah memilih beberapa baris", () => {
  const one = headerSelect("row", { row: 4, col: 0 }, null, false, LAST_ROW, LAST_COL);
  assert.deepEqual(bounds(one), { top: 4, bottom: 4, left: 0, right: 3 });
  assert.equal(one.all, undefined);
  // Sel aktif di kolom pertama baris itu, seperti Excel.
  assert.deepEqual(one.focus, { row: 4, col: 0 });
  const down = dragTo(one, "rows", { row: 6, col: 2 });
  assert.deepEqual(bounds(down), { top: 4, bottom: 6, left: 0, right: 3 });
  const up = dragTo(down, "rows", { row: 2, col: 0 });
  assert.deepEqual(bounds(up), { top: 2, bottom: 4, left: 0, right: 3 });
  // Kursor tetap di baris yang sama: pilihan tidak dibuat ulang.
  assert.equal(dragTo(up, "rows", { row: 2, col: 3 }), up);
});

test("judul kolom memilih seluruh kolom sampai baris tampil terakhir, juga yang tidak digambar", () => {
  const one = headerSelect("col", { row: 1, col: 1 }, null, false, LAST_ROW, LAST_COL);
  assert.deepEqual(bounds(one), { top: 1, bottom: 6, left: 1, right: 1 });
  assert.equal(one.all, true);
  assert.deepEqual(one.focus, { row: 1, col: 1 });
  const wide = dragTo(one, "cols", { row: 4, col: 3 });
  assert.deepEqual(bounds(wide), { top: 1, bottom: 6, left: 1, right: 3 });
  assert.equal(wide.all, true);
  // Dengan 600 baris tampil (500 digambar), rentang salin sampai baris tampilan 601.
  assert.deepEqual(selectionRange(wide, 601), { top: 1, bottom: 601, left: 1, right: 3 });
  assert.deepEqual(selectionRange(dragTo(wide, "cells", { row: 3, col: 2 }), 601), { top: 3, bottom: 6, left: 1, right: 2 });
});

test("Shift+klik judul memperluas dari baris atau kolom sel awal", () => {
  const cell: SheetSelection = { anchor: { row: 3, col: 2 }, focus: { row: 3, col: 2 } };
  assert.deepEqual(bounds(headerSelect("row", { row: 5, col: 0 }, cell, true, LAST_ROW, LAST_COL)), { top: 3, bottom: 5, left: 0, right: 3 });
  assert.deepEqual(bounds(headerSelect("col", { row: 1, col: 0 }, cell, true, LAST_ROW, LAST_COL)), { top: 1, bottom: 6, left: 0, right: 2 });
  const rows = headerSelect("row", { row: 5, col: 0 }, null, false, LAST_ROW, LAST_COL);
  assert.deepEqual(bounds(headerSelect("row", { row: 2, col: 0 }, rows, true, LAST_ROW, LAST_COL)), { top: 2, bottom: 5, left: 0, right: 3 });
  // Tanpa Shift, klik judul lain mulai pilihan baru.
  assert.deepEqual(bounds(headerSelect("row", { row: 2, col: 0 }, rows, false, LAST_ROW, LAST_COL)), { top: 2, bottom: 2, left: 0, right: 3 });
  // Shift+klik nomor baris 1 di pojok: sampai baris judul.
  assert.deepEqual(bounds(headerSelect("all", { row: 1, col: 0 }, rows, true, LAST_ROW, LAST_COL)), { top: 1, bottom: 5, left: 0, right: 3 });
});

test("pojok kiri atas memilih semua; seret dari situ memilih baris 1 sampai kursor", () => {
  const all = headerSelect("all", { row: 1, col: 0 }, null, false, LAST_ROW, LAST_COL);
  assert.equal(all.all, true);
  assert.deepEqual(selectionRange(all, 601), { top: 1, bottom: 601, left: 0, right: 3 });
  assert.deepEqual(selectedHeads(selectionRange(all, 601), 601, LAST_COL), {
    rows: { top: 1, bottom: 601, left: 0, right: 3 },
    cols: { top: 1, bottom: 601, left: 0, right: 3 },
  });
  const firstRows = dragTo(all, "rows", { row: 4, col: 0 });
  assert.equal(firstRows.all, undefined);
  assert.deepEqual(selectionRange(firstRows, 601), { top: 1, bottom: 4, left: 0, right: 3 });
});

test("judul ditandai hanya untuk baris atau kolom yang seluruhnya terpilih", () => {
  const rows = selectionRange(headerSelect("row", { row: 3, col: 0 }, null, false, LAST_ROW, LAST_COL), 6);
  assert.deepEqual(selectedHeads(rows, 6, LAST_COL), { rows, cols: null });
  const col = selectionRange(headerSelect("col", { row: 1, col: 2 }, null, false, LAST_ROW, LAST_COL), 6);
  assert.deepEqual(selectedHeads(col, 6, LAST_COL), { rows: null, cols: col });
  assert.deepEqual(selectedHeads({ top: 2, bottom: 3, left: 1, right: 2 }, 6, LAST_COL), { rows: null, cols: null });
});

test("layar sentuh: ketuk judul memilihnya, ketuk judul kedua membuat rentang, lalu mulai lagi", () => {
  const first = headerTap("row", { row: 3, col: 0 }, null, LAST_ROW, LAST_COL);
  assert.deepEqual(bounds(first), { top: 3, bottom: 3, left: 0, right: 3 });
  const range = headerTap("row", { row: 5, col: 0 }, first, LAST_ROW, LAST_COL);
  assert.deepEqual(bounds(range), { top: 3, bottom: 5, left: 0, right: 3 });
  assert.deepEqual(bounds(headerTap("row", { row: 2, col: 0 }, range, LAST_ROW, LAST_COL)), { top: 2, bottom: 2, left: 0, right: 3 });
  const col = headerTap("col", { row: 1, col: 3 }, range, LAST_ROW, LAST_COL);
  assert.deepEqual(bounds(col), { top: 1, bottom: 6, left: 3, right: 3 });
  const cols = headerTap("col", { row: 1, col: 1 }, col, LAST_ROW, LAST_COL);
  assert.deepEqual(bounds(cols), { top: 1, bottom: 6, left: 1, right: 3 });
  assert.equal(cols.all, true);
  assert.equal(headerTap("all", { row: 1, col: 0 }, cols, LAST_ROW, LAST_COL).all, true);
  assert.deepEqual(bounds(headerTap("all", { row: 1, col: 0 }, first, LAST_ROW, LAST_COL)), { top: 1, bottom: 3, left: 0, right: 3 });
});

test("salin baris terpilih: semua kolom, urutan tampilan, tanpa judul kecuali baris 1 ikut", () => {
  const order = visibleRows(rows, new Map(), { col: 2, dir: "asc" });
  const picked = selectionRange(headerSelect("row", { row: 3, col: 0 }, null, false, LAST_ROW, LAST_COL), order.length + 1);
  const two = dragTo(headerSelect("row", { row: 3, col: 0 }, null, false, LAST_ROW, LAST_COL), "rows", { row: 4, col: 0 });
  const cells = rangeCells(rows, order, columns, selectionRange(two, order.length + 1));
  assert.equal(cells.header, null);
  assert.equal(clipboardTable(cells.header, cells.rows, columns).text, "PROSES\tM-06\t2,5\t2026-06-04\r\n\tM-07\t3\t2026-06-01");
  const withHeader = rangeCells(rows, order, columns, { ...picked, top: 1 });
  assert.equal(
    clipboardTable(withHeader.header, withHeader.rows, columns).text,
    "Status\tMesin\tJumlah\tTanggal\r\nKOREKSI\tM-06\t1\t2026-06-03\r\nPROSES\tM-06\t2,5\t2026-06-04",
  );
});

test("salin seluruh kolom memakai semua baris yang tampil, juga di luar 500 yang digambar", () => {
  const many: Cell[][] = Array.from({ length: 1200 }, (_, i) => [i % 2 ? "ganjil" : "genap", i]);
  const cols: ViewColumn[] = [{ header: "Jenis" }, { header: "No" }];
  const order = visibleRows(many, new Map([[0, new Set(["genap"])]]), null);
  assert.equal(order.length, 600);
  const col = headerSelect("col", { row: 1, col: 1 }, null, false, 501, 1);
  const cells = rangeCells(many, order, cols, selectionRange(col, order.length + 1));
  assert.deepEqual(cells.header, ["No"]);
  assert.equal(cells.rows.length, 600);
  assert.deepEqual(cells.rows.at(-1), [1198]);
});

// Sheet 12 baris x 6 kolom (A-F): baris tampilan 1..13.
const R12 = 13;
const C6 = 5;

test("Shift+klik judul kolom sesudah memilih baris: dari kolom A, seperti Excel", () => {
  const row3 = headerSelect("row", { row: 3, col: 0 }, null, false, R12, C6);
  assert.deepEqual(bounds(headerSelect("col", { row: 1, col: 2 }, row3, true, R12, C6)), { top: 1, bottom: 13, left: 0, right: 2 });
});

test("Shift+klik sel sesudah memilih kolom: dari judul kolom itu", () => {
  const colC = headerSelect("col", { row: 1, col: 2 }, null, false, R12, C6);
  const picked = clickExtend(colC, { row: 5, col: 3 });
  assert.deepEqual(selectionRange(picked, 13), { top: 1, bottom: 5, left: 2, right: 3 });
  assert.equal(picked.all, undefined);
});

test("Shift+klik sel sesudah memilih baris: dari kolom A baris itu", () => {
  const row3 = headerSelect("row", { row: 3, col: 0 }, null, false, R12, C6);
  assert.deepEqual(bounds(clickExtend(row3, { row: 7, col: 1 })), { top: 3, bottom: 7, left: 0, right: 1 });
  // Juga sesudah menyeret nomor baris.
  const rows = dragTo(row3, "rows", { row: 5, col: 0 });
  assert.deepEqual(bounds(clickExtend(rows, { row: 8, col: 1 })), { top: 3, bottom: 8, left: 0, right: 1 });
});

test("Shift+klik nomor baris sesudah memilih kolom: dari baris 1", () => {
  const colC = headerSelect("col", { row: 1, col: 2 }, null, false, R12, C6);
  assert.deepEqual(bounds(headerSelect("row", { row: 6, col: 0 }, colC, true, R12, C6)), { top: 1, bottom: 6, left: 0, right: 5 });
});

test("Shift+panah ke samping tidak membuang baris yang tidak digambar", () => {
  // 10.000 baris tampil, 500 digambar: baris tampilan terakhir 10.001, yang digambar 501.
  const colC = headerSelect("col", { row: 1, col: 2 }, null, false, 501, C6);
  const right = arrowExtend(colC, { row: 1, col: 3 });
  assert.deepEqual(selectionRange(right, 10_001), { top: 1, bottom: 10_001, left: 2, right: 3 });
  const ctrlA: SheetSelection = { anchor: { row: 1, col: 0 }, focus: { row: 501, col: C6 }, all: true };
  assert.deepEqual(selectionRange(arrowExtend(ctrlA, { row: 501, col: 4 }), 10_001), { top: 1, bottom: 10_001, left: 0, right: 4 });
  // Menggeser ujung ke atas atau bawah memilih baris yang digambar saja, seperti sebelumnya.
  assert.equal(arrowExtend(ctrlA, { row: 500, col: C6 }).all, undefined);
  assert.equal(arrowExtend(colC, { row: 2, col: 2 }).all, undefined);
});

test("menekan pojok lalu bergeser di baris judul tetap memilih semua", () => {
  const all = headerSelect("all", { row: 1, col: 0 }, null, false, R12, C6);
  assert.equal(dragTo(all, "rows", { row: 1, col: 0 }), all);
  assert.equal(dragTo(all, "rows", { row: 1, col: 2 }), all);
  assert.deepEqual(bounds(dragTo(all, "rows", { row: 3, col: 2 })), { top: 1, bottom: 3, left: 0, right: 5 });
});
