/** Word dan PowerPoint yang dibuka sebagai tampilan aslinya. */
export const OFFICE_KINDS: ReadonlySet<string> = new Set(["docx", "pptx"]);

export function isOfficeKind(kind: string): kind is "docx" | "pptx" {
  return OFFICE_KINDS.has(kind);
}

/** Batas file yang dibuka di browser. Lampiran sendiri dibatasi 25 MB. */
export const MAX_OFFICE_BYTES = 40 * 1024 * 1024;
/** Batas isi zip setelah dibuka, supaya file kecil berisi data raksasa tidak membekukan tab. */
export const MAX_UNZIPPED_BYTES = 400 * 1024 * 1024;
export const MAX_ZIP_ENTRIES = 20_000;

/** Isi file dari kantor dianggap belum tentu aman: tanpa script (sandbox), tanpa memuat apa pun
 * dari luar, dan gambar hanya dari isi file itu sendiri. */
export const FRAME_CSP = "default-src 'none'; img-src data:; font-src data:; style-src 'unsafe-inline'";

/** Gaya dasar bingkai: kertas putih di atas latar panel, tanpa gulir sendiri (tinggi bingkai
 * mengikuti isinya, yang menggulir adalah panel). */
const FRAME_CSS = `
html, body { margin: 0; background: transparent; overflow: hidden; }
body { color-scheme: light; }
#office-root { width: max-content; transform-origin: 0 0; }
#office-root[data-kind="docx"] .docx-wrapper { background: transparent; padding: 0; gap: 16px; }
#office-root[data-kind="docx"] .docx-wrapper > section.docx { margin: 0; box-shadow: 0 2px 8px #0000001a; }
#office-root[data-kind="pptx"] { display: flex; flex-direction: column; gap: 16px; }
#office-root[data-kind="pptx"] > .office-slide { position: relative; overflow: hidden; background: #fff; box-shadow: 0 2px 8px #0000001a; }
#office-root[data-kind="pptx"] .slide { margin: 0; }
.office-slide-error { display: flex; height: 100%; margin: 0; align-items: center; justify-content: center; color: #5d5d5d; font: 28px sans-serif; }
::highlight(kutipan) { background: #fff1a8; }
`;

export function frameShell(): string {
  return `<!doctype html><html lang="id"><head><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="${FRAME_CSP}"><style>${FRAME_CSS}</style></head><body><div id="office-root"></div></body></html>`;
}

/** Link yang boleh tetap aktif: alamat web, email, dan lompatan di dalam dokumen. Skema lain
 * (`javascript:`, `file:`, `data:`, path relatif ke server) dibuang. */
export function safeLink(href: string | null): { href: string; external: boolean } | null {
  const value = href?.trim();
  if (!value) return null;
  if (value.startsWith("#")) return value.length > 1 ? { href: value, external: false } : null;
  let url: URL;
  try {
    url = new URL(value);
  } catch {
    return null;
  }
  if (url.protocol !== "http:" && url.protocol !== "https:" && url.protocol !== "mailto:") return null;
  return { href: url.href, external: true };
}

/** Sumber gambar yang boleh dipakai: hanya yang dibawa file itu sendiri. */
export function safeImage(src: string | null): boolean {
  const value = src?.trim().toLowerCase() ?? "";
  return value.startsWith("data:image/");
}

/** Elemen yang dibuang dari hasil pembaca: yang bisa menjalankan kode, memuat sesuatu, atau
 * mengubah atribut lain (animasi SVG). */
export const DROP_TAGS: ReadonlySet<string> = new Set([
  "script", "noscript", "template", "iframe", "frame", "frameset", "object", "embed", "applet", "portal",
  "link", "meta", "base", "form", "button", "textarea", "select", "video", "audio", "source", "track",
  "animate", "set", "animatemotion", "animatetransform", "dialog",
]);

const URL_ATTRS = new Set([
  "href", "xlink:href", "src", "srcset", "poster", "background", "action", "formaction", "data", "ping",
  "lowsrc", "dynsrc", "codebase", "cite", "longdesc", "usemap", "manifest",
]);
const IMAGE_TAGS = new Set(["img", "image", "feimage"]);

export type AttributeAction = "keep" | "drop" | { set: string; newTab: boolean };

/** Nasib satu atribut hasil pembaca: event handler dan URL berbahaya dibuang, link aman
 * dinormalkan, link keluar dibuka di tab baru. */
export function cleanAttribute(tag: string, name: string, value: string): AttributeAction {
  const lower = name.toLowerCase();
  if (lower.startsWith("on") || lower === "srcdoc" || lower === "formtarget" || lower === "target") return "drop";
  if (!URL_ATTRS.has(lower)) return "keep";
  if (IMAGE_TAGS.has(tag) && (lower === "src" || lower === "href" || lower === "xlink:href")) return safeImage(value) ? "keep" : "drop";
  if (lower !== "href" && lower !== "xlink:href") return "drop";
  if (tag === "use") return value.trim().startsWith("#") ? "keep" : "drop";
  const link = safeLink(value);
  return link ? { set: link.href, newTab: link.external && tag === "a" } : "drop";
}

/** Skala supaya isi selebar bingkai. */
export function fitScale(available: number, natural: number): number {
  if (!(available > 0) || !(natural > 0)) return 1;
  return Math.min(available / natural, 3);
}

/** Awal potongan yang dikutip, untuk dicari di tampilan asli: baris pertama yang berisi teks,
 * tanpa tanda markdown dari pembaca dokumen. */
export function excerptNeedle(text: string | undefined, length = 60): string {
  for (const raw of (text ?? "").split("\n")) {
    const line = normalizeText(raw.replace(/^\s*(?:#{1,6}\s+|[-*+]\s+|\d+[.)]\s+|>\s*)/, "").replace(/[*_`|]/g, " "));
    if (line.length >= 8 && /\p{L}/u.test(line)) return line.slice(0, length).trim();
  }
  return "";
}

export function normalizeText(text: string): string {
  return text.replace(/\s+/g, " ").trim().toLowerCase();
}

/** Posisi `needle` di gabungan teks tanpa memedulikan spasi dan huruf besar kecil. Word sering
 * memecah satu kata ke beberapa potongan teks, jadi spasi antarpotongan tidak bisa diandalkan.
 * Mengembalikan indeks di teks asli, atau null. */
export function findLoose(haystack: string, needle: string): { start: number; end: number } | null {
  const want = needle.replace(/\s+/g, "").toLowerCase();
  if (!want) return null;
  const map: number[] = [];
  let flat = "";
  for (let i = 0; i < haystack.length; i++) {
    const ch = haystack[i];
    if (/\s/.test(ch)) continue;
    flat += ch.toLowerCase();
    map.push(i);
  }
  const at = flat.indexOf(want);
  if (at < 0) return null;
  return { start: map[at], end: map[at + want.length - 1] + 1 };
}
