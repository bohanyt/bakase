import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it, vi } from "vitest";
import { answerEnd, toThreadMessages, type AnswerMeta, type Step } from "./messages";
import { WorkLine } from "./WorkLine";

const step = (id: string, label: string, done = true, failed = false): Step => ({ id, label, done, failed });
const steps = [
  step("1", "Mencari di Sumber Data"),
  step("2", "Membaca Laporan Operasional generik"),
  step("3", "Mencari downtime line generik"),
  step("4", "Membaca Notulen Rapat Mutu"),
  step("5", "File Excel dibuat: Rekap.xlsx"),
];
const line = (props: Partial<Parameters<typeof WorkLine>[0]>) => renderToStaticMarkup(
  <WorkLine state={null} elapsedMs={0} steps={steps} reasoning="Contoh pemikiran" open={false} onToggle={vi.fn()} {...props} />,
);
const text = (html: string) => html.replace(/<[^>]+>/g, "");

describe("baris status jawaban", () => {
  it("jawaban selesai jadi satu baris: waktu dan jumlah langkah, rincian tertutup", () => {
    const html = line({ durationMs: 23_000 });
    expect(text(html)).toBe("Selesai dalam 23 dtk · 5 langkah");
    expect(html).toContain('aria-expanded="false"');
    expect(html).not.toContain("Mencari di Sumber Data");
    expect(html).not.toContain("Contoh pemikiran");
  });

  it("baris yang dibuka menampilkan semua langkah dan Pemikiran", () => {
    const html = line({ durationMs: 23_000, open: true });
    expect(html).toContain('aria-expanded="true"');
    const controls = /aria-controls="([^"]+)"/.exec(html)?.[1];
    expect(html).toContain(`id="${controls}"`);
    for (const { label } of steps) expect(html).toContain(label);
    expect(html).toContain("Pemikiran");
    expect(html).toContain("Contoh pemikiran");
  });

  it("selama berjalan, maskot tetap ada dan nama langkah aktif menggantikan label umum", () => {
    const running = [...steps.slice(0, 2), step("3", "Membuat file Excel…", false)];
    const html = line({ state: "focus", elapsedMs: 4_000, steps: running });
    expect(html).toContain("working-mascot");
    expect(html).not.toContain("spin");
    expect(text(html)).toBe("Membuat file Excel… · 4 dtk · 3 langkah");
    expect(html).not.toContain("Mencari dokumen");
    expect(html).not.toContain("Mencari di Sumber Data");
  });

  it("tanpa langkah aktif memakai label umum; tanpa rincian tidak ada tombol", () => {
    const html = line({ state: "mikir", elapsedMs: 1_000, steps: [], reasoning: "" });
    expect(text(html)).toBe("Sedang berpikir · 1 dtk");
    expect(html).not.toContain("<button");
    expect(text(line({ state: "bicara", elapsedMs: 6_000, steps: [] }))).toBe("Menjawab · 6 dtk · Pemikiran");
  });

  it("dihentikan user tampil netral: waktu sampai berhenti, langkah yang tertinggal bukan gagal", () => {
    const left = [...steps.slice(0, 2), step("3", "Membuat file Excel…", false)];
    const html = line({ stopped: true, elapsedMs: 9_000, steps: left, reasoning: "" });
    expect(text(html)).toBe("Dihentikan setelah 9 dtk · 3 langkah");
    expect(html).not.toContain("failed");
    expect(html).not.toContain("work-icon");

    const opened = line({ stopped: true, elapsedMs: 9_000, steps: left, reasoning: "", open: true });
    expect(opened).toContain("Membuat file Excel dihentikan");
    expect(opened).not.toContain("failed");
    expect(opened).not.toContain("spin");
    expect(text(line({ stopped: true, steps: left, reasoning: "" }))).toBe("Dihentikan · 3 langkah");
  });

  it("jawaban yang dihentikan tetap netral setelah dimuat ulang, tanpa waktu dari server", () => {
    const left = [...steps.slice(0, 2), step("3", "Membuat file Excel…", false)];
    const [message] = toThreadMessages([{
      id: 7, role: "assistant", content: "Sebagian jawaban", created_at: 0, duration_ms: 24_000,
      feedback: null, files: [], reasoning: null, steps: left, stopped: true,
    }]);
    const custom = message.metadata?.custom as AnswerMeta;
    const props = { ...answerEnd(custom, false), steps: custom.steps, reasoning: "" };
    const html = line(props);
    expect(text(html)).toBe("Dihentikan · 3 langkah");
    expect(html).not.toContain("failed");
    expect(html).not.toContain("work-icon");
    expect(line({ ...props, open: true })).toContain("Membuat file Excel dihentikan");
  });

  it("hanya jawaban yang selesai utuh membawa lama jawaban", () => {
    expect(answerEnd({ durationMs: 5_000 }, false)).toEqual({ stopped: false, durationMs: 5_000 });
    expect(answerEnd({ durationMs: 5_000, partial: true }, false)).toEqual({ stopped: false, durationMs: undefined });
    expect(answerEnd({ durationMs: 5_000, stopped: true }, false)).toEqual({ stopped: true, durationMs: undefined });
    expect(answerEnd({ startedAt: 1 }, true)).toEqual({ stopped: true, durationMs: undefined });
    expect(answerEnd(undefined, false)).toEqual({ stopped: false, durationMs: undefined });
  });

  it("langkah yang benar-benar gagal tetap disebut di baris", () => {
    const failed = [...steps.slice(0, 2), step("3", "Membuat file Excel gagal", true, true)];
    const html = line({ steps: failed, reasoning: "" });
    expect(text(html)).toBe("3 langkah, 1 gagal");
    expect(html).toContain("work-icon failed");
  });

  it("jawaban yang berhenti karena galat di langkah terakhir menyebut langkah itu dengan merah", () => {
    const failed = [...steps.slice(0, 2), step("3", "Membuat file Excel dibatalkan", true, true)];
    // Galat saat mengalir: tanpa waktu selesai.
    const html = line({ errored: true, steps: failed, reasoning: "" });
    expect(text(html)).toBe("Membuat file Excel dibatalkan · 3 langkah");
    expect(html).toContain('class="work-line failed"');
    expect(html).toContain("work-icon failed");
    // Langkah gagal lain tetap dihitung di baris merah.
    const more = [step("1", "Gagal membaca file Excel", true, true), ...failed.slice(1)];
    expect(text(line({ errored: true, steps: more, reasoning: "" }))).toBe("Membuat file Excel dibatalkan · 3 langkah, 2 gagal");
  });

  it("model yang tetap menjawab setelah langkah gagal memakai baris selesai biasa", () => {
    // Contoh: read_xlsx kehabisan jatah baca, lalu model menjawab dari yang sudah ada.
    const lastFailed = [step("1", "Mencari di Sumber Data"), step("2", "Gagal membaca file Excel", true, true)];
    const html = line({ durationMs: 23_000, steps: lastFailed, reasoning: "" });
    expect(text(html)).toBe("Selesai dalam 23 dtk · 2 langkah, 1 gagal");
    expect(html).toContain("work-icon failed");
    expect(html).not.toContain("work-line failed");

    const recovered = [step("1", "Membuat file Excel gagal", true, true), step("2", "File Excel dibuat: Rekap.xlsx")];
    expect(text(line({ durationMs: 23_000, steps: recovered, reasoning: "" }))).toBe("Selesai dalam 23 dtk · 2 langkah, 1 gagal");
    // Galat yang tidak di langkah terakhir juga tidak menamai langkah lama.
    expect(line({ errored: true, steps: recovered, reasoning: "" })).not.toContain("work-line failed");
  });
});
