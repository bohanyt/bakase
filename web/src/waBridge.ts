// Tarik WhatsApp Web untuk Laporan IT. Bakase di panel extension meminta extension
// membaca tab web.whatsapp.com di sebelahnya. Pesan hanya dikirim ke, dan diterima dari,
// origin extension yang terdaftar (lihat pageBridge.ts).
import { api, type AuthOptions } from "./api";
import { allowedOrigin } from "./pageRead.ts";

import { bacaChats, bacaHasil, bacaUrutan, GagalWa, teks, type ChatWa, type HasilChatWa, type KonfigurasiWa } from "./waData";

export { GagalWa };
export type { ChatWa, HasilChatWa, KonfigurasiWa };

const DAFTAR_MS = 120_000;
/** Satu chat panjang dibaca paling lama 4 menit di extension; tanpa kabar selama ini dianggap putus. */
const DIAM_MS = 6 * 60_000;

let originRequest: Promise<string | null> | null = null;

/** Origin extension kalau Bakase dibuka di panelnya, dicek sekali per halaman. */
export function originPanel(): Promise<string | null> {
  originRequest ??= dalamPanel()
    ? api<AuthOptions>("/api/auth/options").then((o) => originExtension(o.extension_ids ?? []), () => null)
    : Promise.resolve(null);
  return originRequest;
}

/** Sama dengan pageBridge.inPanel/panelOrigin, tanpa memuat pageBridge (yang memasang pendengar
 * pesan saat dimuat). */
function dalamPanel(): boolean {
  return typeof window !== "undefined" && window.parent !== window
    && new URLSearchParams(window.location.search).get("panel") === "1";
}

function originExtension(extensionIds: readonly string[]): string | null {
  const origin = window.location.ancestorOrigins?.[0];
  return origin && allowedOrigin(origin, extensionIds) ? origin : null;
}

function newId(): string {
  return typeof crypto.randomUUID === "function" ? crypto.randomUUID() : `${Date.now()}-${Math.random()}`;
}

/** Chat yang ada kegiatannya sejak `dari`, dibaca dari daftar chat WhatsApp Web. */
export interface DaftarWa { chats: ChatWa[]; urutan: string[] | null; ganda: number }

export function daftarChatWa(origin: string, konfigurasi: KonfigurasiWa, dari: string): Promise<DaftarWa> {
  const id = newId();
  return new Promise((resolve, reject) => {
    const selesai = () => {
      clearTimeout(timer);
      window.removeEventListener("message", onMessage);
    };
    const onMessage = (event: MessageEvent) => {
      if (event.source !== window.parent || event.origin !== origin) return;
      const d = event.data;
      if (d?.type !== "app:wa-daftar-hasil" || d.id !== id) return;
      selesai();
      if (typeof d.error === "string") reject(new GagalWa(d.error, teks(d.kode, 40) || "tidak-dikenal"));
      else resolve({ chats: bacaChats(d.chats), urutan: bacaUrutan(d.urutan), ganda: Number(d.ganda) || 0 });
    };
    const timer = setTimeout(() => {
      selesai();
      reject(new GagalWa("Daftar chat terlalu lama dibaca. Coba lagi.", "waktu-habis"));
    }, DAFTAR_MS);
    window.addEventListener("message", onMessage);
    window.parent.postMessage({ type: "app:wa-daftar", id, konfigurasi, dari }, origin);
  });
}

export interface PermintaanTarik { konfigurasi: KonfigurasiWa; chats: string[]; dari: string; sampai: string; urutan: string[] | null }

/** Membaca chat terpilih satu per satu. `onChat` dijalankan berurutan untuk tiap chat; tarikan
 * selesai setelah semua `onChat` selesai. */
export function tarikChatWa(
  origin: string,
  permintaan: PermintaanTarik,
  onProgres: (ke: number, total: number, nama: string) => void,
  onChat: (hasil: HasilChatWa) => Promise<void> | void,
): { selesai: Promise<void>; batal: () => void } {
  const id = newId();
  const selesai = new Promise<void>((resolve, reject) => {
    let antre = Promise.resolve();
    let timer = setTimeout(putus, DIAM_MS);
    function berhenti() {
      clearTimeout(timer);
      window.removeEventListener("message", onMessage);
    }
    function putus() {
      berhenti();
      antre.then(() => reject(new GagalWa("WhatsApp Web berhenti menjawab. Coba lagi.", "waktu-habis")), reject);
    }
    function onMessage(event: MessageEvent) {
      if (event.source !== window.parent || event.origin !== origin) return;
      const d = event.data;
      if (d?.id !== id) return;
      clearTimeout(timer);
      timer = setTimeout(putus, DIAM_MS);
      if (d.type === "app:wa-progres") {
        onProgres(Number(d.ke) || 0, Number(d.total) || 0, teks(d.nama, 200));
      } else if (d.type === "app:wa-chat") {
        antre = antre.then(() => onChat(bacaHasil(d)));
        antre.catch(() => undefined);
      } else if (d.type === "app:wa-selesai") {
        berhenti();
        antre.then(resolve, reject);
      } else if (d.type === "app:wa-gagal") {
        berhenti();
        const galat = new GagalWa(teks(d.error, 300) || "WhatsApp Web tidak bisa dibaca.", teks(d.kode, 40) || "tidak-dikenal");
        antre.then(() => reject(galat), reject);
      }
    }
    window.addEventListener("message", onMessage);
    window.parent.postMessage({ type: "app:wa-tarik", id, ...permintaan }, origin);
  });
  return { selesai, batal: () => window.parent.postMessage({ type: "app:wa-batal", id }, origin) };
}
