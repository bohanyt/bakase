import assert from "node:assert/strict";
import test from "node:test";
import { izin, jalankan, urlTugas, type Tugas } from "./jembatan.ts";

const tugas = (ubah: Partial<Tugas> = {}): Tugas => ({
  id: "a".repeat(32), sistem: "glpi", metode: "GET", jalur: "initSession",
  header: [["app-token", "uji"]], isi: null, ...ubah,
});

test("jembatan hanya menjalankan endpoint GLPI create-only yang diizinkan", () => {
  assert.equal(urlTugas(tugas()), "https://glpi.example.com/apirest.php/initSession");
  assert.equal(urlTugas(tugas({ jalur: "ITILCategory/?range=0-9999" })), "https://glpi.example.com/apirest.php/ITILCategory/?range=0-9999");
  assert.equal(urlTugas(tugas({ metode: "POST", jalur: "Ticket/" })), "https://glpi.example.com/apirest.php/Ticket/");
  for (const jalur of ["", "/etc", "../x", "a//b", "https://lain.test/", "Ticket/", "Ticket/12", "User/", "%2e%2e/x", ".%2e/initSession"]) {
    assert.equal(urlTugas(tugas({ jalur })), null, jalur);
  }
  assert.equal(urlTugas(tugas({ metode: "POST", jalur: "initSession" })), null);
  assert.equal(urlTugas(tugas({ sistem: "lain" })), null);
  assert.equal(urlTugas(tugas({ sistem: "toString" })), null);
  assert.equal(urlTugas(tugas({ metode: "DELETE" })), null);
  assert.equal(urlTugas(tugas({ header: [["cookie", "x"]] })), null);
  assert.equal(urlTugas(tugas({ header: [["app-token", "a\r\nX: b"]] })), null);
  assert.ok(izin("glpi", "POST", "Document/"));
  assert.ok(!izin("glpi", "GET", "ITILCategory/?range=0-9999&x=1"));
});

test("jembatan mengirim isi apa adanya, memakai batas waktu, dan membatasi jawaban", async () => {
  const panggilan: Array<[string, RequestInit | undefined]> = [];
  const palsu = (async (url: string, init?: RequestInit) => {
    panggilan.push([url, init]);
    return new Response(JSON.stringify({ id: 101 }), { status: 201 });
  }) as typeof fetch;
  const hasil = await jalankan(tugas({ metode: "POST", jalur: "Ticket/", isi: btoa("{\"input\":{}}"), batas_ms: 5000 }), palsu);
  assert.equal(hasil?.status, 201);
  assert.equal(new TextDecoder().decode(hasil!.isi), "{\"id\":101}");
  const [url, init] = panggilan[0];
  assert.equal(url, "https://glpi.example.com/apirest.php/Ticket/");
  assert.equal(init?.credentials, "omit");
  assert.equal(init?.redirect, "error");
  assert.ok(init?.signal instanceof AbortSignal);
  assert.equal(new TextDecoder().decode(init?.body as Uint8Array), "{\"input\":{}}");
  // Tugas yang ditolak tidak pernah dijalankan.
  assert.equal(await jalankan(tugas({ jalur: "../x" }), palsu), null);
  assert.equal(panggilan.length, 1);
  // Fetch yang gagal dan jawaban yang terlalu besar dilaporkan gagal.
  const gagal = (async () => { throw new TypeError("network"); }) as typeof fetch;
  assert.equal(await jalankan(tugas(), gagal), null);
  const besar = (async () => new Response(new Uint8Array(4 * 1024 * 1024 + 1))) as typeof fetch;
  assert.equal(await jalankan(tugas(), besar), null);
});
