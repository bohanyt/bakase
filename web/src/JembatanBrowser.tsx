import { useEffect, useState } from "react";
import { SISTEM, putaranJembatan } from "./jembatan";

/** Pekerja jembatan browser selama user login. Selama server masih butuh tab ini
 * (misalnya kiriman tiket GLPI berjalan), tampil penanda dengan bar berjalan dan browser
 * memperingatkan sebelum tab ditutup. Dipasang ulang per akun (lihat `key` di `App.tsx`). */
export function JembatanBrowser({ akun }: { akun: number }) {
  const [sibuk, setSibuk] = useState(false);
  const [tampil, setTampil] = useState(false);
  const [sistem, setSistem] = useState("glpi");
  useEffect(() => {
    const henti = new AbortController();
    let jalan: string | null = null;
    let tertunda = false;
    let jeda: ReturnType<typeof setTimeout> | undefined;
    const perbarui = () => {
      const kini = jalan !== null || tertunda;
      setSibuk(kini);
      clearTimeout(jeda);
      // Penanda tetap tampil sebentar setelah selesai, supaya tidak berkedip di antara langkah.
      if (kini) setTampil(true);
      else jeda = setTimeout(() => setTampil(false), 1500);
    };
    void putaranJembatan(
      henti.signal,
      akun,
      (s) => {
        jalan = s;
        if (s) setSistem(s);
        perbarui();
      },
      (ada) => {
        tertunda = ada;
        perbarui();
      },
    );
    return () => {
      henti.abort();
      clearTimeout(jeda);
    };
  }, [akun]);
  useEffect(() => {
    if (!sibuk) return;
    const cegah = (e: BeforeUnloadEvent) => {
      e.preventDefault();
      e.returnValue = "";
    };
    window.addEventListener("beforeunload", cegah);
    return () => window.removeEventListener("beforeunload", cegah);
  }, [sibuk]);
  if (!tampil) return null;
  const nama = Object.prototype.hasOwnProperty.call(SISTEM, sistem) ? SISTEM[sistem].nama : sistem;
  return (
    <div className="jembatan-sibuk" role="status">
      <span>Bakase sedang memakai {nama} lewat browser ini. Jangan tutup tab sampai selesai.</span>
      <span className="jembatan-bar" aria-hidden />
    </div>
  );
}
