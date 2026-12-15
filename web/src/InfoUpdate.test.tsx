import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import type { User } from "./api";
import { HelpMenu } from "./HelpMenu";
import { INFO_POP_ID, InfoUpdateDialog, InfoUpdateRow } from "./InfoUpdate";
import { barisInfo, bukaInfo, hasilDilihat, tutupInfo, type InfoEntri, type InfoState, type InfoUpdate } from "./infoUpdateState";
import { Sidebar } from "./Sidebar";

const alex: User = { id: 1, email: "alex@contoh.co.id", name: "Alex Example", department: "Review", departments: ["Review"], big_five: false, role: "user" };

const entri = (patch: Partial<InfoEntri> & Pick<InfoEntri, "id" | "grup" | "tanggal">): InfoEntri => ({
  judul: patch.id,
  teks: "Teks uji.",
  contoh: [],
  baru: true,
  ...patch,
});

const daftar: InfoUpdate = {
  baru: 4,
  entri: [
    entri({ id: "excel", grup: "chat", tanggal: "2026-12-15", judul: "Preview Excel", teks: "Klik nomor baris." }),
    entri({ id: "sop", grup: "sumber", tanggal: "2026-12-18", judul: "SOP Uji", teks: "2 dokumen baru.", contoh: ["SOP-001 Pengemasan", "SOP-002 Packing"] }),
    entri({ id: "counting", grup: "aplikasi", tanggal: "2026-12-15", judul: "Counting app", teks: "Sekarang 3 langkah." }),
    entri({ id: "docs", grup: "sumber", tanggal: "2026-12-20", judul: "app-Docs", teks: "Sumber baru: 120 dokumen." }),
    entri({ id: "kelola", grup: "admin", tanggal: "2026-12-21", judul: "Kelola user", teks: "Akses bisa disalin dari user lain." }),
  ],
};

function sidebar(info: number | null, collapsed = false, infoTerbuka = false) {
  return renderToStaticMarkup(
    <Sidebar
      user={alex}
      conversations={[]}
      activeId={null}
      collapsed={collapsed}
      width={260}
      onToggle={vi.fn()}
      onNewChat={vi.fn()}
      onSearch={vi.fn()}
      onSelect={vi.fn()}
      onRename={vi.fn()}
      onDelete={vi.fn(async () => {})}
      page={null}
      onPage={vi.fn()}
      showApps={false}
      infoUpdate={info}
      infoTerbuka={infoTerbuka}
      onInfoUpdate={vi.fn()}
      onAdmin={vi.fn()}
      onPassword={vi.fn()}
      onLogout={vi.fn()}
    />,
  );
}

const dialog = (info: InfoUpdate | null, baru = 0, gagal = false) =>
  renderToStaticMarkup(<InfoUpdateDialog info={info} baru={baru} gagal={gagal} onClose={vi.fn()} />);
const tombolBantuan = {} as HTMLElement;

describe("Info Update di kaki sidebar", () => {
  it("tampil di atas nama user selama ada yang baru, lalu hilang setelah popup dibuka dan ditutup", () => {
    let state: InfoState = { info: daftar, open: null };
    const awal = sidebar(barisInfo(state, false));
    expect(awal).toMatch(/<div class="side-user">\s*<button type="button" class="side-row info-row"[^>]*aria-label="Info Update, 4 baru"/);
    expect(awal).toContain('<span class="info-dot" aria-hidden="true"></span><span>Info Update</span><span class="info-count" aria-hidden="true">4 baru</span>');
    expect(awal.indexOf("info-row")).toBeLessThan(awal.indexOf("user-btn"));
    state = hasilDilihat(bukaInfo(state), daftar);
    state = tutupInfo(state);
    const sesudah = sidebar(barisInfo(state, false));
    expect(sesudah).not.toContain("Info Update");
    expect(sesudah).not.toContain("info-dot");
  });

  it("diam kalau tidak ada yang baru, dan tanpa lonceng", () => {
    const html = sidebar(null);
    expect(html).not.toContain("Info Update");
    expect(sidebar(2)).not.toMatch(/bell/i);
  });

  it("selama popup desktop terbuka, klik barisnya menutup popup seperti tombol X", () => {
    expect(sidebar(4, false, true)).toContain(`aria-expanded="true" aria-controls="${INFO_POP_ID}"`);
    expect(sidebar(4)).toContain('aria-expanded="false"');
    expect(sidebar(4)).not.toContain("aria-controls");
    const klik = (terbuka: boolean, onOpen: (row: HTMLElement) => void, currentTarget = {}) =>
      (InfoUpdateRow({ baru: 4, collapsed: false, terbuka, onOpen }) as { props: { onClick: (e: unknown) => void } }).props.onClick({ currentTarget });
    const pop = { open: true, matches: (s: string) => s === ":popover-open" && pop.open, hidePopover: vi.fn(() => (pop.open = false)) };
    vi.stubGlobal("document", { getElementById: (id: string) => (id === INFO_POP_ID ? pop : null) });
    try {
      const onOpen = vi.fn();
      // Enter dari keyboard: popup masih terbuka, jadi ditutup, tidak dibuka lagi.
      klik(true, onOpen);
      expect(pop.hidePopover).toHaveBeenCalledTimes(1);
      // Klik mouse: browser sudah menutupnya sebagai klik di luar popup; tidak ada yang dibuka lagi.
      klik(true, onOpen);
      expect(pop.hidePopover).toHaveBeenCalledTimes(1);
      expect(onOpen).not.toHaveBeenCalled();
      const row = {};
      klik(false, onOpen, row);
      expect(onOpen).toHaveBeenCalledWith(row);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("sidebar ciut menampilkan ikon dan titik saja, dengan nama untuk pembaca layar", () => {
    const html = sidebar(2, true);
    expect(html).toContain('aria-label="Info Update, 2 baru"');
    expect(html).toMatch(/<span class="info-icon" aria-hidden="true"><svg[^]*?<\/svg><span class="info-dot"><\/span><\/span>/);
    expect(html).not.toContain("2 baru</span>");
  });
});

describe("Info Update di menu Bantuan", () => {
  it("baris pertama selalu ada, juga tanpa WhatsApp dan tanpa pasang extension", () => {
    const html = renderToStaticMarkup(<HelpMenu whatsapp={null} canInstall={false} onInstall={vi.fn()} onInfoUpdate={vi.fn()} />);
    expect(html).toContain('aria-label="Bantuan"');
    expect(html).toMatch(/<div id="help-menu" popover="auto" class="help-menu" role="group" aria-label="Bantuan"><button type="button"><svg[^]*?<\/svg><span>Info Update<small>Yang baru di Bakase, 30 hari terakhir<\/small><\/span><\/button><\/div>/);
    expect(html).not.toContain("<hr");
  });

  it("berada di atas pasang extension dan WhatsApp, dan tidak ikut bergulir di ikon", () => {
    const html = renderToStaticMarkup(<HelpMenu whatsapp="6281200000000" canInstall onInstall={vi.fn()} onInfoUpdate={vi.fn()} />);
    const info = html.indexOf("Info Update");
    expect(info).toBeGreaterThan(-1);
    expect(info).toBeLessThan(html.indexOf("Pasang Bakase"));
    expect(html.indexOf("Pasang Bakase")).toBeLessThan(html.indexOf("Hubungi IT"));
    // Pita ikon: 2 ikon isi menu × 3 putaran + ikon pertama di ujung.
    const strip = /<span class="help-strip"[^>]*>(.*?)<\/span><\/span><svg/.exec(html)?.[1] ?? "";
    expect(strip.match(/<span><svg/g)).toHaveLength(7);
  });
});

describe("popup Info Update", () => {
  it("dikelompokkan seperti sidebar, terbaru dulu, tanggal di kanan, contoh judul di baris kedua", () => {
    const html = dialog(daftar, 4);
    expect(html).toContain('<dialog class="info-dialog" aria-labelledby=');
    expect(html).toContain(">Info Update</h2>");
    expect(html).toContain("4 hal baru sejak kamu terakhir cek");
    const urutan = ["Aplikasi", "Sumber Data", "Chat", "Admin"].map((label) => html.indexOf(`aria-label="${label}"`));
    expect(urutan.every((i) => i > -1)).toBe(true);
    expect(urutan).toEqual([...urutan].sort((a, b) => a - b));
    expect(html).not.toContain('aria-label="File Saya"');
    expect(html.indexOf("app-Docs")).toBeLessThan(html.indexOf("SOP Uji"));
    expect(html).toMatch(/<b>Counting app\.<\/b> Sekarang 3 langkah\.<\/span><span class="info-date">15 Des( 2026)?<\/span>/);
    expect(html).toContain('<div class="info-contoh">SOP-001 Pengemasan · SOP-002 Packing</div>');
  });

  it("di desktop jadi popover yang menempel ke pembukanya, tanpa dialog modal", () => {
    const html = renderToStaticMarkup(
      <InfoUpdateDialog info={daftar} baru={4} anker={{ el: tombolBantuan, tempat: "bawah" }} onClose={vi.fn()} />,
    );
    expect(html).toMatch(new RegExp(`^<div id="${INFO_POP_ID}" popover="auto" role="dialog" class="info-pop" aria-labelledby="[^"]+" aria-describedby="[^"]+">`));
    expect(html).toContain('<div class="info-head"><div><h2');
    expect(html).not.toContain("<dialog");
    expect(html).toContain('<button type="button" class="info-close" aria-label="Tutup">');
    expect(html).toContain("4 hal baru sejak kamu terakhir cek");
    expect(html.indexOf('aria-label="Aplikasi"')).toBeLessThan(html.indexOf('aria-label="Chat"'));
  });

  it("menyebut keadaan kosong, memuat, dan gagal dengan kalimat yang jelas", () => {
    const kosong = dialog({ baru: 0, entri: [] });
    expect(kosong).toContain("Belum ada update dalam 30 hari terakhir.");
    expect(kosong).toContain("Yang baru di Bakase, 30 hari terakhir");
    expect(kosong).not.toContain("<section");
    expect(dialog(null)).toContain("Memuat…");
    expect(dialog(null, 0, true)).toContain('role="alert">Info Update belum bisa dimuat. Coba lagi sebentar lagi.</p>');
  });
});
