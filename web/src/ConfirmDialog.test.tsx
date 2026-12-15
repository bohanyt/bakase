import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { ConfirmDialog, type Confirmation } from "./ConfirmDialog";

const confirmation = (patch: Partial<Confirmation> = {}): Confirmation => ({
  anchor: { focus: vi.fn() } as unknown as HTMLElement,
  title: "Hapus file?",
  description: '"Rekap uji.xlsx" dihapus dari File Saya.',
  label: "Hapus",
  danger: true,
  run: vi.fn(),
  ...patch,
});

describe("dialog konfirmasi aplikasi", () => {
  it("bertanya dengan judul, penjelasan, Batal yang terfokus, dan tombol merah untuk aksi merusak", () => {
    const html = renderToStaticMarkup(<ConfirmDialog confirmation={confirmation()} onClose={vi.fn()} />);
    const [, judul, isi] = /<dialog class="confirm-dialog" role="alertdialog" aria-labelledby="([^"]+)" aria-describedby="([^"]+)">/.exec(html) ?? [];
    expect(judul).toBeTruthy();
    expect(isi).not.toBe(judul);
    expect(html).toContain(`<h2 id="${judul}" class="confirm-title">Hapus file?</h2>`);
    expect(html).toContain(`<p id="${isi}" class="confirm-text">&quot;Rekap uji.xlsx&quot; dihapus dari File Saya.</p>`);
    expect(html).toContain('<button value="cancel" autofocus="">Batal</button>');
    expect(html).toContain('<button class="confirm-ok danger" value="ok">Hapus</button>');
  });

  it("aksi yang tidak merusak memakai tombol utama biasa", () => {
    const html = renderToStaticMarkup(
      <ConfirmDialog confirmation={confirmation({ title: "Jadikan admin?", label: "Jadikan admin", danger: false })} onClose={vi.fn()} />,
    );
    expect(html).toContain('<button class="confirm-ok" value="ok">Jadikan admin</button>');
    expect(html).not.toContain("danger");
  });
});
