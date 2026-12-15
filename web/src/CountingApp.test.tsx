import { isValidElement, type ReactElement, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import { AppsPage } from "./AppsPage";
import { CountingAppPage, DaftarFile, GalatCounting, LangkahCounting, PengaturanCounting, RingkasanCounting, StatusKemajuan } from "./CountingAppPage";
import { ALUR_AWAL, alurCounting, namaPeriode, pengaturanUlang, tabHasil, tambahFile, teksKemajuan } from "./countingAppAlur";
import { ikutiBawaanSite, masalahFile, masalahUnggahan, pengaturanAwal, prosesCounting, tutupCounting, unggahCounting } from "./countingAppApi";
import type { CountingResult, Preview, Settings, Summary } from "./countingAppApi";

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

type Elemen = ReactElement<Record<string, unknown>>;
/** Elemen pertama di pohon hasil komponen (tanpa menjalankan komponen anak) yang cocok. */
function cari(node: ReactNode, cocok: (el: Elemen) => boolean): Elemen | undefined {
  if (Array.isArray(node)) {
    for (const anak of node) {
      const hasil = cari(anak, cocok);
      if (hasil) return hasil;
    }
    return undefined;
  }
  if (!isValidElement(node)) return undefined;
  const el = node as Elemen;
  return cocok(el) ? el : cari(el.props.children as ReactNode, cocok);
}

describe("Aplikasi Counting app", () => {
  it("membuka kartu aplikasi dengan langkah 1, zona unggah berbahasa Indonesia, dan satu tautan kembali", () => {
    const card = renderToStaticMarkup(<AppsPage apps={[
      { id: "counting-app", name: "Counting app", description: "Olah Excel.", ready: false },
    ]} />);
    expect(card).toMatch(/<button[^>]*app-card-open.*Counting app.*Disiapkan/);
    const page = renderToStaticMarkup(<CountingAppPage onKembali={vi.fn()} />);
    // Input bawaan browser disembunyikan; yang tampil zona unggah dengan tombol Tambah file.
    expect(page.match(/type="file"/g)).toHaveLength(1);
    expect(page).toMatch(/<input type="file" hidden="" accept=".xlsx,.xls" multiple=""\/>/);
    expect(page).toContain("Tarik file Excel ke sini");
    expect(page).toContain("Tambah file");
    expect(page).toContain("Periksa file");
    expect(page.match(/Aplikasi/g)).toHaveLength(1);
    expect(page).not.toContain("laporan-kembali");
    expect(page).toContain('<li class="aktif" aria-current="step">');
    // Pengaturan dan hasil belum tampil di layar pertama.
    expect(page).not.toContain("Proses Excel");
    expect(page).not.toContain("Periode LEGACY");
  });

  it("menandai langkah yang selesai, yang aktif, dan yang belum", () => {
    const langkah = renderToStaticMarkup(<LangkahCounting layar="pengaturan" />);
    // Bisa menerima fokus dari skrip saat layar berganti, tanpa masuk urutan Tab.
    expect(langkah).toContain('<ol class="counting-langkah" aria-label="Langkah" tabindex="-1">');
    expect(langkah).toMatch(/<li class="selesai"><span class="counting-nomor" aria-hidden="true"><svg[^]*<\/svg><\/span>Pilih file<\/li>/);
    expect(langkah).toContain('<li class="aktif" aria-current="step"><span class="counting-nomor" aria-hidden="true">2</span>Pengaturan</li>');
    expect(langkah).toContain('<li><span class="counting-nomor" aria-hidden="true">3</span>Hasil</li>');
  });

  it("menampilkan nama, ukuran, dan tabel tiap file, membuang satu per satu, dan mengganti file bernama sama", () => {
    const book = new File(["uji-b"], "Gabungan.xlsx");
    const stock = new File(["uji-s"], "Stok.xls");
    const salah = new File(["uji"], "Catatan.pdf");
    const onHapus = vi.fn();
    const daftar = renderToStaticMarkup(<DaftarFile files={[book, stock, salah]} disabled={false} onHapus={onHapus} />);
    expect(daftar).toContain("File dipilih</h3><span>3 file</span>");
    expect(daftar).toContain('<span class="doc-title" title="Gabungan.xlsx">Gabungan.xlsx</span><span class="doc-sub">5 B</span>');
    // Masalah file tidak mengulang namanya yang tepat di atasnya.
    expect(daftar).toContain('<span class="doc-sub file-gagal">Harus berformat .xlsx atau .xls.</span>');
    expect(daftar).not.toContain("Catatan.pdf harus");
    expect(daftar.match(/aria-label="Hapus [^"]+ dari pilihan"/g)).toHaveLength(3);
    const tombol = cari(DaftarFile({ files: [book, stock], disabled: false, onHapus }),
      (el) => el.props["aria-label"] === "Hapus Stok.xls dari pilihan")!;
    (tombol.props.onClick as () => void)();
    expect(onHapus).toHaveBeenCalledWith(1);
    expect(renderToStaticMarkup(<DaftarFile files={[]} disabled={false} onHapus={onHapus} />)).toBe("");

    // Setelah diperiksa: tabel yang dikenali per file, singkat di baris kecil.
    const diperiksa = renderToStaticMarkup(<DaftarFile files={[book, stock]} preview={{ ...preview, unrecognized_files: ["Stok.xls"] }}
      disabled={false} onHapus={onHapus} />);
    expect(diperiksa).toContain('<span class="doc-sub">5 B · Counting app, On-hand (ENDQTY)</span>');
    expect(diperiksa).toContain('<span class="doc-sub">5 B · Tidak ada tabel yang dikenali</span>');

    const baru = new File(["uji-b2"], "Gabungan.xlsx");
    expect(tambahFile([book, stock], [baru, salah])).toEqual([stock, baru, salah]);
    // Nama sama dalam satu kali pilih: yang terakhir dipakai.
    const stokLagi = new File(["uji-s2"], "Stok.xls");
    expect(tambahFile([book], [stock, salah, stokLagi])).toEqual([book, salah, stokLagi]);
  });

  it("berpindah langkah: periksa, kembali, hitung, ubah pengaturan, dan mulai lagi", () => {
    const book = new File(["uji-b"], "Gabungan.xlsx");
    const session = { id: "sesi-uji", preview };
    const hasil: CountingResult = { status: "row_errors", errors: [] };
    let alur = alurCounting(ALUR_AWAL, { type: "files", files: [book] });
    expect(alur).toMatchObject({ layar: "file", files: [book], session: null });

    alur = alurCounting(alur, { type: "terunggah", session });
    expect(alur).toMatchObject({ layar: "pengaturan", session, settings: pengaturanAwal(preview) });
    // Kembali ke file tanpa membuang sesi; file yang diubah memulai dari awal.
    alur = alurCounting(alur, { type: "layar", layar: "file" });
    expect(alur).toMatchObject({ layar: "file", session });
    expect(alurCounting(alur, { type: "files", files: [] })).toEqual({ ...ALUR_AWAL, settings: alur.settings });

    alur = alurCounting(alur, { type: "layar", layar: "pengaturan" });
    alur = alurCounting(alur, { type: "terhitung", hasil });
    expect(alur).toMatchObject({ layar: "hasil", hasil });
    alur = alurCounting(alur, { type: "layar", layar: "pengaturan" });
    expect(alur).toMatchObject({ layar: "pengaturan", hasil });
    const ubah = { ...alur.settings!, steps: { ...alur.settings!.steps, remainder_last: false } };
    expect(alurCounting(alur, { type: "pengaturan", settings: ubah })).toMatchObject({ settings: ubah, hasil: null });

    // Gagal biasa tetap di layar; sesi yang hilang kembali ke pilih file dengan file yang sama.
    const gagal = alurCounting(alur, { type: "gagal", error: "Gagal uji.", sesiHilang: false });
    expect(gagal).toMatchObject({ layar: "pengaturan", session, error: "Gagal uji." });
    // Mencoba lagi membersihkan galat lama.
    expect(alurCounting(gagal, { type: "mulai" })).toEqual({ ...gagal, error: "" });
    expect(alurCounting(alur, { type: "gagal", error: "Sesi habis.", sesiHilang: true }))
      .toMatchObject({ layar: "file", files: [book], session: null, settings: alur.settings, error: "Sesi habis." });
    expect(alurCounting(alur, { type: "ulang" })).toEqual({ ...ALUR_AWAL, settings: alur.settings });

    // Tabel kurang: tetap di pilih file supaya file bisa ditambah.
    const kurang = alurCounting(ALUR_AWAL, { type: "terunggah", session: { id: "s", preview: { ...preview, missing: ["on_hand"] } } });
    expect(kurang.layar).toBe("file");
  });

  it("memakai lagi pengaturan sebelumnya bila periode dan warehouse-nya masih ada di file baru", () => {
    const lama: Settings = {
      ...pengaturanAwal(preview),
      warehouses: {
        "W-UJI": { site: "SITE-X", warehouse: "W-X" },
        "W-LAIN": { site: "SITE-L", warehouse: "W-L" },
        "W-LALU": { site: "", warehouse: "" },
      },
      steps: { exact_batch: true, endqty: true, endqty_order: "priority", next_usage: false, remainder_last: false },
    };
    const sama: Preview = { ...preview, periods: [preview.periods[0], { period: "202605", warehouses: ["W-BARU"] }] };
    expect(pengaturanUlang(sama, lama)).toEqual({
      ...lama,
      warehouses: {
        "W-UJI": { site: "SITE-X", warehouse: "W-X" },
        "W-LAIN": { site: "SITE-L", warehouse: "W-L" },
        "W-BARU": { site: "", warehouse: "" },
      },
    });
    // Periode hilang, warehouse baru di periode itu, atau belum ada pengaturan: kembali ke pengaturan awal.
    const tanpaPeriode: Preview = { ...preview, periods: [preview.periods[1]], default_period: "202606" };
    expect(pengaturanUlang(tanpaPeriode, lama)).toEqual(pengaturanAwal(tanpaPeriode));
    const gudangBaru: Preview = { ...preview, periods: [{ period: "202607", warehouses: ["W-UJI", "W-BARU"] }] };
    expect(pengaturanUlang(gudangBaru, lama)).toEqual(pengaturanAwal(gudangBaru));
    expect(pengaturanUlang(preview, null)).toEqual(pengaturanAwal(preview));

    // Lewat alur: ganti file, unggah lagi, pengaturan yang diubah tetap.
    const book = new File(["uji-b"], "Gabungan.xlsx");
    let alur = alurCounting(ALUR_AWAL, { type: "files", files: [book] });
    alur = alurCounting(alur, { type: "terunggah", session: { id: "s-1", preview } });
    alur = alurCounting(alur, { type: "pengaturan", settings: lama });
    alur = alurCounting(alur, { type: "files", files: [book, new File(["uji-s"], "Stok.xls")] });
    alur = alurCounting(alur, { type: "terunggah", session: { id: "s-2", preview } });
    expect(alur).toMatchObject({ layar: "pengaturan", settings: lama });
  });

  it("menamai periode dengan bulan berbahasa Indonesia", () => {
    expect(namaPeriode("202612")).toBe("Desember 2026");
    expect(namaPeriode("2026-12")).toBe("Desember 2026");
    expect(namaPeriode("202601")).toBe("Januari 2026");
    expect(namaPeriode("202613")).toBe("202613");
    expect(namaPeriode("Juli")).toBe("Juli");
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
    expect(form).toContain('<option value="202607" selected="">Juli 2026</option><option value="202606">Juni 2026</option>');
    expect(form).toContain('value="SITE-UJI"');
    expect(form).toContain('value="W-app"');
    // Pemetaan gudang: satu tabel tiga kolom, tanpa bingkai per warehouse.
    expect(form).toContain("<th scope=\"col\">Warehouse LEGACY</th><th scope=\"col\">Site app</th><th scope=\"col\">Warehouse app</th>");
    expect(form).toContain('<td>W-LAIN</td><td><input aria-label="Site app untuk W-LAIN"');
    expect(form).not.toContain("W-LALU");
    expect(form).not.toContain("counting-mapping");
    expect(form.match(/checked=""/g)).toHaveLength(4);
    // Keterangan menempel langsung di bawah pilihannya.
    expect(form).toMatch(/<input[^>]*aria-describedby="([^"]+)"[^>]*\/>Sisa ke baris terakhir<\/label><p id="\1" class="counting-ket">Sisa qty LEGACY/);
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
    expect(form).toMatch(/<input[^>]*aria-describedby="([^"]+)"[^>]*\/>Batch yang sama<\/label><p id="\1" class="counting-ket">Tidak dipakai untuk PLANT1/);

    const dicentang = { ...settings, steps: { ...settings.steps, exact_batch: true } };
    const ulang = renderToStaticMarkup(<PengaturanCounting preview={plant1} settings={dicentang} disabled={false} onChange={vi.fn()} />);
    expect(ulang).not.toContain("Tidak dipakai untuk PLANT1");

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
    expect(form).toMatch(/aria-describedby="([^"]+)"[^>]*\/>On-hand \(ENDQTY\)<\/label>.*\/>Next usage<\/label><p id="\1" class="counting-ket">Untuk PLANT2, Next usage tidak ditambahkan/);
    expect(form.match(/checked=""/g)).toHaveLength(3);
    const denganNu = { ...settings, steps: { ...settings.steps, next_usage: true } };
    expect(renderToStaticMarkup(<PengaturanCounting preview={plant2} settings={denganNu} disabled={false} onChange={vi.fn()} />))
      .not.toContain("Untuk PLANT2");
  });

  it("menampilkan satu baris angka, tab berlabel Indonesia, tabel angka, dua unduhan, dan catatan batch", () => {
    const errors = [{ group: { site: "SITE-UJI", pn: "PN-X", customer: "UJI" }, message: "Item number ambigu." }];
    const result = renderToStaticMarkup(<RingkasanCounting summary={summary} errors={errors} onUpload={vi.fn()} onRecon={vi.fn()} />);
    expect(result).toContain("Total beda 2");
    expect(result).toContain("<dt>Qty LEGACY</dt><dd>14,5</dd>");
    expect(result).toContain("<dt>Grup cocok</dt><dd>2</dd>");
    expect(result).toContain("<dt>Grup dengan sisa</dt><dd>1</dd>");
    expect(result).not.toContain("<details");
    expect(result.match(/role="tab"/g)).toHaveLength(4);
    for (const text of ["Selisih qty", "Hanya di LEGACY", "Hanya di app", "Kesalahan"]) {
      expect(result).toContain(`${text} <span class="tab-count">1</span>`);
    }
    for (const text of ["Qty difference", "LEGACY only", "app only", "Match"]) expect(result).not.toContain(text);
    // Tab pertama terbuka: tabel grup dengan angka rata kanan; satu site disebut sekali di bawah.
    expect(result).toMatch(/aria-selected="true"[^>]*>Selisih qty/);
    expect(result).toContain('<td>PN-UJI<small class="counting-sempit">Uji A</small></td><td class="counting-lebar">Uji A</td><td class="angka">4</td><td class="angka">2</td><td class="angka">2</td>');
    expect(result).not.toContain(">Site</th>");
    // Catatan site tepat di bawah baris angka, di atas tab.
    expect(result).toContain('</dl><p class="counting-info">Semua grup di site SITE-UJI</p>');
    expect(result).toContain('aria-label="Unduh file upload app"');
    expect(result).toContain('aria-label="Unduh rekonsiliasi"');
    expect(result).toContain("daftar batch di app");

    const duaSite = { ...summary, groups: [...summary.groups, { ...summary.groups[0], site: "SITE-LAIN" }] };
    const lebar = renderToStaticMarkup(<RingkasanCounting summary={duaSite} errors={[]} onUpload={vi.fn()} onRecon={vi.fn()} />);
    expect(lebar).toContain('<th scope="col">Site</th>');
    expect(lebar).not.toContain("Semua grup di site");

    const equal = renderToStaticMarkup(<RingkasanCounting summary={{ ...summary, totals_equal: true }}
      errors={[]} onUpload={vi.fn()} onRecon={vi.fn()} />);
    expect(equal).toContain("Total sama");

    // Tautan lanjutan ikut di baris itu, bukan di bawah tabel.
    const tautan = renderToStaticMarkup(<RingkasanCounting summary={summary} errors={errors} onUpload={vi.fn()} onRecon={vi.fn()}>
      <button type="button">Ubah pengaturan</button>
    </RingkasanCounting>);
    expect(tautan).toContain('<p class="counting-info">Semua grup di site SITE-UJI · <button type="button">Ubah pengaturan</button></p>');
    expect(tautan.indexOf("Ubah pengaturan")).toBeLessThan(tautan.indexOf('role="tablist"'));
  });

  it("menyembunyikan tab yang kosong dan membuka tab pertama yang berisi", () => {
    const counts = { matched: 3, qty_difference: 0, legacy_only: 0, app_only: 0 };
    const errors = [{ group: { site: "SITE-UJI", pn: "PN-X", customer: "UJI" }, message: "Item number ambigu." }];
    const hanyaGalat = { ...summary, status_counts: counts };
    expect(tabHasil(hanyaGalat, errors).map(({ label, jumlah }) => [label, jumlah])).toEqual([["Kesalahan", 1]]);
    const result = renderToStaticMarkup(<RingkasanCounting summary={hanyaGalat} errors={errors} onUpload={vi.fn()} onRecon={vi.fn()} />);
    expect(result.match(/role="tab"/g)).toHaveLength(1);
    expect(result).not.toContain("Selisih qty");
    expect(result).toContain("Item number ambigu.");

    const sama = renderToStaticMarkup(<RingkasanCounting summary={{ ...summary, status_counts: counts, totals_equal: true }}
      errors={[]} onUpload={vi.fn()} onRecon={vi.fn()} />);
    expect(sama).not.toContain('role="tablist"');
  });

  it("menampilkan file, sheet, dan baris yang perlu diperbaiki dalam tabel", () => {
    const report = renderToStaticMarkup(<GalatCounting errors={[
      { file: "Gabungan.xlsx", sheet: "LEGACY Uji", row: 4, message: "Qty LEGACY harus berupa angka." },
      { group: { site: "SITE-UJI", pn: "PN-X", customer: "UJI" }, message: "Item number ambigu." },
    ]} />);
    expect(report).toContain('<td>Gabungan.xlsx<small class="counting-sempit">LEGACY Uji · Baris 4</small></td><td class="counting-lebar">LEGACY Uji</td><td class="angka counting-lebar">4</td><td>Qty LEGACY harus berupa angka.</td>');
    expect(report).toContain("<td>Grup PN-X<small>UJI · SITE-UJI</small></td>");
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
    expect(masalahUnggahan([new File([bytes, "x"], "3.xlsx")])).toBe("3.xlsx: Melebihi 6 MiB.");
    expect(masalahFile(new File([], "Kosong.xlsx"))).toBe("File kosong.");

    const kemajuan = vi.fn();
    const session = await unggahCounting([book, stock], kemajuan);
    expect(session).toEqual({ id: "sesi-uji", preview });
    expect(kemajuan.mock.calls).toEqual([[0], [1], [2]]);
    expect(teksKemajuan({ terkirim: 1, total: 2 })).toBe("Mengunggah 2 dari 2 file");
    expect(teksKemajuan({ terkirim: 2, total: 2 })).toBe("Memeriksa tabel…");
    expect(teksKemajuan("menghitung")).toBe("Menghitung…");
    // Batang tipis hanya selama mengunggah; saat memeriksa dan menghitung cukup teksnya.
    expect(renderToStaticMarkup(<StatusKemajuan kemajuan={{ terkirim: 1, total: 3 }} />))
      .toContain('<progress aria-label="Kemajuan unggahan" max="3" value="1"></progress>');
    expect(renderToStaticMarkup(<StatusKemajuan kemajuan={{ terkirim: 3, total: 3 }} />)).not.toContain("<progress");
    expect(renderToStaticMarkup(<StatusKemajuan kemajuan="menghitung" />)).not.toContain("<progress");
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
