import { ArrowLeftIcon, CheckCircleIcon, DownloadSimpleIcon, WarningCircleIcon } from "@phosphor-icons/react";
import { Fragment, useId, useState } from "react";
import { ApiError } from "./api";
import { ikutiBawaanSite, masalahUnggahan, pengaturanAwal, prosesCounting, siteTunggal, tutupCounting, unduhCounting, unggahCounting } from "./countingAppApi";
import type { CountingResult, Destination, EndqtyOrder, Issue, Preview, Role, Settings, Status, Steps, Summary } from "./countingAppApi";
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

const statusLabels: Record<Status, string> = {
  match: "Match",
  qty_difference: "Qty difference",
  legacy_only: "LEGACY only",
  app_only: "app only",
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

export function PengaturanCounting({ preview, settings, disabled, onChange }: {
  preview: Preview;
  settings: Settings;
  disabled: boolean;
  onChange: (settings: Settings) => void;
}) {
  const codes = gudangPeriode(preview, settings.period);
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

  function ubahGudang(code: string, field: keyof Destination, value: string) {
    onChange(ikutiBawaanSite(preview, settings, {
      ...settings,
      warehouses: { ...settings.warehouses, [code]: { ...settings.warehouses[code], [field]: value } },
    }));
  }

  return (
    <fieldset className="counting-settings" disabled={disabled}>
      <legend>Pengaturan counting</legend>
      <label className="counting-field">
        <span>Periode LEGACY</span>
        <select value={settings.period}
          onChange={(e) => onChange(ikutiBawaanSite(preview, settings, { ...settings, period: e.target.value }))}>
          {preview.periods.map(({ period }) => <option key={period}>{period}</option>)}
        </select>
      </label>
      {!!codes.length && (
        <div className="counting-warehouses">
          {codes.map((code) => (
            <fieldset className="counting-mapping" key={code}>
              <legend>Warehouse LEGACY {code}</legend>
              <div className="counting-inputs">
                <label className="counting-field">
                  <span>Site app</span>
                  <input value={settings.warehouses[code].site} required
                    onChange={(e) => ubahGudang(code, "site", e.target.value)} />
                </label>
                <label className="counting-field">
                  <span>Warehouse app</span>
                  <input value={settings.warehouses[code].warehouse} required
                    onChange={(e) => ubahGudang(code, "warehouse", e.target.value)} />
                </label>
              </div>
            </fieldset>
          ))}
        </div>
      )}
      <div className="counting-steps" role="group" aria-label="Langkah pengisian Counted">
        {allocations.map(([step, label]) => (
          <Fragment key={step}>
            <label>
              <input type="checkbox" checked={settings.steps[step]}
                aria-describedby={hint(step)}
                onChange={(e) => onChange({ ...settings, steps: { ...settings.steps, [step]: e.target.checked } })} />
              {label}
            </label>
            {step === "endqty" && (
              <label className="counting-order">
                Urutan on-hand
                <select value={settings.steps.endqty_order} disabled={!settings.steps.endqty}
                  aria-describedby={urutanPlant2 ? urutanHintId : undefined}
                  onChange={(e) => onChange({ ...settings, steps: { ...settings.steps, endqty_order: e.target.value as EndqtyOrder } })}>
                  <option value="sheet">Urutan sheet</option>
                  <option value="priority">Next Usage dulu, lalu ENDQTY terkecil</option>
                </select>
              </label>
            )}
          </Fragment>
        ))}
        {batchSamaMati && (
          <p id={batchHintId} className="laporan-meta">
            Batch yang sama tidak dipakai untuk PLANT1, karena gudang PLANT1 mengisi Counted menurut urutan on-hand.
          </p>
        )}
        {urutanPlant2 && (
          <p id={urutanHintId} className="laporan-meta">
            Untuk PLANT2, Next usage tidak ditambahkan di atas on-hand, mengikuti pola rekonsiliasi gudang PLANT2.
          </p>
        )}
        <p id={remainderHintId} className="laporan-meta">
          Sisa qty LEGACY yang tidak tertampung dibebankan ke baris app terakhir di grup, sesuai rekonsiliasi manual gudang.
        </p>
      </div>
    </fieldset>
  );
}

export function GalatCounting({ errors, open }: { errors: Issue[]; open?: boolean }) {
  return (
    <details className="laporan-tutorial" open={open}>
      <summary>Kesalahan ({angka.format(errors.length)})</summary>
      {!!errors.length && <ul>{errors.map((issue, index) => (
        <li key={index}>
          <strong>{"group" in issue
            ? `${issue.group.site} · ${issue.group.pn} · ${issue.group.customer}`
            : `${issue.file} · ${issue.sheet} · Baris ${issue.row}`}</strong>
          {" · "}{issue.message}
        </li>
      ))}</ul>}
    </details>
  );
}

function DaftarGrup({ summary, status }: { summary: Summary; status: Exclude<Status, "match"> }) {
  const [open, setOpen] = useState(false);
  return (
    <details className="laporan-tutorial" onToggle={(e) => setOpen(e.currentTarget.open)}>
      <summary>{statusLabels[status]} ({angka.format(summary.status_counts[status])})</summary>
      {open && summary.status_counts[status] > 0 && (
        <ul>{summary.groups.filter((group) => group.status === status).map((group) => (
          <li key={JSON.stringify([group.site, group.pn, group.customer])}>
            <strong>{group.site} · {group.pn} · {group.customer}</strong>
            {" · "}LEGACY {angka.format(group.legacy_qty)}
            {" · "}Counted {angka.format(group.counted)}
            {" · "}Selisih {angka.format(group.difference)}
          </li>
        ))}</ul>
      )}
    </details>
  );
}

export function RingkasanCounting({ summary, errors, onUpload, onRecon }: {
  summary: Summary;
  errors: Issue[];
  onUpload: () => void;
  onRecon: () => void;
}) {
  return (
    <section className="laporan-daftar counting-result" aria-label="Hasil Counting app">
      <div className="counting-result-head">
        <h3 className={summary.totals_equal ? "counting-equal" : "counting-different"} role="status">
          {summary.totals_equal ? <CheckCircleIcon size={25} aria-hidden /> : <WarningCircleIcon size={25} aria-hidden />}
          {summary.totals_equal ? "Total sama" : "Total beda"}
        </h3>
        <div className="counting-downloads">
          <button type="button" className="laporan-tombol utama counting-download" onClick={onUpload}>
            <DownloadSimpleIcon size={16} aria-hidden /> Unduh file upload app
          </button>
          <button type="button" className="laporan-tombol counting-download" onClick={onRecon}>
            <DownloadSimpleIcon size={16} aria-hidden /> Unduh rekonsiliasi
          </button>
        </div>
      </div>
      <dl className="counting-totals">
        <div><dt>Qty LEGACY</dt><dd>{angka.format(summary.total_legacy_qty)}</dd></div>
        <div><dt>Counted app</dt><dd>{angka.format(summary.total_counted)}</dd></div>
        <div><dt>Selisih (LEGACY − app)</dt><dd>{angka.format(summary.difference)}</dd></div>
        <div><dt>Match</dt><dd>{angka.format(summary.status_counts.matched)}</dd></div>
        <div><dt>Grup dengan sisa</dt><dd>{angka.format(summary.remainder_groups)}</dd></div>
      </dl>
      {summary.appended_rows > 0 && (
        <p className="laporan-meta">
          Daftarkan batch pada {angka.format(summary.appended_rows)} baris kuning di daftar batch di app sebelum upload ke app.
        </p>
      )}
      <DaftarGrup summary={summary} status="qty_difference" />
      <DaftarGrup summary={summary} status="legacy_only" />
      <DaftarGrup summary={summary} status="app_only" />
      <GalatCounting errors={errors} />
    </section>
  );
}

export function CountingAppPage({ onKembali }: { onKembali: () => void }) {
  const [files, setFiles] = useState<File[]>([]);
  const [session, setSession] = useState<{ id: string; preview: Preview } | null>(null);
  const [settings, setSettings] = useState<Settings | null>(null);
  const [hasil, setHasil] = useState<CountingResult | null>(null);
  const [sibuk, setSibuk] = useState(false);
  const [error, setError] = useState("");
  const masalah = masalahUnggahan(files);
  const codes = session && settings ? gudangPeriode(session.preview, settings.period) : [];
  const siap = session && settings
    ? !session.preview.missing.length && !!settings.period && codes.every((code) => {
      const { site, warehouse } = settings.warehouses[code];
      return site.trim() && warehouse.trim();
    })
    : !!files.length && !masalah;

  function pilihFile(next: File[]) {
    if (session) void tutupCounting(session.id).catch(() => {});
    setFiles(next);
    setSession(null);
    setSettings(null);
    setHasil(null);
    setError("");
  }

  async function submit() {
    if (!siap || sibuk) return;
    setSibuk(true);
    setHasil(null);
    setError("");
    try {
      if (session && settings) {
        const warehouses = Object.fromEntries(codes.map((code) => [code, settings.warehouses[code]]));
        setHasil(await prosesCounting(session.id, { ...settings, warehouses }));
      } else {
        const next = await unggahCounting(files);
        setSession(next);
        setSettings(pengaturanAwal(next.preview));
      }
    } catch (e) {
      if (e instanceof ApiError && e.status === 404) {
        setSession(null);
        setSettings(null);
      }
      setError(e instanceof Error ? e.message : "File belum bisa diproses. Coba lagi.");
    } finally {
      setSibuk(false);
    }
  }

  return (
    <div className="page docs-page laporan-it counting-app">
      <button type="button" className="laporan-kembali" disabled={sibuk} onClick={() => {
        if (session) void tutupCounting(session.id).catch(() => {});
        onKembali();
      }}>
        <ArrowLeftIcon size={16} aria-hidden /> Aplikasi
      </button>
      <section className="laporan-layar" aria-label="Counting app">
        <header className="laporan-kepala laporan-judul"><h2>Counting app</h2></header>
        <div className="laporan-isi">
          <form className="counting-form" onSubmit={(e) => { e.preventDefault(); void submit(); }}>
            <label className="counting-field">
              <strong>File Excel (.xlsx, .xls)</strong>
              <input type="file" accept=".xlsx,.xls" multiple disabled={sibuk}
                onChange={(e) => pilihFile(Array.from(e.target.files ?? []))} />
            </label>
            <p className="laporan-meta">
              Pilih Counting app, LEGACY, PRODUCT, dan On-hand. NEXT_USAGES opsional. Bisa satu workbook atau beberapa file, maksimal 6 MiB per file.
            </p>
            {session && settings && (
              <>
                <details className="laporan-tutorial">
                  <summary>Tabel dikenali ({session.preview.tables.length})</summary>
                  <ul>{session.preview.tables.map(({ role, file, sheet, header_row }, index) => (
                    <li key={index}>{roles[role]} · {file} · {sheet} · Baris {header_row}</li>
                  ))}</ul>
                </details>
                {!!session.preview.missing.length && (
                  <p className="form-error" role="alert">Tabel {session.preview.missing.map((role) => roles[role]).join(", ")} belum ditemukan.</p>
                )}
                {!!session.preview.unrecognized_files.length && (
                  <p className="laporan-meta">Tabel tidak dikenali di {session.preview.unrecognized_files.join(", ")}.</p>
                )}
                {!session.preview.missing.length && (
                  settings.period ? <PengaturanCounting preview={session.preview} settings={settings} disabled={sibuk}
                    onChange={(next) => { setSettings(next); setHasil(null); }} />
                    : <p className="form-error" role="alert">Periode LEGACY belum ditemukan. Periksa kolom Period pada file LEGACY.</p>
                )}
              </>
            )}
            {(masalah || error) && <p className="form-error" role="alert">{masalah || error}</p>}
            <button type="submit" className="laporan-tombol utama" disabled={!siap || sibuk}>
              {session ? (sibuk ? "Menghitung…" : "Proses Excel") : (sibuk ? "Mengunggah…" : "Periksa file")}
            </button>
          </form>
        </div>
        {hasil?.status === "row_errors" && (
          <section className="laporan-daftar counting-result" aria-label="Kesalahan sumber">
            <p role="alert">Perbaiki baris berikut di Excel, lalu unggah kembali.</p>
            <GalatCounting errors={hasil.errors} open />
          </section>
        )}
        {hasil?.status === "complete" && (
          <RingkasanCounting summary={hasil.summary} errors={hasil.errors}
            onUpload={() => unduhCounting(hasil.upload)} onRecon={() => unduhCounting(hasil.recon)} />
        )}
      </section>
    </div>
  );
}
