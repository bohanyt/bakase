import assert from "node:assert/strict";
import { test } from "node:test";
import { DEFAULT_SORT, nextSort, sortRows, type SourceRow } from "./usageTable.ts";

const row = (key: string, label: string, department: string, turns: number, cost: number, shared = false): SourceRow => ({
  key, label, email: null, department, shared, turns: shared ? null : turns, input: turns * 1000, output: key === "embed" ? null : turns * 10, cost,
});
const rows = [
  row("u-1", "Sam", "PPIC", 124, 12),
  row("ingest_vision", "Baca scan dan foto (ingest)", "–", 0, 30, true),
  row("u-2", "demo", "IT", 88, 15),
  row("u-3", "Rara", "Review", 96, 9),
  row("embed", "Embedding (lokal, tanpa biaya, di luar total)", "–", 500, 0, true),
];
const keys = (sorted: SourceRow[]) => sorted.map((r) => r.key);

test("tabel Pemakaian: biaya terbesar dulu, pemakaian bersama tetap di bawah", () => {
  assert.deepEqual(keys(sortRows(rows, DEFAULT_SORT)), ["u-2", "u-1", "u-3", "ingest_vision", "embed"]);
  assert.deepEqual(keys(sortRows(rows, { key: "cost", desc: false })), ["u-3", "u-1", "u-2", "ingest_vision", "embed"]);
  assert.deepEqual(keys(sortRows(rows, { key: "share", desc: true })), ["u-2", "u-1", "u-3", "ingest_vision", "embed"]);
});

test("tabel Pemakaian: kolom teks A–Z tanpa peduli huruf besar, kolom angka terbesar dulu", () => {
  assert.deepEqual(keys(sortRows(rows, { key: "label", desc: false })), ["u-2", "u-3", "u-1", "ingest_vision", "embed"]);
  assert.deepEqual(keys(sortRows(rows, { key: "department", desc: true })), ["u-3", "u-1", "u-2", "ingest_vision", "embed"]);
  assert.deepEqual(keys(sortRows(rows, { key: "turns", desc: true })), ["u-1", "u-3", "u-2", "ingest_vision", "embed"]);
  assert.deepEqual(nextSort(DEFAULT_SORT, "label"), { key: "label", desc: false });
  assert.deepEqual(nextSort(DEFAULT_SORT, "turns"), { key: "turns", desc: true });
  assert.deepEqual(nextSort({ key: "label", desc: false }, "label"), { key: "label", desc: true });
  assert.deepEqual(nextSort(DEFAULT_SORT, "cost"), { key: "cost", desc: false });
});
