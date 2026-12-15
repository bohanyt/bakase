import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { User } from "./api";
import { MainHead } from "./MainHead";
import { UserMenu } from "./Sidebar";

const bantuan = <button type="button" aria-label="Bantuan" />;
const demo: User = { id: 1, email: "demo@contoh.co.id", name: "Demo", department: "IT", departments: ["IT"], big_five: false, role: "user" };

function tema(gelap: boolean) {
  vi.stubGlobal("window", { matchMedia: () => ({ matches: gelap }) });
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe("Kepala halaman", () => {
  it("tidak memuat sakelar mode gelap, dan Kembali ke chat hanya saat halaman lain terbuka", () => {
    const halaman = renderToStaticMarkup(<MainHead panel={false} head={null} onMenu={vi.fn()} onChat={vi.fn()} help={bantuan} />);
    expect(halaman).not.toContain("theme-switch");
    expect(halaman).toContain('class="text-btn back"');
    expect(halaman).toContain("Kembali ke chat");
    expect(halaman).toContain('aria-label="Bantuan"');
    const chat = renderToStaticMarkup(<MainHead panel={false} head={null} onMenu={vi.fn()} help={bantuan} />);
    expect(chat).not.toContain("Kembali ke chat");
  });

  it("menampilkan Kembali ke chat di layar lebar saat sidebar diciutkan", () => {
    const hasil = renderToStaticMarkup(<MainHead panel={false} head={null} onMenu={vi.fn()} onChat={vi.fn()} backWide help={bantuan} />);
    expect(hasil).toContain('class="text-btn back back-wide"');
  });

  it("di panel memakai panah kembali dan judul halaman, tanpa tautan Kembali ke chat", () => {
    const head = { title: "Laporan IT", backLabel: "Kembali ke Aplikasi", back: vi.fn() };
    const hasil = renderToStaticMarkup(
      <MainHead panel title="Laporan IT" head={head} onMenu={vi.fn()} onChat={vi.fn()} help={bantuan} />,
    );
    expect(hasil).toContain('class="main-head panel-head has-title"');
    expect(hasil).toContain('aria-label="Kembali ke Aplikasi"');
    expect(hasil).toContain('<span class="head-title">Laporan IT</span>');
    expect(hasil).not.toContain("Buka menu");
    expect(hasil).not.toContain("Kembali ke chat");
  });

  it("di panel chat kosong hanya menu dan Bantuan, tanpa judul dan garis", () => {
    const kosong = renderToStaticMarkup(<MainHead panel head={null} onMenu={vi.fn()} help={bantuan} />);
    expect(kosong).toContain('class="main-head panel-head"');
    expect(kosong).toContain('aria-label="Buka menu"');
    expect(kosong).toContain('<span class="head-title"></span>');
    const percakapan = renderToStaticMarkup(<MainHead panel title="Stok jeruk" head={null} onMenu={vi.fn()} help={bantuan} />);
    expect(percakapan).toContain('aria-label="Buka menu"');
    expect(percakapan).toContain('<span class="head-title">Stok jeruk</span>');
  });
});

describe("Menu akun", () => {
  it("memuat sakelar Mode gelap di antara Ganti password dan Keluar", () => {
    tema(false);
    const hasil = renderToStaticMarkup(<UserMenu user={demo} onAdmin={vi.fn()} onPassword={vi.fn()} onLogout={vi.fn()} />);
    expect(hasil).toMatch(/Ganti password<\/button><button type="button" role="switch" aria-checked="false" class="menu-switch">.*Mode gelap.*<\/button><button[^>]*>.*Keluar/);
    expect(hasil).not.toContain(">Admin<");
  });

  it("menandai Mode gelap menyala kalau tema yang berlaku gelap", () => {
    tema(true);
    const hasil = renderToStaticMarkup(<UserMenu user={demo} onAdmin={vi.fn()} onPassword={vi.fn()} onLogout={vi.fn()} />);
    expect(hasil).toContain('role="switch" aria-checked="true"');
  });
});
