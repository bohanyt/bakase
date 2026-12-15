import { ArrowSquareOutIcon, DownloadSimpleIcon } from "@phosphor-icons/react";
import { useEffect, useState } from "react";
import { Streamdown, type ControlsConfig } from "streamdown";
import { api, ApiError } from "./api";
import { BlockedImage } from "./BlockedImage";
import { CC_BY_LICENSE, CHUNK_GONE, isSourceImage, pdfCitationNote, referenceNote, showPdfAfterChunkError, sourcePreviewPage, sourcePreviewText, statusNote, type DocumentItem } from "./documents";
import { FileIcon } from "./FileIcon";
import { ImageSourceThumb } from "./ImageGallery";
import { DOCUMENT_REMARK_PLUGINS } from "./markdownText";
import { PreviewPanel } from "./FilePreview";
import { kindLabel, placeLabel, sourceName, type SourceRef } from "./messages";
import { isOfficeKind } from "./officeFrame";
import { OfficePreview } from "./OfficePreview";
import { ImagePreview, PdfPreview } from "./OriginalPreview";

type Chunk = {
  page: number | null;
  text: string;
  document: Pick<DocumentItem, "pages" | "status" | "sheet_count">;
  /** Halaman Microsoft Learn untuk docs resmi Business Central. */
  tautan?: string | null;
  /** Potongan dari sumber rujukan (docs resmi), perlu atribusi CC BY. */
  rujukan?: boolean;
};

/** Spreadsheet dan dokumen Office dibaca sebagai markdown (tabel, judul). */
const MARKDOWN_KINDS = new Set(["xlsx", "xls", "xlsm", "docx", "doc", "pptx", "ppt", "md"]);
const PREVIEW_COMPONENTS = { img: BlockedImage };
const PREVIEW_CONTROLS: ControlsConfig = { table: false, code: false, mermaid: false };

const TABLE_SEPARATOR = /^\s*\|?\s*:?-{3,}:?\s*(\|\s*:?-{3,}:?\s*)*\|?\s*$/;

/** PDF, teks, dan hasil bacaan foto: format markdown (tebal, daftar, tabel) ditampilkan, dan
 * setiap baris asli tetap jadi baris baru. Baris tabel markdown (blok baris `|` yang memuat
 * baris pemisah `|---|`) tidak diberi jeda supaya tabelnya utuh. */
function keepLines(text: string): string {
  const lines = text.split("\n");
  const inTable = new Array<boolean>(lines.length).fill(false);
  lines.forEach((line, i) => {
    if (!TABLE_SEPARATOR.test(line) || !line.includes("-")) return;
    let start = i;
    while (start > 0 && lines[start - 1].trimStart().startsWith("|")) start--;
    let end = i;
    while (end + 1 < lines.length && lines[end + 1].trimStart().startsWith("|")) end++;
    for (let j = start; j <= end; j++) inTable[j] = true;
  });
  return lines.map((line, i) => (line.trim() === "" || inTable[i] ? line : `${line}  `)).join("\n");
}

/** Teks satu potongan dokumen, dengan format markdown yang aman. */
export function ChunkText({ kind, text }: { kind: string; text: string }) {
  return (
    <div className="md">
      <Streamdown
        mode="static"
        tableMaxHeight="none"
        components={PREVIEW_COMPONENTS}
        // Isi dokumen tidak pernah dibaca sebagai HTML: `<Review-01>` tetap tampil apa adanya.
        remarkPlugins={DOCUMENT_REMARK_PLUGINS}
        controls={PREVIEW_CONTROLS}
      >
        {MARKDOWN_KINDS.has(kind) ? text : keepLines(text)}
      </Streamdown>
    </div>
  );
}

/** Tombol ke halaman Microsoft Learn untuk docs resmi Business Central. */
export function LearnAction({ href, title }: { href: string; title: string }) {
  return (
    <a className="icon-btn" href={href} target="_blank" rel="noopener noreferrer"
      aria-label={`Buka ${title} di Microsoft Learn`} title="Buka di Microsoft Learn">
      <ArrowSquareOutIcon size={18} />
    </a>
  );
}

/** Atribusi CC BY 4.0 untuk isi sumber rujukan, dengan tautan Learn kalau ada. */
export function ReferenceNote({ learn }: { learn: string | null }) {
  return (
    <>
      Disadur dan diringkas dari docs resmi Microsoft,{" "}
      <a href={CC_BY_LICENSE} target="_blank" rel="noopener noreferrer">CC BY 4.0</a>.
      {learn && (
        <>
          {" "}Isi lengkap dan terbaru ada di{" "}
          <a href={learn} target="_blank" rel="noopener noreferrer">Microsoft Learn</a>.
        </>
      )}
    </>
  );
}

/** Teks dokumen yang bisa diblok lalu dikutip: potongan sumber, atau isi lampiran dari user. */
export function DocumentText({ text, kind, quoteSource }: { text: string; kind: string; quoteSource: string }) {
  return (
    <div className="chunk-view" data-quote-source={quoteSource}>
      <ChunkText kind={kind} text={text} />
    </div>
  );
}

/** Panel kanan untuk dokumen yang dikutip jawaban. */
export function SourcePreview({
  source,
  originalPage,
  width,
  overlay,
  onClose,
}: {
  source: SourceRef;
  originalPage?: number;
  width: number | null;
  overlay: boolean;
  onClose: () => void;
}) {
  const [data, setData] = useState<Chunk | null>(null);
  const [error, setError] = useState<{ message: string; status: number | null } | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    if (source.image) return;
    let stale = false;
    api<Chunk>(`/api/documents/chunks/${encodeURIComponent(source.chunk_id)}`).then(
      (d) => {
        if (stale) return;
        setData(d);
        setError(null);
      },
      // Galat tanpa kode berasal dari browser (jaringan) dan pesannya berbahasa Inggris.
      (err) => !stale && setError(err instanceof ApiError
        ? { message: err.message, status: err.status }
        : { message: "Gagal memuat dokumen. Periksa koneksi, lalu coba lagi.", status: null }),
    );
    return () => {
      stale = true;
    };
  }, [source.chunk_id, source.image, attempt]);

  const title = sourceName(source);
  const page = originalPage ?? sourcePreviewPage(source.page, data?.page);
  const pdf = source.kind === "pdf" && (originalPage != null || source.image || data
    || (error && showPdfAfterChunkError(error.status) && source.doc_id > 0));
  const url = `/api/documents/${source.doc_id}/file`;
  const quoteSource = [title, placeLabel(source.kind, page)].filter(Boolean).join(" · ");
  const counted = data?.document;
  const reference = referenceNote(data?.rujukan, data?.tautan);
  const learn = reference?.learn;
  const subtitle = [
    kindLabel(source.kind),
    counted?.sheet_count ? counted.sheet_count + " sheet" : source.kind === "pdf" && counted?.pages ? counted.pages + " halaman" : "",
    source.source,
  ].filter(Boolean).join(" · ");
  const text = data?.text ? (
    <DocumentText text={sourcePreviewText(data.text, source.kind, data.document.status, data.document.sheet_count)}
      kind={source.kind} quoteSource={quoteSource} />
  ) : null;
  const thumbnail = source.image ? (
    <div className="source-image-location"><ImageSourceThumb source={source} /></div>
  ) : undefined;
  const chunkView = !data && !error ? (
    <div className="loading">Memuat potongan…</div>
  ) : error ? (
    <p className="preview-note original-failure">
      <span role="status">{error.message}</span>
      <button type="button" onClick={() => { setError(null); setAttempt((n) => n + 1); }}>Coba lagi</button>
    </p>
  ) : text ? (
    <>
      {text}
      <p className="preview-note">
        {reference ? <ReferenceNote learn={reference.learn} /> : "Ini potongan yang dibaca Bakase. Isi lengkapnya ada di dokumen asli."}
      </p>
    </>
  ) : data && <p className="doc-note">{statusNote(data.document.status)}</p>;

  return (
    <PreviewPanel
      title={title}
      titleHint={source.title}
      subtitle={subtitle}
      icon={<FileIcon kind={source.kind} size={22} />}
      actions={
        <>
          {learn && <LearnAction href={learn} title={title} />}
          <a className="icon-btn" href={url} download aria-label={`Unduh asli ${title}`} title="Unduh asli">
            <DownloadSimpleIcon size={18} />
          </a>
        </>
      }
      width={width}
      overlay={overlay}
      onClose={onClose}
    >
      {source.image && (
        <p className="source-meta">{[`Sumber ${source.source}`, kindLabel(source.kind), source.image.place].filter(Boolean).join(" · ")}</p>
      )}
      {pdf ? (
        <>
          {error && (
            <p className="preview-note original-failure">
              <span role="status">{pdfCitationNote(error.status, error.message)}</span>
              {/* Galat dibiarkan tampil sampai percobaan baru selesai, supaya PDF di bawahnya tidak dimuat ulang. */}
              {error.status !== CHUNK_GONE && (
                <button type="button" onClick={() => setAttempt((n) => n + 1)}>Coba lagi potongan</button>
              )}
            </p>
          )}
          <PdfPreview docId={source.doc_id} title={title} initialPage={page ?? 1} pageCount={data?.document.pages ?? 0}
            excerpt={data?.page != null && data.page === page ? data.text : undefined}
            documentText={data?.page === null ? data.text : undefined} failureFallback={thumbnail} />
        </>
      ) : thumbnail && originalPage == null ? thumbnail : isSourceImage(source.kind) ? (
        <ImagePreview url={url} title={title} fallback={text} />
      ) : isOfficeKind(source.kind) && source.doc_id > 0 ? (
        <OfficePreview url={url} kind={source.kind} title={title} slide={page} excerpt={data?.text} fallback={chunkView} />
      ) : chunkView}
    </PreviewPanel>
  );
}
