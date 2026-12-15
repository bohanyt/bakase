// Tampilan sheet di pratinjau: format sel, filter dan urutan per kolom ala Excel, pilihan sel,
// baris, dan kolom, dan isi clipboard yang ditempel rapi ke Excel 2016/365 maupun Word. Tanpa
// React supaya bisa dites.

import { rangeBounds, type CellPos } from "./quote.ts";

export type Cell = string | number | boolean | null;
export type ViewColumn = { header: string; format?: string | null };

const number = new Intl.NumberFormat("id-ID");
const decimal = new Intl.NumberFormat("id-ID", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
const percent = new Intl.NumberFormat("id-ID", { style: "percent", maximumFractionDigits: 1 });

export function formatCell(value: Cell, format?: string | null): string {
  if (value === null || value === undefined) return "";
  if (typeof value === "boolean") return value ? "TRUE" : "FALSE";
  if (typeof value === "string") return value;
  // File lama atau data tak terduga: jangan sampai preview crash.
  if (typeof value !== "number") return JSON.stringify(value) ?? "";
  switch (format) {
    case "desimal":
      return decimal.format(value);
    case "rupiah":
      return `Rp ${number.format(value)}`;
    case "persen":
      return percent.format(value);
    default:
      return number.format(value);
  }
}

/** Nilai yang boleh tampil per kolom. Kolom yang tidak ada di peta tidak disaring. */
export type Filters = ReadonlyMap<number, ReadonlySet<Cell>>;
export type Sort = { col: number; dir: "asc" | "desc" } | null;

/** Label sel kosong di daftar filter, seperti "(Blanks)" di Excel. */
export const EMPTY_LABEL = "(Kosong)";

function filterValue(value: Cell): Cell {
  if (typeof value === "number" || typeof value === "boolean") return value;
  return formatCell(value).trim() || null;
}

function passes(row: readonly Cell[], filters: Filters, skip = -1): boolean {
  for (const [col, allowed] of filters) {
    if (col !== skip && !allowed.has(filterValue(row[col] ?? null))) return false;
  }
  return true;
}

const collator = new Intl.Collator("id-ID", { numeric: true, sensitivity: "base" });

/** Urutan menaik ala Excel: angka, teks, logika; sel kosong selalu paling bawah. */
export function compareCells(a: Cell, b: Cell): number {
  const blankA = a === null || a === "";
  const blankB = b === null || b === "";
  if (blankA || blankB) return Number(blankA) - Number(blankB);
  const rank = (v: Cell) => (typeof v === "number" ? 0 : typeof v === "string" ? 1 : 2);
  if (rank(a) !== rank(b)) return rank(a) - rank(b);
  if (typeof a === "number" && typeof b === "number") return a - b;
  return collator.compare(String(a), String(b));
}

/** Indeks baris yang tampil, sesuai filter lalu urutan. Tanpa urutan, urutan asli dipertahankan. */
export function visibleRows(
  rows: readonly (readonly Cell[])[],
  filters: Filters,
  sort: Sort,
): number[] {
  const shown: number[] = [];
  rows.forEach((row, i) => {
    if (passes(row, filters)) shown.push(i);
  });
  if (sort) {
    const sign = sort.dir === "asc" ? 1 : -1;
    shown.sort((x, y) => {
      const a = rows[x][sort.col] ?? null;
      const b = rows[y][sort.col] ?? null;
      const blankA = a === null || a === "";
      const blankB = b === null || b === "";
      // Sel kosong tetap di bawah, menaik maupun menurun.
      if (blankA || blankB) return Number(blankA) - Number(blankB) || x - y;
      return sign * compareCells(a, b) || x - y;
    });
  }
  return shown;
}

export type Distinct = { value: Cell; label: string; count: number };

export const FILTER_CHOICE_HEIGHT = 24;
const FILTER_OVERSCAN = 4;

/** Rentang pilihan yang digambar. Baris "Pilih semua" mendahului pilihan pertama. */
export function filterChoiceRange(count: number, scrollTop: number, height: number) {
  const start = Math.min(count, Math.max(0, Math.floor(scrollTop / FILTER_CHOICE_HEIGHT) - 1 - FILTER_OVERSCAN));
  const end = Math.min(count, Math.ceil((scrollTop + height) / FILTER_CHOICE_HEIGHT) - 1 + FILTER_OVERSCAN);
  return { start, end: Math.max(start, end) };
}

/** Nilai unik satu kolom beserta jumlahnya, dihitung dari baris yang lolos filter kolom lain
 * (seperti daftar filter Excel). Urut seperti urutan menaik; sel kosong di akhir. */
export function distinctValues(
  rows: readonly (readonly Cell[])[],
  columns: readonly ViewColumn[],
  col: number,
  filters: Filters,
): Distinct[] {
  const counts = new Map<Cell, number>();
  for (const row of rows) {
    if (!passes(row, filters, col)) continue;
    const value = filterValue(row[col] ?? null);
    counts.set(value, (counts.get(value) ?? 0) + 1);
  }
  const labels = new Map<string, number>();
  const format = columns[col]?.format;
  const choices = Array.from(counts, ([value, count]) => {
    const label = value === null ? EMPTY_LABEL : formatCell(value, format);
    labels.set(label, (labels.get(label) ?? 0) + 1);
    return { value, label, count };
  });
  return choices.sort((a, b) => compareCells(a.value, b.value)).map((choice) => {
    const { value, label, count } = choice;
    if (value === null || labels.get(label) === 1) return choice;
    const detail = typeof value === "number" ? String(value).replace(".", ",") : typeof value === "boolean" ? "logika" : "teks";
    return { value, label: `${label} (${detail})`, count };
  });
}

/** Pilihan di tabel. Baris 1 adalah judul kolom; baris r ≥ 2 adalah baris tampil ke-(r - 1).
 * `all`: sampai baris tampil terakhir, juga yang tidak digambar (Ctrl+A, pojok kiri atas, judul
 * kolom). `focus` tetap di baris yang digambar supaya panah sesudahnya tidak melompat. `kind`:
 * dipilih dari nomor baris atau judul kolom; `anchor` ada di ujung jauhnya, jadi Shift+klik
 * memperluas dari sel aktif (lihat `activeCell`). */
export type SheetSelection = { anchor: CellPos; focus: CellPos; all?: boolean; kind?: "rows" | "cols" };
export type Bounds = ReturnType<typeof rangeBounds>;
/** Judul yang ditekan: nomor baris, judul kolom, atau nomor baris 1 di pojok kiri atas. */
export type Head = "row" | "col" | "all";
export type DragMode = "cells" | "rows" | "cols";

/** Seluruh baris `from` sampai `to`. Sel aktif di kolom pertama, seperti Excel. */
export function selectRows(from: number, to: number, lastCol: number): SheetSelection {
  return { anchor: { row: from, col: lastCol }, focus: { row: to, col: 0 }, kind: "rows" };
}

/** Seluruh kolom `from` sampai `to`, termasuk baris yang tidak digambar. Sel aktif di judulnya. */
export function selectColumns(from: number, to: number, lastRow: number): SheetSelection {
  return { anchor: { row: lastRow, col: from }, focus: { row: 1, col: to }, all: true, kind: "cols" };
}

function selectAll(lastRow: number, lastCol: number): SheetSelection {
  return { ...selectRows(1, lastRow, lastCol), all: true };
}

/** Sel aktif tempat Shift+klik mulai, seperti Excel: kolom A di baris awal pilihan baris, judul
 * kolom awal pilihan kolom, atau sel awal pilihan biasa. */
export function activeCell(current: SheetSelection): CellPos {
  const { anchor, kind } = current;
  return kind === "rows" ? { row: anchor.row, col: 0 } : kind === "cols" ? { row: 1, col: anchor.col } : anchor;
}

/** Shift+klik sel: rentang biasa dari sel aktif sampai sel itu. */
export function clickExtend(current: SheetSelection, at: CellPos): SheetSelection {
  return { anchor: activeCell(current), focus: at };
}

/** Shift+panah: ujung pilihan bergeser satu sel. Bergeser ke samping tidak membuang baris yang
 * tidak digambar (setelah Ctrl+A, pojok, atau judul kolom). */
export function arrowExtend(current: SheetSelection, at: CellPos): SheetSelection {
  const next: SheetSelection = { ...current, focus: at };
  if (!(current.all && at.row === current.focus.row)) delete next.all;
  return next;
}

/** Tekan judul dengan mouse. Shift memperluas dari sel aktif pilihan sekarang. Pojok kiri atas
 * (nomor baris 1) memilih semua; seret dari situ memilih baris 1 sampai kursor. */
export function headerSelect(
  head: Head,
  at: CellPos,
  current: SheetSelection | null,
  extend: boolean,
  lastRow: number,
  lastCol: number,
): SheetSelection {
  const from = extend && current ? activeCell(current) : undefined;
  if (head === "col") return selectColumns(from?.col ?? at.col, at.col, lastRow);
  if (head === "row" || from) return selectRows(from?.row ?? at.row, at.row, lastCol);
  return selectAll(lastRow, lastCol);
}

/** Ketuk judul di layar sentuh: ketukan pertama memilih baris atau kolom itu, ketukan judul kedua
 * membuat rentang dari yang pertama, ketukan berikutnya mulai lagi (sama seperti ketuk sel). */
export function headerTap(
  head: Head,
  at: CellPos,
  current: SheetSelection | null,
  lastRow: number,
  lastCol: number,
): SheetSelection {
  const b = current && rangeBounds(current.anchor, current.focus);
  const oneRow = b && !current?.all && b.top === b.bottom && b.left === 0 && b.right === lastCol ? b.top : null;
  const oneCol = b && current?.all && b.top === 1 && b.left === b.right ? b.left : null;
  if (head === "col") return selectColumns(oneCol !== null && oneCol !== at.col ? oneCol : at.col, at.col, lastRow);
  const fromRow = oneRow !== null && oneRow !== at.row ? oneRow : null;
  if (head === "row" || fromRow !== null) return selectRows(fromRow ?? at.row, at.row, lastCol);
  return selectAll(lastRow, lastCol);
}

/** Seret sesudah menekan sel, nomor baris, atau judul kolom: pilihan melebar sampai kursor.
 * Selama kursor masih di baris 1 sesudah menekan pojok, semua tetap terpilih. */
export function dragTo(current: SheetSelection, mode: DragMode, at: CellPos): SheetSelection {
  const { anchor, focus } = current;
  if (mode === "rows") {
    if (current.all ? at.row === 1 : focus.row === at.row) return current;
    return selectRows(anchor.row, at.row, anchor.col);
  }
  if (mode === "cols") return focus.col === at.col ? current : selectColumns(anchor.col, at.col, anchor.row);
  return focus.row === at.row && focus.col === at.col ? current : { anchor, focus: at };
}

/** Rentang yang dikutip dan disalin. Dengan `all` sampai baris tampil terakhir (`lastShown`). */
export function selectionRange(sel: SheetSelection, lastShown: number): Bounds {
  const box = rangeBounds(sel.anchor, sel.focus);
  return sel.all ? { ...box, bottom: lastShown } : box;
}

/** Judul yang ditandai terpilih, seperti Excel: nomor baris yang seluruh barisnya terpilih dan
 * judul kolom yang seluruh kolomnya terpilih. */
export function selectedHeads(range: Bounds, lastShown: number, lastCol: number) {
  return {
    rows: range.left === 0 && range.right === lastCol ? range : null,
    cols: range.top === 1 && range.bottom === lastShown ? range : null,
  };
}

/** Isi rentang menurut urutan tampilan (`order`: indeks ke `rows` setelah filter dan urutan),
 * termasuk baris yang tidak digambar. `header` diisi kalau baris judul ikut dipilih. */
export function rangeCells(
  rows: readonly (readonly Cell[])[],
  order: readonly number[],
  columns: readonly ViewColumn[],
  b: Bounds,
): { cols: number[]; rows: Cell[][]; header: string[] | null } {
  const cols = Array.from({ length: b.right - b.left + 1 }, (_, i) => b.left + i);
  const picked: Cell[][] = [];
  for (let r = Math.max(b.top, 2); r <= b.bottom; r++) {
    const row = rows[order[r - 2]] ?? [];
    picked.push(cols.map((j) => row[j] ?? null));
  }
  const header = b.top === 1 ? cols.map((j) => columns[j]?.header ?? "") : null;
  return { cols, rows: picked, header };
}

const HTML_ESCAPES: Record<string, string> = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" };
const escapeHtml = (text: string) => text.replace(/[&<>"]/g, (c) => HTML_ESCAPES[c]);

/** Nomor seri tanggal Excel untuk tanggal ISO (yyyy-mm-dd), atau null. */
function excelDate(text: string): number | null {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(text);
  if (!match) return null;
  const time = Date.UTC(Number(match[1]), Number(match[2]) - 1, Number(match[3]));
  const date = new Date(time);
  if (date.getUTCMonth() !== Number(match[2]) - 1) return null;
  return Math.round((time - Date.UTC(1899, 11, 30)) / 86_400_000);
}

function htmlCell(value: Cell, format: string | null | undefined, header: boolean): string {
  const tag = header ? "th" : "td";
  const text = escapeHtml(formatCell(value, format));
  if (typeof value === "number" && Number.isFinite(value)) {
    // x:num: Excel memakai nilai aslinya, bukan teks tampilan berformat Indonesia, jadi tetap
    // angka di Excel berbahasa apa pun.
    const style =
      format === "persen" ? ` style="mso-number-format:'0\\.0%'"` : format === "desimal" ? ` style="mso-number-format:'0\\.00'"` : "";
    return `<${tag} x:num="${value}"${style}>${text}</${tag}>`;
  }
  if (typeof value === "string" && format === "tanggal") {
    const serial = excelDate(value);
    if (serial !== null) return `<${tag} x:num="${serial}" style="mso-number-format:'yyyy\\-mm\\-dd'">${text}</${tag}>`;
  }
  if (typeof value === "boolean") return `<${tag} x:bool="${value ? "TRUE" : "FALSE"}">${text}</${tag}>`;
  // x:str: teks tetap teks (kode "00123", "1-2", atau "=A1" tidak berubah jadi angka, tanggal,
  // atau rumus saat ditempel).
  return `<${tag}${value === null ? "" : " x:str"}>${text}</${tag}>`;
}

/** Isi clipboard untuk rentang sel: tabel HTML (Excel dan Word menempelnya per sel) dan teks
 * bertab untuk aplikasi lain. `header` diisi kalau baris judul ikut dipilih. */
export function clipboardTable(
  header: readonly string[] | null,
  rows: readonly (readonly Cell[])[],
  columns: readonly ViewColumn[],
): { text: string; html: string } {
  const plain = (text: string) => text.replace(/[\t\r\n]+/g, " ");
  const lines: string[] = [];
  const body: string[] = [];
  if (header) {
    lines.push(header.map(plain).join("\t"));
    body.push(`<tr>${header.map((h) => `<th x:str>${escapeHtml(h)}</th>`).join("")}</tr>`);
  }
  for (const row of rows) {
    lines.push(columns.map((c, j) => plain(formatCell(row[j] ?? null, c.format))).join("\t"));
    body.push(`<tr>${columns.map((c, j) => htmlCell(row[j] ?? null, c.format, false)).join("")}</tr>`);
  }
  const html =
    `<html xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:schemas-microsoft-com:office:excel">` +
    `<head><meta charset="utf-8"></head><body><table>${body.join("")}</table></body></html>`;
  return { text: lines.join("\r\n"), html };
}

/** Fokus dari Baca halaman, misalnya `sheet aktif "Line 2"; sel dipilih D260`, jadi nama sheet. */
export function focusSheet(focus: unknown): string | null {
  if (typeof focus !== "string") return null;
  const match = /sheet aktif ("(?:[^"\\]|\\.)*")/.exec(focus);
  if (!match) return null;
  try {
    const name: unknown = JSON.parse(match[1]);
    return typeof name === "string" ? name : null;
  } catch {
    return null;
  }
}
