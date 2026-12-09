import assert from "node:assert/strict";
import { test } from "node:test";
import { cleanAttribute, DROP_TAGS, excerptNeedle, findLoose, fitScale, frameShell, safeImage, safeLink } from "./officeFrame.ts";

test("link dokumen: hanya web, email, dan lompatan di dalam dokumen", () => {
  assert.deepEqual(safeLink("https://contoh.co.id/a b"), { href: "https://contoh.co.id/a%20b", external: true });
  assert.deepEqual(safeLink(" mailto:it@contoh.co.id "), { href: "mailto:it@contoh.co.id", external: true });
  assert.deepEqual(safeLink("#_Toc123"), { href: "#_Toc123", external: false });
  for (const bad of ["javascript:alert(1)", "JaVaScRiPt:alert(1)", "java\tscript:alert(1)", " javascript:x", "vbscript:x",
    "data:text/html,<b>x</b>", "file:///C:/Windows", "/api/auth/logout", "laporan.docx", "#", "", null]) {
    assert.equal(safeLink(bad), null, String(bad));
  }
});

test("gambar hanya dari isi file sendiri", () => {
  assert.ok(safeImage("data:image/png;base64,AAAA"));
  assert.ok(!safeImage("blob:https://hub/1234"));
  assert.ok(!safeImage("https://contoh.co.id/pixel.gif"));
  assert.ok(!safeImage("/api/files/x"));
  assert.ok(!safeImage("data:text/html,x"));
  assert.ok(!safeImage(null));
});

test("atribut hasil pembaca: handler dan URL berbahaya dibuang", () => {
  assert.equal(cleanAttribute("p", "onclick", "alert(1)"), "drop");
  assert.equal(cleanAttribute("svg", "OnLoad", "alert(1)"), "drop");
  assert.equal(cleanAttribute("iframe", "srcdoc", "<b>x</b>"), "drop");
  assert.equal(cleanAttribute("a", "target", "_top"), "drop");
  assert.equal(cleanAttribute("a", "href", "javascript:alert(1)"), "drop");
  assert.equal(cleanAttribute("a", "xlink:href", "javascript:alert(1)"), "drop");
  assert.deepEqual(cleanAttribute("a", "href", "https://contoh.co.id"), { set: "https://contoh.co.id/", newTab: true });
  assert.deepEqual(cleanAttribute("a", "href", "#_Toc1"), { set: "#_Toc1", newTab: false });
  assert.equal(cleanAttribute("use", "href", "#panah"), "keep");
  assert.equal(cleanAttribute("use", "xlink:href", "https://luar.test/s.svg#x"), "drop");
  assert.equal(cleanAttribute("img", "src", "data:image/png;base64,AAAA"), "keep");
  assert.equal(cleanAttribute("img", "src", "null"), "drop");
  assert.equal(cleanAttribute("image", "xlink:href", "https://luar.test/x.png"), "drop");
  assert.equal(cleanAttribute("img", "srcset", "data:image/png;base64,AAAA 1x"), "drop");
  assert.equal(cleanAttribute("td", "background", "https://luar.test/x.png"), "drop");
  assert.equal(cleanAttribute("span", "style", "font-weight: bold"), "keep");
  assert.equal(cleanAttribute("td", "colspan", "2"), "keep");
  assert.ok(DROP_TAGS.has("script") && DROP_TAGS.has("link") && DROP_TAGS.has("set") && !DROP_TAGS.has("style"));
});

test("bingkai menolak script dan sumber luar", () => {
  const shell = frameShell();
  assert.match(shell, /default-src 'none'/);
  assert.doesNotMatch(shell, /script-src|https?:/);
});

test("skala mengikuti lebar bingkai", () => {
  assert.equal(fitScale(397, 794), 0.5);
  assert.equal(fitScale(800, 0), 1);
  assert.equal(fitScale(10_000, 100), 3);
});

test("awal kutipan dicari tanpa tanda markdown", () => {
  assert.equal(excerptNeedle("## Ruang Lingkup\n\nProsedur ini berlaku"), "ruang lingkup");
  assert.equal(excerptNeedle("| No | Item |\n|---|---|\n| 1 | Unit |\n\nKeterangan produk contoh"), "keterangan produk contoh");
  assert.equal(excerptNeedle("- **Suhu** maksimal 40 derajat"), "suhu maksimal 40 derajat");
  assert.equal(excerptNeedle("1.\n2.\nTeks panjang pertama di sini"), "teks panjang pertama di sini");
  assert.equal(excerptNeedle(undefined), "");
});

test("pencarian longgar mengembalikan posisi di teks asli", () => {
  const text = "Judul\n\n  Ruang   Lingkup\nProsedur";
  const hit = findLoose(text, "ruang lingkup");
  assert.ok(hit);
  assert.equal(text.slice(hit.start, hit.end), "Ruang   Lingkup");
  // Kata yang dipecah Word ke dua potongan teks tetap ketemu.
  const split = findLoose("JudulRu" + "ang Lingkup", "ruang lingkup");
  assert.deepEqual(split, { start: 5, end: 18 });
  assert.equal(findLoose(text, "tidak ada"), null);
  assert.equal(findLoose(text, ""), null);
});
