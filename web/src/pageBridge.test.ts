import assert from "node:assert/strict";
import { test } from "node:test";

type Listener = (event: { source: unknown; origin: string; data: unknown }) => void;

// pageBridge memasang listener di `window` saat dimuat, jadi window tiruan dipasang dulu.
const listeners = new Set<Listener>();
const sent: unknown[] = [];
const parent = { postMessage: (data: unknown) => sent.push(data) };
(globalThis as { window?: unknown }).window = {
  parent,
  addEventListener: (_type: string, listener: Listener) => listeners.add(listener),
  removeEventListener: (_type: string, listener: Listener) => listeners.delete(listener),
};
const { requestPage } = await import("./pageBridge.ts");

const origin = "chrome-extension://uji";
const emit = (data: unknown) => {
  for (const listener of [...listeners]) listener({ source: parent, origin, data });
};
const lastId = () => (sent.at(-1) as { id: string }).id;
const progress = (id: string, text: string) => emit({ type: "app:progres", id, text });

test("Baca halaman yang terus memberi kabar progres tidak dibatalkan walau total waktunya lewat 2 menit", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const seen: string[] = [];
  const reading = requestPage(origin, (text) => seen.push(text));
  const id = lastId();
  // Enam menit, kabar tiap menit: tidak pernah 2 menit tanpa kemajuan.
  for (let minute = 1; minute <= 6; minute += 1) {
    t.mock.timers.tick(60_000);
    progress(id, `Mengambil file Excel… ${minute},0 MB`);
  }
  emit({ type: "app:halaman", id, page: { title: "Rekap", url: "https://contoh.test/", text: "isi", image: null } });
  const page = await reading;
  assert.equal(page.title, "Rekap");
  assert.equal(seen.length, 6);
});

test("Baca halaman yang 2 menit tanpa kemajuan dibatalkan", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const reading = requestPage(origin);
  const rejected = assert.rejects(reading, /tanpa kemajuan/);
  t.mock.timers.tick(119_999);
  progress(lastId(), "Mencatat sheet yang kamu buka…");
  t.mock.timers.tick(120_000);
  await rejected;
});

test("kabar progres yang tidak pernah berhenti tetap dibatasi 10 menit", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const reading = requestPage(origin);
  const rejected = assert.rejects(reading, /lebih dari 10 menit/);
  const id = lastId();
  for (let second = 0; second < 11 * 60; second += 30) {
    t.mock.timers.tick(30_000);
    progress(id, "Mengambil file Excel… 1,0 MB");
  }
  await rejected;
});

const bcId = "a".repeat(32);
const bcExtension = `chrome-extension://${bcId}`;
const bcReply = (data: unknown, from = bcExtension) => {
  for (const listener of [...listeners]) listener({ source: parent, origin: from, data });
};
const bcAsked = () => {
  const message = sent.at(-1) as { type: string; id: string };
  assert.equal(message.type, "app:page-bc");
  return message.id;
};

test("page BC: hanya balasan extension dengan id yang sama dan angka wajar yang dipakai", async () => {
  const { askBcPage, readBcPage } = await import("./pageBridge.ts");
  const ask = (answer: (id: string) => void) => {
    const asking = askBcPage(bcExtension, new AbortController().signal);
    answer(bcAsked());
    return asking;
  };
  assert.equal(await ask((asked) => {
    bcReply({ type: "app:page-bc-hasil", id: "lain", page: 1 });
    bcReply({ type: "app:page-bc-hasil", id: asked, page: 2 }, origin);
    bcReply({ type: "app:page-bc-hasil", id: asked, page: 9305 });
  }), 9305);
  assert.equal(await ask((asked) => bcReply({ type: "app:page-bc-hasil", id: asked, page: "9305" })), null);
  assert.equal(await ask((asked) => bcReply({ type: "app:page-bc-hasil", id: asked, page: null })), null);
  assert.deepEqual([1, 2_000_000_000, 0, 2_000_000_001, 1.5, -3, Number.NaN].map(readBcPage),
    [1, 2_000_000_000, null, null, null, null, null]);
});

test("page BC: dibatalkan atau tanpa jawaban 0,5 detik berarti tanpa page, dan listener dilepas", async (t) => {
  const { askBcPage } = await import("./pageBridge.ts");
  const before = listeners.size;
  const stop = new AbortController();
  const stopped = askBcPage(bcExtension, stop.signal);
  stop.abort();
  assert.equal(await stopped, null);
  assert.equal(listeners.size, before);

  t.mock.timers.enable({ apis: ["setTimeout"] });
  const silent = askBcPage(bcExtension, new AbortController().signal);
  const asked = bcAsked();
  t.mock.timers.tick(499);
  assert.equal(listeners.size, before + 1);
  t.mock.timers.tick(1);
  assert.equal(await silent, null);
  assert.equal(listeners.size, before);
  bcReply({ type: "app:page-bc-hasil", id: asked, page: 21 });
});

test("page BC hanya ditanyakan di panel dengan extension 0.6.0 ke atas", async (t) => {
  const { currentBcPage, extensionOrigin } = await import("./pageBridge.ts");
  const win = (globalThis as unknown as { window: { location?: unknown } }).window;
  t.mock.method(globalThis, "fetch", async () => Response.json({ extension_ids: [bcId] }));
  const before = sent.length;
  win.location = { search: "?panel=1&v=0.5.8", ancestorOrigins: [bcExtension] };
  assert.equal(await currentBcPage(new AbortController().signal), null);
  assert.equal(sent.length, before, "extension lama tidak ditanya");

  win.location = { search: "?panel=1&v=0.6.0", ancestorOrigins: [bcExtension] };
  const asking = currentBcPage(new AbortController().signal);
  // currentBcPage menunggu janji origin yang sama lebih dulu, jadi pertanyaannya sudah terkirim di sini.
  assert.equal(await extensionOrigin(), bcExtension);
  bcReply({ type: "app:page-bc-hasil", id: bcAsked(), page: 9305 });
  assert.equal(await asking, 9305);
});