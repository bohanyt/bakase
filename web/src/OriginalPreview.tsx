import { CaretLeftIcon, CaretRightIcon, MinusIcon, PlusIcon } from "@phosphor-icons/react";
import { Fragment, useContext, useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import type { PDFDocumentLoadingTask, PDFDocumentProxy, PDFPageProxy } from "pdfjs-dist";
import { api } from "./api";
import { JEDA_GERAKAN_MS, ZOOM_MAKS, ZOOM_MIN, geserJangkar, jangkar, jarakRoda, langkahZoom, rodaZoom, type Jangkar } from "./mediaZoom";
import { kepadatanTajam, perluRenderUlang, sapuan } from "./pdfTajam";
import { isMissingPreviewAsset } from "./previewAsset";
import { ReloadAppContext } from "./previewContext";
import "./OriginalPreview.css";

const PAGE_WIDTH = 720;

type Pager = { page: number; total: number; move: (page: number) => void };

export function MediaViewer({ pager, waiting, wheelZoom = true, note, onScroll, onFit, children }: {
  pager?: Pager;
  waiting: boolean;
  /** Ctrl + scroll di atas halaman untuk zoom. Mati untuk isi di dalam iframe (Word, PowerPoint):
   * scroll di atas iframe tidak sampai ke sini, jadi hanya tepinya yang ikut. */
  wheelZoom?: boolean;
  note?: ReactNode;
  onScroll?: () => void;
  onFit?: () => void;
  children: ReactNode;
}) {
  const [zoom, setZoom] = useState(100);
  const viewport = useRef<HTMLDivElement>(null);
  const media = useRef<HTMLDivElement>(null);
  // Zoom terbaru untuk listener scroll, termasuk yang belum sempat dirender. Diubah di setiap
  // tempat yang mengubah zoom.
  const zoomNow = useRef(zoom);
  const waitingNow = useRef(waiting);
  // Titik di bawah kursor saat Ctrl + scroll, sampai zoom `target` dirender. Tombol zoom
  // membuangnya, supaya tidak ikut menggeser.
  const anchor = useRef<{ target: number; point: Jangkar } | null>(null);

  useLayoutEffect(() => {
    waitingNow.current = waiting;
  }, [waiting]);

  function zoomTo(next: number) {
    anchor.current = null;
    zoomNow.current = next;
    setZoom(next);
  }

  // Ctrl + scroll (juga pinch touchpad) di atas halaman mengubah zoom halaman, bukan zoom browser.
  // Listener biasa karena React memasang onWheel sebagai pasif, jadi tidak bisa dicegah.
  useEffect(() => {
    const el = viewport.current;
    if (!el || !wheelZoom) return;
    let sisa = 0;
    let terakhir = -Infinity;
    const onWheel = (event: WheelEvent) => {
      if (!event.ctrlKey || !event.deltaY) return;
      event.preventDefault();
      if (waitingNow.current) return;
      if (event.timeStamp - terakhir > JEDA_GERAKAN_MS) sisa = 0;
      terakhir = event.timeStamp;
      const roda = rodaZoom(sisa, jarakRoda(event.deltaY, event.deltaMode));
      sisa = roda.sisa;
      const now = zoomNow.current;
      const next = langkahZoom(now, roda.langkah);
      const box = media.current?.getBoundingClientRect();
      if (next === now || !box?.width || !box.height) return;
      zoomNow.current = next;
      // Titik dari zoom yang sudah dirender tetap berlaku; yang lebih baru menunggu renderannya.
      anchor.current = { target: next, point: anchor.current?.point ?? jangkar(event.clientX, event.clientY, box) };
      setZoom(next);
    };
    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [wheelZoom]);

  useLayoutEffect(() => {
    const el = viewport.current;
    const pending = anchor.current;
    const box = media.current?.getBoundingClientRect();
    if (!el || !pending || !box) return;
    // Zoom di antaranya juga dijaga titiknya; jangkar selesai saat targetnya dirender.
    if (pending.target === zoom) anchor.current = null;
    const { dx, dy } = geserJangkar(pending.point, box);
    el.scrollLeft += dx;
    el.scrollTop += dy;
  }, [zoom]);

  function move(page: number) {
    pager?.move(page);
    viewport.current?.scrollTo(0, 0);
  }

  return (
    <div className="original-viewer" role="region" aria-label="Tampilan sumber">
      <div className="original-toolbar">
        {pager && (
          <div className="original-pager">
            <button type="button" className="icon-btn" aria-label="Halaman sebelumnya" title="Halaman sebelumnya"
              disabled={waiting || pager.page <= 1} onClick={() => move(pager.page - 1)}>
              <CaretLeftIcon size={16} />
            </button>
            <span aria-live="polite">hal. {pager.page} / {pager.total || "…"}</span>
            <button type="button" className="icon-btn" aria-label="Halaman berikutnya" title="Halaman berikutnya"
              disabled={waiting || pager.page >= pager.total} onClick={() => move(pager.page + 1)}>
              <CaretRightIcon size={16} />
            </button>
          </div>
        )}
        <div className="original-zoom" role="group" aria-label="Ukuran tampilan">
          <button type="button" className="text-btn" aria-pressed={zoom === 100} disabled={waiting} onClick={() => {
            zoomTo(100);
            if (viewport.current) viewport.current.scrollLeft = 0;
            onFit?.();
          }}>Pas lebar</button>
          <button type="button" className="icon-btn" aria-label="Perkecil" title="Perkecil"
            disabled={waiting || zoom <= ZOOM_MIN} onClick={() => zoomTo(langkahZoom(zoom, -1))}>
            <MinusIcon size={16} />
          </button>
          <span aria-live="polite">{zoom}%</span>
          <button type="button" className="icon-btn" aria-label="Perbesar" title="Perbesar"
            disabled={waiting || zoom >= ZOOM_MAKS} onClick={() => zoomTo(langkahZoom(zoom, 1))}>
            <PlusIcon size={16} />
          </button>
        </div>
      </div>
      {note}
      <div className="original-viewport" ref={viewport} tabIndex={0} aria-label="Area halaman" aria-busy={waiting}
        onScrollCapture={onScroll} onWheelCapture={onScroll} onTouchMoveCapture={onScroll}>
        <div className="original-stage">
          <div className="original-media" ref={media} style={{ width: `${zoom}%` }}>{children}</div>
        </div>
      </div>
    </div>
  );
}

function PreviewFailure({ retry, asset }: { retry: () => void; asset?: boolean }) {
  const reloadApp = useContext(ReloadAppContext);
  return (
    <p className="preview-note original-failure">
      <span role="status">{asset ? "Pemuat PDF belum bisa dimuat." : "Halaman belum bisa dimuat."}</span>
      <button type="button" onClick={asset ? reloadApp : retry}>
        {asset ? "Muat ulang aplikasi" : "Coba lagi"}
      </button>
    </p>
  );
}

type Pdf = { document: PDFDocumentProxy; api: typeof import("./pdfPage") };
type Drawn = { page: PDFPageProxy; viewport: ReturnType<PDFPageProxy["getViewport"]>; density: number };
type Failure = "page" | "asset" | null;
type TextChunks = { chunks: { page: number | null; text: string }[] };

function PdfPaper({ pdf, page, excerpt, quoteSource, ready, aspect, setAspect, setReady, fail, onShown }: {
  pdf: Pdf | null;
  page: number;
  excerpt?: string;
  quoteSource: string;
  ready: boolean;
  aspect?: number;
  setAspect: (ratio: number) => void;
  setReady: (value: boolean) => void;
  fail: (value: Failure) => void;
  onShown: () => void;
}) {
  const frame = useRef<HTMLDivElement>(null);
  const sheet = useRef<HTMLDivElement>(null);
  const canvas = useRef<HTMLCanvasElement>(null);
  const layer = useRef<HTMLDivElement>(null);
  const sharp = useRef<HTMLDivElement>(null);
  // Gambar pertama yang sudah selesai, untuk lapisan tajam. Dikosongkan begitu dokumennya diganti
  // atau dimuat ulang, supaya halaman yang sudah dihancurkan tidak dirender lagi.
  const [drawn, setDrawn] = useState<Drawn | null>(null);
  // Lapisan tajam yang sedang terpasang: dari gambar pertama yang mana, dan kepadatannya.
  const installed = useRef<{ from: Drawn; density: number } | null>(null);
  // Skala tampil halaman (lebar tampil / 720), diperbarui setelah ukurannya berhenti berubah.
  const [scale, setScale] = useState(0);
  // Kepadatan layar; berubah saat browser di-zoom (Ctrl +/-) atau jendela pindah monitor.
  const [dpr, setDpr] = useState(() => window.devicePixelRatio || 1);

  useEffect(() => {
    const media = window.matchMedia(`(resolution: ${dpr}dppx)`);
    const change = () => setDpr(window.devicePixelRatio || 1);
    media.addEventListener("change", change);
    return () => media.removeEventListener("change", change);
  }, [dpr]);

  useEffect(() => {
    // Kanvas lapisan tajam bisa sampai ±64 MB; dilepas saat pindah halaman atau preview ditutup.
    const holder = sharp.current;
    return () => {
      if (holder) release(holder);
    };
  }, []);

  useLayoutEffect(() => {
    const outer = frame.current;
    const inner = sheet.current;
    if (!outer || !inner || !aspect) return;
    let settle: number | undefined;
    const fit = ({ width, height }: { width: number; height: number }, first = false) => {
      const zoom = Math.min(width, height * aspect) / PAGE_WIDTH;
      inner.style.zoom = String(zoom);
      window.clearTimeout(settle);
      if (first) setScale(zoom);
      else settle = window.setTimeout(() => setScale(zoom), 200);
    };
    fit(outer.getBoundingClientRect(), true);
    const observer = new ResizeObserver(([entry]) => fit(entry.contentRect));
    observer.observe(outer);
    return () => {
      observer.disconnect();
      window.clearTimeout(settle);
    };
  }, [aspect]);

  useEffect(() => {
    const bitmap = canvas.current;
    const text = layer.current;
    if (!pdf || !bitmap || !text) return;
    let stale = false;
    let task: ReturnType<Pdf["api"]["drawPdfPage"]> | undefined;
    let clearMark: (() => void) | undefined;
    void (async () => {
      try {
        const original = await pdf.document.getPage(page);
        if (stale) return;
        const natural = original.getViewport({ scale: 1 });
        const viewport = original.getViewport({ scale: PAGE_WIDTH / natural.width });
        setAspect(viewport.width / viewport.height);
        task = pdf.api.drawPdfPage(original, viewport, bitmap, text);
        await task.done;
        if (stale) return;
        setDrawn({ page: original, viewport, density: bitmap.width / viewport.width });
        if (excerpt) clearMark = pdf.api.markPdfCitation(task.layer, excerpt);
        setReady(true);
      } catch {
        if (!stale) fail("page");
      }
    })();
    return () => {
      stale = true;
      task?.cancel();
      setDrawn(null);
      clearMark?.();
      if (text.contains(window.getSelection()?.anchorNode ?? null)) window.getSelection()?.removeAllRanges();
    };
  }, [pdf, page, excerpt, setAspect, setReady, fail]);

  // Lapisan tajam: gambar pertama dibuat cepat untuk lebar 720 px. Kalau halamannya tampil dengan
  // ukuran lain, halaman dirender ulang tepat seukuran tampilnya di kanvas terpisah lalu dipasang
  // di atasnya.
  // Pemasangan pertama menyapu dari atas ke bawah, kecuali datang sangat cepat; berikutnya (zoom,
  // panel dilebarkan) langsung diganti.
  useEffect(() => {
    const holder = sharp.current;
    if (!pdf || !ready || !holder || !drawn || !scale || drawn.page.destroyed) return;
    const { page: original, viewport } = drawn;
    // Kesempatan pertama halaman ini; zoom dan ubah ukuran sesudahnya tidak menyapu lagi, juga
    // kalau kesempatan pertama ternyata tidak butuh lapisan tajam.
    const first = holder.dataset.scan === undefined;
    const density = kepadatanTajam(viewport.width, viewport.height, scale, dpr, drawn.density);
    if (density === null) {
      release(holder);
      installed.current = null;
      if (first) holder.dataset.scan = "false";
      return;
    }
    const now = installed.current;
    if (now?.from === drawn && !perluRenderUlang(density, now.density)) return;
    let stale = false;
    let placed = false;
    const started = performance.now();
    const next = document.createElement("canvas");
    let task: ReturnType<Pdf["api"]["drawPdfBitmap"]>;
    try {
      task = pdf.api.drawPdfBitmap(original, viewport, next, density);
    } catch {
      // Gambar pertama tetap tampil kalau lapisan tajam gagal.
      return;
    }
    task.done.then(() => {
      if (stale) return;
      release(holder);
      holder.append(next);
      placed = true;
      installed.current = { from: drawn, density };
      if (first) holder.dataset.scan = String(sapuan(performance.now() - started));
    }, () => {});
    return () => {
      stale = true;
      task.cancel();
      if (!placed) next.width = next.height = 0;
    };
  }, [pdf, ready, drawn, scale, dpr]);

  return (
    <div className="original-paper" ref={frame} inert={!ready}
      onTransitionEnd={(event) => {
        if (ready && event.target === event.currentTarget && event.propertyName === "opacity") onShown();
      }}>
      <div className="original-sheet" ref={sheet} style={{ width: PAGE_WIDTH }}>
        <canvas ref={canvas} aria-label={`Halaman ${page}`} role="img" />
        <div ref={sharp} className="pdf-sharp" aria-hidden="true" onAnimationEnd={(event) => {
          // Sapuan selesai: lepas mask-nya supaya pergantian berikutnya tidak lewat mask.
          if (event.animationName === "pdf-scan") event.currentTarget.dataset.scan = "selesai";
        }} />
        <div ref={layer} className="pdf-text-layer" data-quote-source={quoteSource} />
      </div>
    </div>
  );
}

/** Melepas kanvas lapisan tajam; lebar nol membebaskan memorinya segera. */
function release(holder: HTMLElement) {
  for (const old of holder.querySelectorAll("canvas")) old.width = old.height = 0;
  holder.replaceChildren();
}

export function PdfPreview({ docId, initialPage, pageCount, excerpt, pageTexts, documentText, title, failureFallback }: {
  docId: number;
  initialPage: number;
  pageCount: number;
  excerpt?: string;
  pageTexts?: ReadonlyMap<number | null, string>;
  documentText?: string;
  title: string;
  failureFallback?: ReactNode;
}) {
  const [page, setPage] = useState(initialPage);
  const [attempt, setAttempt] = useState(0);
  const [pdf, setPdf] = useState<Pdf | null>(null);
  const [failure, setFailure] = useState<Failure>(null);
  const [ready, setReady] = useState(false);
  const [aspect, setAspect] = useState<number>();
  const [frameAspect, setFrameAspect] = useState<number>();
  const [total, setTotal] = useState(pageCount);
  const [missingCitation, setMissingCitation] = useState(false);
  const [fallback, setFallback] = useState<{ page: number; text: string }>();
  const [unpagedFallback, setUnpagedFallback] = useState("");
  const scrolled = useRef(false);
  const shown = useRef(false);
  const excerptRegion = useRef<HTMLDivElement>(null);
  const citation = !missingCitation && page === initialPage ? excerpt : undefined;
  const indexedText = citation || pageTexts?.get(page);
  const pageText = indexedText || (fallback?.page === page ? fallback.text : undefined);
  const generalText = documentText || pageTexts?.get(null) || unpagedFallback;
  const showingGeneral = !!(failure && !pageText && generalText);
  const loadingText = showingGeneral ? generalText : pageText;
  const quoteSource = showingGeneral ? title : `${title} · hal. ${page}`;

  useEffect(() => {
    let stale = false;
    let task: PDFDocumentLoadingTask | undefined;
    const controller = new AbortController();
    const stop = () => {
      controller.abort();
      void task?.destroy().catch(() => {});
      task = undefined;
    };
    const failSession = (reason: Failure) => {
      if (stale) return;
      stale = true;
      stop();
      setPdf(null);
      setReady(false);
      setFailure(reason);
    };
    void (async () => {
      try {
        const api = await import("./pdfPage").catch(async (error: unknown) => {
          failSession(await isMissingPreviewAsset(error, controller.signal) ? "asset" : "page");
          return null;
        });
        if (!api || stale) return;
        task = await api.openPdf(`/api/documents/${docId}/file`, controller, () => failSession("page"));
        if (stale) {
          stop();
          return;
        }
        const document = await task.promise;
        if (stale || controller.signal.aborted) return;
        setMissingCitation(initialPage > document.numPages);
        setPage((current) => current > document.numPages ? 1 : current);
        setTotal(document.numPages);
        setPdf({ document, api });
      } catch {
        failSession("page");
      }
    })();
    return () => {
      stale = true;
      stop();
    };
  }, [docId, attempt, initialPage]);

  useEffect(() => {
    if (!failure || failureFallback || pageText || generalText) return;
    let stale = false;
    const url = `/api/documents/${docId}/chunks`;
    void (async () => {
      const result = await api<TextChunks>(`${url}?page=${page}`).catch(() => null);
      if (stale) return;
      const text = result?.chunks.map((chunk) => chunk.text).join("\n\n");
      if (text) setFallback({ page, text });
      else {
        const document = await api<TextChunks>(url).catch(() => null);
        if (!stale && document) setUnpagedFallback(document.chunks.filter((chunk) => chunk.page === null).map((chunk) => chunk.text).join("\n\n"));
      }
    })();
    return () => { stale = true; };
  }, [docId, page, failure, failureFallback, pageText, generalText]);

  useEffect(() => {
    const selection = window.getSelection();
    if (ready && excerptRegion.current?.contains(selection?.anchorNode ?? null)) selection?.removeAllRanges();
    if (ready && window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      shown.current = true;
      if (!scrolled.current) setFrameAspect(aspect);
    }
  }, [ready, aspect]);

  function retry() {
    setPdf(null);
    setReady(false);
    setFailure(null);
    shown.current = false;
    scrolled.current = false;
    setAttempt((current) => current + 1);
  }

  function move(next: number) {
    setReady(false);
    setFailure(null);
    shown.current = false;
    scrolled.current = false;
    setPage(next);
    if (!pdf) retry();
  }

  return (
    <MediaViewer waiting={!ready && !failure} pager={{ page, total, move }}
      onScroll={() => { scrolled.current = true; }} onFit={() => { if (shown.current) setFrameAspect(aspect); }}
      note={<>
        {missingCitation && <p className="preview-note original-notice" role="status">Halaman kutipan sudah tidak ada.</p>}
        {failure && <PreviewFailure retry={retry} asset={failure === "asset"} />}
      </>}>
      {failure && failureFallback ? failureFallback : <div className="original-stack" data-ready={ready} style={{ aspectRatio: frameAspect }}>
        <div className="original-excerpt" ref={excerptRegion} inert={ready || !loadingText}>
          {showingGeneral && <p className="original-text-label">Teks dokumen</p>}
          <div data-quote-source={quoteSource}>
            {!failure && citation && loadingText ? loadingText.split("\n").map((line, i) => (
              <Fragment key={i}>{i > 0 && "\n"}{line.trim() ? <mark>{line}</mark> : line}</Fragment>
            )) : loadingText}
          </div>
        </div>
        {!failure && <PdfPaper key={page} pdf={pdf} page={page} excerpt={citation} quoteSource={`${title} · hal. ${page}`}
          ready={ready} aspect={aspect} setAspect={setAspect} setReady={setReady} fail={setFailure} onShown={() => {
            shown.current = true;
            if (!scrolled.current) setFrameAspect(aspect);
          }} />}
      </div>}
    </MediaViewer>
  );
}

export function ImagePreview({ url, title, fallback }: { url: string; title: string; fallback?: ReactNode }) {
  const [state, setState] = useState<"waiting" | "ready" | "failed">("waiting");
  if (state === "failed") return <><PreviewFailure retry={() => setState("waiting")} />{fallback}</>;
  return (
    <MediaViewer waiting={state === "waiting"}>
      <img className="original-image" src={url} alt={title} draggable={false}
        onLoad={() => setState("ready")} onError={() => setState("failed")} />
    </MediaViewer>
  );
}
