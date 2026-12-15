import assert from "node:assert/strict";
import { test } from "node:test";
import { listedSources, thumbnailSource, type SourceRef } from "./messages.ts";
import { drawnPage, queuePage } from "./pageImages.ts";

const source = (n: number, kind: string, page: number | null, image?: SourceRef["image"]): SourceRef => ({
  n, chunk_id: `c${n}`, doc_id: n, title: `Uji ${n}`, source: "Uji", kind, page, image,
});

test("thumbnail memakai halaman PDF pertama yang dikutip", () => {
  const image = { key: "k", place: "hal. 1", similar: false };
  const sources = [source(1, "xlsx", null), source(2, "pdf", 4, image), source(3, "pdf", null), source(4, "pdf", 7), source(5, "pdf", 1)];
  assert.equal(thumbnailSource(sources)?.n, 4);
  assert.equal(thumbnailSource([source(1, "pptx", 2)]), undefined);
  assert.equal(thumbnailSource(undefined), undefined);
});

test("tombol N sumber menghitung dokumen per letak, tanpa gambar", () => {
  const image = { key: "k", place: "hal. 1", similar: false };
  const samePage = { ...source(5, "pdf", 7), doc_id: 4 };
  const otherPage = { ...source(6, "pdf", 8), doc_id: 4 };
  const myFile = (n: number, id: string) => ({ ...source(n, "docx", null), doc_id: 0, file: { id, size: 1 } });
  const sources = [source(1, "xlsx", null), source(2, "pdf", 4, image), source(4, "pdf", 7), samePage, otherPage, myFile(7, "a"), myFile(8, "b")];
  assert.deepEqual(listedSources(sources).map((s) => s.n), [1, 4, 6, 7, 8]);
});

const bitmap = () => {
  const image = { closed: false, close() { image.closed = true; } };
  return image as unknown as ImageBitmap & { closed: boolean };
};

test("halaman PDF diunduh sekali untuk samping jawaban, kartu chip, dan kartu N sumber", async () => {
  const image = bitmap();
  let renders = 0;
  const render = async () => (renders++, image);
  // Gambar di samping jawaban dan kartu chip meminta halaman yang sama sebelum selesai digambar.
  const both = await Promise.all([queuePage("10:2", render, () => true), queuePage("10:2", render, () => true)]);
  assert.deepEqual(both, [image, image]);
  // Kartu "N sumber" dibuka belakangan.
  assert.equal(drawnPage("10:2"), image);
  assert.equal(await queuePage("10:2", render, () => true), image);
  assert.equal(renders, 1);
});

test("antrean halaman: peminta yang sudah tutup dilewati dan halaman gagal boleh dicoba lagi", async () => {
  let renders = 0;
  assert.equal(await queuePage("11:1", async () => (renders++, bitmap()), () => false), null);
  assert.equal(renders, 0);
  await assert.rejects(queuePage("11:1", () => Promise.reject(new Error("gagal")), () => true));
  const image = bitmap();
  assert.equal(await queuePage("11:1", async () => image, () => true), image);
});

test("hanya 8 halaman terakhir yang diingat; yang terlama dilepas", async () => {
  const images = Array.from({ length: 9 }, bitmap);
  for (const [i, image] of images.entries()) await queuePage(`20:${i}`, async () => image, () => true);
  assert.equal(drawnPage("20:0"), undefined);
  assert.equal(images[0].closed, true);
  assert.equal(drawnPage("20:8"), images[8]);
  assert.equal(images[1].closed, false);
});
