import { ArrowLeftIcon, CaretRightIcon, TrashIcon, UploadSimpleIcon } from "@phosphor-icons/react";
import { useEffect, useRef, useState, useSyncExternalStore } from "react";
import type { FormEvent, ReactNode, Ref } from "react";
import { api } from "./api";
import { formatSize } from "./messages";
import { fullDateTime } from "./time";
import { ConfirmDialog, type Confirmation } from "./ConfirmDialog";
import { DialogGlpi, StatusGlpi } from "./LaporanItGlpi";
import { StatusJob, TinjauPekerjaan } from "./LaporanItReview";
import { TinjauRapat } from "./LaporanItRapat";
import { LAPORAN_IT, PEKERJAAN, labelJenis, masalahFile, menungguKamu, pekerjaanRapat, unggahLaporan } from "./laporanItApi";
import type { DetailPekerjaan, Pekerjaan, SambunganGlpi } from "./laporanItApi";
import { barisBerikutnya, konfirmasiHapus } from "./laporanItHapus";
import { TarikWhatsApp, type IngatanWa } from "./LaporanItWa";
import { usePageHead } from "./pageHead";
import { originPanel } from "./waBridge";
import { extensionMendukungWa, VERSI_EXTENSION_WA } from "./waData";
import "./LaporanIt.css";

/** Bagian halaman daftar yang tampil sebagai tab di lebar sempit. */
export type Bagian = "wa" | "unggah" | "pekerjaan";

/** Lebar panel extension; di sini ketiga bagian jadi tab. Konten halaman ±490 px. */
const SEMPIT = "(max-width: 540px)";

function ikutiSempit(ubah: () => void) {
  const media = window.matchMedia(SEMPIT);
  media.addEventListener("change", ubah);
  return () => media.removeEventListener("change", ubah);
}

function pesan(e: unknown) {
  return e instanceof Error ? e.message : "Pekerjaan tidak bisa dimuat. Coba lagi.";
}

export function LaporanItPage({ onKembali, awal = null }: { onKembali: () => void; awal?: string | null }) {
  const [jobs, setJobs] = useState<Pekerjaan[] | null>(null);
  const [id, setId] = useState<string | null>(awal);
  const [detail, setDetail] = useState<DetailPekerjaan | null>(null);
  const [glpi, setGlpi] = useState<SambunganGlpi | null>(null);
  // Dialog token GLPI dan konfirmasi hapus; isinya tombol pembuka untuk mengembalikan fokus.
  const [dialogGlpi, setDialogGlpi] = useState<HTMLElement | null>(null);
  const [konfirmasi, setKonfirmasi] = useState<Confirmation | null>(null);
  const judulDaftar = useRef<HTMLHeadingElement>(null);
  // Diisi setelah hapus berhasil; dipakai sekali setelah daftar digambar ulang.
  const fokusSesudahHapus = useRef<HTMLElement | "judul" | null>(null);
  const [muat, setMuat] = useState(0);
  const [muatGlpi, setMuatGlpi] = useState(0);
  const [galatMuat, setGalatMuat] = useState("");
  const [galatGlpi, setGalatGlpi] = useState("");
  const [error, setError] = useState("");
  const [sibuk, setSibuk] = useState(false);
  const [progress, setProgress] = useState<{ id: string; byte: number } | null>(null);
  // undefined selama origin panel masih dicek.
  const [originWa, setOriginWa] = useState<string | null>();
  // Tarik ulang tetap tersedia setelah pekerjaan hasil tarikan dibuka lalu ditutup.
  const [ingatanWa, setIngatanWa] = useState<IngatanWa | null>(null);
  const [pilihanBagian, setBagian] = useState<Bagian | null>(null);
  const sempit = useSyncExternalStore(ikutiSempit, () => window.matchMedia(SEMPIT).matches);
  const waTerbaru = extensionMendukungWa(window.location.search);
  // Extension lama tidak bisa menarik WhatsApp, jadi tab awalnya Unggah file.
  const bagian = pilihanBagian ?? (waTerbaru ? "wa" : "unggah");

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
        // Tab tersembunyi tidak ditanya terus; lanjut saat terlihat lagi.
        if (aktif && jalan && !document.hidden) timer = setTimeout(() => void segarkan(), 1800);
        menunggu = aktif && jalan && document.hidden;
      }
    }
    let menunggu = false;
    const terlihat = () => {
      if (!document.hidden && menunggu) {
        menunggu = false;
        void segarkan();
      }
    };
    document.addEventListener("visibilitychange", terlihat);
    void segarkan();
    return () => {
      aktif = false;
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", terlihat);
    };
  }, [id, muat]);

  useEffect(() => {
    const tujuan = fokusSesudahHapus.current;
    if (!tujuan || id) return;
    fokusSesudahHapus.current = null;
    (tujuan !== "judul" && tujuan.isConnected ? tujuan : judulDaftar.current)?.focus();
  }, [id, jobs]);

  function buka(job: string | null) {
    setId(job);
    setDetail(null);
    setError("");
    setGalatMuat("");
  }

  const judul = id ? (detail?.pekerjaan.nama ?? jobs?.find((j) => j.id === id)?.nama ?? "Laporan IT") : "Laporan IT";
  const panel = usePageHead(judul, id ? "Kembali ke Laporan IT" : "Kembali ke Aplikasi", id ? () => buka(null) : onKembali);

  function simpanJob(job: Pekerjaan) {
    setJobs((list) => {
      const lama = list ?? [];
      return lama.some((j) => j.id === job.id) ? lama.map((j) => j.id === job.id ? job : j) : [job, ...lama];
    });
  }

  async function unggah(file: File, keterangan: string, mulai: string) {
    setError("");
    // Di lebar sempit pekerjaan baru langsung terlihat di tab Pekerjaan, sekali per unggahan.
    let pindah = true;
    const catat = (job: Pekerjaan) => {
      simpanJob(job);
      if (pindah) setBagian("pekerjaan");
      pindah = false;
    };
    try {
      await unggahLaporan(file, keterangan, catat, (id, byte) => setProgress({ id, byte }), mulai);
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

  function hapus(job: string, tombol: HTMLElement) {
    setKonfirmasi(konfirmasiHapus(tombol, () => void aksi(async () => {
      await api(PEKERJAAN + "/" + job, { method: "DELETE" });
      fokusSesudahHapus.current = barisBerikutnya(tombol) ?? "judul";
      setJobs((list) => list?.filter((j) => j.id !== job) ?? null);
      if (job === id) buka(null);
    })));
  }

  // Di panel bagian WhatsApp sudah disiapkan selama origin dicek, supaya tata letaknya tidak berganti.
  const isiWa = !panel || originWa === null ? undefined
    : !originWa ? null
    : waTerbaru ? <TarikWhatsApp origin={originWa} ingatan={ingatanWa} onIngat={setIngatanWa} onPekerjaan={simpanJob} onSelesai={() => setMuat((n) => n + 1)} />
    : <p className="laporan-meta laporan-isi">Perbarui extension Bakase ke versi {VERSI_EXTENSION_WA} untuk menarik chat dari WhatsApp Web.</p>;
  const statusGlpi = <StatusGlpi sambungan={glpi} galat={galatGlpi} onCobaLagi={() => setMuatGlpi((n) => n + 1)} onBuka={setDialogGlpi} />;

  return (
    <div className={"page docs-page laporan-it" + (panel ? " laporan-di-panel" : "")}>
      {/* Di panel tombol kembali dan judul ada di kepala panel. */}
      {!panel && (
        <button type="button" className="laporan-kembali" onClick={id ? () => buka(null) : onKembali}>
          <ArrowLeftIcon size={16} aria-hidden /> {id ? "Laporan IT" : "Aplikasi"}
        </button>
      )}
      <section className="laporan-layar" aria-label={id ? "Tinjau pekerjaan" : "Laporan IT"}>
        {id && (
          detail && pekerjaanRapat(detail.pekerjaan) ? (
            <TinjauRapat
              key={id}
              detail={detail}
              sibuk={sibuk}
              onSimpan={(buang) => void aksi(() => api(PEKERJAAN + "/" + id + "/simpan", { body: { buang } }))}
              onUlang={() => void aksi(() => api(PEKERJAAN + "/" + id + "/ulang", { method: "POST" }))}
              onHapus={(tombol) => hapus(id, tombol)}
            />
          ) : detail ? (
            <TinjauPekerjaan
              key={id}
              detail={detail}
              sibuk={sibuk}
              terhubung={glpi?.terhubung === true}
              glpi={detail.pekerjaan.status !== "terkirim" && (glpi || galatGlpi) ? statusGlpi : undefined}
              onPilih={(nama) => void aksi(() => api(PEKERJAAN + "/" + id + "/pemilik", { body: { nama } }))}
              onKirim={(buang) => void aksi(() => api(PEKERJAAN + "/" + id + "/kirim", { body: { buang } }))}
              onUlang={() => void aksi(() => api(PEKERJAAN + "/" + id + "/ulang", { method: "POST" }))}
              onHapus={(tombol) => hapus(id, tombol)}
            />
          ) : !galatMuat && <p className="laporan-meta" role="status">Memuat pekerjaan…</p>
        )}
        {/* Daftar tetap terpasang saat pekerjaan dibuka, supaya tarikan WhatsApp dan unggahan yang
            sedang berjalan tidak terputus. */}
        <div hidden={!!id}>
          <header className="laporan-kepala laporan-judul">
            <h2>Laporan IT</h2>
            {(glpi || galatGlpi) && statusGlpi}
          </header>
          <BagianLaporan
            bagian={bagian}
            onBagian={setBagian}
            sempit={sempit}
            jumlah={jobs?.length}
            wa={isiWa}
            unggah={<KotakUnggah onUnggah={unggah} />}
            pekerjaan={<DaftarPekerjaan jobs={jobs} progress={progress} disabled={sibuk} judulRef={judulDaftar} onBuka={buka} onHapus={hapus} />}
          />
        </div>
        {(error || galatMuat) && (
          <p className="form-error" role="alert">
            {error || galatMuat}{" "}
            {!error && <button className="laporan-tautan" onClick={() => setMuat((n) => n + 1)}>Coba lagi</button>}
          </p>
        )}
      </section>
      {dialogGlpi && (
        <DialogGlpi
          pembuka={dialogGlpi}
          onTutup={() => setDialogGlpi(null)}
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
        />
      )}
      {konfirmasi && <ConfirmDialog confirmation={konfirmasi} onClose={() => setKonfirmasi(null)} />}
    </div>
  );
}

const TAB_BAGIAN: [Bagian, string][] = [["wa", "WhatsApp Web"], ["unggah", "Unggah file"], ["pekerjaan", "Pekerjaan"]];

/** Tarik WhatsApp (hanya di panel), unggah, dan daftar pekerjaan. Di lebar sempit ketiganya jadi
 * tab supaya pekerjaan tidak tertimbun di bawah dua layar; di lebar biasa ditumpuk. Susunannya
 * selalu sama dan bagian yang tidak dipilih hanya disembunyikan, jadi unggahan atau tarikan yang
 * sedang berjalan tidak terputus saat tab atau lebar berganti. */
export function BagianLaporan({ bagian, onBagian, sempit, jumlah, wa, unggah, pekerjaan }: {
  bagian: Bagian;
  onBagian: (bagian: Bagian) => void;
  sempit: boolean;
  /** Jumlah pekerjaan di tab Pekerjaan; kosong selama memuat. */
  jumlah?: number;
  /** Tarik WhatsApp Web. undefined: tidak ada (di luar panel), jadi tanpa tab; null: sedang disiapkan. */
  wa: ReactNode | undefined;
  unggah: ReactNode;
  pekerjaan: ReactNode;
}) {
  const isi: Record<Bagian, ReactNode> = { wa, unggah, pekerjaan };
  const tab = sempit && wa !== undefined;
  return (
    <>
      {tab && (
        <div className="search-tabs docs-tabs" role="tablist" aria-label="Bagian Laporan IT">
          {TAB_BAGIAN.map(([kode, label]) => (
            <button
              key={kode}
              id={"laporan-tab-" + kode}
              type="button"
              role="tab"
              aria-selected={bagian === kode}
              aria-controls={"laporan-bagian-" + kode}
              onClick={() => onBagian(kode)}
            >
              {label}
              {kode === "pekerjaan" && jumlah !== undefined && <> <span className="tab-count">{jumlah}</span></>}
            </button>
          ))}
        </div>
      )}
      <div className="laporan-bagian" data-bagian={tab ? bagian : undefined}>
        {TAB_BAGIAN.map(([kode]) => (
          <div
            key={kode}
            id={"laporan-bagian-" + kode}
            data-isi={kode}
            hidden={kode === "wa" && wa === undefined}
            {...(tab ? { role: "tabpanel", "aria-labelledby": "laporan-tab-" + kode } : {})}
          >
            {isi[kode]}
          </div>
        ))}
      </div>
    </>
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
  judulRef,
  onBuka,
  onHapus,
}: {
  jobs: Pekerjaan[] | null;
  progress: { id: string; byte: number } | null;
  disabled: boolean;
  /** Judul daftar menerima fokus kalau pekerjaan terakhir dihapus. */
  judulRef?: Ref<HTMLHeadingElement>;
  onBuka: (id: string) => void;
  onHapus: (id: string, tombol: HTMLElement) => void;
}) {
  const menunggu = jobs?.filter(menungguKamu).length ?? 0;
  return (
    <section className="laporan-daftar">
      <div className="laporan-sub">
        <h3 ref={judulRef} tabIndex={-1}>Pekerjaan</h3>
        {!!jobs?.length && <span>{jobs.length} pekerjaan{menunggu > 0 && ` · ${menunggu} perlu kamu cek`}</span>}
      </div>
      {jobs === null && <p className="laporan-meta" role="status">Memuat…</p>}
      {jobs?.length === 0 && <p className="laporan-meta">Belum ada pekerjaan.</p>}
      {!!jobs?.length && (
        <ul className="laporan-jobs">
          {jobs.map((job) => (
            <li key={job.id}>
              <button type="button" className="laporan-job-buka" onClick={() => onBuka(job.id)}>
                <strong>{job.nama}</strong>
                <span className="laporan-meta">{labelJenis(job)} · {fullDateTime(job.dibuat)}</span>
              </button>
              <span className="laporan-job-status">
                {menungguKamu(job) && <span className="laporan-titik" aria-hidden="true" />}
                <StatusJob job={job} byte={progress?.id === job.id ? progress.byte : undefined} />
              </span>
              {job.status === "gagal" ? (
                <button type="button" className="icon-btn laporan-job-hapus" disabled={disabled} onClick={(e) => onHapus(job.id, e.currentTarget)} aria-label={"Hapus " + job.nama} title="Hapus">
                  <TrashIcon size={17} aria-hidden />
                </button>
              ) : <CaretRightIcon className="laporan-job-panah" size={15} aria-hidden />}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}
