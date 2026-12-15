import type { ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { AnswerTd, AnswerTh } from "./answerCells";
import { cellTextLength } from "./answerCellText";

const cells = (row: ReactNode) => renderToStaticMarkup(<table><tbody><tr>{row}</tr></tbody></table>);

describe("sel tabel jawaban", () => {
  it("menghitung teks di dalam tebal dan tautan", () => {
    expect(cellTextLength(["Minggu ", <strong key="b">1</strong>])).toBe(8);
    expect(cellTextLength(1148)).toBe(4);
    expect(cellTextLength(null)).toBe(0);
    expect(cellTextLength(<img alt="Grafik operasional" />)).toBeGreaterThan(12);
  });

  it("sel pendek tidak dipatahkan, teks panjang tetap membungkus", () => {
    const html = cells(<>
      <AnswerTd>Minggu 1</AnswerTd>
      <AnswerTd>Penggantian motor conveyor selama 11 jam dan gangguan forklift</AnswerTd>
    </>);
    const [pendek, panjang] = html.match(/<td[^>]*>/g) ?? [];
    expect(pendek).toContain("cell-short");
    expect(panjang).not.toContain("cell-short");
    expect(pendek).toContain('data-streamdown="table-cell"');
  });

  it("judul kolom pendek juga satu baris", () => {
    const html = cells(<AnswerTh>Reject (%)</AnswerTh>);
    expect(html).toContain("cell-short");
    expect(html).toContain('data-streamdown="table-header-cell"');
  });
});
