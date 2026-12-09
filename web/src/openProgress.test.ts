import assert from "node:assert/strict";
import { test } from "node:test";
import { progressShare, progressText, readWithProgress } from "./openProgress.ts";

const MB = 1024 * 1024;

function streamed(parts: number[]): Response {
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      parts.forEach((size, i) => controller.enqueue(new Uint8Array(size).fill(i + 1)));
      controller.close();
    },
  });
  return new Response(body);
}

test("isi dibaca utuh sambil melaporkan byte yang diterima", async () => {
  const seen: number[] = [];
  const bytes = await readWithProgress(streamed([3, 2]), 10, (n) => seen.push(n));
  assert.deepEqual(Array.from(bytes ?? []), [1, 1, 1, 2, 2]);
  assert.deepEqual(seen, [3, 5]);
});

test("file yang melewati batas berhenti diunduh", async () => {
  assert.equal(await readWithProgress(streamed([6, 6]), 10, () => {}), null);
});

test("teks kemajuan: persen kalau ukurannya diketahui", () => {
  assert.equal(progressText(null), "Membuka dokumen…");
  assert.equal(progressText({ received: 3 * MB, total: 12 * MB, preparing: false }), "Mengunduh 25% · 3,0 MB dari 12,0 MB");
  assert.equal(progressText({ received: 512 * 1024, total: null, preparing: false }), "Mengunduh 512 KB…");
  assert.equal(progressText({ received: 12 * MB, total: 12 * MB, preparing: true }), "Menyiapkan tampilan…");
  // Isi yang dikompres di jalan bisa lebih besar dari Content-Length.
  assert.equal(progressShare({ received: 14 * MB, total: 12 * MB, preparing: false }), 0.99);
  assert.equal(progressShare({ received: 1, total: null, preparing: false }), null);
});
