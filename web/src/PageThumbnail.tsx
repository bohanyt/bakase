import { useEffect, useRef, useState } from "react";
import { placeLabel, sourceName, type SourceRef } from "./messages";
import { drawnPage, queuePage } from "./pageImages";

/** Lebar kolom jawaban terkecil yang masih nyaman dibagi dua. */
const MIN_COLUMN = 560;

/** Sesudah ini halaman dianggap gagal, supaya antreannya tetap jalan. */
const TIMEOUT_MS = 20_000;

function paint(canvas: HTMLCanvasElement, image: ImageBitmap) {
  canvas.width = image.width;
  canvas.height = image.height;
  canvas.getContext("2d")?.drawImage(image, 0, 0);
}

/** Digambar di canvas lepas supaya hasilnya sama tajam untuk ketiga tempat yang memakainya. */
async function renderPage(docId: number, page: number, controller: AbortController): Promise<ImageBitmap> {
  const timer = setTimeout(() => controller.abort(), TIMEOUT_MS);
  const stopped = new Promise<never>((_, reject) => {
    controller.signal.addEventListener("abort", () => reject(new Error("aborted")));
  });
  try {
    const { drawPdfThumbnail } = await import("./pdfPage");
    const canvas = document.createElement("canvas");
    await Promise.race([drawPdfThumbnail(`/api/documents/${docId}/file`, page, canvas, controller), stopped]);
    return await createImageBitmap(canvas);
  } finally {
    clearTimeout(timer);
  }
}

/** Gambar halaman yang dikutip di canvas. Dimuat saat canvas terlihat; kalau gagal, `failed`. */
function usePageCanvas({ doc_id: docId, page }: SourceRef) {
  const canvas = useRef<HTMLCanvasElement>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    const target = canvas.current;
    if (!target || page === null) return;
    const key = `${docId}:${page}`;
    const ready = drawnPage(key);
    if (ready) {
      paint(target, ready);
      return;
    }
    const controller = new AbortController();
    let mounted = true;
    const watcher = new IntersectionObserver(([entry]) => {
      if (!entry.isIntersecting) return;
      watcher.disconnect();
      queuePage(key, () => renderPage(docId, page, controller), () => mounted).then(
        (image) => {
          if (image && mounted) paint(target, image);
        },
        () => {
          if (mounted) setFailed(true);
        },
      );
    }, { rootMargin: "200px" });
    watcher.observe(target);
    return () => {
      mounted = false;
      watcher.disconnect();
      controller.abort();
    };
  }, [docId, page]);

  return { canvas, failed };
}

/** Halaman yang dikutip, di samping awal jawaban. Hilang saja kalau gagal dimuat. */
export function PageThumbnail({ source, onOpen }: { source: SourceRef; onOpen: (source: SourceRef) => void }) {
  const { canvas, failed } = usePageCanvas(source);

  // Kolom yang sempit (panel samping, preview terbuka, HP) tidak dibagi dua.
  const [wide, setWide] = useState(false);
  const probe = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!probe.current) return;
    const observer = new ResizeObserver(([entry]) => setWide(entry.contentRect.width >= MIN_COLUMN));
    observer.observe(probe.current);
    return () => observer.disconnect();
  }, []);

  if (failed) return null;
  const name = sourceName(source);
  const place = placeLabel(source.kind, source.page);
  return (
    <>
      <div ref={probe} aria-hidden="true" />
      <button type="button" className="page-thumb" hidden={!wide}
        aria-label={`Buka ${name}${place ? `, ${place}` : ""}`} onClick={() => onOpen(source)}>
        <span className="page-thumb-window" aria-hidden="true"><canvas ref={canvas} width={210} height={297} /></span>
        <span className="page-thumb-caption" aria-hidden="true">
          <span className="page-thumb-name">{name}</span>
          {place && <span className="page-thumb-place">{place}</span>}
        </span>
      </button>
    </>
  );
}

/** Halaman yang dikutip, di kartu sumber. Hilang saja kalau gagal dimuat. */
export function SourcePageImage({ source }: { source: SourceRef }) {
  const { canvas, failed } = usePageCanvas(source);
  if (failed) return null;
  return (
    <span className="source-pop-thumb" aria-hidden="true">
      <canvas ref={canvas} width={210} height={297} />
    </span>
  );
}
