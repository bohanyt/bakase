import { DownloadSimpleIcon, MicrophoneIcon } from "@phosphor-icons/react";
import { useEffect, useState } from "react";
import { api, type MyFile } from "./api";
import { FileIcon } from "./FileIcon";
import { formatSize, type FileRef } from "./messages";
import { fileDate, filesOf, type FilesTab } from "./myFiles";
import { fullDateTime } from "./time";
import { PEKERJAAN, labelJenis, pekerjaanRapat } from "./laporanItApi";
import type { Pekerjaan } from "./laporanItApi";

type Tab = FilesTab | "rapat";

const TABS: Array<{ id: Tab; label: string; empty: string }> = [
  { id: "hasil", label: "Hasil Bakase", empty: "Belum ada file buatan Bakase. Minta Bakase membuat Excel, Word, atau PowerPoint di chat." },
  { id: "upload", label: "Upload", empty: "Belum ada file yang kamu lampirkan di chat." },
  { id: "rapat", label: "Rapat", empty: "Belum ada kartu rapat yang disimpan. Unggah rekaman di Aplikasi > Laporan IT." },
];

/** Kartu rapat yang sudah disimpan dari Laporan IT. */
export function RapatRow({ job, onBuka }: { job: Pekerjaan; onBuka: () => void }) {
  const url = PEKERJAAN + "/" + job.id;
  const kartu = Math.max(0, job.jumlah - job.dibuang);
  return (
    <li className="doc-row file-row">
      <div className="doc-open">
        <MicrophoneIcon size={20} aria-hidden />
        <span className="doc-text">
          <button type="button" className="doc-title file-name" title={job.nama} onClick={onBuka}>
            {job.nama}
          </button>
          <span className="doc-sub">
            {labelJenis(job)}
            {" · "}
            <span title={fullDateTime(job.dibuat)}>{fileDate(job.dibuat)}</span>
            {" · "}
            {kartu} kartu{" · "}
            <a className="file-chat" href={url + "/transkrip"} download>Transkrip</a>
          </span>
        </span>
      </div>
      <span />
      <a className="icon-btn doc-dl" href={url + "/kartu"} download aria-label={`Unduh kartu ${job.nama}`} title="Unduh kartu">
        <DownloadSimpleIcon size={17} />
      </a>
    </li>
  );
}

function FileRow({
  file,
  active,
  onOpen,
  onOpenChat,
}: {
  file: MyFile;
  active: boolean;
  onOpen: () => void;
  onOpenChat: () => void;
}) {
  return (
    <li
      className={`doc-row file-row${active ? " active" : ""}`}
      onClick={(e) => {
        if (!(e.target as Element).closest("button, a")) onOpen();
      }}
    >
      <div className="doc-open">
        <FileIcon kind={file.kind} size={20} />
        <span className="doc-text">
          <button type="button" className="doc-title file-name" title={file.name} onClick={onOpen}>
            {file.name}
          </button>
          <span className="doc-sub">
            <button type="button" className="file-chat" title="Buka percakapannya" onClick={onOpenChat}>
              {file.conversation_title}
            </button>
            {" · "}
            <span title={fullDateTime(file.created_at)}>{fileDate(file.created_at)}</span>
            {" · "}
            {formatSize(file.size)}
          </span>
        </span>
      </div>
      <span />
      <a className="icon-btn doc-dl" href={`/api/files/${file.id}`} download aria-label={`Unduh ${file.name}`} title="Unduh">
        <DownloadSimpleIcon size={17} />
      </a>
    </li>
  );
}

/** Halaman File Saya: file buatan Bakase dan lampiran dari chat milik user sendiri. */
export function FilesPage({
  openId,
  onOpen,
  onOpenChat,
  rapat = false,
  onBukaRapat,
}: {
  openId: string | null;
  onOpen: (file: FileRef) => void;
  onOpenChat: (conversationId: string) => void;
  /** Tab Rapat hanya untuk yang boleh memakai Laporan IT. */
  rapat?: boolean;
  onBukaRapat?: (id: string) => void;
}) {
  const [tab, setTab] = useState<Tab>("hasil");
  const [jobs, setJobs] = useState<Pekerjaan[] | null>(null);
  const [files, setFiles] = useState<MyFile[] | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [retry, setRetry] = useState(0);

  useEffect(() => {
    let active = true;
    setError(null);
    api<MyFile[]>("/api/files")
      .then((list) => active && setFiles(list))
      .catch((e: Error) => active && setError(e.message));
    return () => {
      active = false;
    };
  }, [retry]);

  useEffect(() => {
    if (tab !== "rapat") return;
    let active = true;
    api<Pekerjaan[]>(PEKERJAAN)
      .then((list) => {
        if (!active) return;
        setJobs(list.filter((j) => pekerjaanRapat(j) && j.status === "tersimpan"));
        setError(null);
      })
      .catch((e: Error) => active && setError(e.message));
    return () => {
      active = false;
    };
  }, [tab, retry]);

  const shown = files && tab !== "rapat" ? filesOf(files, tab) : [];
  const current = TABS.find((t) => t.id === tab)!;
  const count = tab === "rapat" ? (jobs ? jobs.length + " rapat" : null) : files ? shown.length + " file" : null;
  const empty = tab === "rapat" ? jobs?.length === 0 : files !== null && shown.length === 0;

  return (
    <div className="page docs-page files-page">
      <h2>File Saya</h2>
      <p className="docs-lead muted">File dari chat-mu sendiri. Hanya kamu yang bisa melihatnya.</p>
      <div className="search-tabs docs-tabs" role="tablist" aria-label="Jenis file">
        {TABS.filter((t) => t.id !== "rapat" || rapat).map((t) => (
          <button key={t.id} type="button" role="tab" aria-selected={tab === t.id} onClick={() => setTab(t.id)}>
            {t.label}
          </button>
        ))}
      </div>
      {error && (
        <p className="form-error">
          {error}{" "}
          <button type="button" className="text-btn" onClick={() => setRetry((r) => r + 1)}>
            Coba lagi
          </button>
        </p>
      )}
      <p className="docs-count" aria-live="polite">
        {count ?? (error ? "" : "Memuat…")}
      </p>
      <ul className="docs-list">
        {shown.map((f) => (
          <FileRow
            key={f.id}
            file={f}
            active={f.id === openId}
            onOpen={() => onOpen({ id: f.id, name: f.name, kind: f.kind, size: f.size })}
            onOpenChat={() => onOpenChat(f.conversation_id)}
          />
        ))}
        {tab === "rapat" && jobs?.map((j) => <RapatRow key={j.id} job={j} onBuka={() => onBukaRapat?.(j.id)} />)}
      </ul>
      {empty && <p className="docs-empty">{current.empty}</p>}
    </div>
  );
}
