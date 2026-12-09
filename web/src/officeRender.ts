import { cleanAttribute, DROP_TAGS, MAX_UNZIPPED_BYTES, MAX_ZIP_ENTRIES } from "./officeFrame";
import { checkZip as checkZipLimits, OfficeFileError } from "./officeZip";

function checkZip(bytes: Uint8Array) {
  checkZipLimits(bytes, MAX_UNZIPPED_BYTES, MAX_ZIP_ENTRIES);
}

/** Hasil pembaca dibersihkan sebelum masuk bingkai: tanpa elemen aktif, tanpa event handler,
 * link hanya web/email/lompatan di dokumen, dan gambar hanya dari isi file. Bingkainya sendiri
 * sudah tanpa script; ini lapisan kedua. */
export function sanitize(root: Element | DocumentFragment) {
  const all = [...(root instanceof Element ? [root] : []), ...root.querySelectorAll("*")];
  for (const el of all) {
    const tag = el.localName.toLowerCase();
    if (DROP_TAGS.has(tag)) {
      el.remove();
      continue;
    }
    if (tag === "input") el.setAttribute("disabled", "");
    let newTab = false;
    for (const { name, value } of [...el.attributes]) {
      const action = cleanAttribute(tag, name, value);
      if (action === "keep") continue;
      if (action === "drop") {
        el.removeAttribute(name);
        continue;
      }
      el.setAttribute(name, action.set);
      newTab ||= action.newTab;
    }
    // Dipasang setelah semua atribut diproses: `target` bawaan file selalu dibuang.
    if (newTab) {
      el.setAttribute("target", "_blank");
      el.setAttribute("rel", "noopener noreferrer");
    }
  }
}

/** Isi bingkai: gaya untuk `<head>` dan isi untuk wadahnya, sudah milik dokumen bingkai.
 * `failed` berisi nomor slide yang gagal digambar. */
export type Rendered = { head: Node[]; body: Node[]; failed: number[] };

/** Word digambar per halaman seperti di Word. Elemen dibuat di halaman Bakase tapi tidak pernah
 * dipasang di sana; gambar memakai data: (bukan blob) supaya tidak ada URL yang tertinggal. */
export async function renderDocx(bytes: Uint8Array, frame: Document): Promise<Rendered> {
  checkZip(bytes);
  const { parseAsync, renderDocument } = await import("docx-preview");
  // AltChunk berisi HTML mentah dari file; tidak ditampilkan.
  const options = { useBase64URL: true, renderAltChunks: false };
  const nodes = await renderDocument(await parseAsync(bytes, options), options);
  const out: Rendered = { head: [], body: [], failed: [] };
  for (const node of nodes) {
    if (!(node instanceof Element)) continue;
    sanitize(node);
    (node.localName === "style" ? out.head : out.body).push(frame.adoptNode(node));
  }
  if (!out.body.some((node) => node instanceof Element && node.querySelector("section"))) throw new OfficeFileError("dokumen kosong");
  return out;
}

/** PowerPoint digambar sebagai HTML (teks tetap bisa diblok dan disalin), satu kotak per slide.
 * Lebar teks diukur di dalam bingkai, bukan di halaman Bakase, dan HTML yang diukur dibersihkan
 * dulu di `<template>` (isinya tidak memuat apa pun). */
export async function renderPptx(bytes: Uint8Array, frame: Document): Promise<Rendered> {
  checkZip(bytes);
  const { BASE_CSS, renderToHtml } = await import("@meshesha/pptxjs");
  const measure = frame.createElement("div");
  measure.className = "pptxjs pptxjs-measure";
  measure.style.cssText = "position:absolute;left:-10000px;top:0;visibility:hidden;white-space:nowrap;pointer-events:none";
  frame.body.append(measure);
  const template = frame.createElement("template");
  try {
    const result = await renderToHtml(bytes, {
      limits: { maxUncompressedSize: MAX_UNZIPPED_BYTES, maxEntries: MAX_ZIP_ENTRIES },
      mediaProcess: false,
      externalMedia: false,
      measureHtmlWidth: (html) => {
        template.innerHTML = html;
        sanitize(template.content);
        measure.replaceChildren(template.content);
        // Elemen ini milik dokumen bingkai, jadi `instanceof HTMLElement` halaman Bakase tidak berlaku.
        const first = measure.firstElementChild as HTMLElement | null;
        if (!first?.style) return 0;
        first.style.position = "absolute";
        first.style.whiteSpace = "nowrap";
        const width = first.getBoundingClientRect().width;
        measure.textContent = "";
        return width;
      },
    });
    const failed = result.slides.filter((slide) => slide.error).map((slide) => slide.number);
    if (!result.slides.length || failed.length === result.slides.length) throw new OfficeFileError("presentasi tidak bisa digambar");
    const style = frame.createElement("style");
    style.textContent = `${BASE_CSS}\n${result.css}`;
    const out: Rendered = { head: [style], body: [], failed };
    const parser = new DOMParser();
    for (const slide of result.slides) {
      const box = frame.createElement("div");
      box.className = "office-slide";
      box.dataset.slide = String(slide.number);
      box.style.width = `${result.width}px`;
      box.style.height = `${result.height}px`;
      if (slide.error) {
        const note = frame.createElement("p");
        note.className = "office-slide-error";
        note.textContent = `Slide ${slide.number} belum bisa ditampilkan. Unduh file untuk melihatnya.`;
        box.append(note);
      } else {
        const parsed = parser.parseFromString(`<body>${slide.html}</body>`, "text/html").body;
        sanitize(parsed);
        box.append(...[...parsed.childNodes].map((node) => frame.importNode(node, true)));
      }
      out.body.push(box);
    }
    return out;
  } finally {
    measure.remove();
  }
}
