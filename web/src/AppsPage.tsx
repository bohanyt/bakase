import { ClipboardTextIcon, SquaresFourIcon, TableIcon } from "@phosphor-icons/react";
import { useEffect, useState } from "react";
import { api, type AppCard } from "./api";
import { CountingAppPage } from "./CountingAppPage";
import { menungguKamu, PEKERJAAN, type Pekerjaan } from "./laporanItApi";
import { LaporanItPage } from "./LaporanItPage";

function AppIcon({ id }: { id: string }) {
  switch (id) {
    case "laporan-it":
      return <ClipboardTextIcon size={22} />;
    case "counting-app":
      return <TableIcon size={22} />;
    default:
      return <SquaresFourIcon size={22} />;
  }
}

/** Isi kartu aplikasi. `menunggu`: pekerjaan yang menunggu tindakan user, hanya untuk Laporan IT. */
export function AppCardText({ app, menunggu = null }: { app: AppCard; menunggu?: number | null }) {
  return (
    <>
      <span className="app-icon" aria-hidden><AppIcon id={app.id} /></span>
      <span className="app-text">
        <span className="app-name">{app.name}</span>
        <span className="app-desc">{app.description}</span>
        {!app.ready && <span className="app-soon">Disiapkan</span>}
        {!!menunggu && <span className="app-menunggu">{menunggu} perlu kamu cek</span>}
      </span>
    </>
  );
}

/** Halaman Aplikasi. Daftar dan izinnya dari server (`/api/apps`). */
export function AppsPage({ apps, pekerjaan = null }: { apps: AppCard[]; pekerjaan?: string | null }) {
  const [buka, setBuka] = useState<string | null>(pekerjaan === null ? null : "laporan-it");
  // Pekerjaan dari File Saya hanya dibuka sekali; kembali ke Aplikasi melupakannya.
  const [awal, setAwal] = useState(pekerjaan);
  const laporanIt = apps.some((app) => app.id === "laporan-it" && app.ready);
  // Jumlah yang menunggu dimuat ulang setiap kembali ke daftar aplikasi. Selama dimuat, dan kalau gagal,
  // kartu tampil tanpa jumlah daripada menyebut angka lama.
  const [menunggu, setMenunggu] = useState<number | null>(null);
  useEffect(() => {
    if (buka !== null || !laporanIt) return;
    let active = true;
    api<Pekerjaan[]>(PEKERJAAN).then(
      (jobs) => active && setMenunggu(jobs.filter(menungguKamu).length),
      () => active && setMenunggu(null),
    );
    return () => {
      active = false;
    };
  }, [buka, laporanIt]);
  function bukaAplikasi(id: string) {
    setMenunggu(null);
    setBuka(id);
  }
  if (buka === "laporan-it" && apps.some((app) => app.id === buka && app.ready)) {
    return <LaporanItPage awal={awal} onKembali={() => { setBuka(null); setAwal(null); }} />;
  }
  if (buka === "counting-app" && apps.some((app) => app.id === buka)) {
    return <CountingAppPage onKembali={() => setBuka(null)} />;
  }
  return (
    <div className="page docs-page apps-page">
      <h2>Aplikasi</h2>
      <p className="docs-lead muted">Pekerjaan yang punya langkah sendiri. Hanya aplikasi yang boleh kamu pakai yang muncul di sini.</p>
      <ul className="app-grid">
        {apps.map((app) => (app.id === "laporan-it" && app.ready) || app.id === "counting-app" ? (
          <li key={app.id}>
            <button type="button" className="app-card app-card-open" onClick={() => bukaAplikasi(app.id)}>
              <AppCardText app={app} menunggu={app.id === "laporan-it" ? menunggu : null} />
            </button>
          </li>
        ) : (
          <li key={app.id} className="app-card" aria-disabled={!app.ready || undefined}>
            <AppCardText app={app} />
          </li>
        ))}
      </ul>
    </div>
  );
}
