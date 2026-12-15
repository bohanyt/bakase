import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { AppCard } from "./api";
import { AppCardText } from "./AppsPage";

const laporan: AppCard = { id: "laporan-it", name: "Laporan IT", description: "Tiket dari ekspor WhatsApp.", ready: true };
const kartu = (app: AppCard, menunggu?: number | null) => renderToStaticMarkup(<AppCardText app={app} menunggu={menunggu} />);

describe("halaman Aplikasi", () => {
  it("kartu Laporan IT menyebut jumlah pekerjaan yang menunggu kamu, dan diam kalau tidak ada", () => {
    expect(kartu(laporan, 3)).toContain('<span class="app-menunggu">3 perlu kamu cek</span>');
    expect(kartu(laporan, 0)).not.toContain("perlu kamu cek");
    // Belum dimuat ulang atau gagal dimuat: tanpa angka lama.
    expect(kartu(laporan, null)).not.toContain("perlu kamu cek");
    expect(kartu(laporan)).not.toContain("perlu kamu cek");
  });

  it("aplikasi yang belum siap ditandai di bawah keterangannya", () => {
    const html = kartu({ id: "rekap-lembur", name: "Rekap Lembur", description: "Rekap jam lembur.", ready: false });
    expect(html).toMatch(/Rekap jam lembur\.<\/span><span class="app-soon">Disiapkan<\/span>/);
  });
});
