import {
  CaretDownIcon,
  CaretLeftIcon,
  CaretRightIcon,
  CopyIcon,
  FunnelSimpleIcon,
  QuotesIcon,
  SortAscendingIcon,
  SortDescendingIcon,
} from "@phosphor-icons/react";
import { memo, useCallback, useContext, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { api } from "./api";
import { CiteContext } from "./citeContext";
import { OpeningNote } from "./OpeningNote";
import { columnName, edgeScrollStep, markdownTable, rangeA1, rangeBounds, type CellPos } from "./quote";
import {
  arrowExtend,
  clickExtend,
  clipboardTable,
  distinctValues,
  dragTo,
  FILTER_CHOICE_HEIGHT,
  filterChoiceRange,
  focusSheet,
  formatCell,
  headerSelect,
  headerTap,
  rangeCells,
  selectedHeads,
  selectionRange,
  visibleRows,
  type Bounds,
  type Cell,
  type Distinct,
  type DragMode,
  type Filters,
  type Head,
  type SheetSelection,
  type Sort,
  type ViewColumn,
} from "./sheetView";

/** `terpotong`: sheet dari workbook besar yang dibaca sampai 10.000 baris pertama saja. */
export type Sheet = { name: string; columns: ViewColumn[]; rows: Cell[][]; terpotong?: boolean };
export type XlsxSpec = { filename: string; sheets: Sheet[] };

/** Baris yang digambar; sisanya tetap ikut filter, urutan, dan salin. */
const MAX_ROWS = 500;
/** Nilai yang ditampilkan di daftar filter; sisanya dicari lewat kotak cari. */
const MAX_VALUES = 500;
/** Tab sheet sebanyak ini ke atas mendapat daftar lompat ke sheet. */
const JUMP_TABS = 8;

type View = { filters: Filters; sort: Sort };
const EMPTY_VIEW: View = { filters: new Map(), sort: null };

const number = new Intl.NumberFormat("id-ID");

/** Potong ke `max` karakter (code point, bukan satuan UTF-16), dengan elipsis. */
function clipChars(text: string, max: number): string {
  const chars = [...text];
  return chars.length > max ? `${chars.slice(0, max).join("")}…` : text;
}

function cellClass(...names: (string | false)[]): string | undefined {
  return names.filter(Boolean).join(" ") || undefined;
}

/** Satu baris data. Hanya baris yang pilihannya berubah yang digambar ulang. */
const SheetRow = memo(function SheetRow({
  row,
  viewRow,
  rowNum,
  columns,
  selLeft,
  selRight,
  focusCol,
  wholeRow,
}: {
  row: readonly Cell[];
  /** Baris di tampilan (2 = baris data pertama yang tampil), untuk pilihan sel. */
  viewRow: number;
  /** Nomor baris asli di file, tetap seperti Excel walau difilter atau diurutkan. */
  rowNum: number;
  columns: readonly ViewColumn[];
  /** Kolom pertama dan terakhir yang dipilih di baris ini, atau -1. */
  selLeft: number;
  selRight: number;
  focusCol: number;
  /** Seluruh baris terpilih: nomor barisnya ditandai. */
  wholeRow: boolean;
}) {
  return (
    <tr>
      <td className={cellClass("rownum", wholeRow && "sel-head")} data-row={viewRow}>
        {rowNum}
      </td>
      {columns.map((c, j) => {
        const v = row[j] ?? null;
        // Di kolom teks, "=..." tetap teks biasa.
        const formula = typeof v === "string" && v.startsWith("=") && c.format !== "teks";
        const numeric = typeof v === "number";
        return (
          <td
            key={j}
            data-cell={`${viewRow}:${j}`}
            className={cellClass(
              formula ? "formula" : numeric && "num",
              j >= selLeft && j <= selRight && "sel",
              j === focusCol && "sel-focus",
            )}
          >
            {formatCell(v, c.format)}
          </td>
        );
      })}
    </tr>
  );
});

type MenuAt = { col: number; x: number; below: number; above: number; trigger: HTMLElement };

/** Sel atau judul di bawah kursor. Nomor baris dihitung kolom pertama (seret sel ke kiri berhenti
 * di kolom A), judul kolom dihitung baris 1. Tombol filter bukan bagian pilihan. */
function hitAt(target: EventTarget | null): (CellPos & { head?: Head }) | null {
  if (!(target instanceof Element) || target.closest(".filter-btn")) return null;
  const el = target.closest("[data-cell], [data-row]");
  const rowHead = el?.getAttribute("data-row");
  if (rowHead) {
    const row = Number(rowHead);
    return Number.isInteger(row) ? { row, col: 0, head: row === 1 ? "all" : "row" } : null;
  }
  const [row, col] = (el?.getAttribute("data-cell") ?? "").split(":").map(Number);
  if (!Number.isInteger(row) || !Number.isInteger(col)) return null;
  return row === 1 ? { row, col, head: "col" } : { row, col };
}

const samePos = (a: CellPos, b: CellPos) => a.row === b.row && a.col === b.col;

const ARROWS: Record<string, [number, number]> = {
  ArrowUp: [-1, 0],
  ArrowDown: [1, 0],
  ArrowLeft: [0, -1],
  ArrowRight: [0, 1],
};

function FilterChoices({
  shown,
  total,
  checked,
  searching,
  draft,
  onToggle,
  onToggleAll,
}: {
  shown: readonly Distinct[];
  total: number;
  checked: number;
  searching: boolean;
  draft: ReadonlySet<Cell>;
  onToggle: (value: Cell) => void;
  onToggleAll: () => void;
}) {
  const viewport = useRef<HTMLDivElement>(null);
  const requestedFocus = useRef<number | null>(null);
  const [focused, setFocused] = useState<number | null>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [height, setHeight] = useState(420);
  const { start, end } = filterChoiceRange(shown.length, scrollTop, height);
  const indexes = Array.from({ length: end - start }, (_, i) => start + i);
  // Biarkan checkbox yang berfokus tetap terpasang saat pengguna menggulir dengan mouse.
  if (focused !== null && focused >= 0 && focused < shown.length) {
    if (focused < start) indexes.unshift(focused);
    if (focused >= end) indexes.push(focused);
  }

  useLayoutEffect(() => {
    const el = viewport.current;
    if (!el) return;
    const observer = new ResizeObserver(() => setHeight(el.clientHeight));
    observer.observe(el);
    return () => observer.disconnect();
  }, []);
  useLayoutEffect(() => {
    if (requestedFocus.current === null) return;
    const input = viewport.current?.querySelector<HTMLInputElement>(`[data-choice-index="${requestedFocus.current}"]`);
    if (input) {
      requestedFocus.current = null;
      input.focus({ preventScroll: true });
    }
  });

  return (
    <div
      ref={viewport}
      className="filter-values"
      role="group"
      aria-label="Nilai"
      onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
      onKeyDown={(e) => {
        if (e.key !== "Tab" || e.ctrlKey || e.altKey || e.metaKey || !(e.target instanceof HTMLInputElement)) return;
        const next = Number(e.target.dataset.choiceIndex) + (e.shiftKey ? -1 : 1);
        const el = e.currentTarget;
        if (next < 0 || next >= shown.length || el.querySelector(`[data-choice-index="${next}"]`)) return;
        e.preventDefault();
        requestedFocus.current = next;
        // Tab tetap mengikuti urutan nilai ketika checkbox berikutnya belum digambar.
        const top = (next + 1) * FILTER_CHOICE_HEIGHT;
        el.scrollTop = e.shiftKey ? top : top + FILTER_CHOICE_HEIGHT - el.clientHeight;
        setScrollTop(el.scrollTop);
        setFocused(next);
      }}
    >
      <label className="filter-value" style={{ height: FILTER_CHOICE_HEIGHT }}>
        <input
          type="checkbox"
          data-choice-index={-1}
          checked={total > 0 && checked === total}
          ref={(el) => {
            if (el) el.indeterminate = checked > 0 && checked < total;
          }}
          onChange={onToggleAll}
        />
        <span>{searching ? "(Pilih semua hasil cari)" : "(Pilih semua)"}</span>
      </label>
      <div className="filter-choice-window" style={{ height: shown.length * FILTER_CHOICE_HEIGHT }}>
        {indexes.map((i) => {
          const v = shown[i];
          return (
            <label
              key={`${typeof v.value}:${v.value}`}
              className="filter-value"
              style={{ top: i * FILTER_CHOICE_HEIGHT, height: FILTER_CHOICE_HEIGHT }}
            >
              <input
                type="checkbox"
                data-choice-index={i}
                checked={draft.has(v.value)}
                onFocus={() => setFocused(i)}
                onBlur={() => setFocused((current) => current === i ? null : current)}
                onChange={() => onToggle(v.value)}
              />
              <span className={v.value === null ? "filter-empty" : undefined} title={v.label}>{clipChars(v.label, 80)}</span>
              <span className="filter-count">{number.format(v.count)}</span>
            </label>
          );
        })}
      </div>
      {total > shown.length && (
        <p className="filter-more">{number.format(total - shown.length)} nilai lain. Persempit dengan kotak cari.</p>
      )}
      {total === 0 && <p className="filter-more">Tidak ada nilai yang cocok.</p>}
    </div>
  );
}

/** Menu filter satu kolom, seperti tombol filter di judul kolom Excel. */
function FilterMenu({
  sheet,
  col,
  view,
  at,
  onApply,
  onSort,
  onClose,
}: {
  sheet: Sheet;
  col: number;
  view: View;
  at: MenuAt;
  onApply: (allowed: ReadonlySet<Cell> | null) => void;
  onSort: (dir: "asc" | "desc") => void;
  /** `restore`: fokus kembali ke tombol filter (Escape), bukan saat klik di luar menu. */
  onClose: (restore: boolean) => void;
}) {
  const box = useRef<HTMLDivElement>(null);
  // Daftar yang tampil: nilai di baris yang lolos filter kolom lain. Isi kolom seluruhnya dipakai
  // untuk menentukan apakah semua nilai tercentang (filter dihapus) atau filter tetap berlaku.
  const domain = useMemo(() => distinctValues(sheet.rows, sheet.columns, col, new Map()), [sheet, col]);
  const values = useMemo(
    () => view.filters.size === 0 || (view.filters.size === 1 && view.filters.has(col))
      ? domain
      : distinctValues(sheet.rows, sheet.columns, col, view.filters),
    [sheet, col, domain, view.filters],
  );
  const [draft, setDraft] = useState(() => new Set(view.filters.get(col) ?? domain.map((v) => v.value)));
  const [search, setSearch] = useState("");
  const name = sheet.columns[col]?.header?.trim() || columnName(col);
  const needle = search.trim().toLocaleLowerCase("id-ID");
  const matching = needle ? values.filter((v) => v.label.toLocaleLowerCase("id-ID").includes(needle)) : values;
  const shown = matching.slice(0, MAX_VALUES);
  const checked = matching.filter((v) => draft.has(v.value)).length;

  const close = useRef(onClose);
  useEffect(() => {
    close.current = onClose;
  });
  // Di bawah tombol kalau muat, kalau tidak di atasnya; selalu di dalam layar, juga saat jendela
  // atau panel berubah ukuran.
  useLayoutEffect(() => {
    const place = () => {
      const el = box.current;
      if (!el) return;
      const height = el.offsetHeight;
      const top = at.below + height <= window.innerHeight - 8 ? at.below : Math.max(8, at.above - height);
      el.style.top = `${top}px`;
      el.style.left = `${Math.max(8, Math.min(at.x, window.innerWidth - el.offsetWidth - 8))}px`;
    };
    place();
    window.addEventListener("resize", place);
    return () => window.removeEventListener("resize", place);
  }, [at]);
  useEffect(() => {
    box.current?.querySelector<HTMLElement>("button, input")?.focus();
    // Klik di luar menu menutupnya. Tombol filter mengurus dirinya sendiri (klik lagi menutup).
    const outside = (e: PointerEvent) => {
      const target = e.target instanceof Element ? e.target : null;
      if (!box.current?.contains(target) && !target?.closest(".filter-btn")) close.current(false);
    };
    window.addEventListener("pointerdown", outside, true);
    return () => window.removeEventListener("pointerdown", outside, true);
  }, []);

  function toggle(value: Cell) {
    setDraft((d) => {
      const next = new Set(d);
      if (next.has(value)) next.delete(value);
      else next.add(value);
      return next;
    });
  }

  function toggleAll() {
    setDraft((d) => {
      const next = new Set(d);
      const all = checked === matching.length;
      for (const v of matching) {
        if (all) next.delete(v.value);
        else next.add(v.value);
      }
      return next;
    });
  }

  function apply() {
    const everything = domain.every((v) => draft.has(v.value));
    onApply(everything ? null : draft);
  }

  return (
    <div
      ref={box}
      className="filter-menu"
      role="dialog"
      aria-label={`Filter kolom ${name}`}
      style={{ left: at.x, top: at.below }}
      onKeyDown={(e) => {
        if (e.key === "Escape") {
          e.preventDefault();
          e.stopPropagation();
          onClose(true);
        }
      }}
    >
      <button type="button" className="filter-item" onClick={() => onSort("asc")}>
        <SortAscendingIcon size={16} /> Urutkan A → Z
      </button>
      <button type="button" className="filter-item" onClick={() => onSort("desc")}>
        <SortDescendingIcon size={16} /> Urutkan Z → A
      </button>
      <hr />
      <input
        type="search"
        className="filter-search"
        placeholder="Cari nilai…"
        aria-label={`Cari nilai di kolom ${name}`}
        value={search}
        onChange={(e) => setSearch(e.target.value)}
      />
      <FilterChoices
        key={needle}
        shown={shown}
        total={matching.length}
        checked={checked}
        searching={needle !== ""}
        draft={draft}
        onToggle={toggle}
        onToggleAll={toggleAll}
      />
      <div className="filter-actions">
        {view.filters.has(col) && (
          <button type="button" className="text-btn" onClick={() => onApply(null)}>
            Hapus filter
          </button>
        )}
        <button type="button" className="text-btn filter-apply" disabled={draft.size === 0} onClick={apply}>
          Terapkan
        </button>
      </div>
    </div>
  );
}

/** Tabel Excel dengan tab sheet di bawah, filter dan urutan per kolom, dan salin ke Excel/Word.
 * Sel atau rentang bisa dipilih (klik, Shift+klik, seret, atau panah), lalu dikutip atau disalin. */
export function SheetPreview({
  spec,
  fileName,
  initialSheet = 0,
  onSheet,
  status,
  onRetry,
}: {
  spec: XlsxSpec;
  fileName: string;
  /** Sheet yang dibuka pertama (misalnya sheet yang sedang dilihat saat Baca halaman). */
  initialSheet?: number;
  /** Dipanggil saat pindah sheet, untuk workbook yang dimuat per sheet. */
  onSheet?: (index: number) => void;
  /** Pengganti tabel kalau sheet itu belum siap (sedang dimuat atau gagal), atau null. */
  status?: (index: number) => { message: string; failed: boolean } | null;
  /** Memuat ulang sheet yang gagal. */
  onRetry?: (index: number) => void;
}) {
  const cite = useContext(CiteContext);
  const [active, setActive] = useState(initialSheet);
  const [views, setViews] = useState<Record<number, View>>({});
  const [menu, setMenu] = useState<MenuAt | null>(null);
  const [sel, setSel] = useState<SheetSelection | null>(null);
  const [citeError, setCiteError] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);
  const tabsRef = useRef<HTMLDivElement>(null);
  const dragging = useRef<DragMode | null>(null);
  const onCorner = useRef(false);
  const pointerType = useRef("mouse");
  const statusId = useId();
  const gridId = useId();

  const sheets = spec.sheets ?? [];
  const index = Math.min(active, Math.max(sheets.length - 1, 0));
  const sheet = sheets[index];
  const view = views[index] ?? EMPTY_VIEW;
  // Urutan baris yang tampil: indeks ke sheet.rows, setelah filter dan urutan.
  const order = useMemo(
    () => (sheet ? visibleRows(sheet.rows, view.filters, view.sort) : []),
    [sheet, view],
  );

  useEffect(() => {
    let point: { x: number; y: number } | null = null;
    let frame = 0;
    // Seret sampai tepi: tabel ikut bergulir dan pilihan melebar ke sel di bawah kursor,
    // seperti Excel. Berhenti saat tombol dilepas atau tabel sudah mentok.
    const step = () => {
      frame = 0;
      const wrap = wrapRef.current;
      const mode = dragging.current;
      // Pojok yang baru ditekan tidak menggulir sampai kursor keluar dari baris 1.
      if (!mode || !wrap || !point || onCorner.current) return;
      const r = wrap.getBoundingClientRect();
      const left = r.left + wrap.clientLeft;
      const top = r.top + wrap.clientTop;
      const right = left + wrap.clientWidth;
      const bottom = top + wrap.clientHeight;
      // Nomor baris dan judul kolom menempel, jadi tepi sel yang terlihat ada di balik keduanya.
      const start = left + (wrap.querySelector<HTMLElement>("thead .rownum")?.offsetWidth ?? 0);
      const head = top + (wrap.querySelector<HTMLElement>("thead")?.offsetHeight ?? 0);
      // Seret nomor baris hanya bergulir tegak, judul kolom hanya mendatar.
      const dx = mode === "rows" ? 0 : edgeScrollStep(point.x, start, right);
      const dy = mode === "cols" ? 0 : edgeScrollStep(point.y, head, bottom);
      const x0 = wrap.scrollLeft;
      const y0 = wrap.scrollTop;
      if (dx || dy) wrap.scrollBy({ left: dx, top: dy, behavior: "instant" });
      const scrolled = wrap.scrollLeft !== x0 || wrap.scrollTop !== y0;
      // Sudah paling atas dan kursor di baris judul: ujung pilihan sampai baris 1.
      const atHead = !scrolled && mode !== "cols" && point.y < head && wrap.scrollTop === 0;
      if (!scrolled && !atHead) return;
      const x = Math.min(Math.max(point.x, start + 1), right - 2);
      const y = atHead ? (top + head) / 2 : Math.min(Math.max(point.y, head + 1), bottom - 2);
      const pos = hitAt(document.elementFromPoint(x, y));
      if (pos) setSel((s) => s && dragTo(s, mode, pos));
      if (scrolled) frame = requestAnimationFrame(step);
    };
    const move = (e: PointerEvent) => {
      if (!dragging.current) return;
      point = { x: e.clientX, y: e.clientY };
      if (!frame) frame = requestAnimationFrame(step);
    };
    const up = () => {
      dragging.current = null;
      point = null;
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", up);
    return () => {
      cancelAnimationFrame(frame);
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", up);
    };
  }, []);

  useEffect(() => {
    tabsRef.current?.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [index]);

  useEffect(() => {
    if (!copied) return;
    const timer = setTimeout(() => setCopied(false), 1500);
    return () => clearTimeout(timer);
  }, [copied]);

  if (!sheet) return null;
  const sheetLabel = sheets.length > 1 ? sheet.name : null;
  const shown = order.slice(0, MAX_ROWS);
  // Baris tampilan 1 adalah judul kolom; baris tampilan r ≥ 2 adalah sheet.rows[order[r - 2]].
  const lastRow = shown.length + 1;
  const lastCol = sheet.columns.length - 1;
  const rowAt = (viewRow: number): readonly Cell[] => sheet.rows[order[viewRow - 2]] ?? [];
  const fileRow = (viewRow: number) => (viewRow <= 1 ? 1 : (order[viewRow - 2] ?? 0) + 2);
  const changed = view.filters.size > 0 || view.sort !== null;
  // `box`: rentang yang disorot di baris yang digambar. `range`: rentang yang dikutip dan disalin
  // (setelah Ctrl+A, pojok, atau judul kolom: sampai baris terakhir yang tampil walau tidak digambar).
  const box = sel && rangeBounds(sel.anchor, sel.focus);
  const range = sel && selectionRange(sel, order.length + 1);
  const heads = range ? selectedHeads(range, order.length + 1, lastCol) : null;
  const wholeRow = (r: number) => !!heads?.rows && r >= heads.rows.top && r <= heads.rows.bottom;
  const wholeCol = (j: number) => !!heads?.cols && j >= heads.cols.left && j <= heads.cols.right;
  const a1 = range
    ? rangeA1(sheetLabel, { row: fileRow(range.top), col: range.left }, { row: fileRow(range.bottom), col: range.right }) +
      (changed && range.bottom > range.top ? " (tampilan difilter/diurutkan)" : "")
    : "";
  const filteredNames = [...view.filters.keys()].map((j) => clipChars(sheet.columns[j]?.header?.trim() || columnName(j), 30));
  // Sel aktif (judul kolom dan isinya) di status, supaya pembaca layar tahu apa yang akan
  // dikutip; pilihan di tabel hanya ditandai warna.
  const focusCell = (() => {
    if (!sel) return "";
    const { row, col } = sel.focus;
    const header = sheet.columns[col]?.header?.trim() ?? "";
    const name = clipChars(header, 40) || columnName(col);
    if (row === 1) return `sel aktif: judul kolom ${name}${header ? "" : " (kosong)"}`;
    const value = formatCell(rowAt(row)[col] ?? null, sheet.columns[col]?.format).trim();
    return `sel aktif ${name}: ${clipChars(value, 80) || "kosong"}`;
  })();

  function setView(next: View) {
    setViews((v) => ({ ...v, [index]: next }));
    setSel(null);
    wrapRef.current?.scrollTo({ top: 0 });
  }

  function switchSheet(i: number) {
    setActive(i);
    onSheet?.(i);
    setMenu(null);
    setSel(null);
    setCiteError(null);
    wrapRef.current?.scrollTo(0, 0);
  }

  /** `extend`: Shift+klik memperluas dari sel aktif, Shift+panah menggeser ujung pilihan. */
  function select(pos: CellPos, extend: "click" | "arrow" | null) {
    setCiteError(null);
    setSel((s) =>
      !s || !extend ? { anchor: pos, focus: pos } : extend === "click" ? clickExtend(s, pos) : arrowExtend(s, pos),
    );
  }

  /** Isi rentang sebagai tabel kecil, dengan judul kolom supaya angkanya punya arti. */
  function rangeText(b: Bounds): string {
    const { cols, rows } = rangeCells(sheet.rows, order, sheet.columns, b);
    const header = cols.map((j) => sheet.columns[j]?.header?.trim() || columnName(j));
    return markdownTable(
      header,
      rows.map((row) => row.map((v, i) => formatCell(v, sheet.columns[cols[i]]?.format))),
    );
  }

  function citeRange() {
    if (!range) return;
    const err = cite({ text: rangeText(range), source: `${fileName} · ${a1}` });
    setCiteError(err);
    if (!err) setSel(null);
  }

  /** Isi clipboard: tabel HTML untuk Excel/Word dan teks bertab, hanya baris yang tampil. */
  function fillClipboard(data: DataTransfer | null): boolean {
    if (!range || !data) return false;
    const { cols, rows, header } = rangeCells(sheet.rows, order, sheet.columns, range);
    const columns = cols.map((j) => sheet.columns[j] ?? { header: "" });
    const content = clipboardTable(header, rows, columns);
    data.setData("text/plain", content.text);
    data.setData("text/html", content.html);
    setCopied(true);
    return true;
  }

  /** Salin lewat perintah copy browser (bekerja juga di panel extension tanpa izin clipboard).
   * Event copy bisa mendarat di body kalau tidak ada teks terpilih, jadi didengar di dokumen. */
  function copyRange() {
    // Fokus ke tabel dulu, supaya Ctrl+C sesudahnya (misalnya mencoba lagi) tetap kena tabel.
    wrapRef.current?.focus({ preventScroll: true });
    let written = false;
    const handler = (e: ClipboardEvent) => {
      written = fillClipboard(e.clipboardData);
      if (written) {
        e.preventDefault();
        // Handler copy tabel tidak perlu mengisi ulang isi yang sama.
        e.stopPropagation();
      }
    };
    document.addEventListener("copy", handler, true);
    try {
      document.execCommand("copy");
    } finally {
      document.removeEventListener("copy", handler, true);
    }
    setCiteError(written ? null : "Browser menolak menyalin. Coba Ctrl+C sekali lagi.");
  }

  function onPointerDown(e: React.PointerEvent) {
    pointerType.current = e.pointerType;
    const hit = hitAt(e.target);
    if (!hit || e.pointerType !== "mouse" || e.button !== 0) return;
    wrapRef.current?.focus({ preventScroll: true });
    const { head } = hit;
    onCorner.current = head === "all";
    if (!head) {
      dragging.current = "cells";
      select(hit, e.shiftKey ? "click" : null);
      return;
    }
    // Nomor baris dan judul kolom memilih seluruh baris atau kolom, seperti Excel.
    const extend = e.shiftKey;
    dragging.current = head === "col" ? "cols" : "rows";
    setCiteError(null);
    setSel((s) => headerSelect(head, hit, s, extend, lastRow, lastCol));
  }

  function onPointerOver(e: React.PointerEvent) {
    const mode = dragging.current;
    const pos = mode ? hitAt(e.target) : null;
    if (!mode || !pos) return;
    if (pos.row !== 1) onCorner.current = false;
    // Baris judul selalu terlihat. Selama tabel masih bisa bergulir ke atas, ujung pilihan mengikuti
    // baris teratas yang terlihat (gulir di tepi), bukan melompat ke baris 1.
    if (pos.row === 1 && mode !== "cols" && (wrapRef.current?.scrollTop ?? 0) > 0) return;
    setSel((s) => s && dragTo(s, mode, pos));
  }

  // Layar sentuh: ketuk sel (atau judul) awal, lalu yang akhir. Ketukan berikutnya mulai pilihan baru.
  function onClick(e: React.MouseEvent) {
    const pos = hitAt(e.target);
    if (!pos || pointerType.current === "mouse") return;
    setCiteError(null);
    const { head } = pos;
    if (head) {
      setSel((s) => headerTap(head, pos, s, lastRow, lastCol));
      return;
    }
    setSel((s) =>
      s && samePos(s.anchor, s.focus) && !samePos(s.anchor, pos) ? { anchor: s.anchor, focus: pos } : { anchor: pos, focus: pos },
    );
  }

  function openMenu(col: number, button: HTMLElement) {
    const r = button.getBoundingClientRect();
    setMenu((m) => (m?.col === col ? null : { col, x: r.left, below: r.bottom + 4, above: r.top - 4, trigger: button }));
  }

  function closeMenu(restore: boolean) {
    const trigger = menu?.trigger;
    setMenu(null);
    if (restore) trigger?.focus();
  }

  function onKeyDown(e: React.KeyboardEvent) {
    // Tombol filter memakai Enter/Spasi-nya sendiri, bukan pintasan tabel.
    if (e.target instanceof Element && e.target.closest(".filter-btn")) return;
    const arrow = ARROWS[e.key];
    if (e.altKey && e.key === "ArrowDown" && sel) {
      // Alt+↓ membuka filter kolom sel aktif, seperti Excel.
      e.preventDefault();
      const button = wrapRef.current?.querySelector<HTMLElement>(`[data-filter="${sel.focus.col}"]`);
      if (button) openMenu(sel.focus.col, button);
    } else if (arrow && !e.altKey && !e.ctrlKey && !e.metaKey) {
      e.preventDefault();
      const from = sel?.focus;
      const next = from
        ? {
            row: Math.min(Math.max(from.row + arrow[0], 1), lastRow),
            col: Math.min(Math.max(from.col + arrow[1], 0), lastCol),
          }
        : { row: Math.min(2, lastRow), col: 0 };
      select(next, e.shiftKey && from ? "arrow" : null);
      requestAnimationFrame(() =>
        wrapRef.current
          ?.querySelector(`[data-cell="${next.row}:${next.col}"]`)
          ?.scrollIntoView({ block: "nearest", inline: "nearest" }),
      );
    } else if (e.key === "Escape" && sel) {
      e.preventDefault();
      setSel(null);
      setCiteError(null);
    } else if (e.key === "Enter" && range) {
      e.preventDefault();
      citeRange();
    } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "a") {
      // Ctrl+A memilih seluruh tabel yang tampil (termasuk baris di luar 500 yang digambar).
      e.preventDefault();
      setCiteError(null);
      setSel({ anchor: { row: 1, col: 0 }, focus: { row: lastRow, col: lastCol }, all: true });
    } else if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "c" && range) {
      // Teks di tabel ini tidak bisa diblok, jadi Ctrl+C menyalin rentang yang dipilih.
      e.preventDefault();
      copyRange();
    }
  }

  const headerSel = (j: number) => !!box && box.top === 1 && j >= box.left && j <= box.right;
  const cells = range ? (range.bottom - range.top + 1) * (range.right - range.left + 1) : 0;
  const pending = status?.(index) ?? null;
  return (
    <>
      {pending !== null ? (
        <div id={gridId} className="preview-table-wrap sheet-pending" role="status">
          <span>{pending.message}</span>
          {pending.failed && onRetry && (
            <button type="button" className="text-btn" onClick={() => onRetry(index)}>
              Coba lagi
            </button>
          )}
        </div>
      ) : (
      <div
        ref={wrapRef}
        id={gridId}
        className="preview-table-wrap sheet-grid"
        tabIndex={0}
        role="group"
        aria-label={`${sheetLabel ? `Sheet ${sheetLabel}` : "Tabel"}. Panah memilih sel, Shift+panah memilih rentang, Ctrl+C menyalin, Enter mengutip, Alt+panah bawah membuka filter.`}
        aria-describedby={statusId}
        onKeyDown={onKeyDown}
        onCopy={(e) => {
          if (fillClipboard(e.clipboardData)) e.preventDefault();
        }}
      >
        <table
          className="preview-table"
          onPointerDown={onPointerDown}
          onPointerOver={onPointerOver}
          onClick={onClick}
          onMouseDown={(e) => {
            // Blok teks biasa dimatikan supaya seret memilih sel, baris, atau kolom.
            if (hitAt(e.target)) e.preventDefault();
          }}
        >
          <thead>
            <tr>
              <th className={cellClass("rownum", wholeRow(1) && "sel-head")} data-row={1}>
                1
              </th>
              {sheet.columns.map((c, j) => {
                const filtered = view.filters.has(j);
                const sorted = view.sort?.col === j ? view.sort.dir : null;
                const name = c.header?.trim() || columnName(j);
                return (
                  <th
                    key={j}
                    data-cell={`1:${j}`}
                    className={cellClass(
                      headerSel(j) && "sel",
                      wholeCol(j) && "sel-head",
                      sel?.focus.row === 1 && sel.focus.col === j && "sel-focus",
                    )}
                  >
                    <span className="th-label">{c.header}</span>
                    <button
                      type="button"
                      className={cellClass("filter-btn", (filtered || sorted !== null) && "on")}
                      data-filter={j}
                      aria-label={`Filter dan urutan kolom ${name}${filtered ? " (filter aktif)" : ""}${sorted ? ` (diurutkan ${sorted === "asc" ? "naik" : "turun"})` : ""}`}
                      aria-haspopup="dialog"
                      aria-expanded={menu?.col === j}
                      onClick={(e) => openMenu(j, e.currentTarget)}
                    >
                      {filtered ? (
                        <FunnelSimpleIcon size={12} weight="bold" />
                      ) : sorted === "asc" ? (
                        <SortAscendingIcon size={12} />
                      ) : sorted === "desc" ? (
                        <SortDescendingIcon size={12} />
                      ) : (
                        <CaretDownIcon size={12} />
                      )}
                    </button>
                  </th>
                );
              })}
            </tr>
          </thead>
          <tbody>
            {shown.map((rowIndex, i) => {
              const viewRow = i + 2;
              const inRange = !!box && viewRow >= box.top && viewRow <= box.bottom;
              return (
                <SheetRow
                  key={rowIndex}
                  row={sheet.rows[rowIndex]}
                  viewRow={viewRow}
                  rowNum={rowIndex + 2}
                  columns={sheet.columns}
                  selLeft={inRange ? box.left : -1}
                  selRight={inRange ? box.right : -1}
                  focusCol={sel?.focus.row === viewRow ? sel.focus.col : -1}
                  wholeRow={wholeRow(viewRow)}
                />
              );
            })}
          </tbody>
        </table>
        {shown.length === 0 && (
          <p className="sheet-empty">
            {view.filters.size ? "Tidak ada baris yang cocok dengan filter." : "Sheet ini belum berisi baris data."}
          </p>
        )}
      </div>
      )}
      {sheets.length > 1 && (
        <div className="sheet-tabs">
          <button type="button" className="icon-btn" aria-label="Geser daftar sheet ke kiri" onClick={() => tabsRef.current?.scrollBy({ left: -200, behavior: "smooth" })}>
            <CaretLeftIcon size={14} />
          </button>
          <button type="button" className="icon-btn" aria-label="Geser daftar sheet ke kanan" onClick={() => tabsRef.current?.scrollBy({ left: 200, behavior: "smooth" })}>
            <CaretRightIcon size={14} />
          </button>
          <div
            ref={tabsRef}
            className="sheet-tab-list"
            role="tablist"
            aria-label="Sheet"
            onKeyDown={(e) => {
              // Panah kiri/kanan, Home, dan End berpindah sheet; Tab langsung keluar dari daftar.
              const last = sheets.length - 1;
              const next =
                e.key === "ArrowLeft" ? Math.max(0, index - 1)
                : e.key === "ArrowRight" ? Math.min(last, index + 1)
                : e.key === "Home" ? 0
                : e.key === "End" ? last
                : null;
              if (next === null) return;
              e.preventDefault();
              switchSheet(next);
              requestAnimationFrame(() => tabsRef.current?.querySelector<HTMLElement>('[aria-selected="true"]')?.focus());
            }}
          >
            {sheets.map((s, i) => (
              <button
                key={i}
                type="button"
                role="tab"
                tabIndex={i === index ? 0 : -1}
                aria-controls={gridId}
                aria-selected={i === index}
                className={cellClass("sheet-tab", i === index && "on", (views[i]?.filters.size ?? 0) > 0 && "filtered")}
                title={s.name}
                onClick={() => switchSheet(i)}
              >
                {clipChars(s.name, 40)}
              </button>
            ))}
          </div>
          {sheets.length >= JUMP_TABS && (
            <select className="sheet-jump" aria-label="Lompat ke sheet" value={index} onChange={(e) => switchSheet(Number(e.target.value))}>
              {sheets.map((s, i) => (
                <option key={i} value={i}>
                  {s.name}
                </option>
              ))}
            </select>
          )}
        </div>
      )}
      {/* Satu baris tetap: petunjuk singkat saat belum ada pilihan, lalu status pilihan di tempat yang sama,
          jadi tab sheet dan tabel tidak bergeser saat sel diklik. Rinciannya di tooltip. */}
      <div className="range-bar">
        <span id={statusId} className="range-status" aria-live="polite">
          {box ? (
            <>
              <strong className="range-ref">{a1}</strong> · {number.format(cells)} sel · {focusCell}
              {copied && " · tersalin"}
            </>
          ) : changed ? (
            <>
              {filteredNames.length > 0 && <strong className="range-ref">Filter: {filteredNames.join(", ")}</strong>}
              {filteredNames.length > 0 && " · "}
              {number.format(order.length)} dari {number.format(sheet.rows.length)} baris
            </>
          ) : pending === null && (
            <span className="sheet-hint" title="Klik sel untuk mengutip atau menyalin. Shift+klik atau seret untuk rentang. Nomor baris dan judul kolom memilih seluruh baris atau kolom; nomor 1 di pojok atau Ctrl+A memilih semua. Rumus dihitung saat file dibuka di Excel.">
              {number.format(sheet.rows.length)} baris · <span className="hint-mouse">klik sel untuk mengutip</span>
              <span className="hint-touch">ketuk sel untuk mengutip, ketuk sel kedua untuk rentang</span>
            </span>
          )}
        </span>
        {!box && changed && (
          <button type="button" className="text-btn" onClick={() => setView(EMPTY_VIEW)}>
            Hapus filter
          </button>
        )}
        {box && (
          <>
            <button
              type="button"
              className="text-btn"
              onClick={() => {
                setSel(null);
                setCiteError(null);
              }}
            >
              Batal
            </button>
            <button type="button" className="text-btn" onClick={copyRange}>
              <CopyIcon size={16} /> Salin
            </button>
            <button type="button" className="text-btn range-cite" onClick={citeRange}>
              <QuotesIcon size={16} weight="fill" /> Kutip
            </button>
          </>
        )}
      </div>
      {citeError && (
        <p className="form-error range-error" role="alert">
          {citeError}
        </p>
      )}
      {(sheet.terpotong || order.length > MAX_ROWS) && (
        <p className="preview-note">
          {sheet.terpotong &&
            `Sheet ini terlalu besar untuk dibaca semua: yang dibaca ${number.format(sheet.rows.length)} baris pertama; unduh file untuk melihat semuanya. `}
          {order.length > MAX_ROWS &&
            `Menampilkan ${number.format(MAX_ROWS)} dari ${number.format(order.length)} baris${view.filters.size ? " hasil filter" : ""}; filter mempersempit, Ctrl+A lalu Ctrl+C menyalin semuanya.`}
        </p>
      )}
      {menu && (
        <FilterMenu
          key={`${index}:${menu.col}`}
          sheet={sheet}
          col={menu.col}
          view={view}
          at={menu}
          onClose={closeMenu}
          onSort={(dir) => {
            setView({ ...view, sort: { col: menu.col, dir } });
            closeMenu(true);
          }}
          onApply={(allowed) => {
            const filters = new Map(view.filters);
            if (allowed) filters.set(menu.col, allowed);
            else filters.delete(menu.col);
            setView({ ...view, filters });
            closeMenu(true);
          }}
        />
      )}
    </>
  );
}

type SheetList = { sheets: { name: string }[] };

/** Workbook yang terlalu besar untuk disimpan utuh: daftar sheet dimuat dulu, lalu isi tiap sheet
 * saat tabnya dibuka (dibaca server di proses pembaca, sampai 10.000 baris). Sheet yang sedang
 * dilihat saat Baca halaman dibuka pertama. Kalau daftar sheet gagal dimuat, `fallback` tampil.
 * `sheetUrl` adalah endpoint pratinjau sheet: lampiran (`/api/files/{id}/sheet`) atau dokumen
 * sumber (`/api/documents/{id}/sheet`). */
export function WorkbookPreview({
  sheetUrl,
  fileName,
  focus,
  fallback,
}: {
  sheetUrl: string;
  fileName: string;
  focus?: unknown;
  fallback: ReactNode;
}) {
  const [names, setNames] = useState<string[] | null>(null);
  const [first, setFirst] = useState(0);
  const [failed, setFailed] = useState(false);
  const [loaded, setLoaded] = useState<Record<number, Sheet>>({});
  const [errors, setErrors] = useState<Record<number, string>>({});
  const requested = useRef(new Set<number>());
  const list = useRef<string[]>([]);
  // Jawaban yang datang setelah pratinjau ditutup tidak mengubah apa pun, dan permintaan yang
  // belum selesai dibatalkan: server menghentikan pembaca Excel-nya, jadi antrean pembaca (dipakai
  // juga untuk unggahan dan hitung_xlsx) tidak tertahan oleh pratinjau yang sudah ditutup.
  const alive = useRef(true);
  const requests = useRef(new AbortController());
  useEffect(() => {
    alive.current = true;
    const controller = new AbortController();
    requests.current = controller;
    return () => {
      alive.current = false;
      controller.abort();
    };
  }, []);

  const load = useCallback(
    (index: number) => {
      const name = list.current[index];
      if (name === undefined || requested.current.has(index)) return;
      requested.current.add(index);
      api<Sheet>(`${sheetUrl}?name=${encodeURIComponent(name)}`, { signal: requests.current.signal }).then(
        (sheet) => alive.current && setLoaded((l) => ({ ...l, [index]: { ...sheet, name } })),
        (err: unknown) => {
          requested.current.delete(index);
          if (alive.current) {
            setErrors((e) => ({ ...e, [index]: err instanceof Error ? err.message : "Sheet ini gagal dimuat." }));
          }
        },
      );
    },
    [sheetUrl],
  );

  useEffect(() => {
    let stale = false;
    const controller = new AbortController();
    api<SheetList>(sheetUrl, { signal: controller.signal }).then(
      (result) => {
        if (stale) return;
        const sheetNames = result.sheets.map((s) => s.name);
        list.current = sheetNames;
        // Nama dari catatan fokus: persis dulu, lalu tanpa beda spasi (catatan fokus merapatkan
        // spasi ganda).
        const wanted = focusSheet(focus);
        const loose = (name: string) => name.replace(/\s+/g, " ").trim().toLocaleLowerCase("id-ID");
        const exact = wanted === null ? -1 : sheetNames.indexOf(wanted);
        const near = wanted === null ? [] : sheetNames.flatMap((name, i) => (loose(name) === loose(wanted) ? [i] : []));
        const start = exact >= 0 ? exact : near.length === 1 ? near[0] : 0;
        setNames(sheetNames);
        setFirst(start);
        load(start);
      },
      () => !stale && setFailed(true),
    );
    return () => {
      stale = true;
      controller.abort();
    };
  }, [sheetUrl, focus, load]);

  if (failed || names?.length === 0) return <>{fallback}</>;
  // Server membaca seluruh workbook dulu; tidak ada angka kemajuan, jadi bilahnya bergerak terus.
  if (!names) return <OpeningNote text="Membuka file Excel…" share={null} />;
  const sheets = names.map((name, i) => loaded[i] ?? { name, columns: [], rows: [] });
  return (
    <SheetPreview
      spec={{ filename: fileName, sheets }}
      fileName={fileName}
      initialSheet={first}
      onSheet={(i) => {
        setErrors((e) => {
          const next = { ...e };
          delete next[i];
          return next;
        });
        load(i);
      }}
      onRetry={(i) => {
        setErrors((e) => {
          const next = { ...e };
          delete next[i];
          return next;
        });
        load(i);
      }}
      status={(i) =>
        loaded[i] ? null : errors[i] ? { message: errors[i], failed: true } : { message: "Memuat sheet…", failed: false }
      }
    />
  );
}
