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
