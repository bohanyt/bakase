import { api } from "./api";

export type Role = "counting" | "legacy" | "product" | "on_hand" | "next_usages" | "last_prod";
export type Destination = { site: string; warehouse: string };
export type EndqtyOrder = "sheet" | "priority";
export type Steps = {
  exact_batch: boolean;
  endqty: boolean;
  endqty_order: EndqtyOrder;
  next_usage: boolean;
  remainder_last: boolean;
};
export type Settings = { period: string; warehouses: Record<string, Destination>; steps: Steps };

export type Preview = {
  tables: { role: Role; file: string; sheet: string; header_row: number }[];
  missing: Role[];
  unrecognized_files: string[];
  periods: { period: string; warehouses: string[] }[];
  default_period: string | null;
  warehouse_defaults: Record<string, Destination>;
};

export type Status = "match" | "qty_difference" | "app_only" | "legacy_only";
type GroupName = { site: string; pn: string; customer: string };
export type Group = GroupName & { legacy_qty: number; counted: number; difference: number; remainder: number; status: Status };
export type Issue = { message: string } & (
  { file: string; sheet: string; row: number } | { group: GroupName }
);

export type Summary = {
  total_legacy_qty: number;
  total_counted: number;
  difference: number;
  totals_equal: boolean;
  status_counts: { matched: number; qty_difference: number; app_only: number; legacy_only: number };
  appended_rows: number;
  remainder_groups: number;
  groups: Group[];
};

export type Download = { name: string; base64: string };
export type CountingResult =
  | { status: "row_errors"; errors: Issue[] }
  | { status: "complete"; summary: Summary; errors: Issue[]; upload: Download; recon: Download };

const SESSIONS = "/api/apps/counting-app/sessions";
const FILE_LIMIT = 6 * 1024 * 1024;

/** Langkah yang bawaannya bergantung pada site app. */
type BawaanSite = Pick<Steps, "exact_batch" | "endqty_order" | "next_usage">;
const BAWAAN_UMUM: BawaanSite = { exact_batch: true, endqty_order: "sheet", next_usage: true };
// Bawaan per site: PLANT1 menurut urutan sheet tanpa
// batch yang sama; PLANT2 mulai batch ber-Next Usage lalu ENDQTY terkecil, tanpa tambahan Next Usage.
const BAWAAN_SITE: Record<string, BawaanSite> = {
  PLANT1: { exact_batch: false, endqty_order: "sheet", next_usage: true },
  PLANT2: { exact_batch: true, endqty_order: "priority", next_usage: false },
};

/** Site app kalau semua warehouse periode terpilih dipetakan ke satu site yang sama. */
export function siteTunggal(preview: Preview, settings: Pick<Settings, "period" | "warehouses">): string | null {
  const codes = preview.periods.find((entry) => entry.period === settings.period)?.warehouses ?? [];
  const sites = new Set(codes.map((code) => settings.warehouses[code]?.site.trim().toUpperCase() ?? ""));
  return codes.length > 0 && sites.size === 1 ? [...sites][0] : null;
}

export function bawaanSite(preview: Preview, settings: Pick<Settings, "period" | "warehouses">): BawaanSite {
  const site = siteTunggal(preview, settings);
  return site !== null && Object.hasOwn(BAWAAN_SITE, site) ? BAWAAN_SITE[site] : BAWAAN_UMUM;
}

/**
 * Pengaturan sesudah periode atau site diubah. Langkah yang bergantung pada site mengikuti bawaan
 * site yang baru, kecuali nilainya sudah diubah pengguna (berbeda dari bawaan pengaturan lama).
 */
export function ikutiBawaanSite(preview: Preview, lama: Settings, baru: Settings): Settings {
  const bawaanLama = bawaanSite(preview, lama);
  const bawaanBaru = bawaanSite(preview, baru);
  const pilih = <K extends keyof BawaanSite>(langkah: K) =>
    lama.steps[langkah] === bawaanLama[langkah] ? bawaanBaru[langkah] : baru.steps[langkah];
  return {
    ...baru,
    steps: {
      ...baru.steps,
      exact_batch: pilih("exact_batch"),
      endqty_order: pilih("endqty_order"),
      next_usage: pilih("next_usage"),
    },
  };
}

export function pengaturanAwal(preview: Preview): Settings {
  const codes = new Set(preview.periods.flatMap(({ warehouses }) => warehouses));
  const warehouses = Object.fromEntries([...codes].map((code) => [
    code, Object.hasOwn(preview.warehouse_defaults, code)
      ? preview.warehouse_defaults[code]
      : { site: "", warehouse: "" },
  ]));
  const period = preview.default_period ?? "";
  return {
    period,
    warehouses,
    steps: { ...bawaanSite(preview, { period, warehouses }), endqty: true, remainder_last: true },
  };
}

/** Masalah satu file, tanpa menyebut namanya (dipakai di baris file itu sendiri). */
export function masalahFile(file: File): string | null {
  if (!/\.xlsx?$/i.test(file.name)) return "Harus berformat .xlsx atau .xls.";
  if (!file.size) return "File kosong.";
  if (file.size > FILE_LIMIT) return "Melebihi 6 MiB.";
  return null;
}

export function masalahUnggahan(files: File[]): string | null {
  if (files.length > 6) return "Pilih maksimal 6 file Excel.";
  const salah = files.find((file) => masalahFile(file));
  return salah ? `${salah.name}: ${masalahFile(salah)}` : null;
}

async function fileData(file: File) {
  const bytes = new Uint8Array(await file.arrayBuffer());
  const text: string[] = [];
  for (let offset = 0; offset < bytes.length; offset += 32768) {
    text.push(String.fromCharCode(...bytes.subarray(offset, offset + 32768)));
  }
  return { name: file.name, base64: btoa(text.join("")) };
}

export function tutupCounting(id: string) {
  return api<void>(`${SESSIONS}/${id}`, { method: "DELETE" });
}

/** `onKemajuan` menerima jumlah file yang sudah terkirim; sama dengan jumlah file saat tabel diperiksa. */
export async function unggahCounting(files: File[], onKemajuan?: (terkirim: number) => void) {
  const { id } = await api<{ id: string }>(SESSIONS, { method: "POST" });
  try {
    for (const [slot, file] of files.entries()) {
      onKemajuan?.(slot);
      await api<void>(`${SESSIONS}/${id}/files/${slot}`, { method: "PUT", body: await fileData(file) });
    }
    onKemajuan?.(files.length);
    const preview = await api<Preview>(`${SESSIONS}/${id}/inspect`, { method: "POST" });
    return { id, preview };
  } catch (error) {
    await tutupCounting(id).catch(() => {});
    throw error;
  }
}

export function prosesCounting(id: string, settings: Settings) {
  return api<CountingResult>(`${SESSIONS}/${id}/process`, { body: settings });
}

export function unduhCounting(file: Download) {
  const bytes = Uint8Array.from(atob(file.base64), (c) => c.charCodeAt(0));
  const url = URL.createObjectURL(new Blob([bytes], {
    type: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
  }));
  const a = document.createElement("a");
  a.href = url;
  a.download = file.name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
