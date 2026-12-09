import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AppsPage } from "./AppsPage";
import { CountingAppPage, GalatCounting, PengaturanCounting, RingkasanCounting } from "./CountingAppPage";
import { ikutiBawaanSite, masalahUnggahan, pengaturanAwal, prosesCounting, tutupCounting, unggahCounting } from "./countingAppApi";
import type { Preview, Settings, Summary } from "./countingAppApi";

const preview: Preview = {
  tables: [
    { role: "counting", file: "Gabungan.xlsx", sheet: "Counting uji", header_row: 1 },
    { role: "on_hand", file: "Gabungan.xlsx", sheet: "Laporan uji", header_row: 2 },
  ],
  missing: [],
  unrecognized_files: [],
  periods: [
    { period: "202607", warehouses: ["W-UJI", "W-LAIN"] },
    { period: "202606", warehouses: ["W-LALU"] },
  ],
  default_period: "202607",
  warehouse_defaults: { "W-UJI": { site: "SITE-UJI", warehouse: "W-app" } },
};

const summary: Summary = {
  total_legacy_qty: 14.5,
  total_counted: 12.5,
  difference: 2,
  totals_equal: false,
  status_counts: { matched: 2, qty_difference: 1, legacy_only: 1, app_only: 1 },
  appended_rows: 1,
  remainder_groups: 1,
  groups: [{ site: "SITE-UJI", pn: "PN-UJI", customer: "Uji A", legacy_qty: 4, counted: 2, difference: 2, remainder: 0, status: "qty_difference" }],
};

afterEach(() => vi.unstubAllGlobals());

describe("Aplikasi Counting app", () => {
  it("membuka kartu pilot dan menyediakan satu pemilih untuk beberapa workbook", () => {
    const card = renderToStaticMarkup(<AppsPage apps={[
      { id: "counting-app", name: "Counting app", description: "Olah Excel.", ready: false },
    ]} />);
    expect(card).toMatch(/<button[^>]*app-card-open.*Counting app.*Disiapkan/);
    const page = renderToStaticMarkup(<CountingAppPage onKembali={vi.fn()} />);
    expect(page.match(/type="file"/g)).toHaveLength(1);
    expect(page).toContain('accept=".xlsx,.xls"');
    expect(page).toContain('multiple=""');
    expect(page).toContain("Periksa file");
  });

  it("menawarkan periode, pemetaan yang bisa disunting, dan empat langkah aktif", () => {
    const settings = pengaturanAwal(preview);
    expect(settings).toEqual({
      period: "202607",
      warehouses: {
        "W-UJI": { site: "SITE-UJI", warehouse: "W-app" },
        "W-LAIN": { site: "", warehouse: "" },
        "W-LALU": { site: "", warehouse: "" },
      },
      steps: { exact_batch: true, endqty: true, endqty_order: "sheet", next_usage: true, remainder_last: true },
    });
    const form = renderToStaticMarkup(<PengaturanCounting preview={preview} settings={settings} disabled={false} onChange={vi.fn()} />);
    expect(form).toContain('<option selected="">202607</option>');
    expect(form).toContain('value="SITE-UJI"');
    expect(form).toContain('value="W-app"');
    expect(form).toContain("Warehouse LEGACY W-LAIN");
    expect(form).not.toContain("Warehouse LEGACY W-LALU");
    expect(form.match(/checked=""/g)).toHaveLength(4);
    expect(form).toMatch(/<input[^>]*aria-describedby="([^"]+)"[^>]*\/>Sisa ke baris terakhir<\/label>.*<p id="\1" class="laporan-meta">Sisa qty LEGACY/);
  });

  it("mematikan batch yang sama bila semua warehouse periode dipetakan ke PLANT1", () => {
    const plant1: Preview = {
      ...preview,
      periods: [{ period: "202607", warehouses: ["A-UJI"] }, { period: "202606", warehouses: ["B-UJI"] }],
      warehouse_defaults: {
        "A-UJI": { site: "PLANT1", warehouse: "W-A" },
        "B-UJI": { site: "PLANT2", warehouse: "W-B" },
      },
    };
    const settings = pengaturanAwal(plant1);
    expect(settings.steps).toEqual({ exact_batch: false, endqty: true, endqty_order: "sheet", next_usage: true, remainder_last: true });
    const form = renderToStaticMarkup(<PengaturanCounting preview={plant1} settings={settings} disabled={false} onChange={vi.fn()} />);
    expect(form.match(/checked=""/g)).toHaveLength(3);
    expect(form).toMatch(/<input[^>]*aria-describedby="([^"]+)"[^>]*\/>Batch yang sama<\/label>.*<p id="\1" class="laporan-meta">Batch yang sama tidak dipakai untuk PLANT1/);

    const dicentang = { ...settings, steps: { ...settings.steps, exact_batch: true } };
    const ulang = renderToStaticMarkup(<PengaturanCounting preview={plant1} settings={dicentang} disabled={false} onChange={vi.fn()} />);
    expect(ulang).not.toContain("tidak dipakai untuk PLANT1");

    const campuran: Preview = { ...plant1, periods: [{ period: "202607", warehouses: ["A-UJI", "B-UJI"] }] };
    expect(pengaturanAwal(campuran).steps.exact_batch).toBe(true);
  });

  it("langkah bawaan site mengikuti periode dan site yang diubah, kecuali sudah dipilih pengguna", () => {
    const data: Preview = {
      ...preview,
      periods: [
        { period: "202607", warehouses: ["A-UJI"] },
        { period: "202606", warehouses: ["B-UJI"] },
        { period: "202605", warehouses: ["A-UJI", "X-UJI"] },
        { period: "202604", warehouses: [] },
      ],
      warehouse_defaults: {
        "A-UJI": { site: "PLANT1", warehouse: "W-A" },
        "B-UJI": { site: "PLANT2", warehouse: "W-B" },
      },
    };
    const awal = pengaturanAwal(data);
    const periode = (lama: Settings, period: string) => ikutiBawaanSite(data, lama, { ...lama, period });
    const site = (lama: Settings, code: string, value: string) => ikutiBawaanSite(data, lama, {
      ...lama, warehouses: { ...lama.warehouses, [code]: { ...lama.warehouses[code], site: value } },
    });
    const centang = (lama: Settings, exact_batch: boolean): Settings => ({ ...lama, steps: { ...lama.steps, exact_batch } });

    // Pindah periode: PLANT1 mati, PLANT2 nyala lagi, periode tanpa warehouse nyala.
    expect(awal.steps.exact_batch).toBe(false);
    const plant2 = periode(awal, "202606");
    expect(plant2.steps.exact_batch).toBe(true);
    expect(periode(plant2, "202607").steps.exact_batch).toBe(false);
    expect(periode(awal, "202604").steps.exact_batch).toBe(true);

    // Site dikoreksi: PLANT1 ke PLANT2 menyalakan, warehouse tanpa bawaan yang diisi PLANT1 mematikan.
    expect(site(awal, "A-UJI", "PLANT2").steps.exact_batch).toBe(true);
    const belumLengkap = periode(awal, "202605");
    expect(belumLengkap.steps.exact_batch).toBe(true);
    expect(site(belumLengkap, "X-UJI", "PLANT").steps.exact_batch).toBe(true);
    expect(site(belumLengkap, "X-UJI", " plant1 ").steps.exact_batch).toBe(false);

    // Pilihan pengguna tidak ditimpa saat periode atau site berubah.
    const dinyalakan = centang(awal, true);
    expect(site(dinyalakan, "A-UJI", "PLANT1 ").steps.exact_batch).toBe(true);
    const dimatikan = centang(plant2, false);
    expect(site(dimatikan, "B-UJI", "PLANT3").steps.exact_batch).toBe(false);
    expect(periode(dimatikan, "202605").steps.exact_batch).toBe(false);

    // Langkah yang tidak bergantung site (sisa ke baris terakhir) tidak ikut berubah.
    const tanpaSisa = { ...awal, steps: { ...awal.steps, remainder_last: false } };
    expect(periode(tanpaSisa, "202606").steps).toEqual({
      exact_batch: true, endqty: true, endqty_order: "priority", next_usage: false, remainder_last: false,
    });

    // PLANT2: urutan prioritas tanpa Next usage; kembali ke PLANT1 memulihkan urutan sheet.
    expect(plant2.steps).toMatchObject({ endqty_order: "priority", next_usage: false });
    expect(periode(plant2, "202607").steps).toMatchObject({ endqty_order: "sheet", next_usage: true });
    expect(periode(awal, "202605").steps).toMatchObject({ endqty_order: "sheet", next_usage: true });
    const urutSheet: Settings = { ...plant2, steps: { ...plant2.steps, endqty_order: "sheet" } };
    expect(site(urutSheet, "B-UJI", " plant2 ").steps.endqty_order).toBe("sheet");
    const plant1Prioritas: Settings = { ...awal, steps: { ...awal.steps, endqty_order: "priority", next_usage: false } };
    expect(periode(plant1Prioritas, "202605").steps).toMatchObject({ endqty_order: "priority", next_usage: false });
  });

  it("menjelaskan urutan on-hand PLANT2 dan menyediakan pilihan urutan", () => {
    const plant2: Preview = {
      ...preview,
      periods: [{ period: "202607", warehouses: ["B-UJI"] }],
      warehouse_defaults: { "B-UJI": { site: "PLANT2", warehouse: "W-B" } },
    };
    const settings = pengaturanAwal(plant2);
    const form = renderToStaticMarkup(<PengaturanCounting preview={plant2} settings={settings} disabled={false} onChange={vi.fn()} />);
    expect(form).toContain('<option value="priority" selected="">Next Usage dulu, lalu ENDQTY terkecil</option>');
    expect(form).toMatch(/aria-describedby="([^"]+)"[^>]*\/>On-hand \(ENDQTY\)<\/label>.*<p id="\1" class="laporan-meta">Untuk PLANT2, Next usage tidak ditambahkan/);
    expect(form.match(/checked=""/g)).toHaveLength(3);
    const denganNu = { ...settings, steps: { ...settings.steps, next_usage: true } };
    expect(renderToStaticMarkup(<PengaturanCounting preview={plant2} settings={denganNu} disabled={false} onChange={vi.fn()} />))
      .not.toContain("Untuk PLANT2");
  });

  it("menampilkan total, daftar per status, dua unduhan, dan catatan registrasi batch", () => {
    const errors = [{ group: { site: "SITE-UJI", pn: "PN-X", customer: "UJI" }, message: "Item number ambigu." }];
    const result = renderToStaticMarkup(<RingkasanCounting summary={summary} errors={errors} onUpload={vi.fn()} onRecon={vi.fn()} />);
    expect(result).toContain("Total beda");
    expect(result).toContain("14,5");
    expect(result).toContain("<dt>Grup dengan sisa</dt><dd>1</dd>");
    expect(result.match(/<details/g)).toHaveLength(4);
    for (const text of ["Qty difference", "LEGACY only", "app only", "Kesalahan"]) {
      expect(result).toMatch(new RegExp(`${text} \\(1\\)`));
    }
    expect(result).toContain("Unduh file upload app");
    expect(result).toContain("Unduh rekonsiliasi");
    expect(result).toContain("daftar batch di app");
    expect(result).toContain("Item number ambigu.");
    const equal = renderToStaticMarkup(<RingkasanCounting summary={{ ...summary, totals_equal: true }}
      errors={[]} onUpload={vi.fn()} onRecon={vi.fn()} />);
    expect(equal).toContain("Total sama");
  });

  it("menampilkan file, sheet, dan baris yang perlu diperbaiki", () => {
    const report = renderToStaticMarkup(<GalatCounting open errors={[
      { file: "Gabungan.xlsx", sheet: "LEGACY Uji", row: 4, message: "Qty LEGACY harus berupa angka." },
    ]} />);
    expect(report).toContain("Gabungan.xlsx · LEGACY Uji · Baris 4");
    expect(report).toContain("Qty LEGACY harus berupa angka.");
  });

  it("mengunggah setiap file sekali dan membandingkan konfigurasi dalam sesi yang sama", async () => {
    const book = new File(["uji-b"], "Gabungan.xlsx");
    const stock = new File(["uji-s"], "Stok.xls");
    const response = { status: "complete", summary, errors: [], upload: { name: "app.xlsx", base64: "dWpp" },
      recon: { name: "Recon.xlsx", base64: "dWpp" } };
    const fetch = vi.fn()
      .mockResolvedValueOnce(Response.json({ id: "sesi-uji" }))
      .mockResolvedValueOnce(new Response(null, { status: 204 }))
      .mockResolvedValueOnce(new Response(null, { status: 204 }))
      .mockResolvedValueOnce(Response.json(preview))
      .mockResolvedValueOnce(Response.json(response))
      .mockResolvedValueOnce(Response.json(response))
      .mockResolvedValueOnce(new Response(null, { status: 204 }));
    vi.stubGlobal("fetch", fetch);
    expect(masalahUnggahan([book, stock])).toBeNull();
    expect(masalahUnggahan([new File(["uji"], "Tidak.xlsx.tmp")])).toMatch(/\.xlsx atau \.xls/);
    const bytes = new ArrayBuffer(6 * 1024 * 1024);
    expect(masalahUnggahan([new File([bytes], "1.xlsx"), new File([bytes], "2.xlsx")])).toBeNull();
    expect(masalahUnggahan([new File([bytes, "x"], "3.xlsx")])).toContain("6 MiB");

    const session = await unggahCounting([book, stock]);
    expect(session).toEqual({ id: "sesi-uji", preview });
    const settings = pengaturanAwal(session.preview);
    await expect(prosesCounting(session.id, settings)).resolves.toEqual(response);
    const variant = { ...settings, steps: { ...settings.steps, remainder_last: false } };
    await prosesCounting(session.id, variant);
    await tutupCounting(session.id);
    const root = "/api/apps/counting-app/sessions";
    const paths = fetch.mock.calls.map(([path, options]) => [options.method, path]);
    expect(paths).toEqual([
      ["POST", root],
      ["PUT", `${root}/sesi-uji/files/0`],
      ["PUT", `${root}/sesi-uji/files/1`],
      ["POST", `${root}/sesi-uji/inspect`],
      ["POST", `${root}/sesi-uji/process`],
      ["POST", `${root}/sesi-uji/process`],
      ["DELETE", `${root}/sesi-uji`],
    ]);
    expect(JSON.parse(fetch.mock.calls[1][1].body)).toEqual({ name: book.name, base64: btoa("uji-b") });
    expect(JSON.parse(fetch.mock.calls[2][1].body)).toEqual({ name: stock.name, base64: btoa("uji-s") });
    expect(JSON.parse(fetch.mock.calls[5][1].body)).toEqual(variant);
  });

  it("menutup sesi jika unggahan gagal agar pengguna bisa mencoba kembali", async () => {
    const fetch = vi.fn()
      .mockResolvedValueOnce(Response.json({ id: "gagal-uji" }))
      .mockResolvedValueOnce(Response.json({ message: "File terlalu besar." }, { status: 413 }))
      .mockResolvedValueOnce(new Response(null, { status: 204 }));
    vi.stubGlobal("fetch", fetch);
    await expect(unggahCounting([new File(["uji"], "Uji.xlsx")])).rejects.toMatchObject({ status: 413 });
    expect(fetch.mock.calls[2][0]).toContain("/sessions/gagal-uji");
    expect(fetch.mock.calls[2][1].method).toBe("DELETE");
  });
});
