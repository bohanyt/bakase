/** Satu baris tabel "Pemakaian menurut sumber". `null` tampil sebagai "–". */
export type SourceRow = {
  key: string;
  label: string;
  email: string | null;
  department: string;
  /** Pemakaian bersama (ingest, label scan, terminal, embedding): selalu di bawah. */
  shared: boolean;
  turns: number | null;
  input: number;
  output: number | null;
  cost: number;
};

/** Bagian mengikuti biaya, tapi punya judul kolomnya sendiri. */
export type SortKey = "label" | "department" | "turns" | "input" | "output" | "cost" | "share";
export type Sort = { key: SortKey; desc: boolean };

export const DEFAULT_SORT: Sort = { key: "cost", desc: true };

const collator = new Intl.Collator("id", { sensitivity: "base", numeric: true });

function value(row: SourceRow, key: SortKey): string | number {
  switch (key) {
    case "label":
    case "department":
      return row[key];
    case "share":
      return row.cost;
    default:
      return row[key] ?? 0;
  }
}

/** Baris user diurutkan; pemakaian bersama tetap di bawah dengan urutannya sendiri. */
export function sortRows(rows: readonly SourceRow[], { key, desc }: Sort): SourceRow[] {
  const own = rows.filter((row) => !row.shared).toSorted((a, b) => {
    const x = value(a, key);
    const y = value(b, key);
    const order = typeof x === "string" && typeof y === "string" ? collator.compare(x, y) : Number(x) - Number(y);
    return desc ? -order : order;
  });
  return [...own, ...rows.filter((row) => row.shared)];
}

/** Klik kolom yang sama membalik arah. Kolom baru mulai dari A–Z untuk teks, terbesar untuk angka. */
export function nextSort(current: Sort, key: SortKey): Sort {
  if (current.key === key) return { key, desc: !current.desc };
  return { key, desc: key !== "label" && key !== "department" };
}
