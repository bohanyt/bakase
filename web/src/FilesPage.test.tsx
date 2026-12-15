import { Children, isValidElement, type ReactElement, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import type { MyFile } from "./api";
import { FileRow, UnggahanRow } from "./FilesPage";
import type { Unggahan } from "./unggahFileSaya";

const file = (langsung: boolean): MyFile => ({
  id: "a".repeat(32),
  name: "Rekap uji.xlsx",
  kind: "xlsx",
  size: 2048,
  created_at: 0,
  conversation_id: "c",
  conversation_title: "Chat uji",
  upload: true,
  langsung,
});

const row = (f: MyFile) =>
  renderToStaticMarkup(<FileRow file={f} active={false} onOpen={() => {}} onOpenChat={() => {}} onHapus={() => {}} />);

type TombolHapus = ReactElement<{ "aria-disabled"?: boolean; onClick: (e: { currentTarget: HTMLElement }) => void }>;
const tombolHapus = (menghapus: boolean, onHapus: (tombol: HTMLElement) => void) => {
  const baris = FileRow({ file: file(true), active: false, menghapus, onOpen: () => {}, onOpenChat: () => {}, onHapus });
  return Children.toArray((baris.props as { children: ReactNode }).children)
    .find((el) => isValidElement<{ className?: string }>(el) && el.props.className === "icon-btn file-hapus") as TombolHapus;
};

const unggahan = (patch: Partial<Unggahan>): Unggahan => ({
  key: 1,
  file: new File(["isi"], "Data uji.csv"),
  progress: 0.4,
  status: "jalan",
  error: null,
  bisaUlang: false,
  ...patch,
});

const pending = (u: Unggahan) => renderToStaticMarkup(<UnggahanRow u={u} onUlang={() => {}} onTutup={() => {}} />);

describe("File Saya", () => {
  it("upload langsung tidak menautkan chat, lampiran chat tetap menautkan chatnya", () => {
    const langsung = row(file(true));
    expect(langsung).toContain("Diupload langsung");
    expect(langsung).not.toContain("Chat uji");
    expect(langsung).toContain('aria-label="Hapus Rekap uji.xlsx"');
    const chat = row(file(false));
    expect(chat).toContain("Chat uji");
    expect(chat).not.toContain("Diupload langsung");
  });

  it("selama penghapusan berjalan tombol hapus diam, jadi tidak ada dialog atau DELETE kedua", () => {
    const onHapus = vi.fn();
    const tombol = tombolHapus(true, onHapus);
    expect(tombol.props["aria-disabled"]).toBe(true);
    tombol.props.onClick({ currentTarget: { focus: vi.fn() } as unknown as HTMLElement });
    expect(onHapus).not.toHaveBeenCalled();
    expect(tombolHapus(false, onHapus).props["aria-disabled"]).toBeUndefined();
  });

  it("tombol hapus menyerahkan dirinya ke dialog konfirmasi aplikasi, bukan window.confirm", () => {
    const confirm = vi.fn(() => { throw new Error("window.confirm tidak boleh dipakai"); });
    vi.stubGlobal("confirm", confirm);
    try {
      const onHapus = vi.fn();
      const pembuka = { focus: vi.fn() } as unknown as HTMLElement;
      tombolHapus(false, onHapus).props.onClick({ currentTarget: pembuka });
      expect(onHapus).toHaveBeenCalledWith(pembuka);
      expect(confirm).not.toHaveBeenCalled();
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("baris upload menampilkan kemajuan, lalu pesan gagal dengan Coba lagi hanya kalau masuk akal", () => {
    expect(pending(unggahan({}))).toContain("Mengunggah 40%");
    expect(pending(unggahan({ status: "antre" }))).toContain("Menunggu giliran");
    expect(pending(unggahan({ progress: 1 }))).toContain("Memeriksa isi file…");
    const ditolak = pending(unggahan({ status: "gagal", error: "Jenis file ini belum bisa dilampirkan." }));
    expect(ditolak).toContain("Jenis file ini belum bisa dilampirkan.");
    expect(ditolak).not.toContain("Coba lagi");
    expect(ditolak).toContain('aria-label="Tutup Data uji.csv"');
    expect(pending(unggahan({ status: "gagal", error: "Gagal mengunggah.", bisaUlang: true }))).toContain("Coba lagi");
  });
});
