import { createContext, useContext, useEffect, useRef } from "react";

/** Halaman yang dibuka dari halaman lain (misalnya Laporan IT dari Aplikasi). Di panel extension
 * judul dan tombol kembalinya pindah ke kepala panel. */
export type PageHead = { title: string; backLabel: string; back: () => void };

/** `shown`: kepala sedang menampilkan judul dan tombol kembali halaman (di panel extension). */
export const PageHeadContext = createContext<{ set: (head: PageHead | null) => void; shown: boolean }>({
  set: () => {},
  shown: false,
});

/** Memasang judul dan tombol kembali di kepala selama komponen ini terpasang. Hasilnya true kalau
 * kepala menampilkannya, jadi halaman tidak perlu memasang judul dan tautan kembali sendiri. */
export function usePageHead(title: string, backLabel: string, back: () => void): boolean {
  const { set, shown } = useContext(PageHeadContext);
  // Fungsi kembali biasanya dibuat ulang tiap render; yang terbaru dibaca saat tombol ditekan.
  const latest = useRef(back);
  useEffect(() => {
    latest.current = back;
  });
  useEffect(() => {
    set({ title, backLabel, back: () => latest.current() });
    return () => set(null);
  }, [set, title, backLabel]);
  return shown;
}
