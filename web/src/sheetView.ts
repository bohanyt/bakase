// Tampilan sheet di pratinjau: format sel, filter dan urutan per kolom ala Excel, dan isi
// clipboard yang ditempel rapi ke Excel 2016/365 maupun Word. Tanpa React supaya bisa dites.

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
