import assert from "node:assert/strict";
import { test } from "node:test";
import { TANPA_SCAN_MS, kepadatanDasar, kepadatanTajam, perluRenderUlang, sapuan } from "./pdfTajam.ts";

// Halaman A4 selebar 720 px.
const A4 = [720, 1018] as const;

test("gambar pertama memakai kepadatan layar, maks 2×, dan dibatasi untuk halaman raksasa", () => {
  assert.equal(kepadatanDasar(...A4, 1), 1);
  assert.equal(kepadatanDasar(...A4, 1.25), 1.25);
  assert.equal(kepadatanDasar(...A4, 3), 2);
  assert.equal(kepadatanDasar(...A4, 0), 1);
  // Poster 720 × 7200: 8 juta piksel tercapai sebelum 2×.
  assert.ok(Math.abs(kepadatanDasar(720, 7200, 2) - Math.sqrt(8_000_000 / (720 * 7200))) < 1e-9);
});

test("lapisan tajam kalau halaman tampil lebih besar atau lebih kecil dari gambar pertama", () => {
  // Pas: halaman tampil 720 px di layar 100%, atau selisihnya di bawah 5%.
  assert.equal(kepadatanTajam(...A4, 1, 1), null);
  assert.equal(kepadatanTajam(...A4, 1.04, 1), null);
  assert.equal(kepadatanTajam(...A4, 0.97, 1), null);
  // Panel 1000 px pada zoom 200%, layar 125%.
  const besar = kepadatanTajam(...A4, 2000 / 720, 1.25);
  assert.ok(besar !== null && Math.abs(besar - (2000 / 720) * 1.25) < 1e-9);
  // Panel sempit 560 px, layar 125%: gambar pertama 900 px diperkecil, teksnya lembek.
  const kecil = kepadatanTajam(...A4, 560 / 720, 1.25);
  assert.ok(kecil !== null && Math.abs(kecil - (560 / 720) * 1.25) < 1e-9);
});

test("lapisan tajam dibatasi 16 juta piksel", () => {
  const d = kepadatanTajam(...A4, 6, 2);
  assert.ok(d !== null);
  assert.ok(Math.abs(720 * d * 1018 * d - 16_000_000) < 1);
});

test("layar lebih dari 2× dan halaman raksasa juga dapat lapisan tajam", () => {
  // Layar 3×: gambar pertama hanya 2×.
  assert.equal(kepadatanTajam(...A4, 1, 3), 3);
  // Poster 720 × 7200 di layar 2×: gambar pertama terpotong batas 8 juta piksel.
  const poster = kepadatanTajam(720, 7200, 1, 2);
  assert.ok(poster !== null && Math.abs(poster - Math.sqrt(16_000_000 / (720 * 7200))) < 1e-9);
  assert.ok(poster > kepadatanDasar(720, 7200, 2));
});

test("dibandingkan dengan kepadatan gambar pertama yang sebenarnya, misalnya setelah layar berganti", () => {
  // Gambar pertama dibuat di layar 1×, lalu jendela pindah ke layar 1,5×.
  assert.equal(kepadatanTajam(...A4, 1, 1.5, 1), 1.5);
  // Gambar pertama dibuat di layar 1,5×, sekarang di layar 1×: diperkecil, perlu lapisan pas.
  assert.equal(kepadatanTajam(...A4, 1, 1, 1.5), 1);
  assert.equal(kepadatanTajam(...A4, 1, 1.5, 1.5), null);
});

test("sapuan hanya kalau lapisan tajam datang setelah gambar pertama sempat terlihat", () => {
  assert.equal(sapuan(TANPA_SCAN_MS - 1), false);
  assert.equal(sapuan(TANPA_SCAN_MS), false);
  assert.equal(sapuan(600), true);
});

test("render ulang kalau ukuran tampil berubah lebih dari 5%", () => {
  assert.equal(perluRenderUlang(2, null), true);
  assert.equal(perluRenderUlang(2.08, 2), false);
  assert.equal(perluRenderUlang(1.92, 2), false);
  assert.equal(perluRenderUlang(2.5, 2), true);
  assert.equal(perluRenderUlang(1.5, 2), true);
});
