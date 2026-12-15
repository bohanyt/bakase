import { useContext, useEffect, useRef, useState, type ReactNode } from "react";
import { excerptNeedle, findLoose, fitScale, frameShell, MAX_OFFICE_BYTES } from "./officeFrame";
import { OpeningNote } from "./OpeningNote";
import { progressShare, progressText, readWithProgress, type OpenProgress } from "./openProgress";
import { MediaViewer } from "./OriginalPreview";
import { isMissingPreviewAsset } from "./previewAsset";
import { ReloadAppContext } from "./previewContext";

type Failure = "file" | "big" | "asset" | "slide";

const SHELL = frameShell();

/** Kejadian di dalam bingkai yang dibutuhkan tombol Kutip di halaman Bakase. */
function forwardEvents(doc: Document) {
  const pointer = (event: PointerEvent) =>
    document.dispatchEvent(new PointerEvent(event.type, { pointerType: event.pointerType, bubbles: true }));
  doc.addEventListener("pointerdown", pointer, true);
  doc.addEventListener("pointerup", pointer, true);
  doc.addEventListener("pointercancel", pointer, true);
  doc.addEventListener("selectionchange", () => document.dispatchEvent(new Event("selectionchange")));
  doc.addEventListener("keydown", (event) => {
    if (event.key !== "Tab") return;
    const copy = new KeyboardEvent("keydown", {
      key: "Tab", shiftKey: event.shiftKey, altKey: event.altKey, ctrlKey: event.ctrlKey, metaKey: event.metaKey, cancelable: true,
    });
    document.dispatchEvent(copy);
    if (copy.defaultPrevented) event.preventDefault();
  });
}

/** Menggulir panel sampai `target` (elemen atau rentang di dalam bingkai) dekat tepi atas. */
function scrollIntoPanel(frame: HTMLIFrameElement, target: Element | Range) {
  const viewport = frame.closest(".original-viewport");
  if (!viewport) return;
  const top = frame.getBoundingClientRect().top - viewport.getBoundingClientRect().top + viewport.scrollTop;
  viewport.scrollTo({ top: Math.max(0, top + target.getBoundingClientRect().top - 24) });
}

/** Rentang teks di tampilan asli yang cocok dengan awal potongan yang dikutip. */
function excerptRange(doc: Document, root: HTMLElement, excerpt: string | undefined): Range | null {
  const needle = excerptNeedle(excerpt);
  if (!needle) return null;
  const walker = doc.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  const nodes: Text[] = [];
  let text = "";
  for (let node = walker.nextNode(); node; node = walker.nextNode()) {
    nodes.push(node as Text);
    text += (node as Text).data;
  }
  const hit = findLoose(text, needle);
  if (!hit) return null;
  const range = doc.createRange();
  let offset = 0;
  for (const node of nodes) {
    const end = offset + node.data.length;
    if (hit.start >= offset && hit.start < end) range.setStart(node, hit.start - offset);
    if (hit.end > offset && hit.end <= end) {
      range.setEnd(node, hit.end - offset);
      break;
    }
    offset = end;
  }
  return range;
}

/** Word dan PowerPoint ditampilkan seperti aslinya di bingkai tanpa script. Teksnya bisa diblok,
 * disalin ke Office, dan dikutip. Kalau gagal dibuka, `fallback` (teks hasil baca) yang tampil. */
export function OfficePreview({ url, kind, title, slide, excerpt, fallback }: {
  url: string;
  kind: "docx" | "pptx";
  title: string;
  /** Slide yang dikutip (PowerPoint). */
  slide?: number | null;
  /** Isi potongan yang dikutip (Word), untuk ditandai dan digulir ke sana. */
  excerpt?: string;
  fallback: ReactNode;
}) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [attempt, setAttempt] = useState(0);
  const [loaded, setLoaded] = useState(false);
  const [ready, setReady] = useState(false);
  const [failure, setFailure] = useState<Failure | null>(null);
  const [height, setHeight] = useState(0);
  const [failedSlides, setFailedSlides] = useState<number[]>([]);
  const [progress, setProgress] = useState<OpenProgress | null>(null);
  const reloadApp = useContext(ReloadAppContext);
  // Slide yang dikutip gagal digambar: teks potongannya lebih berguna daripada slide kosong.
  const shown: Failure | null = failure ?? (kind === "pptx" && slide && failedSlides.includes(slide) ? "slide" : null);

  useEffect(() => {
    const el = frame.current;
    const doc = el?.contentDocument;
    const root = doc?.getElementById("office-root");
    if (!loaded || !el || !doc || !root) return;
    let stale = false;
    const controller = new AbortController();
    const layout = () => {
      if (stale || !root.offsetWidth) return;
      const scale = fitScale(el.clientWidth, root.offsetWidth);
      root.style.transform = `scale(${scale})`;
      setHeight(Math.ceil(root.offsetHeight * scale));
    };
    const observer = new ResizeObserver(layout);
    const fail = (reason: Failure) => {
      if (!stale) setFailure(reason);
    };
    void (async () => {
      try {
        const response = await fetch(url, { credentials: "same-origin", signal: controller.signal });
        if (!response.ok || (Number(response.headers.get("content-length") ?? 0) || 0) > MAX_OFFICE_BYTES) {
          // Sisa isinya tidak dipakai: hentikan unduhannya.
          void response.body?.cancel();
          return fail(response.ok ? "big" : "file");
        }
        const total = Number(response.headers.get("content-length") ?? 0) || null;
        // Kemajuan dilaporkan per persen (atau per 256 KB kalau ukurannya tidak diketahui), supaya
        // panel tidak digambar ulang untuk setiap potongan kecil.
        let step = -1;
        const bytes = await readWithProgress(response, MAX_OFFICE_BYTES, (received) => {
          const next = total ? Math.floor((received / total) * 100) : Math.floor(received / (256 * 1024));
          if (stale || next === step) return;
          step = next;
          setProgress({ received, total, preparing: false });
        });
        if (bytes === null) return fail("big");
        if (stale) return;
        setProgress({ received: bytes.byteLength, total, preparing: true });
        const office = await import("./officeRender");
        if (stale) return;
        const rendered = kind === "docx" ? await office.renderDocx(bytes, doc) : await office.renderPptx(bytes, doc);
        if (stale) return;
        doc.head.append(...rendered.head);
        root.dataset.kind = kind;
        // Gaya dasar pptxjs hanya berlaku di dalam `.pptxjs`.
        root.classList.toggle("pptxjs", kind === "pptx");
        root.replaceChildren(...rendered.body);
        forwardEvents(doc);
        // Link daftar isi (`#bookmark`) di srcdoc menunjuk ke alamat Bakase; tanpa ini klik
        // mengganti isi bingkai. Panel yang digulir, karena bingkai tidak punya gulir sendiri.
        doc.addEventListener("click", (event) => {
          const link = (event.target as Element | null)?.closest?.('a[href^="#"]');
          if (!link) return;
          event.preventDefault();
          let id = link.getAttribute("href")!.slice(1);
          try {
            id = decodeURIComponent(id);
          } catch {
            /* nama bookmark apa adanya */
          }
          const target = doc.getElementById(id) ?? doc.getElementsByName(id)[0];
          if (target) scrollIntoPanel(el, target);
        });
        observer.observe(el);
        observer.observe(root);
        layout();
        setFailedSlides(rendered.failed);
        setReady(true);
      } catch (error) {
        // Setelah deploy, chunk pembuka versi lama bisa sudah terhapus: muat ulang aplikasi.
        fail(await isMissingPreviewAsset(error, controller.signal) ? "asset" : "file");
      }
    })();
    return () => {
      stale = true;
      controller.abort();
      observer.disconnect();
    };
  }, [loaded, url, kind]);

  // Setelah tinggi bingkai dipakai panel, gulir ke bagian yang dikutip dan tandai.
  useEffect(() => {
    const el = frame.current;
    const doc = el?.contentDocument;
    const root = doc?.getElementById("office-root");
    if (!ready || !el || !doc || !root) return;
    const win = el.contentWindow as (Window & typeof globalThis) | null;
    const range = kind === "docx" ? excerptRange(doc, root, excerpt) : null;
    const target = kind === "pptx" && slide ? root.querySelector(`[data-slide="${slide}"]`) : range;
    if (range && win?.CSS?.highlights && win.Highlight) win.CSS.highlights.set("kutipan", new win.Highlight(range));
    if (!target) return;
    const frameId = requestAnimationFrame(() => scrollIntoPanel(el, target));
    return () => {
      cancelAnimationFrame(frameId);
      win?.CSS?.highlights?.delete("kutipan");
    };
  }, [ready, kind, slide, excerpt]);

  // Bingkai tetap terpasang saat slide yang dikutip gagal (hanya disembunyikan), supaya kalau
  // nomor slide-nya berubah, isi yang sudah digambar langsung tampil lagi.
  const keepFrame = shown === null || shown === "slide";
  return (
    <>
      {shown && (
        <p className="preview-note original-failure">
          <span role="status">
            {shown === "big"
              ? "File ini terlalu besar untuk ditampilkan seperti aslinya. Unduh untuk membukanya."
              : shown === "slide" ? `Slide ${slide} belum bisa ditampilkan seperti aslinya.`
              : shown === "asset" ? "Pembuka dokumen belum bisa dimuat." : "Tampilan asli belum bisa dibuka."}
          </span>
          {(shown === "file" || shown === "asset") && (
            <button type="button" onClick={shown === "asset" ? reloadApp : () => {
              setFailure(null);
              setLoaded(false);
              setReady(false);
              setHeight(0);
              setFailedSlides([]);
              setProgress(null);
              setAttempt((n) => n + 1);
            }}>
              {shown === "asset" ? "Muat ulang aplikasi" : "Coba lagi"}
            </button>
          )}
        </p>
      )}
      {shown && fallback}
      {keepFrame && (
        <div className="office-viewer" hidden={shown === "slide"}>
          <MediaViewer waiting={!ready} wheelZoom={false} note={!ready && <OpeningNote text={progressText(progress)} share={progressShare(progress)} />}>
            <iframe
              key={attempt}
              ref={frame}
              className="office-frame"
              title={`Isi ${title}`}
              data-quote-source={title}
              // Tanpa allow-scripts: isi file tidak pernah menjalankan kode. allow-same-origin supaya
              // Bakase bisa menggambar ke dalamnya dan membaca teks yang diblok.
              sandbox="allow-same-origin allow-popups allow-popups-to-escape-sandbox"
              srcDoc={SHELL}
              style={{ height }}
              onLoad={() => setLoaded(true)}
            />
          </MediaViewer>
        </div>
      )}
    </>
  );
}
