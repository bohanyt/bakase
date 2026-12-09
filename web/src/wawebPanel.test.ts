import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { createContext, runInContext } from "node:vm";

const sumber = readFileSync(new URL("../../extension/panel.js", import.meta.url), "utf8");

for (const tahap of ["mencari tab", "memasang lapisan"]) {
  test(`batal saat ${tahap} menghentikan permintaan sebelum chat dibaca`, async () => {
    let lanjut!: () => void;
    let mulai!: () => void;
    const ditahan = new Promise<void>((resolve) => { lanjut = resolve; });
    const siap = new Promise<void>((resolve) => { mulai = resolve; });
    const keluar: { type: string; kode?: string }[] = [];
    const fungsi: string[] = [];
    const tunggu = async () => {
      mulai();
      await ditahan;
    };
    let panelDibuka = false;
    const konteks = createContext({
      URL,
      crypto,
      setInterval,
      clearInterval,
      window: { addEventListener() {} },
      document: {
        addEventListener() {},
        getElementById: () => ({ addEventListener() {}, contentWindow: { postMessage: (data: typeof keluar[number]) => keluar.push(data) } }),
      },
      chrome: {
        runtime: { getManifest: () => ({ version: "0.0.0" }), onMessage: { addListener() {} } },
        tabs: { query: async () => {
          if (panelDibuka && tahap === "mencari tab") await tunggu();
          panelDibuka = true;
          return [{ url: "https://web.whatsapp.com/", id: 7 }];
        } },
        scripting: { executeScript: async ({ args }: { args?: string[] }) => {
          const nama = args?.[0];
          if (nama) fungsi.push(nama);
          if (nama === "pasangLapisan" && tahap === "memasang lapisan") await tunggu();
          return [{ result: { gambar: [], pesan: [] } }];
        } },
      },
    });
    const { tarikWa, batalWa } = runInContext(sumber + "\n;({ tarikWa, batalWa });", konteks);
    const tarik = tarikWa({ id: "uji", chats: ["Chat uji"] });
    await siap;
    await batalWa({ id: "uji" });
    lanjut();
    await tarik;
    assert.deepEqual(keluar.map(({ type, kode }) => [type, kode]), [["app:wa-gagal", "batal"]]);
    assert.deepEqual(fungsi, tahap === "mencari tab" ? [] : ["pasangLapisan", "lepasLapisan"]);
  });
}
