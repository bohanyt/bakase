import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";

// Semua font-size dan border-radius di CSS memakai token --fs-* / --radius-* dari :root di
// App.css. Nilai lain hanya boleh lewat daftar ini, dengan jenis, selector, dan alasannya.
const izin = [
  { jenis: "huruf", file: "App.css", selector: ":root", value: "15px", alasan: "dasar 1rem, sumber skala --fs-*" },
  { jenis: "huruf", file: "App.css", selector: ".welcome h1", value: "1.85rem", alasan: "judul sambutan chat kosong tidak berubah" },
  { jenis: "huruf", file: "App.css", selector: ".welcome h1", value: "1.5rem", alasan: "judul sambutan di layar sempit dan panel Edge" },
  { jenis: "huruf", file: "App.css", selector: ".auth-title", value: "clamp(2.3rem, 4.4vw, 3.6rem)", alasan: "judul besar login mengikuti lebar layar" },
  { jenis: "huruf", file: "App.css", selector: ".md code", value: "0.88em", alasan: "kode di dalam kalimat, relatif ke teksnya" },
  {
    jenis: "huruf",
    file: "pdfPage.css",
    selector: ".pdf-text-layer span",
    value: "calc(var(--total-scale-factor) * var(--min-font-size) * var(--font-height))",
    alasan: "ukuran lapisan teks dari pdf.js",
  },
  { jenis: "huruf", file: "theme-switch.css", selector: ".theme-switch", value: "14px", alasan: "satuan em ukuran tombol, tanpa teks terlihat" },
  { jenis: "radius", file: "theme-switch.css", selector: ".theme-switch__input", value: "0.75em", alasan: "bentuk tombol dalam em" },
  { jenis: "radius", file: "theme-switch.css", selector: ".theme-switch__part--3 ~ .theme-switch__part", value: "0.0625em", alasan: "sinar matahari dalam em" },
  { jenis: "radius", file: "App.css", selector: ".composer", value: "28px", alasan: "bentuk kotak ketik" },
  { jenis: "radius", file: "App.css", selector: ".bubble", value: "22px", alasan: "bentuk gelembung pesan user" },
  { jenis: "radius", file: "App.css", selector: ".guest-question", value: "18px", alasan: "gelembung pertanyaan tamu, peran sama dengan .bubble" },
  { jenis: "radius", file: "App.css", selector: ".auth-bubble", value: "16px 16px 16px 4px", alasan: "gelembung ilustrasi login dengan ekor" },
  { jenis: "radius", file: "App.css", selector: ".auth-visual", value: "28px", alasan: "panel ilustrasi login, sebesar kotak ketik" },
  { jenis: "radius", file: "App.css", selector: ".auth-visual", value: "22px", alasan: "panel ilustrasi login di layar sempit" },
  { jenis: "radius", file: "App.css", selector: "mark", value: "3px", alasan: "sorotan teks kecil" },
  { jenis: "radius", file: "OriginalPreview.css", selector: ".original-excerpt mark", value: "2px", alasan: "sorotan teks kecil" },
  { jenis: "radius", file: "App.css", selector: ".chart-keys i", value: "3px", alasan: "kotak warna legenda 10px" },
  { jenis: "radius", file: "App.css", selector: ".uc-bar", value: "4px 4px 0 0", alasan: "batang grafik, sama dengan Chart.js" },
  { jenis: "radius", file: "App.css", selector: ".ms-logo", value: "2px", alasan: "alas logo Microsoft" },
];

type Deklarasi = { file: string; selector: string; prop: string; value: string; line: number };

const src = new URL("./", import.meta.url);
const files = readdirSync(src, { recursive: true, encoding: "utf8" })
  .map((f) => f.replaceAll("\\", "/"))
  .filter((f) => f.endsWith(".css") && !f.includes("node_modules/"));

function deklarasi(file: string, text: string): Deklarasi[] {
  const clean = text.replace(/\/\*[\s\S]*?\*\//g, (c) => c.replace(/[^\n]/g, " "));
  const hasil: Deklarasi[] = [];
  const stack: string[] = [];
  let start = 0;
  const ambil = (end: number) => {
    const m = /^(\s*)(-?-?[a-zA-Z][\w-]*)\s*:\s*([\s\S]+?)\s*$/.exec(clean.slice(start, end));
    // Nama properti tidak peka huruf besar dan awalan vendor (-webkit-border-radius) ikut diperiksa.
    const prop = m?.[2].startsWith("--") ? m[2] : m?.[2].toLowerCase().replace(/^-[a-z]+-/, "");
    if (m && prop && (/^(font|font-size|border(-[a-z]+)*-radius)$/.test(prop) || /^--(fs|radius)-/.test(prop))) {
      const selector = stack.filter((s) => !s.startsWith("@")).at(-1) ?? "";
      const line = clean.slice(0, start + m[1].length).split("\n").length;
      hasil.push({ file, selector, prop, value: m[3].replace(/\s*!important$/i, ""), line });
    }
  };
  for (let i = 0; i < clean.length; i++) {
    const ch = clean[i];
    if (ch === "{") {
      stack.push(clean.slice(start, i).trim().replace(/\s+/g, " "));
      start = i + 1;
    } else if (ch === "}" || ch === ";") {
      ambil(i);
      if (ch === "}") stack.pop();
      start = i + 1;
    }
  }
  return hasil;
}

const dibaca = files.flatMap((f) => deklarasi(f, readFileSync(new URL(f, src), "utf8")));
const semua = dibaca.filter((d) => !d.prop.startsWith("--"));
const definisi = dibaca.filter((d) => d.prop.startsWith("--"));
const jenis = (d: Deklarasi) => (d.prop === "font" || d.prop === "font-size" ? "huruf" : "radius");
const root = readFileSync(new URL("App.css", src), "utf8");
const fs = new Map([...root.matchAll(/--fs-(\d+):\s*([\d.]+)rem;/g)].map((m) => [m[1], Number(m[2])]));
const radius = new Map([...root.matchAll(/--radius-(\w+):\s*(\d+)px;/g)].map((m) => [m[1], Number(m[2])]));

function token(d: Deklarasi): boolean {
  if (d.prop === "font") return d.value === "inherit";
  if (d.prop === "font-size") {
    const m = /^var\(--fs-(\d+)\)$/.exec(d.value);
    return d.value === "inherit" || (m !== null && fs.has(m[1]));
  }
  return d.value.split(/\s+/).every((part) => {
    const m = /^var\(--radius-(\w+)\)$/.exec(part);
    return ["0", "50%", "inherit"].includes(part) || (m !== null && radius.has(m[1]));
  });
}

const diizinkan = (d: Deklarasi) =>
  izin.some((i) => i.jenis === jenis(d) && i.file === d.file && i.selector === d.selector && i.value === d.value);

test("token huruf sesuai ukuran px di namanya, dengan 1rem = 15px", () => {
  assert.deepEqual([...fs.keys()], ["12", "13", "15", "17", "20", "24"]);
  for (const [px, rem] of fs) assert.ok(Math.abs(rem * 15 - Number(px)) < 0.01, `--fs-${px}: ${rem}rem`);
  assert.deepEqual(Object.fromEntries(radius), { "6": 6, "10": 10, "14": 14, round: 999 });
});

test("pemindai CSS menemukan deklarasi, termasuk yang terakhir tanpa titik koma", () => {
  const contoh = deklarasi(
    "x.css",
    ".a { color: red; font-size: 13px }\n@media (x) { .b { border-radius: 2px } }\n.c { FONT-SIZE: 9px; -webkit-border-radius: 3px; --fs-13: 1px }",
  );
  assert.deepEqual(
    contoh.map((d) => [d.selector, d.prop, d.value]),
    [[".a", "font-size", "13px"], [".b", "border-radius", "2px"], [".c", "font-size", "9px"], [".c", "border-radius", "3px"], [".c", "--fs-13", "1px"]],
  );
  assert.ok(semua.length > 300, `hanya ${semua.length} deklarasi terbaca`);
});

test("font-size dan border-radius di CSS memakai token atau ada di daftar izin", () => {
  const salah = semua.filter((d) => !token(d) && !diizinkan(d));
  assert.deepEqual(
    salah.map((d) => `${d.file}:${d.line} ${d.selector} { ${d.prop}: ${d.value} }`),
    [],
    "pakai var(--fs-12|13|15|17|20|24) atau var(--radius-6|10|14|round), atau tambahkan ke daftar izin dengan alasannya",
  );
});

test("setiap entri daftar izin masih dipakai", () => {
  const basi = izin.filter((i) => !semua.some((d) => i.jenis === jenis(d) && i.file === d.file && i.selector === d.selector && i.value === d.value));
  assert.deepEqual(basi, []);
});

test("token hanya didefinisikan sekali, di :root App.css", () => {
  const luar = definisi.filter((d) => d.file !== "App.css" || d.selector !== ":root");
  assert.deepEqual(luar.map((d) => `${d.file}:${d.line} ${d.selector} { ${d.prop} }`), []);
  assert.equal(definisi.length, fs.size + radius.size);
});
