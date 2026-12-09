import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { createContext, runInContext } from "node:vm";

// Penangkap file dokumen WhatsApp Web (extension/lib/waweb-tangkap.js) diuji dengan halaman tiruan:
// unduhan blob dibatalkan dan dititipkan ke lapisan Bakase hanya selama penyadap terpasang.
const sumber = readFileSync(new URL("../../extension/lib/waweb-tangkap.js", import.meta.url), "utf8");
const versiBaru = sumber.replace(/const VERSI = (\d+);/, (_, v: string) => `const VERSI = ${Number(v) + 1};`);

function halaman({ adaLapisan = true } = {}) {
  const pendengar: [string, () => void][] = [];
  const lapisan = { dataset: {} as Record<string, string> };
  const diklik: string[] = [];
  const dicabut: string[] = [];
  class TargetTiruan {
    dispatchEvent(_e: { type: string }): boolean {
      return true;
    }
  }
  class TautanTiruan extends TargetTiruan {
    readonly href: string;
    readonly atribut: Map<string, string>;
    /** `unduh`: true untuk atribut download kosong, teks untuk nama file. */
    constructor(href: string, unduh: boolean | string) {
      super();
      this.href = href;
      this.atribut = new Map(unduh === false ? [] : [["download", unduh === true ? "" : unduh]]);
    }
    hasAttribute(nama: string) {
      return this.atribut.has(nama);
    }
    getAttribute(nama: string) {
      return this.atribut.get(nama) ?? null;
    }
    click() {
      diklik.push(this.href);
    }
  }
  const url = { revokeObjectURL: (u: string) => void dicabut.push(u) };
  const konteks = createContext({
    window: {},
    document: {
      addEventListener: (nama: string, fn: () => void) => pendengar.push([nama, fn]),
      removeEventListener: (nama: string, fn: () => void) => {
        const i = pendengar.findIndex(([n, f]) => n === nama && f === fn);
        if (i >= 0) pendengar.splice(i, 1);
      },
      getElementById: (id: string) => (adaLapisan && id === "app-wa-lapisan" ? lapisan : null),
    },
    URL: url,
    HTMLAnchorElement: TautanTiruan,
    EventTarget: TargetTiruan,
    setTimeout,
    clearTimeout,
  });
  runInContext(sumber, konteks);
  const kirim = (nama: string) => [...pendengar].filter(([n]) => n === nama).forEach(([, fn]) => fn());
  return { konteks, pendengar, lapisan, diklik, dicabut, url, kirim, Tautan: TautanTiruan, Target: TargetTiruan };
}

test("unduhan blob dibatalkan dan dititipkan ke lapisan hanya selama penyadap terpasang", () => {
  const h = halaman();
  const klikAsli = h.Tautan.prototype.click;
  const kirimAsli = h.Target.prototype.dispatchEvent;
  const blob = "blob:https://web.whatsapp.com/1";

  new h.Tautan(blob, true).click();
  assert.deepEqual(h.diklik, [blob]);

  h.kirim("app-tangkap-pasang");
  new h.Tautan("blob:https://web.whatsapp.com/2", "Laporan uji.pdf").click();
  assert.deepEqual(h.diklik, [blob]);
  assert.equal(h.lapisan.dataset.berkasUrl, "blob:https://web.whatsapp.com/2");
  // Nama file dari atribut download ikut dititipkan, untuk dicocokkan dengan nama di pesan.
  assert.equal(h.lapisan.dataset.berkasNama, "Laporan uji.pdf");
  // Tautan biasa dan blob tanpa atribut download tetap jalan seperti biasa.
  new h.Tautan("https://contoh.invalid/a", true).click();
  new h.Tautan("blob:https://web.whatsapp.com/3", false).click();
  assert.deepEqual(h.diklik, [blob, "https://contoh.invalid/a", "blob:https://web.whatsapp.com/3"]);
  // Unduhan kedua selagi ada titipan diteruskan, tidak ditelan; titipan pertama tetap.
  assert.equal(new h.Tautan("blob:https://web.whatsapp.com/4", true).dispatchEvent({ type: "click" }), true);
  new h.Tautan("blob:https://web.whatsapp.com/5", true).click();
  assert.equal(h.diklik.at(-1), "blob:https://web.whatsapp.com/5");
  assert.equal(h.lapisan.dataset.berkasUrl, "blob:https://web.whatsapp.com/2");
  // Blob yang dititipkan tidak dicabut sebelum dibaca; blob lain tetap dicabut.
  h.url.revokeObjectURL("blob:https://web.whatsapp.com/2");
  h.url.revokeObjectURL("blob:https://web.whatsapp.com/9");
  assert.deepEqual(h.dicabut, ["blob:https://web.whatsapp.com/9"]);

  h.kirim("app-tangkap-lepas");
  assert.equal(h.Tautan.prototype.click, klikAsli);
  assert.equal(h.Target.prototype.dispatchEvent, kirimAsli);
  assert.deepEqual(h.dicabut.sort(), ["blob:https://web.whatsapp.com/2", "blob:https://web.whatsapp.com/9"]);
  new h.Tautan(blob, true).click();
  assert.equal(h.diklik.at(-1), blob);
});

test("tanpa lapisan Bakase unduhan tidak ditelan", () => {
  const h = halaman({ adaLapisan: false });
  h.kirim("app-tangkap-pasang");
  new h.Tautan("blob:https://web.whatsapp.com/1", true).click();
  assert.deepEqual(h.diklik, ["blob:https://web.whatsapp.com/1"]);
  h.kirim("app-tangkap-lepas");
});

test("penangkap tidak dipasang dua kali di tab yang sama", () => {
  const h = halaman();
  const jumlah = h.pendengar.length;
  runInContext(sumber, h.konteks);
  assert.equal(h.pendengar.length, jumlah);
});

test("versi baru membuang penangkap lama walau sedang terpasang", () => {
  const h = halaman();
  const klikAsli = h.Tautan.prototype.click;
  const cabutAsli = h.url.revokeObjectURL;
  const jumlah = h.pendengar.length;
  h.kirim("app-tangkap-pasang");
  new h.Tautan("blob:https://web.whatsapp.com/1", true).click();
  assert.notEqual(h.Tautan.prototype.click, klikAsli);

  runInContext(versiBaru, h.konteks);
  // Penangkap lama dilepas: fungsi asli kembali, titipannya dicabut, pendengarnya diganti.
  assert.equal(h.Tautan.prototype.click, klikAsli);
  assert.equal(h.url.revokeObjectURL, cabutAsli);
  assert.deepEqual(h.dicabut, ["blob:https://web.whatsapp.com/1"]);
  assert.equal(h.pendengar.length, jumlah);

  delete h.lapisan.dataset.berkasUrl;
  h.kirim("app-tangkap-pasang");
  new h.Tautan("blob:https://web.whatsapp.com/2", true).click();
  assert.equal(h.lapisan.dataset.berkasUrl, "blob:https://web.whatsapp.com/2");
  h.kirim("app-tangkap-lepas");
  assert.equal(h.Tautan.prototype.click, klikAsli);
  assert.deepEqual(h.diklik, []);
});

test("pengganti dari pihak lain yang terpasang sesudahnya tidak ditimpa saat lepas", () => {
  const h = halaman();
  h.kirim("app-tangkap-pasang");
  const kami = h.Tautan.prototype.click;
  const lain = function (this: { href: string }) {
    return kami.call(this);
  };
  h.Tautan.prototype.click = lain;
  h.kirim("app-tangkap-lepas");
  assert.equal(h.Tautan.prototype.click, lain);
  // Pengganti kami masih di rantai, tapi sesudah lepas meneruskan semuanya.
  new h.Tautan("blob:https://web.whatsapp.com/1", true).click();
  assert.deepEqual(h.diklik, ["blob:https://web.whatsapp.com/1"]);
});
