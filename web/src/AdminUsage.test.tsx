import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { SourceTable } from "./AdminUsage";
import type { SourceRow } from "./usageTable";

const rows: SourceRow[] = [
  { key: "u-1", label: "Sam Contoh", email: "sam@contoh.test", department: "PPIC", shared: false, turns: 1240, input: 2_600_000, output: 111_600, cost: 3 },
  { key: "terminal", label: "Alat CLI (perintah terminal)", email: null, department: "–", shared: true, turns: null, input: 400_000, output: 5_000, cost: 1 },
  { key: "embed", label: "Embedding (lokal, tanpa biaya, di luar total)", email: null, department: "–", shared: true, turns: null, input: 4_200_000, output: null, cost: 0 },
  { key: "u-2", label: "Demo Pengguna", email: "demo@contoh.test", department: "IT", shared: false, turns: 88, input: 1_800_000, output: 79_200, cost: 4 },
];
// Ringkasan dari server (report.total): embedding tidak ikut.
const total = { turns: 1328, input: 4_800_000, cached: 0, output: 195_800, reasoning: 0, requests: 9, reported: 9, cost_usd: 8 };

it("tabel Pemakaian: email di bawah nama, judul kolom berupa tombol, dan Total sama dengan ringkasan", () => {
  const html = renderToStaticMarkup(<SourceTable rows={rows} total={total} money={(usd) => `$${usd}`} />);
  expect(html.match(/<th[^>]*><button type="button" class="usage-sort/g)).toHaveLength(7);
  expect(html.match(/aria-sort=/g)).toHaveLength(1);
  expect(html).toContain('<th class="num" aria-sort="descending"><button type="button" class="usage-sort on">Biaya');
  expect(html).toContain('<div class="usage-email">sam@contoh.test</div>');
  // Biaya terbesar dulu, pemakaian bersama di bawah.
  expect(html.indexOf("Demo Pengguna")).toBeLessThan(html.indexOf("Sam Contoh"));
  expect(html.indexOf("Sam Contoh")).toBeLessThan(html.indexOf("Alat CLI"));
  // Angka ringkas memakai spasi tak putus. Input 4,8 jt dari ringkasan, bukan 9 jt dengan embedding.
  const foot = html.slice(html.indexOf("<tfoot>")).replaceAll(" ", " ");
  expect(foot).toContain('<th scope="row">Total</th><td></td><td class="num">1.328</td><td class="num">4,8 jt</td><td class="num">195,8 rb</td><td class="num">$8</td><td class="num">100%</td>');
});
