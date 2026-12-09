import { ClipboardTextIcon, SquaresFourIcon, TableIcon } from "@phosphor-icons/react";
import { useState } from "react";
import type { AppCard } from "./api";
import { CountingAppPage } from "./CountingAppPage";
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

function AppCardText({ app }: { app: AppCard }) {
  return (
    <>
      <span className="app-icon" aria-hidden><AppIcon id={app.id} /></span>
      <span className="app-text">
        <span className="app-name">
          {app.name}
          {!app.ready && <span className="app-soon">Disiapkan</span>}
        </span>
        <span className="app-desc">{app.description}</span>
      </span>
    </>
  );
}

/** Halaman Aplikasi. Daftar dan izinnya dari server (`/api/apps`). */
export function AppsPage({ apps, pekerjaan = null }: { apps: AppCard[]; pekerjaan?: string | null }) {
  const [buka, setBuka] = useState<string | null>(pekerjaan === null ? null : "laporan-it");
  // Pekerjaan dari File Saya hanya dibuka sekali; kembali ke Aplikasi melupakannya.
  const [awal, setAwal] = useState(pekerjaan);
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
            <button type="button" className="app-card app-card-open" onClick={() => setBuka(app.id)}>
              <AppCardText app={app} />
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
