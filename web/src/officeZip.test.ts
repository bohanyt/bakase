import assert from "node:assert/strict";
import { test } from "node:test";
import { Zip, ZipDeflate, ZipPassThrough, zipSync } from "fflate";
import { checkZip, OfficeFileError } from "./officeZip.ts";

const MB = 1024 * 1024;

/** Mengganti ukuran asli yang tertulis di zip (header lokal dan direktori pusat). */
function lie(zip: Uint8Array, size: number): Uint8Array {
  const out = zip.slice();
  const view = new DataView(out.buffer);
  for (let i = 0; i + 4 <= out.length; i++) {
    const sig = view.getUint32(i, true);
    if (sig === 0x04034b50) view.setUint32(i + 22, size, true);
    if (sig === 0x02014b50) view.setUint32(i + 24, size, true);
  }
  return out;
}

test("zip biasa lolos", () => {
  const zip = zipSync({ "word/document.xml": new TextEncoder().encode("<w:document/>"), "[Content_Types].xml": new Uint8Array(10) });
  checkZip(zip, 10 * MB, 100);
});

test("isi zip dihitung dari hasil buka, bukan dari ukuran yang tertulis", () => {
  const bomb = lie(zipSync({ "word/document.xml": new Uint8Array(12 * MB) }), 100);
  assert.ok(bomb.length < MB);
  assert.throws(() => checkZip(bomb, 4 * MB, 100), (error) => error instanceof OfficeFileError && /terlalu besar/.test(error.message));
});

test("jumlah isi zip dibatasi", () => {
  const files = Object.fromEntries(Array.from({ length: 6 }, (_, i) => [`x${i}.xml`, new Uint8Array(1)]));
  assert.throws(() => checkZip(zipSync(files), 10 * MB, 5), OfficeFileError);
});

test("zip tanpa ukuran di header lokal (data descriptor, termasuk STORE) tetap lolos", () => {
  for (const make of [(name: string) => new ZipPassThrough(name), (name: string) => new ZipDeflate(name)]) {
    const parts: Uint8Array[] = [];
    const zip = new Zip((error, data) => {
      if (error) throw error;
      parts.push(data);
    });
    for (const name of ["word/document.xml", "word/media/a.png"]) {
      const file = make(name);
      zip.add(file);
      file.push(new Uint8Array(70_000).map((_, i) => i % 251), true);
    }
    zip.end();
    const bytes = new Uint8Array(parts.reduce((sum, part) => sum + part.length, 0));
    parts.reduce((at, part) => (bytes.set(part, at), at + part.length), 0);
    checkZip(bytes, 10 * MB, 100);
  }
});

test("zip terpotong ditolak, tidak diloloskan setengah jalan", () => {
  const zip = zipSync({ "word/document.xml": new Uint8Array(200_000).map((_, i) => i % 7), "word/styles.xml": new Uint8Array(200_000) });
  assert.throws(() => checkZip(zip.subarray(0, Math.floor(zip.length / 2)), 10 * MB, 100), OfficeFileError);
});

test("bukan zip ditolak", () => {
  assert.throws(() => checkZip(new TextEncoder().encode("bukan file office"), 10 * MB, 100), OfficeFileError);
});
