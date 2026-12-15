import { XIcon } from "@phosphor-icons/react";
import { useId, useLayoutEffect, useRef, useState } from "react";
import type { FormEvent } from "react";
import type { SambunganGlpi } from "./laporanItApi";

/** Status sambungan GLPI di kepala Laporan IT; Ganti token atau Hubungkan membuka dialog token.
 * Kalau status gagal dimuat, baris ini jadi pesan galat (dengan pesan server, supaya terbaca juga di
 * layar sentuh) dan Coba lagi. */
export function StatusGlpi({ sambungan, galat, onCobaLagi, onBuka }: {
  sambungan: SambunganGlpi | null;
  galat?: string;
  onCobaLagi?: () => void;
  onBuka: (tombol: HTMLElement) => void;
}) {
  if (galat && !sambungan) {
    return (
      <p className="laporan-meta laporan-status-glpi laporan-status-galat" role="alert">
        {`Status GLPI gagal dimuat: ${galat}`}
        {onCobaLagi && <>{" · "}<button type="button" className="laporan-tautan" onClick={onCobaLagi}>Coba lagi</button></>}
      </p>
    );
  }
  const terhubung = sambungan?.terhubung === true;
  return (
    <p className="laporan-meta laporan-status-glpi">
      {terhubung ? <>GLPI: <strong>{sambungan.nama}</strong></> : "GLPI belum terhubung"}
      {" · "}
      <button type="button" className="laporan-tautan" aria-haspopup="dialog" onClick={(e) => onBuka(e.currentTarget)}>
        {!terhubung ? "Hubungkan" : "Ganti token"}
      </button>
    </p>
  );
}

type PropsSambungan = {
  sambungan: SambunganGlpi | null;
  galatMuat?: string;
  onCobaLagi?: () => void;
  onHubungkan: (token: string) => Promise<void>;
  onPutuskan: () => Promise<void>;
};

/** Isi dialog token: form, Putuskan sambungan, dan tutorial yang tertutup dulu. */
export function SambunganGlpiBox({
  sambungan,
  galatMuat,
  onCobaLagi,
  onHubungkan,
  onPutuskan,
  judulId,
  onSelesai,
}: PropsSambungan & { judulId?: string; onSelesai?: () => void }) {
  const [token, setToken] = useState("");
  const [sibuk, setSibuk] = useState(false);
  const [error, setError] = useState("");

  async function ubah(aksi: () => Promise<void>) {
    setSibuk(true);
    setError("");
    try {
      await aksi();
      setToken("");
      onSelesai?.();
    } catch (e) {
      setError(e instanceof Error ? e.message : "Sambungan GLPI gagal. Coba lagi.");
    } finally {
      setSibuk(false);
    }
  }

  function hubungkan(e: FormEvent) {
    e.preventDefault();
    void ubah(() => onHubungkan(token.trim()));
  }

  return (
    <section className="laporan-sambungan" aria-labelledby={judulId}>
      <h3 id={judulId}>{sambungan?.terhubung ? "Ganti token GLPI" : "Hubungkan GLPI"}</h3>
      <p className="laporan-meta">Token dipakai untuk membuat tiket atas namamu dan disimpan terenkripsi di server.</p>
      <form className="laporan-baris" onSubmit={hubungkan}>
        <input type="password" aria-label="Token API GLPI" placeholder="Tempel token API GLPI di sini" autoComplete="off" value={token} onChange={(e) => setToken(e.target.value)} disabled={sibuk} maxLength={512} />
        <button type="submit" className="laporan-tombol utama" disabled={sibuk || !token.trim()}>{sibuk ? "Memproses…" : "Hubungkan"}</button>
      </form>
      {(error || galatMuat) && <p className="form-error" role="alert">
        {error || galatMuat}
        {!error && onCobaLagi && <> <button type="button" className="laporan-tautan" onClick={onCobaLagi}>Coba lagi</button></>}
      </p>}
      {sambungan?.terhubung && (
        <button type="button" className="laporan-tautan" disabled={sibuk} onClick={() => void ubah(onPutuskan)}>Putuskan sambungan GLPI</button>
      )}
      <TutorialGlpi />
    </section>
  );
}

/** Form token GLPI di dialog modal. Fokus kembali ke tombol pembukanya saat ditutup. */
export function DialogGlpi({ pembuka, onTutup, ...props }: PropsSambungan & { pembuka: HTMLElement; onTutup: () => void }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const judulId = useId();
  useLayoutEffect(() => {
    const element = dialog.current!;
    if (!element.open) element.showModal();
    // Fokus ke kolom token, bukan ke tombol tutup yang pertama di urutan.
    element.querySelector<HTMLInputElement>("input[type=password]")?.focus();
  }, []);

  return (
    <dialog
      ref={dialog}
      className="laporan-dialog"
      aria-labelledby={judulId}
      onClose={() => {
        onTutup();
        pembuka.focus({ preventScroll: true });
      }}
    >
      <button type="button" className="icon-btn laporan-dialog-tutup" aria-label="Tutup" onClick={() => dialog.current?.close()}>
        <XIcon size={18} aria-hidden />
      </button>
      <SambunganGlpiBox {...props} judulId={judulId} onSelesai={() => dialog.current?.close()} />
    </dialog>
  );
}

function TutorialGlpi() {
  return (
    <details className="laporan-tutorial laporan-tutorial-glpi">
      <summary>Cara mendapatkan token (1 menit)</summary>
      <ol>
        <li>Buka <a href="https://glpi.example.com" target="_blank" rel="noreferrer">glpi.example.com</a> dan login seperti biasa.</li>
        <li>Klik nama kamu di kanan atas, pilih <strong>My settings</strong> (Pengaturan saya).</li>
        <li>
          Di bagian <strong>Remote access keys</strong>, centang <strong>Regenerate</strong> di baris <strong>API token</strong>, lalu klik <strong>Save</strong>.
          <div className="laporan-contoh">
            <span className="laporan-meta">Contoh tampilan</span>
            <div><span>API token</span><span aria-hidden>••••••••••••</span><strong>☐ Regenerate</strong></div>
            <div><span className="laporan-contoh-simpan">Save</span></div>
          </div>
        </li>
        <li>Token muncul di baris API token. Salin, lalu tempel di kotak atas.</li>
      </ol>
      <p className="laporan-meta">Kalau sebelumnya sudah punya token, Regenerate mematikan token lama.</p>
    </details>
  );
}
