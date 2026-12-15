import assert from "node:assert/strict";
import { test } from "node:test";
import { ZOOM_MAKS, ZOOM_MIN, geserJangkar, jangkar, jarakRoda, langkahZoom, rodaZoom } from "./mediaZoom.ts";

test("zoom naik turun 25% dalam batas 75–200%", () => {
  assert.equal(langkahZoom(100, 1), 125);
  assert.equal(langkahZoom(100, -1), 75);
  assert.equal(langkahZoom(100, 3), 175);
  assert.equal(langkahZoom(ZOOM_MIN, -1), ZOOM_MIN);
  assert.equal(langkahZoom(ZOOM_MAKS, 1), ZOOM_MAKS);
});

test("satu klik roda mouse satu langkah; scroll ke atas memperbesar", () => {
  assert.deepEqual(rodaZoom(0, -100), { sisa: 0, langkah: 1 });
  assert.deepEqual(rodaZoom(0, 100), { sisa: 0, langkah: -1 });
  // Klik yang digabung browser saat sibuk tetap dihitung semua.
  assert.deepEqual(rodaZoom(0, -300), { sisa: 0, langkah: 3 });
});

test("roda per baris atau per layar: satu laporan satu klik", () => {
  assert.equal(rodaZoom(0, jarakRoda(-3, 1)).langkah, 1);
  assert.equal(rodaZoom(0, jarakRoda(1, 2)).langkah, -1);
  assert.equal(jarakRoda(-40, 0), -40);
});

/** Satu gerakan pinch: `n` laporan dengan jarak total `total`; jumlah langkah zoom-nya. */
function pinch(n: number, total: number): number {
  let s = { sisa: 0, langkah: 0 };
  let langkah = 0;
  for (let i = 0; i < n; i++) {
    s = rodaZoom(s.sisa, total / n);
    langkah += s.langkah;
  }
  return langkah;
}

test("pinch touchpad: jari direnggangkan 1,25× jadi satu langkah, dirapatkan 0,8× juga", () => {
  // Chrome: 11 laporan dengan total −100·ln(1,25) ≈ −22,3 px; di layar 125% dibagi 1,25.
  assert.equal(pinch(11, -22.3), 1);
  assert.equal(pinch(11, -22.3 / 1.25), 1);
  assert.equal(pinch(12, 22.3), -1);
  assert.equal(pinch(12, 22.3 / 1.25), -1);
  // Jari direnggangkan 2× (−69 px): beberapa langkah, bukan satu.
  assert.ok(pinch(39, -69.3) >= 3);
  // Gerakan kecil tidak mengubah zoom; berbalik arah saling meniadakan.
  assert.equal(pinch(5, -8), 0);
  assert.equal(rodaZoom(-12, 10).langkah, 0);
});

test("titik di bawah kursor kembali ke bawah kursor setelah halaman membesar", () => {
  const sebelum = { left: 100, top: 50, width: 400, height: 560 };
  const j = jangkar(300, 330, sebelum);
  assert.deepEqual(j, { x: 300, y: 330, fx: 0.5, fy: 0.5 });
  // Halaman 125%: titik tengah bergeser 50 px ke kanan dan 70 px ke bawah.
  assert.deepEqual(geserJangkar(j, { left: 50, top: 50, width: 500, height: 700 }), { dx: 0, dy: 70 });
  assert.deepEqual(geserJangkar(j, { left: 100, top: 50, width: 500, height: 700 }), { dx: 50, dy: 70 });
});
