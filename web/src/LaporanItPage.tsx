import { ArrowLeftIcon, UploadSimpleIcon } from "@phosphor-icons/react";
import { useEffect, useRef, useState } from "react";
import type { FormEvent } from "react";
import { api } from "./api";
import { formatSize } from "./messages";
import { fullDateTime } from "./time";
import { SambunganGlpiBox, StatusGlpi } from "./LaporanItGlpi";
import { StatusJob, TinjauPekerjaan } from "./LaporanItReview";
import { TinjauRapat } from "./LaporanItRapat";
import { LAPORAN_IT, PEKERJAAN, labelJenis, masalahFile, pekerjaanRapat, unggahLaporan } from "./laporanItApi";
import type { DetailPekerjaan, Pekerjaan, SambunganGlpi } from "./laporanItApi";
import { TarikWhatsApp, type IngatanWa } from "./LaporanItWa";
import { originPanel } from "./waBridge";
import { extensionMendukungWa, VERSI_EXTENSION_WA } from "./waData";
import "./LaporanIt.css";

function pesan(e: unknown) {
  return e instanceof Error ? e.message : "Pekerjaan tidak bisa dimuat. Coba lagi.";
}

export function LaporanItPage({ onKembali, awal = null }: { onKembali: () => void; awal?: string | null }) {
  const [jobs, setJobs] = useState<Pekerjaan[] | null>(null);
  const [id, setId] = useState<string | null>(awal);
  const [detail, setDetail] = useState<DetailPekerjaan | null>(null);
  const [glpi, setGlpi] = useState<SambunganGlpi | null>(null);
  // Form token dibuka dari Ganti token di kepala halaman.
  const [gantiToken, setGantiToken] = useState(false);
  const [muat, setMuat] = useState(0);
  const [muatGlpi, setMuatGlpi] = useState(0);
  const [galatMuat, setGalatMuat] = useState("");
  const [galatGlpi, setGalatGlpi] = useState("");
  const [error, setError] = useState("");
  const [sibuk, setSibuk] = useState(false);
  const [progress, setProgress] = useState<{ id: string; byte: number } | null>(null);
  const [originWa, setOriginWa] = useState<string | null>(null);
  // Tarik ulang tetap tersedia setelah pekerjaan hasil tarikan dibuka lalu ditutup.
  const [ingatanWa, setIngatanWa] = useState<IngatanWa | null>(null);

  useEffect(() => {
    let aktif = true;
    void originPanel().then((o) => { if (aktif) setOriginWa(o); });
    return () => { aktif = false; };
  }, []);

  useEffect(() => {
    let aktif = true;
    api<SambunganGlpi>(LAPORAN_IT + "/glpi")
      .then((hasil) => { if (aktif) { setGlpi(hasil); setGalatGlpi(""); } })
      .catch((e: unknown) => { if (aktif) setGalatGlpi(pesan(e)); });
    return () => { aktif = false; };
  }, [muatGlpi]);

  useEffect(() => {
    let aktif = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let jalan = false;
    async function segarkan() {
      try {
        const list = await api<Pekerjaan[]>(PEKERJAAN);
        if (!aktif) return;
        jalan = list.some((job) => job.status === "diproses" || job.mengirim);
        setJobs(list);
        if (id) {
          const job = await api<DetailPekerjaan>(PEKERJAAN + "/" + id);
          if (!aktif) return;
          setDetail(job);
          jalan ||= job.pekerjaan.status === "diproses" || job.pekerjaan.mengirim;
        }
        setGalatMuat("");
      } catch (e) {
        if (aktif) setGalatMuat(pesan(e));
      } finally {
        if (aktif && jalan) timer = setTimeout(() => void segarkan(), 1800);
      }
    }
    void segarkan();
    return () => { aktif = false; clearTimeout(timer); };
  }, [id, muat]);

  function buka(job: string | null) {
    setId(job);
    setGantiToken(false);
    setDetail(null);
    setError("");
    setGalatMuat("");
  }

  function simpanJob(job: Pekerjaan) {
    setJobs((list) => {
      const lama = list ?? [];
      return lama.some((j) => j.id === job.id) ? lama.map((j) => j.id === job.id ? job : j) : [job, ...lama];
    });
  }

  async function unggah(file: File, keterangan: string, mulai: string) {
    setError("");
    try {
      await unggahLaporan(file, keterangan, simpanJob, (id, byte) => setProgress({ id, byte }), mulai);
    } catch (e) {
      setError(pesan(e));
      throw e;
    } finally {
      setProgress(null);
      setMuat((n) => n + 1);
    }
  }

  async function aksi(jalankan: () => Promise<unknown>) {
    setError("");
    setSibuk(true);
    try {
      await jalankan();
      setMuat((n) => n + 1);
    } catch (e) {
      setError(pesan(e));
    } finally {
      setSibuk(false);
    }
  }

  function hapus(job: string) {
    if (!window.confirm("Hapus pekerjaan ini? File dan draf di Bakase akan dihapus.")) return;
    void aksi(async () => {
      await api(PEKERJAAN + "/" + job, { method: "DELETE" });
      setJobs((list) => list?.filter((j) => j.id !== job) ?? null);
      if (job === id) buka(null);
    });
  }

  const sambunganGlpi = (onTutup?: () => void) => (
    <SambunganGlpiBox
      sambungan={glpi}
      galatMuat={galatGlpi}
      onCobaLagi={() => setMuatGlpi((n) => n + 1)}
      onHubungkan={async (token) => {
        setGlpi(await api<SambunganGlpi>(LAPORAN_IT + "/glpi", { body: { token } }));
        setGalatGlpi("");
      }}
      onPutuskan={async () => {
        await api(LAPORAN_IT + "/glpi", { method: "DELETE" });
        setGlpi({ terhubung: false, nama: null });
        setGalatGlpi("");
      }}
      onTutup={onTutup}
    />
  );
  const sambungan = sambunganGlpi();

  return (
    <div className="page docs-page laporan-it">
      <button type="button" className="laporan-kembali" onClick={id ? () => buka(null) : onKembali}>
        <ArrowLeftIcon size={16} aria-hidden /> {id ? "Laporan IT" : "Aplikasi"}
      </button>
      <section className="laporan-layar" aria-label={id ? "Tinjau pekerjaan" : "Laporan IT"}>
        {id ? (
          <>
            {detail && pekerjaanRapat(detail.pekerjaan) ? (
              <TinjauRapat
                key={id}
                detail={detail}
                sibuk={sibuk}
                onSimpan={(buang) => void aksi(() => api(PEKERJAAN + "/" + id + "/simpan", { body: { buang } }))}
                onUlang={() => void aksi(() => api(PEKERJAAN + "/" + id + "/ulang", { method: "POST" }))}
                onHapus={() => hapus(id)}
              />
            ) : detail ? (
              <TinjauPekerjaan
                key={id}
                detail={detail}
                sibuk={sibuk}
                terhubung={glpi?.terhubung === true}
                onPilih={(nama) => void aksi(() => api(PEKERJAAN + "/" + id + "/pemilik", { body: { nama } }))}
                onKirim={(buang) => void aksi(() => api(PEKERJAAN + "/" + id + "/kirim", { body: { buang } }))}
                onUlang={() => void aksi(() => api(PEKERJAAN + "/" + id + "/ulang", { method: "POST" }))}
                onHapus={() => hapus(id)}
              />
            ) : !galatMuat && <p className="laporan-isi laporan-meta" role="status">Memuat pekerjaan…</p>}
            {detail && !pekerjaanRapat(detail.pekerjaan) && detail.pekerjaan.status !== "terkirim" && <div className="laporan-isi">{sambungan}</div>}
          </>
        ) : (
          <>
            <header className="laporan-kepala laporan-judul">
              <h2>Laporan IT</h2>
              {glpi?.terhubung && <StatusGlpi nama={glpi.nama} buka={gantiToken} onBuka={setGantiToken} />}
            </header>
            <div className="laporan-isi">
              {glpi?.terhubung && gantiToken && sambunganGlpi(() => setGantiToken(false))}
              {originWa && extensionMendukungWa(window.location.search) ? (
                <TarikWhatsApp origin={originWa} ingatan={ingatanWa} onIngat={setIngatanWa} onPekerjaan={simpanJob} onSelesai={() => setMuat((n) => n + 1)} />
              ) : originWa ? (
                <p className="laporan-meta">Perbarui extension Bakase ke versi {VERSI_EXTENSION_WA} untuk menarik chat dari WhatsApp Web.</p>
              ) : null}
              <KotakUnggah onUnggah={unggah} />
              {!glpi?.terhubung && sambungan}
            </div>
            <DaftarPekerjaan jobs={jobs} progress={progress} disabled={sibuk} onBuka={buka} onHapus={hapus} />
          </>
        )}
        {(error || galatMuat) && (
          <p className="form-error" role="alert">
            {error || galatMuat}{" "}
            {!error && <button className="laporan-tautan" onClick={() => setMuat((n) => n + 1)}>Coba lagi</button>}
          </p>
        )}
      </section>
    </div>
  );
}

export function KotakUnggah({ onUnggah }: { onUnggah: (file: File, keterangan: string, mulai: string) => Promise<void> }) {
  const input = useRef<HTMLInputElement>(null);
  const [file, setFile] = useState<File | null>(null);
  const [keterangan, setKeterangan] = useState("");
  const [mulai, setMulai] = useState("");
  const ekspor = !!file && /\.(zip|txt)$/i.test(file.name);
  const [sibuk, setSibuk] = useState(false);
  const [seret, setSeret] = useState(false);
  const [info, setInfo] = useState("");

  function pilih(file: File | undefined) {
    if (!file) return;
    const masalah = masalahFile(file.name, file.size);
    setFile(masalah ? null : file);
    setInfo(masalah ?? "");
  }

  async function proses(e: FormEvent) {
    e.preventDefault();
    if (!file || sibuk) return;
    setSibuk(true);
    try {
      await onUnggah(file, keterangan.trim(), ekspor ? mulai : "");
      setFile(null);
      setKeterangan("");
      setMulai("");
    } catch {
      // Pesan jaringan ditampilkan bersama status pekerjaan.
    } finally {
      setSibuk(false);
    }
  }

  return (
    <form className="laporan-unggah" onSubmit={(e) => void proses(e)}>
      <input ref={input} type="file" hidden accept=".zip,.txt,.vtt,.docx,.mp4,.mkv,.m4a,.mp3,.wav,.webm,.mov" onChange={(e) => { pilih(e.target.files?.[0]); e.target.value = ""; }} />
      <button
        type="button"
        className={"laporan-drop" + (seret ? " seret" : "")}
        disabled={sibuk}
        onClick={() => input.current?.click()}
        onDragOver={(e) => { e.preventDefault(); e.dataTransfer.dropEffect = sibuk ? "none" : "copy"; if (!sibuk) setSeret(true); }}
        onDragLeave={() => setSeret(false)}
        onDrop={(e) => { e.preventDefault(); setSeret(false); if (!sibuk) pilih(e.dataTransfer.files[0]); }}
      >
        <UploadSimpleIcon size={19} aria-hidden />
        <strong>{file ? file.name : "Tarik file ke sini atau pilih file"}</strong>
        <span>{file ? formatSize(file.size) + " · Pilih file lain" : "Jenisnya dikenali sendiri"}</span>
        {!file && (
          <span className="laporan-chips">
            <span className="laporan-chip">Ekspor WhatsApp .zip</span>
            <span className="laporan-chip">Rekaman rapat .mp4 .mkv .m4a</span>
            <span className="laporan-chip">Transkrip Teams .vtt</span>
          </span>
        )}
      </button>
      {info && <p className="laporan-meta" role="status">{info}</p>}
      {ekspor && (
        <label className="laporan-mulai">
          <span>Mulai tanggal (opsional)</span>
          <input type="date" value={mulai} onChange={(e) => setMulai(e.target.value)} disabled={sibuk} />
          <span className="laporan-meta">Hari yang tiketnya sudah pernah dibuat dilewati otomatis. Hari terakhir di ekspor disusun di unggahan berikutnya.</span>
        </label>
      )}
      <div className="laporan-baris">
        <input type="text" aria-label="Keterangan (opsional)" placeholder="Keterangan (opsional), misalnya Chat IT Support atau Rapat mingguan IT" value={keterangan} maxLength={240} onChange={(e) => setKeterangan(e.target.value)} disabled={sibuk} />
        <button type="submit" className="laporan-tombol utama" disabled={!file || sibuk}>{sibuk ? "Mengunggah…" : "Proses"}</button>
      </div>
    </form>
  );
}

export function DaftarPekerjaan({
  jobs,
  progress,
  disabled,
  onBuka,
  onHapus,
}: {
  jobs: Pekerjaan[] | null;
  progress: { id: string; byte: number } | null;
  disabled: boolean;
  onBuka: (id: string) => void;
  onHapus: (id: string) => void;
}) {
  return (
    <section className="laporan-daftar">
      <h3>Pekerjaan</h3>
      {jobs === null && <p className="laporan-meta" role="status">Memuat…</p>}
      {jobs?.length === 0 && <p className="laporan-meta">Belum ada pekerjaan.</p>}
      {!!jobs?.length && (
        <ul className="laporan-jobs">
          {jobs.map((job) => (
            <li key={job.id}>
              <div>
                <strong>{job.nama}</strong>
                <div className="laporan-meta">{labelJenis(job)} · {fullDateTime(job.dibuat)}</div>
              </div>
              <div className="laporan-meta">
                <StatusJob job={job} byte={progress?.id === job.id ? progress.byte : undefined} />
              </div>
              <div className="laporan-aksi">
                <button type="button" className="laporan-tombol" onClick={() => onBuka(job.id)} aria-label={"Buka " + job.nama}>Buka</button>
                {job.status === "gagal" && <button type="button" className="laporan-tombol" disabled={disabled} onClick={() => onHapus(job.id)} aria-label={"Hapus " + job.nama}>Hapus</button>}
              </div>
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
