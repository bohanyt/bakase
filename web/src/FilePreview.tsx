import { DownloadSimpleIcon, XIcon } from "@phosphor-icons/react";
import { Fragment, useEffect, useState } from "react";
import { api } from "./api";
import { FileIcon } from "./FileIcon";
import { formatSize, kindLabel, type FileRef } from "./messages";
import { isImageKind } from "./attachment";
import { isOfficeKind } from "./officeFrame";
import { OfficePreview } from "./OfficePreview";
import { SheetPreview, WorkbookPreview, type XlsxSpec } from "./SheetPreview";
import { formatCell, type Cell } from "./sheetView";
import { DocumentText } from "./SourcePreview";

type Block =
  | { type: "heading"; level?: number; text: string }
  | { type: "paragraph"; text: string }
  | { type: "bullets"; items: string[] }
  | { type: "numbered"; items: string[] }
  | { type: "table"; columns: string[]; rows: Cell[][] }
  | { type: "page_break" };
type DocxSpec = { filename: string; title?: string | null; blocks: Block[] };

type Slide = { title: string } & (
  | { type: "title"; subtitle: string | null }
  | { type: "bullets"; items: string[] }
  | { type: "table"; columns: string[]; rows: Cell[][] }
  | { type: "chart"; chart_type: "bar" | "line" | "pie"; unit: string; categories: string[]; series: { name: string; values: number[] }[] }
);

type Preview = { name: string; kind: string; spec: unknown };

/** Baris tabel yang digambar; sisanya cukup dilihat di file aslinya. */
const MAX_ROWS = 500;

/** Teks dengan **tebal**; tanda yang tidak berpasangan dibiarkan apa adanya. */
function Rich({ text }: { text: string }) {
  const parts = text.split("**");
  if (parts.length % 2 === 0) return <>{text}</>;
  return (
    <>
      {parts.map((p, i) => (i % 2 === 1 ? <strong key={i}>{p}</strong> : <Fragment key={i}>{p}</Fragment>))}
    </>
  );
}

function DocPreview({ spec, fileName }: { spec: DocxSpec; fileName: string }) {
  return (
    <article className="doc-preview" data-quote-source={fileName}>
      {spec.title && <h1>{spec.title}</h1>}
      {(spec.blocks ?? []).map((block, i) => {
        switch (block.type) {
          case "heading": {
            const Tag = block.level === 1 ? "h2" : block.level === 3 ? "h4" : "h3";
            return <Tag key={i}>{block.text}</Tag>;
          }
          case "paragraph":
            return block.text.split("\n").map((line, j) => (
              <p key={`${i}-${j}`}>
                <Rich text={line} />
              </p>
            ));
          case "bullets":
            return (
              <ul key={i}>
                {block.items.map((t, j) => (
                  <li key={j}>
                    <Rich text={t} />
                  </li>
                ))}
              </ul>
            );
          case "numbered":
            return (
              <ol key={i}>
                {block.items.map((t, j) => (
                  <li key={j}>
                    <Rich text={t} />
                  </li>
                ))}
              </ol>
            );
          case "table":
            return <PreviewTable key={i} columns={block.columns} rows={block.rows} />;
          case "page_break":
            return <hr key={i} className="page-break" aria-label="Halaman baru" />;
          default:
            return null;
        }
      })}
    </article>
  );
}

function PreviewTable({ columns, rows }: { columns: string[]; rows: Cell[][] }) {
  return (
    <div className="doc-table-wrap">
      <table className="preview-table doc-table">
        <thead>
          <tr>{columns.map((column, index) => <th key={index} scope="col">{column}</th>)}</tr>
        </thead>
        <tbody>
          {rows.slice(0, MAX_ROWS).map((row, index) => (
            <tr key={index}>
              {columns.map((_, column) => <td key={column}>{formatCell(row[column] ?? null)}</td>)}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

const CHART_LABELS = { bar: "Grafik batang", line: "Grafik garis", pie: "Grafik pai" };

function SlideContent({ slide }: { slide: Slide }) {
  switch (slide.type) {
    case "title":
      return slide.subtitle && <p>{slide.subtitle}</p>;
    case "bullets":
      return <ul>{slide.items.map((item, i) => <li key={i}>{item}</li>)}</ul>;
    case "table":
      return <PreviewTable columns={slide.columns} rows={slide.rows} />;
    case "chart":
      return (
        <>
          <p>{CHART_LABELS[slide.chart_type]} · {slide.unit}</p>
          <ul>
            {slide.series.map((series, i) => (
              <li key={i}>
                <strong>{series.name}</strong>{" · "}
                {series.values.map((value, j) => `${slide.categories[j]} ${value.toString().replace(".", ",")}`).join(", ")}
              </li>
            ))}
          </ul>
        </>
      );
  }
}

function SlidePreview({ slides }: { slides: Slide[] }) {
  return (
    <div className="doc-preview">
      <ol className="slide-list" aria-label="Daftar slide">
        {slides.map((slide, index) => (
          <li key={index}>
            <h2>{slide.title}</h2>
            <SlideContent slide={slide} />
          </li>
        ))}
      </ol>
    </div>
  );
}

/** Kerangka panel kanan: judul dan keterangan, tombol aksi, tombol tutup, lalu isinya. */
export function PreviewPanel({
  title,
  titleHint = title,
  subtitle,
  icon,
  actions,
  width,
  overlay,
  onClose,
  children,
}: {
  title: string;
  titleHint?: string;
  /** Baris kedua kepala: jenis, jumlah sheet atau halaman, folder, tanggal. */
  subtitle?: string;
  icon: React.ReactNode;
  actions?: React.ReactNode;
  /** Lebar hasil tarikan pembatas; null berarti lebar bawaan. */
  width: number | null;
  /** Tampil penuh di atas chat karena ruangnya tidak cukup. */
  overlay: boolean;
  onClose: () => void;
  children: React.ReactNode;
}) {
  return (
    <aside
      className={`preview-panel${overlay ? " full" : ""}`}
      aria-label={`Preview ${title}`}
      style={width ? ({ "--preview-width": `${width}px` } as React.CSSProperties) : undefined}
    >
      <header className="preview-head">
        {icon}
        <span className="preview-heading">
          <span className="preview-title" title={titleHint}>
            {title}
          </span>
          {subtitle && <span className="preview-sub" title={subtitle}>{subtitle}</span>}
        </span>
        {actions}
        <button type="button" className="icon-btn" aria-label="Tutup preview" title="Tutup" onClick={onClose}>
          <XIcon size={18} />
        </button>
      </header>
      {children}
    </aside>
  );
}

/** Panel kanan: isi file buatan Bakase, digambar dari isi terstruktur yang dipakai membuat file. */
export function FilePreview({
  file,
  width,
  overlay,
  onClose,
}: {
  file: FileRef;
  /** Lebar hasil tarikan pembatas; null berarti lebar bawaan. */
  width: number | null;
  /** Tampil penuh di atas chat karena ruangnya tidak cukup. */
  overlay: boolean;
  onClose: () => void;
}) {
  const [data, setData] = useState<Preview | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let stale = false;
    api<Preview>(`/api/files/${file.id}/preview`).then(
      (d) => !stale && setData(d),
      (err) => !stale && setError(err instanceof Error ? err.message : "Gagal memuat preview."),
    );
    return () => {
      stale = true;
    };
  }, [file.id]);

  return (
    <PreviewPanel
      title={file.name}
      subtitle={[kindLabel(file.kind), formatSize(file.size)].join(" · ")}
      icon={<FileIcon kind={file.kind} size={22} />}
      actions={
        <a className="icon-btn" href={`/api/files/${file.id}`} download aria-label={`Unduh ${file.name}`} title="Unduh">
          <DownloadSimpleIcon size={18} />
        </a>
      }
      width={width}
      overlay={overlay}
      onClose={onClose}
    >
      {error && <p className="form-error">{error}</p>}
      {!data && !error && <div className="loading">Memuat preview…</div>}
      {data && <PreviewBody data={data} file={file} />}
    </PreviewPanel>
  );
}

/** Isi lampiran yang ditampilkan; sisanya cukup dibuka dari file aslinya. */
const MAX_TEXT = 60_000;
const textNumber = new Intl.NumberFormat("id-ID");

/** File buatan Bakase punya isi terstruktur (sheet atau blok). Lampiran dari user membawa
 * teks hasil baca server, dan lampiran Excel yang tidak terlalu besar juga sel per sheet.
 * Word dan PowerPoint ditampilkan seperti aslinya; isi terstruktur atau teksnya jadi cadangan. */
function PreviewBody({ data, file, original = true }: { data: Preview; file: FileRef; original?: boolean }) {
  if (original && isOfficeKind(data.kind)) {
    return (
      <OfficePreview url={`/api/files/${file.id}`} kind={data.kind} title={file.name}
        fallback={<PreviewBody data={data} file={file} original={false} />} />
    );
  }
  const spec = (data.spec ?? {}) as {
    sheets?: unknown;
    blocks?: unknown;
    slides?: unknown;
    text?: unknown;
    truncated?: unknown;
    lampiran?: unknown;
    fokus?: unknown;
  };
  // Lampiran Excel yang terlalu besar untuk disimpan utuh (misalnya 99 sheet) dibuka per sheet;
  // teksnya tetap jadi cadangan kalau pembaca Excel menolak file itu.
  if (!Array.isArray(spec.sheets) && spec.lampiran === true && ["xlsx", "xlsm", "xls"].includes(data.kind)) {
    return (
      <WorkbookPreview
        sheetUrl={`/api/files/${file.id}/sheet`}
        fileName={file.name}
        focus={spec.fokus}
        fallback={<PreviewBody data={{ ...data, kind: "teks", spec: { ...spec, lampiran: false } }} file={file} />}
      />
    );
  }
  if (isImageKind(data.kind)) {
    return (
      <div className="image-preview">
        <img src={`/api/files/${file.id}`} alt={file.name} />
      </div>
    );
  }
  if (Array.isArray(spec.sheets)) return <SheetPreview spec={data.spec as XlsxSpec} fileName={file.name} />;
  if (Array.isArray(spec.blocks)) return <DocPreview spec={data.spec as DocxSpec} fileName={file.name} />;
  if (data.kind === "pptx" && Array.isArray(spec.slides)) return <SlidePreview slides={spec.slides as Slide[]} />;
  if (typeof spec.text === "string") {
    const text = spec.text;
    const cut = text.length > MAX_TEXT || spec.truncated === true;
    return (
      <>
        {text.trim() ? (
          <DocumentText text={text.slice(0, MAX_TEXT)} kind={data.kind} quoteSource={file.name} />
        ) : (
          <p className="preview-note">File ini tidak memuat teks yang bisa dibaca, misalnya PDF hasil scan. Bakase tetap membacanya langsung dari file saat pesan dikirim.</p>
        )}
        <p className="preview-note">
          {cut && `Menampilkan ${textNumber.format(Math.min(text.length, MAX_TEXT))} karakter pertama. `}
          Ini teks yang dibaca Bakase dari lampiranmu. Isi lengkapnya ada di file asli.
        </p>
      </>
    );
  }
  return <p className="preview-note">Preview belum tersedia untuk file ini. Unduh untuk membukanya.</p>;
}
