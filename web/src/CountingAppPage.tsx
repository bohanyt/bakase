import { CaretLeftIcon, CheckCircleIcon, CheckIcon, DownloadSimpleIcon, UploadSimpleIcon, WarningCircleIcon, XIcon } from "@phosphor-icons/react";
import { useEffect, useId, useReducer, useRef, useState } from "react";
import type { DragEvent, ReactNode, Ref } from "react";
import { ApiError } from "./api";
import { extensionOf } from "./attachment";
import { FileIcon } from "./FileIcon";
import { formatSize } from "./messages";
import { ALUR_AWAL, alurCounting, namaPeriode, sesiLengkap, tabHasil, tambahFile, teksKemajuan } from "./countingAppAlur";
import type { Kemajuan, Layar, TabHasil } from "./countingAppAlur";
import { usePageHead } from "./pageHead";
import { ikutiBawaanSite, masalahFile, masalahUnggahan, prosesCounting, siteTunggal, tutupCounting, unduhCounting, unggahCounting } from "./countingAppApi";
import type { Destination, EndqtyOrder, Group, Issue, Preview, Role, Settings, Steps, Summary } from "./countingAppApi";
import "./LaporanIt.css";
import "./CountingApp.css";

const roles: Record<Role, string> = {
  counting: "Counting app",
  legacy: "LEGACY",
  product: "PRODUCT",
  on_hand: "On-hand (ENDQTY)",
  next_usages: "NEXT_USAGES",
  last_prod: "LAST_PROD (diabaikan)",
};

type Langkah = Exclude<keyof Steps, "endqty_order">;

const allocations: [Langkah, string][] = [
  ["exact_batch", "Batch yang sama"],
  ["endqty", "On-hand (ENDQTY)"],
  ["next_usage", "Next usage"],
  ["remainder_last", "Sisa ke baris terakhir"],
];

const angka = new Intl.NumberFormat("id-ID", { maximumSignificantDigits: 15 });

function gudangPeriode(preview: Preview, period: string) {
  return preview.periods.find((entry) => entry.period === period)?.warehouses ?? [];
}

const LAYAR: [Layar, string][] = [["file", "Pilih file"], ["pengaturan", "Pengaturan"], ["hasil", "Hasil"]];

/** Daftar langkah; menerima fokus (tabIndex -1) saat layar berganti. */
export function LangkahCounting({ layar, ref }: { layar: Layar; ref?: Ref<HTMLOListElement> }) {
  const aktif = LAYAR.findIndex(([id]) => id === layar);
  return (
    <ol ref={ref} className="counting-langkah" aria-label="Langkah" tabIndex={-1}>
      {LAYAR.map(([id, label], index) => (
        <li key={id} className={index < aktif ? "selesai" : index === aktif ? "aktif" : undefined}
          aria-current={index === aktif ? "step" : undefined}>
          <span className="counting-nomor" aria-hidden>{index < aktif ? <CheckIcon size={12} weight="bold" /> : index + 1}</span>
          {label}
        </li>
      ))}
    </ol>
  );
}

/** Isi baris kecil di bawah nama file: masalahnya, atau ukuran dan tabel yang dikenali setelah diperiksa. */
function keteranganFile(file: File, preview: Preview | null) {
  const masalah = masalahFile(file);
  if (masalah) return { masalah, teks: masalah };
  if (!preview) return { masalah: null, teks: formatSize(file.size) };
  const tabel = [...new Set(preview.tables.filter((table) => table.file === file.name).map((table) => roles[table.role]))];
  return { masalah: null, teks: `${formatSize(file.size)} · ${tabel.length ? tabel.join(", ") : "Tidak ada tabel yang dikenali"}` };
}

export function DaftarFile({ files, preview = null, disabled, onHapus }: {
  files: File[];
  /** Hasil pemeriksaan untuk file ini, kalau sudah diperiksa. */
  preview?: Preview | null;
  disabled: boolean;
  onHapus: (index: number) => void;
}) {
  if (!files.length) return null;
  return (
    <section className="counting-files" aria-label="File dipilih">
      <div className="laporan-sub"><h3>File dipilih</h3><span>{files.length} file</span></div>
      <ul className="docs-list">
        {files.map((file, index) => {
          const { masalah, teks } = keteranganFile(file, preview);
          return (
            <li key={file.name} className="doc-row">
              <div className="doc-open">
                <FileIcon kind={extensionOf(file.name)} size={20} />
                <span className="doc-text">
                  <span className="doc-title" title={file.name}>{file.name}</span>
                  <span className={masalah ? "doc-sub file-gagal" : "doc-sub"}>{teks}</span>
                </span>
              </div>
              <span />
              <button type="button" className="icon-btn file-tutup" disabled={disabled}
                aria-label={`Hapus ${file.name} dari pilihan`} title="Hapus dari pilihan" onClick={() => onHapus(index)}>
                <XIcon size={16} aria-hidden />
              </button>
            </li>
          );
        })}
      </ul>
    </section>
  );
}

function KotakFile({ seret, disabled, onTambah }: { seret: boolean; disabled: boolean; onTambah: (files: File[]) => void }) {
  const input = useRef<HTMLInputElement>(null);
  const hintId = useId();
  return (
    <>
      <input ref={input} type="file" hidden accept=".xlsx,.xls" multiple
        onChange={(e) => { onTambah(Array.from(e.target.files ?? [])); e.target.value = ""; }} />
      <button type="button" className={seret ? "counting-drop seret" : "counting-drop"} disabled={disabled}
        aria-label="Tambah file Excel" aria-describedby={hintId} onClick={() => input.current?.click()}>
        <UploadSimpleIcon size={22} aria-hidden />
        <span className="counting-drop-teks">
          <span><strong>Tarik file Excel ke sini</strong> atau pilih file</span>
          <small id={hintId}>
            Counting app, LEGACY, PRODUCT, dan On-hand, satu workbook atau terpisah. NEXT_USAGES opsional. Maksimal 6 file, 6 MiB per file.
          </small>
        </span>
        <span className="files-upload" aria-hidden>Tambah file</span>
      </button>
    </>
  );
}

/** File yang diseret ke halaman, bukan teks atau tautan. */
function seretFile(e: DragEvent) {
  return Array.from(e.dataTransfer?.types ?? []).includes("Files");
}

function RingkasFile({ jumlah, preview, disabled, onGanti }: {
  jumlah: number;
  preview: Preview;
  disabled: boolean;
  onGanti: () => void;
}) {
  const [lihat, setLihat] = useState(false);
  const tabelId = useId();
  return (
    <div className="counting-ringkas">
      <p className="laporan-meta">
        <CheckCircleIcon size={16} aria-hidden className="counting-ok" />
        {jumlah} file · {preview.tables.length} tabel dikenali ·{" "}
        <button type="button" className="laporan-tautan" aria-expanded={lihat} aria-controls={tabelId} onClick={() => setLihat(!lihat)}>
          Lihat tabel
        </button>
        {" · "}
        <button type="button" className="laporan-tautan" disabled={disabled} onClick={onGanti}>Ganti file</button>
      </p>
      {!!preview.unrecognized_files.length && (
        <p className="laporan-meta">Tabel tidak dikenali di {preview.unrecognized_files.join(", ")}.</p>
      )}
      <table id={tabelId} className="counting-tabel" hidden={!lihat}>
        <thead><tr><th scope="col">Tabel</th><th scope="col">File</th><th scope="col">Sheet</th><th scope="col" className="angka">Baris judul</th></tr></thead>
        <tbody>{preview.tables.map(({ role, file, sheet, header_row }, index) => (
          <tr key={index}><td>{roles[role]}</td><td>{file}</td><td>{sheet}</td><td className="angka">{header_row}</td></tr>
        ))}</tbody>
      </table>
    </div>
  );
}

export function PengaturanCounting({ preview, settings, disabled, onChange }: {
  preview: Preview;
  settings: Settings;
  disabled: boolean;
  onChange: (settings: Settings) => void;
}) {
  const codes = gudangPeriode(preview, settings.period);
  const periodeId = useId();
  const urutanId = useId();
  const remainderHintId = useId();
  const batchHintId = useId();
  const urutanHintId = useId();
  const site = siteTunggal(preview, settings);
  const batchSamaMati = !settings.steps.exact_batch && site === "PLANT1";
  const urutanPlant2 = site === "PLANT2" && settings.steps.endqty && settings.steps.endqty_order === "priority"
    && !settings.steps.next_usage;
  const hint = (step: Langkah) =>
    step === "remainder_last" ? remainderHintId
      : step === "exact_batch" && batchSamaMati ? batchHintId
        : (step === "endqty" || step === "next_usage") && urutanPlant2 ? urutanHintId
          : undefined;
  // Keterangan menempel di bawah pilihannya.
  const keterangan: Partial<Record<Langkah, ReactNode>> = {
    exact_batch: batchSamaMati && (
      <p id={batchHintId} className="counting-ket">
        Tidak dipakai untuk PLANT1: gudang PLANT1 mengisi Counted menurut urutan on-hand.
      </p>
    ),
    next_usage: urutanPlant2 && (
      <p id={urutanHintId} className="counting-ket">
        Untuk PLANT2, Next usage tidak ditambahkan di atas on-hand, mengikuti pola rekonsiliasi gudang PLANT2.
      </p>
    ),
    remainder_last: (
      <p id={remainderHintId} className="counting-ket">
        Sisa qty LEGACY yang tidak tertampung dibebankan ke baris app terakhir di grup, sesuai rekonsiliasi manual gudang.
      </p>
    ),
  };

  function ubahGudang(code: string, field: keyof Destination, value: string) {
    onChange(ikutiBawaanSite(preview, settings, {
      ...settings,
      warehouses: { ...settings.warehouses, [code]: { ...settings.warehouses[code], [field]: value } },
    }));
  }

  return (
    <fieldset className="counting-settings" disabled={disabled} aria-label="Pengaturan counting">
      <label className="counting-label" htmlFor={periodeId}>Periode LEGACY</label>
      <select id={periodeId} className="counting-periode" value={settings.period}
        onChange={(e) => onChange(ikutiBawaanSite(preview, settings, { ...settings, period: e.target.value }))}>
        {preview.periods.map(({ period }) => <option key={period} value={period}>{namaPeriode(period)}</option>)}
      </select>
      {!!codes.length && (
        <table className="counting-tabel counting-tujuan">
          <caption className="counting-label">Tujuan di app</caption>
          <thead><tr><th scope="col">Warehouse LEGACY</th><th scope="col">Site app</th><th scope="col">Warehouse app</th></tr></thead>
          <tbody>{codes.map((code) => (
            <tr key={code}>
              <td>{code}</td>
              <td>
                <input aria-label={`Site app untuk ${code}`} value={settings.warehouses[code].site} required
                  onChange={(e) => ubahGudang(code, "site", e.target.value)} />
              </td>
              <td>
                <input aria-label={`Warehouse app untuk ${code}`} value={settings.warehouses[code].warehouse} required
                  onChange={(e) => ubahGudang(code, "warehouse", e.target.value)} />
              </td>
            </tr>
          ))}</tbody>
        </table>
      )}
      <p className="counting-label" id={urutanId}>Urutan pengisian Counted</p>
      <div className="counting-steps" role="group" aria-labelledby={urutanId}>
        {allocations.map(([step, label]) => (
          <div className="counting-pilihan" key={step}>
            <label>
              <input type="checkbox" checked={settings.steps[step]}
                aria-describedby={hint(step)}
                onChange={(e) => onChange({ ...settings, steps: { ...settings.steps, [step]: e.target.checked } })} />
              {label}
            </label>
            {step === "endqty" && (
              <select aria-label="Urutan on-hand" value={settings.steps.endqty_order} disabled={!settings.steps.endqty}
                aria-describedby={urutanPlant2 ? urutanHintId : undefined}
                onChange={(e) => onChange({ ...settings, steps: { ...settings.steps, endqty_order: e.target.value as EndqtyOrder } })}>
                <option value="sheet">Urutan sheet</option>
                <option value="priority">Next Usage dulu, lalu ENDQTY terkecil</option>
              </select>
            )}
            {keterangan[step]}
          </div>
        ))}
      </div>
    </fieldset>
  );
}

export function GalatCounting({ errors }: { errors: Issue[] }) {
  return (
    <table className="counting-tabel">
      <thead>
        <tr>
          <th scope="col">File</th>
          <th scope="col" className="counting-lebar">Sheet</th>
          <th scope="col" className="angka counting-lebar">Baris</th>
          <th scope="col">Masalah</th>
        </tr>
      </thead>
      <tbody>{errors.map((issue, index) => "group" in issue ? (
        <tr key={index}>
          <td>Grup {issue.group.pn}<small>{issue.group.customer} · {issue.group.site}</small></td>
          <td className="counting-lebar">–</td>
          <td className="angka counting-lebar">–</td>
          <td>{issue.message}</td>
        </tr>
      ) : (
        <tr key={index}>
          <td>{issue.file}<small className="counting-sempit">{issue.sheet} · Baris {issue.row}</small></td>
          <td className="counting-lebar">{issue.sheet}</td>
          <td className="angka counting-lebar">{issue.row}</td>
          <td>{issue.message}</td>
        </tr>
      ))}</tbody>
    </table>
  );
}

function TabelGrup({ groups, site }: { groups: Group[]; site: boolean }) {
  return (
    <table className="counting-tabel">
      <thead>
        <tr>
          {site && <th scope="col">Site</th>}
          <th scope="col">Part number</th>
          <th scope="col" className="counting-lebar">Customer</th>
          <th scope="col" className="angka">LEGACY</th>
          <th scope="col" className="angka">Counted</th>
          <th scope="col" className="angka">Selisih</th>
        </tr>
      </thead>
      <tbody>{groups.map((group) => (
        <tr key={JSON.stringify([group.site, group.pn, group.customer])}>
          {site && <td>{group.site}</td>}
          <td>{group.pn}<small className="counting-sempit">{group.customer}</small></td>
          <td className="counting-lebar">{group.customer}</td>
          <td className="angka">{angka.format(group.legacy_qty)}</td>
          <td className="angka">{angka.format(group.counted)}</td>
          <td className="angka">{angka.format(group.difference)}</td>
        </tr>
      ))}</tbody>
    </table>
  );
}

export function RingkasanCounting({ summary, errors, onUpload, onRecon, children }: {
  summary: Summary;
  errors: Issue[];
  onUpload: () => void;
  onRecon: () => void;
  /** Tautan lanjutan, satu baris dengan catatan site di bawah angka. */
  children?: ReactNode;
}) {
  const tabs = tabHasil(summary, errors);
  const [pilihan, setPilihan] = useState<TabHasil | null>(null);
  const aktif = tabs.find(({ id }) => id === pilihan) ?? tabs[0];
  const tabId = useId();
  const sites = new Set(summary.groups.map((group) => group.site));
  const site = sites.size === 1 ? [...sites][0] : null;
  return (
    <section className="counting-result" aria-label="Hasil Counting app">
      <div className="counting-result-head">
        <h3 className={summary.totals_equal ? "counting-equal" : "counting-different"} role="status">
          {summary.totals_equal ? <CheckCircleIcon size={22} aria-hidden /> : <WarningCircleIcon size={22} aria-hidden />}
          {summary.totals_equal ? "Total sama" : `Total beda ${angka.format(summary.difference)}`}
        </h3>
        <div className="counting-downloads">
          <button type="button" className="laporan-tombol counting-download" aria-label="Unduh rekonsiliasi" onClick={onRecon}>
            <DownloadSimpleIcon size={16} aria-hidden /> Rekonsiliasi
          </button>
          <button type="button" className="laporan-tombol utama counting-download" aria-label="Unduh file upload app" onClick={onUpload}>
            <DownloadSimpleIcon size={16} aria-hidden /> File upload app
          </button>
        </div>
      </div>
      <dl className="counting-angka">
        <div><dt>Qty LEGACY</dt><dd>{angka.format(summary.total_legacy_qty)}</dd></div>
        <div><dt>Counted app</dt><dd>{angka.format(summary.total_counted)}</dd></div>
        <div><dt>Selisih (LEGACY − app)</dt><dd>{angka.format(summary.difference)}</dd></div>
        <div><dt>Grup cocok</dt><dd>{angka.format(summary.status_counts.matched)}</dd></div>
        <div><dt>Grup dengan sisa</dt><dd>{angka.format(summary.remainder_groups)}</dd></div>
      </dl>
      {(site || children) && (
        <p className="counting-info">
          {site && `Semua grup di site ${site}`}
          {site && children && " · "}
          {children}
        </p>
      )}
      {summary.appended_rows > 0 && (
        <p className="counting-catatan">
          <WarningCircleIcon size={16} aria-hidden />
          <span>
            Sebelum upload: daftarkan batch untuk <strong>{angka.format(summary.appended_rows)} baris kuning</strong> di daftar batch di app.
          </span>
        </p>
      )}
      {aktif && (
        <>
          <div className="search-tabs counting-tabs" role="tablist" aria-label="Rincian hasil">
            {tabs.map(({ id, label, jumlah }) => (
              <button key={id} type="button" role="tab" id={`${tabId}-${id}`} aria-selected={id === aktif.id}
                aria-controls={`${tabId}-isi`} onClick={() => setPilihan(id)}>
                {label} <span className="tab-count">{angka.format(jumlah)}</span>
              </button>
            ))}
          </div>
          <div role="tabpanel" id={`${tabId}-isi`} aria-labelledby={`${tabId}-${aktif.id}`}>
            {aktif.id === "galat"
              ? <GalatCounting errors={errors} />
              : <TabelGrup groups={summary.groups.filter((group) => group.status === aktif.id)} site={!site} />}
          </div>
        </>
      )}
    </section>
  );
}

export function StatusKemajuan({ kemajuan }: { kemajuan: Kemajuan }) {
  const unggah = kemajuan !== "menghitung" && kemajuan.terkirim < kemajuan.total ? kemajuan : null;
  return (
    <span className="counting-status" role="status">
      {teksKemajuan(kemajuan)}
      {unggah && <progress aria-label="Kemajuan unggahan" max={unggah.total} value={unggah.terkirim} />}
    </span>
  );
}

/** Tabel yang dikenali tampil di daftar file; di sini cukup yang masih kurang. */
function tabelKurang(preview: Preview) {
  if (!preview.missing.length) return "Periode LEGACY belum ditemukan. Periksa kolom Period pada file LEGACY.";
  return `Tabel ${preview.missing.map((role) => roles[role]).join(", ")} belum ditemukan. Tambahkan filenya, lalu periksa lagi.`;
}

function pesan(e: unknown) {
  return e instanceof Error ? e.message : "File belum bisa diproses. Coba lagi.";
}

export function CountingAppPage({ onKembali }: { onKembali: () => void }) {
  const [alur, kirim] = useReducer(alurCounting, ALUR_AWAL);
  // Di panel extension judul dan tombol kembali ada di kepala panel.
  const diPanel = usePageHead("Counting app", "Kembali ke Aplikasi", onKembali);
  const [kemajuan, setKemajuan] = useState<Kemajuan | null>(null);
  const [seret, setSeret] = useState(false);
  const { layar, files, session, settings, hasil, error } = alur;
  const sibuk = kemajuan !== null;
  const masalah = masalahUnggahan(files);
  const lengkap = !!session && !!settings && sesiLengkap(session, settings);
  const codes = session && settings ? gudangPeriode(session.preview, settings.period) : [];
  const tujuanLengkap = !!settings && codes.every((code) => {
    const { site, warehouse } = settings.warehouses[code];
    return site.trim() && warehouse.trim();
  });
  const langkah = useRef<HTMLOListElement>(null);
  const formFile = useRef<HTMLFormElement>(null);
  const layarTampil = useRef(layar);
  const dihapus = useRef<number | null>(null);
  const sesiTerbuka = useRef<string | null>(null);
  const terpasang = useRef(true);

  // Layar berganti: fokus pindah ke daftar langkah, bukan jatuh ke body.
  useEffect(() => {
    if (layarTampil.current === layar) return;
    layarTampil.current = layar;
    langkah.current?.focus();
  }, [layar]);

  // Setelah file dibuang: fokus ke tombol hapus berikutnya, atau ke zona unggah bila daftar kosong.
  useEffect(() => {
    const index = dihapus.current;
    if (index === null) return;
    dihapus.current = null;
    const tombol = formFile.current?.querySelectorAll<HTMLButtonElement>(".file-tutup");
    (tombol?.length ? tombol[Math.min(index, tombol.length - 1)] : formFile.current?.querySelector<HTMLButtonElement>(".counting-drop"))?.focus();
  }, [files]);

  // Unduhan ikut di jawaban proses, jadi sesi server boleh ditutup kapan pun halaman ditinggal.
  useEffect(() => {
    sesiTerbuka.current = session?.id ?? null;
  }, [session]);
  useEffect(() => {
    terpasang.current = true;
    return () => {
      terpasang.current = false;
      if (sesiTerbuka.current) void tutupCounting(sesiTerbuka.current).catch(() => {});
      sesiTerbuka.current = null;
    };
  }, []);

  function tutupSesi() {
    if (session) void tutupCounting(session.id).catch(() => {});
  }

  function gantiFile(next: File[]) {
    tutupSesi();
    kirim({ type: "files", files: next });
  }

  function mulaiLagi() {
    tutupSesi();
    kirim({ type: "ulang" });
  }

  async function periksa() {
    if (sibuk || !files.length || masalah) return;
    if (session) {
      if (lengkap) kirim({ type: "layar", layar: "pengaturan" });
      return;
    }
    const total = files.length;
    kirim({ type: "mulai" });
    setKemajuan({ terkirim: 0, total });
    try {
      const baru = await unggahCounting(files, (terkirim) => setKemajuan({ terkirim, total }));
      // Halaman sudah ditinggal selama mengunggah: sesi yang baru dibuat langsung ditutup.
      if (!terpasang.current) {
        void tutupCounting(baru.id).catch(() => {});
        return;
      }
      kirim({ type: "terunggah", session: baru });
    } catch (e) {
      kirim({ type: "gagal", error: pesan(e), sesiHilang: false });
    } finally {
      setKemajuan(null);
    }
  }

  async function hitung() {
    if (sibuk || !session || !settings || !lengkap || !tujuanLengkap) return;
    kirim({ type: "mulai" });
    setKemajuan("menghitung");
    try {
      const warehouses = Object.fromEntries(codes.map((code) => [code, settings.warehouses[code]]));
      kirim({ type: "terhitung", hasil: await prosesCounting(session.id, { ...settings, warehouses }) });
    } catch (e) {
      kirim({ type: "gagal", error: pesan(e), sesiHilang: e instanceof ApiError && e.status === 404 });
    } finally {
      setKemajuan(null);
    }
  }

  const kePengaturan = () => kirim({ type: "layar", layar: "pengaturan" });
  const keFile = () => kirim({ type: "layar", layar: "file" });

  return (
    <section className={"page docs-page laporan-it counting-app" + (diPanel ? " counting-di-panel" : "")} aria-label="Counting app"
      // Seluruh halaman menahan file yang dijatuhkan, supaya file tidak terbuka di tab; hanya langkah 1 yang menerimanya.
      onDragOver={(e) => {
        if (!seretFile(e)) return;
        e.preventDefault();
        const terima = layar === "file" && !sibuk;
        e.dataTransfer.dropEffect = terima ? "copy" : "none";
        setSeret(terima);
      }}
      onDragLeave={(e) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setSeret(false);
      }}
      onDrop={(e) => {
        if (!seretFile(e)) return;
        e.preventDefault();
        setSeret(false);
        if (layar === "file" && !sibuk && e.dataTransfer.files.length) gantiFile(tambahFile(files, Array.from(e.dataTransfer.files)));
      }}>
      {/* Sesi server ditutup saat halaman dilepas. */}
      {!diPanel && (
        <button type="button" className="counting-crumb" disabled={sibuk} onClick={onKembali}>
          <CaretLeftIcon size={14} aria-hidden /> Aplikasi
        </button>
      )}
      <h2>Counting app</h2>
      {layar === "file" && <p className="docs-lead muted">Isi kolom Counted dari LEGACY, siap diunggah ke app.</p>}
      <LangkahCounting ref={langkah} layar={layar} />

      {layar === "file" && (
        <form ref={formFile} className="counting-layar" onSubmit={(e) => { e.preventDefault(); void periksa(); }}>
          <KotakFile seret={seret} disabled={sibuk} onTambah={(baru) => { if (baru.length) gantiFile(tambahFile(files, baru)); }} />
          <DaftarFile files={files} preview={session?.preview} disabled={sibuk} onHapus={(index) => {
            dihapus.current = index;
            gantiFile(files.filter((_, i) => i !== index));
          }} />
          {session && !lengkap && <p className="form-error" role="alert">{tabelKurang(session.preview)}</p>}
          {files.length > 6 && masalah && <p className="form-error" role="alert">{masalah}</p>}
          {error && <p className="form-error" role="alert">{error}</p>}
          <div className="counting-aksi">
            <button type="submit" className="laporan-tombol utama" disabled={sibuk || !files.length || !!masalah || (!!session && !lengkap)}>
              {lengkap ? "Lanjut" : "Periksa file"}
            </button>
            {kemajuan ? <StatusKemajuan kemajuan={kemajuan} />
              : !!files.length && !session && <span className="counting-status">Bakase mencari tabelnya dulu. Belum ada yang dihitung.</span>}
          </div>
        </form>
      )}

      {layar === "pengaturan" && session && settings && (
        <form className="counting-layar" onSubmit={(e) => { e.preventDefault(); void hitung(); }}>
          <RingkasFile jumlah={files.length} preview={session.preview} disabled={sibuk} onGanti={keFile} />
          <PengaturanCounting preview={session.preview} settings={settings} disabled={sibuk}
            onChange={(next) => kirim({ type: "pengaturan", settings: next })} />
          {error && <p className="form-error" role="alert">{error}</p>}
          <div className="counting-aksi">
            <button type="button" className="laporan-tombol" disabled={sibuk} onClick={keFile}>Kembali</button>
            <button type="submit" className="laporan-tombol utama" disabled={sibuk || !tujuanLengkap}>Proses Excel</button>
            {kemajuan && <StatusKemajuan kemajuan={kemajuan} />}
          </div>
        </form>
      )}

      {layar === "hasil" && hasil?.status === "row_errors" && (
        <section className="counting-result" aria-label="Kesalahan sumber">
          <p className="form-error counting-galat" role="alert">
            <WarningCircleIcon size={16} aria-hidden />
            <span>
              <strong>Belum bisa dihitung: {angka.format(hasil.errors.length)} kesalahan perlu diperbaiki di Excel.</strong>
              {" "}Perbaiki, lalu unggah lagi filenya.
            </span>
          </p>
          <GalatCounting errors={hasil.errors} />
          <div className="counting-aksi">
            <button type="button" className="laporan-tombol utama" onClick={mulaiLagi}>Unggah file yang sudah diperbaiki</button>
            <button type="button" className="laporan-tombol" onClick={kePengaturan}>Ubah pengaturan</button>
          </div>
        </section>
      )}
      {layar === "hasil" && hasil?.status === "complete" && (
        <RingkasanCounting summary={hasil.summary} errors={hasil.errors}
          onUpload={() => unduhCounting(hasil.upload)} onRecon={() => unduhCounting(hasil.recon)}>
          <button type="button" className="laporan-tautan" onClick={kePengaturan}>Ubah pengaturan</button>
          {" · "}
          <button type="button" className="laporan-tautan" onClick={mulaiLagi}>Mulai dengan file lain</button>
        </RingkasanCounting>
      )}
    </section>
  );
}
