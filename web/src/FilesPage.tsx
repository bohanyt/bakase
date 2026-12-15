import { DownloadSimpleIcon, MicrophoneIcon, TrashIcon, UploadSimpleIcon, XIcon } from "@phosphor-icons/react";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import { api, type MyFile } from "./api";
import { ACCEPT, extensionOf, uploadText } from "./attachment";
import { ConfirmDialog, type Confirmation } from "./ConfirmDialog";
import { FileIcon } from "./FileIcon";
import { formatSize, type FileRef } from "./messages";
import { fileDate, filesOf, fokusTetangga, type FilesTab } from "./myFiles";
import { fileSaya } from "./antreanFileSaya";
import type { Unggahan } from "./unggahFileSaya";
import { fullDateTime } from "./time";
import { PEKERJAAN, labelJenis, pekerjaanRapat } from "./laporanItApi";
import type { Pekerjaan } from "./laporanItApi";

type Tab = FilesTab | "rapat";

const TABS: Array<{ id: Tab; label: string; empty: string }> = [
  { id: "hasil", label: "Hasil Bakase", empty: "Belum ada file buatan Bakase. Minta Bakase membuat Excel, Word, atau PowerPoint di chat." },
  { id: "upload", label: "Upload", empty: "Belum ada file. Klik Upload file atau seret file ke sini; lampiran chat juga masuk ke sini." },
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

export function UnggahanRow({ u, onUlang, onTutup }: { u: Unggahan; onUlang: () => void; onTutup: () => void }) {
  return (
    <li className="doc-row file-row">
      <div className="doc-open">
        <FileIcon kind={extensionOf(u.file.name)} size={20} />
        <span className="doc-text">
          <span className="doc-title file-name" title={u.file.name}>{u.file.name}</span>
          {u.status === "gagal" ? (
            <span className="doc-sub file-gagal" role="alert">
              {u.error}
              {u.bisaUlang && (
                <>
                  {" · "}
                  <button type="button" className="file-chat" onClick={onUlang}>Coba lagi</button>
                </>
              )}
            </span>
          ) : (
            <span className="doc-sub">
              {u.status === "antre" ? `Menunggu giliran · ${formatSize(u.file.size)}` : uploadText(u.progress, formatSize(u.file.size))}
            </span>
          )}
        </span>
      </div>
      <span />
      <button
        type="button"
        className="icon-btn file-tutup"
        aria-label={u.status === "gagal" ? `Tutup ${u.file.name}` : `Batalkan ${u.file.name}`}
        title={u.status === "gagal" ? "Tutup" : "Batalkan"}
        onClick={onTutup}
      >
        <XIcon size={16} />
      </button>
    </li>
  );
}

export function FileRow({
  file,
  active,
  menghapus = false,
  onOpen,
  onOpenChat,
  onHapus,
}: {
  file: MyFile;
  active: boolean;
  /** Penghapusan file ini sedang berjalan: tombol hapus diam, supaya tidak terkirim dua kali. */
  menghapus?: boolean;
  onOpen: () => void;
  onOpenChat: () => void;
  onHapus: (tombol: HTMLElement) => void;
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
            {file.langsung ? (
              "Diupload langsung"
            ) : (
              <button type="button" className="file-chat" title="Buka percakapannya" onClick={onOpenChat}>
                {file.conversation_title}
              </button>
            )}
            {" · "}
            <span title={fullDateTime(file.created_at)}>{fileDate(file.created_at)}</span>
            {" · "}
            {formatSize(file.size)}
          </span>
        </span>
      </div>
      <button
        type="button"
        className="icon-btn file-hapus"
        aria-label={`Hapus ${file.name}`}
        aria-disabled={menghapus || undefined}
        title={menghapus ? "Sedang dihapus…" : "Hapus"}
        onClick={(e) => {
          if (!menghapus) onHapus(e.currentTarget);
        }}
      >
        <TrashIcon size={17} />
      </button>
      <a className="icon-btn doc-dl" href={`/api/files/${file.id}`} download aria-label={`Unduh ${file.name}`} title="Unduh">
        <DownloadSimpleIcon size={17} />
      </a>
    </li>
  );
}

/** File yang diseret ke halaman, bukan teks atau tautan. */
function seretFile(e: React.DragEvent) {
  return Array.from(e.dataTransfer?.types ?? []).includes("Files");
}

/** Halaman File Saya: perpustakaan pribadi berisi file buatan Bakase, lampiran chat,
 * dan file yang diupload langsung. Hanya pemiliknya yang bisa melihat dan mencarinya. */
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
  const unggahan = useSyncExternalStore(fileSaya.subscribe, fileSaya.daftar);
  const [seret, setSeret] = useState(false);
  const [konfirmasi, setKonfirmasi] = useState<Confirmation | null>(null);
  // File yang penghapusannya sedang berjalan; tombol hapusnya diam sampai selesai.
  const [menghapus, setMenghapus] = useState<ReadonlySet<string>>(new Set());
  const judul = useRef<HTMLHeadingElement>(null);
  const input = useRef<HTMLInputElement>(null);
  // File yang baru dihapus tidak boleh muncul lagi dari daftar yang sedang dimuat.
  const dihapus = useRef(new Set<string>());

  useEffect(() => fileSaya.onSaved(() => setRetry((r) => r + 1)), []);

  function tambah(list: File[]) {
    if (list.length === 0) return;
    setTab("upload");
    fileSaya.tambah(list);
  }

  function mintaHapus(file: MyFile, tombol: HTMLElement) {
    setKonfirmasi({
      anchor: tombol,
      title: "Hapus file?",
      description: `"${file.name}" dihapus dari File Saya dan tidak dipakai Bakase lagi. Salinannya tetap disimpan di arsip IT, tapi tidak dihitung di kuotamu lagi.`,
      label: "Hapus",
      danger: true,
      run: () => void hapus(file, tombol),
    });
  }

  function tandaiHapus(id: string, berjalan: boolean) {
    setMenghapus((ids) => {
      const next = new Set(ids);
      if (berjalan) next.add(id);
      else next.delete(id);
      return next;
    });
  }

  async function hapus(file: MyFile, tombol: HTMLElement) {
    tandaiHapus(file.id, true);
    try {
      await api<void>(`/api/files/${file.id}`, { method: "DELETE" });
      dihapus.current.add(file.id);
      // Baris ini hilang bersama tombolnya. Kalau fokus masih di sana, pindahkan ke baris tetangga atau judul.
      const baris = tombol.closest("li");
      if (document.activeElement === tombol || document.activeElement === document.body) {
        ((baris && fokusTetangga(baris)) ?? judul.current)?.focus();
      }
      setFiles((list) => list?.filter((f) => f.id !== file.id) ?? list);
    } catch (e) {
      setError((e as Error).message);
    } finally {
      tandaiHapus(file.id, false);
    }
  }

  useEffect(() => {
    let active = true;
    setError(null);
    api<MyFile[]>("/api/files")
      .then((list) => active && setFiles(list.filter((f) => !dihapus.current.has(f.id))))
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
  const shownUnggahan = tab === "upload" ? unggahan : [];
  const empty = tab === "rapat" ? jobs?.length === 0 : files !== null && shown.length === 0 && shownUnggahan.length === 0;

  return (
    <div
      className={`page docs-page files-page${seret ? " dragging" : ""}`}
      onDragOver={(e) => {
        if (!seretFile(e)) return;
        e.preventDefault();
        e.dataTransfer.dropEffect = "copy";
        setSeret(true);
      }}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setSeret(false);
      }}
      onDrop={(e) => {
        if (!seretFile(e)) return;
        e.preventDefault();
        setSeret(false);
        tambah(Array.from(e.dataTransfer.files));
      }}
    >
      <h2 ref={judul} tabIndex={-1}>File Saya</h2>
      <p className="docs-lead muted">
        File dari chat-mu dan yang kamu upload. Hanya kamu yang bisa melihatnya. Bakase ikut mencari di sini saat kamu bertanya.
      </p>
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
      <div className="files-bar">
        <p className="docs-count" aria-live="polite">
          {count ?? (error ? "" : "Memuat…")}
        </p>
        {tab === "upload" && (
          <>
            <input
              ref={input}
              type="file"
              hidden
              multiple
              accept={ACCEPT}
              onChange={(e) => {
                tambah(Array.from(e.target.files ?? []));
                e.target.value = "";
              }}
            />
            <button type="button" className="files-upload" onClick={() => input.current?.click()}>
              <UploadSimpleIcon size={16} aria-hidden />
              Upload file
            </button>
          </>
        )}
      </div>
      <ul className="docs-list">
        {shownUnggahan.map((u) => (
          <UnggahanRow key={u.key} u={u} onUlang={() => fileSaya.ulang(u.key)} onTutup={() => fileSaya.tutup(u.key)} />
        ))}
        {shown.map((f) => (
          <FileRow
            key={f.id}
            file={f}
            active={f.id === openId}
            menghapus={menghapus.has(f.id)}
            onOpen={() => onOpen({ id: f.id, name: f.name, kind: f.kind, size: f.size })}
            onOpenChat={() => onOpenChat(f.conversation_id)}
            onHapus={(tombol) => mintaHapus(f, tombol)}
          />
        ))}
        {tab === "rapat" && jobs?.map((j) => <RapatRow key={j.id} job={j} onBuka={() => onBukaRapat?.(j.id)} />)}
      </ul>
      {empty && <p className="docs-empty">{current.empty}</p>}
      {konfirmasi && <ConfirmDialog confirmation={konfirmasi} onClose={() => setKonfirmasi(null)} />}
    </div>
  );
}
