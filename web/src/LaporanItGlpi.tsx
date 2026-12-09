import { useState } from "react";
import type { FormEvent } from "react";
import type { SambunganGlpi } from "./laporanItApi";

/** Status sambungan GLPI di kepala Laporan IT: nama akun dan tombol Ganti token. */
export function StatusGlpi({ nama, buka, onBuka }: { nama: string | null; buka: boolean; onBuka: (buka: boolean) => void }) {
  return (
    <p className="laporan-meta laporan-status-glpi">
      GLPI: <strong>{nama}</strong>
      {" · "}
      <button type="button" className="laporan-tautan" aria-expanded={buka} onClick={() => onBuka(!buka)}>{buka ? "Batal" : "Ganti token"}</button>
    </p>
  );
}

export function SambunganGlpiBox({
  sambungan,
  galatMuat,
  onCobaLagi,
  onHubungkan,
  onPutuskan,
  onTutup,
}: {
  sambungan: SambunganGlpi | null;
  galatMuat?: string;
  onCobaLagi?: () => void;
  onHubungkan: (token: string) => Promise<void>;
  onPutuskan: () => Promise<void>;
  /** Form dibuka dari Ganti token di kepala (`StatusGlpi`): baris status tidak ditampilkan lagi,
   * dan form ditutup lewat fungsi ini setelah berhasil. */
  onTutup?: () => void;
}) {
  const [bukaSendiri, setBuka] = useState(false);
  const buka = bukaSendiri || !!onTutup;
  const [token, setToken] = useState("");
  const [sibuk, setSibuk] = useState(false);
  const [error, setError] = useState("");

  async function ubah(aksi: () => Promise<void>) {
    setSibuk(true);
    setError("");
    try {
      await aksi();
      setToken("");
      setBuka(false);
      onTutup?.();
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

  if (!sambungan && !galatMuat) return null;
  return (
    <div className="laporan-glpi">
      {sambungan?.terhubung && !onTutup && (
        <p className="laporan-meta">
          GLPI terhubung sebagai <strong>{sambungan.nama}</strong>
          {" · "}
          <button type="button" className="laporan-tautan" aria-expanded={buka} disabled={sibuk} onClick={() => {
            setBuka(!bukaSendiri);
            setToken("");
            setError("");
          }}>{buka ? "Batal" : "Ganti token"}</button>
        </p>
      )}
      {(!sambungan?.terhubung || buka || galatMuat) && (
        <section className="laporan-sambungan" aria-label="Hubungkan GLPI">
          <h3>Hubungkan GLPI</h3>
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
      )}
    </div>
  );
}

function TutorialGlpi() {
  return (
    <details className="laporan-tutorial" open>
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
