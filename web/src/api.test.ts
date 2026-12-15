import assert from "node:assert/strict";
import { test } from "node:test";
import { errorMessage, readSse, type SseEvent } from "./api.ts";

const enc = (text: string) => new TextEncoder().encode(text);

/** Body stream yang mengirim potongan byte apa adanya, lalu selesai. */
function body(chunks: Uint8Array<ArrayBuffer>[]) {
  return new ReadableStream<Uint8Array<ArrayBuffer>>({
    pull(controller) {
      const next = chunks.shift();
      if (next) controller.enqueue(next);
      else controller.close();
    },
  });
}

/** Stream tanpa akhir: kalau tidak dibatalkan, baca berikutnya masih mendapat isi. */
function endless(frame: string) {
  return new ReadableStream<Uint8Array<ArrayBuffer>>({ pull: (controller) => controller.enqueue(enc(frame)) });
}

async function all(events: AsyncIterable<SseEvent>) {
  const out: SseEvent[] = [];
  for await (const e of events) out.push(e);
  return out;
}

test("frame SSE dibaca walau terpotong di tengah baris atau huruf", async () => {
  const bytes = enc(
    'event: delta\ndata: {"text":"Halo é"}\n\n: tanda hidup\n\ndata: {"a":\ndata: 1}\n\nevent: done\ndata: {}\n\nevent: delta\ndata: {"text":"sisa',
  );
  // Huruf é (2 byte) ikut terbelah di antara potongan.
  const cut = bytes.indexOf(0xc3) + 1;
  assert.deepEqual(await all(readSse(body([bytes.slice(0, 5), bytes.slice(5, cut), bytes.slice(cut)]))), [
    { event: "delta", data: { text: "Halo é" } },
    { event: "message", data: { a: 1 } },
    { event: "done", data: {} },
  ]);
});

test("pembaca pengganti dipakai dan stream dibatalkan begitu pembaca berhenti", async () => {
  let reads = 0;
  let reader: ReadableStreamDefaultReader<string> | undefined;
  const read = (r: ReadableStreamDefaultReader<string>) => ((reads += 1), (reader = r), r.read());
  for await (const e of readSse(endless("data: 1\n\n"), read)) {
    assert.equal(e.data, 1);
    break;
  }
  assert.equal(reads, 1);
  assert.deepEqual(await reader!.read(), { done: true, value: undefined });

  await assert.rejects(all(readSse(endless("data: {bukan json\n\n"), read)), SyntaxError);
  assert.deepEqual(await reader!.read(), { done: true, value: undefined });
});

test("pesan error memakai message dari server, atau kalimat sesuai kode aslinya", async () => {
  assert.equal(await errorMessage(Response.json({ message: "Percakapan tidak ditemukan." }, { status: 404 })), "Percakapan tidak ditemukan.");
  // Halaman galat proxy saat slot dimulai ulang: bukan kode HTTP mentah.
  for (const status of [502, 503, 504]) {
    assert.equal(
      await errorMessage(new Response("<html>proxy</html>", { status })),
      "Bakase sedang dimulai ulang atau sibuk. Coba lagi sebentar lagi.",
    );
  }
  assert.equal(
    await errorMessage(Response.json({ message: 7 }, { status: 500 })),
    "Ada galat di Bakase (kode 500). Coba lagi; kalau berulang, hubungi IT.",
  );
  assert.equal(await errorMessage(new Response("", { status: 429 })), "Terlalu banyak permintaan. Coba lagi sebentar lagi.");
  assert.equal(await errorMessage(new Response("", { status: 404 })), "Permintaan gagal (kode 404). Coba lagi.");
  // Error yang dibungkus jadi 200: kode asli dari X-app-Status.
  assert.equal(await errorMessage(new Response("", { headers: { "X-app-Status": "413" } })), "File terlalu besar.");
});
