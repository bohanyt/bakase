import assert from "node:assert/strict";
import { test } from "node:test";
import { clipboardTable, distinctValues, EMPTY_LABEL, filterChoiceRange, focusSheet, visibleRows, type Cell, type ViewColumn } from "./sheetView.ts";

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
