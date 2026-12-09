/**
 * Jembatan browser. Server kadang tidak bisa menjangkau sistem internal yang
 * bisa dijangkau browser ini. Server mengolah semuanya dan menitipkan permintaan HTTP ke sistem itu ke tab
 * hub yang terbuka; tab ini menjalankannya lalu mengembalikan jawabannya.
 *
 * Alamat dan pasangan metode-endpoint dikunci di sini (dan di server). Server hanya mengirim nama
 * sistem dan jalur.
 */
export const SISTEM: Record<string, { dasar: string; nama: string }> = {
  glpi: { dasar: "https://glpi.example.com/apirest.php/", nama: "GLPI" },
};
const HEADER_BOLEH = ["app-token", "session-token", "authorization", "content-type"];
const MAKS_JAWABAN = 4 * 1024 * 1024;
const BATAS_BAWAAN = 120_000;
const BATAS_KIRIM_BALIK = 30_000;

export interface Tugas {
  id: string;
  sistem: string;
  metode: string;
  jalur: string;
  header: [string, string][];
  isi: string | null;
  batas_ms?: number;
}

/** Pasangan metode dan endpoint yang boleh dijalankan. Sama dengan `izin` di server. */
export function izin(sistem: string, metode: string, jalur: string): boolean {
  if (sistem !== "glpi") return false;
  if (metode === "GET") {
    return ["initSession", "getFullSession", "killSession"].includes(jalur)
      || ["ITILCategory/", "Location/", "RequestType/"].some((d) => jalur === d + "?range=0-9999");
  }
  return metode === "POST" && (jalur === "Ticket/" || jalur === "Document/");
}

/** Alamat lengkap tugas, atau `null` kalau tugas itu keluar dari daftar yang diizinkan. */
export function urlTugas(t: Tugas): string | null {
  const sistem = Object.prototype.hasOwnProperty.call(SISTEM, t.sistem) ? SISTEM[t.sistem] : undefined;
  if (!sistem || !izin(t.sistem, t.metode, t.jalur)) return null;
  if (!t.header.every(([k, v]) => HEADER_BOLEH.includes(k.toLowerCase()) && !/[\r\n]/.test(v))) return null;
  const url = new URL(t.jalur, sistem.dasar);
  return url.href.startsWith(sistem.dasar) ? url.href : null;
}

function dariBase64(isi: string): Uint8Array {
  const biner = atob(isi);
  const hasil = new Uint8Array(biner.length);
  for (let i = 0; i < biner.length; i++) hasil[i] = biner.charCodeAt(i);
  return hasil;
}

/** Isi jawaban, dibaca bertahap dan dihentikan begitu melewati batas. */
async function bacaTerbatas(res: Response): Promise<ArrayBuffer | null> {
  if (Number(res.headers.get("content-length") ?? 0) > MAKS_JAWABAN) return null;
  if (!res.body) return new ArrayBuffer(0);
  const pembaca = res.body.getReader();
  const potongan: Uint8Array[] = [];
  let total = 0;
  for (;;) {
    const { done, value } = await pembaca.read();
    if (done) break;
    total += value.byteLength;
    if (total > MAKS_JAWABAN) {
      await pembaca.cancel();
      return null;
    }
    potongan.push(value);
  }
  const hasil = new Uint8Array(total);
  let posisi = 0;
  for (const p of potongan) {
    hasil.set(p, posisi);
    posisi += p.byteLength;
  }
  return hasil.buffer;
}

/** Menjalankan satu tugas dengan batas waktu dari server. `null` kalau ditolak, gagal, atau
 * melewati batas. */
export async function jalankan(t: Tugas, ambil: typeof fetch = fetch): Promise<{ status: number; isi: ArrayBuffer } | null> {
  const url = urlTugas(t);
  if (!url) return null;
  const batas = Math.min(Math.max(t.batas_ms ?? BATAS_BAWAAN, 1000), BATAS_BAWAAN);
  try {
    const res = await ambil(url, {
      method: t.metode,
      headers: t.header,
      body: t.isi ? (dariBase64(t.isi) as BodyInit) : undefined,
      credentials: "omit",
      redirect: "error",
      cache: "no-store",
      referrerPolicy: "no-referrer",
      mode: "cors",
      signal: AbortSignal.timeout(batas),
    });
    const isi = await bacaTerbatas(res);
    return isi ? { status: res.status, isi } : null;
  } catch {
    return null;
  }
}

function tidur(ms: number, signal: AbortSignal): Promise<void> {
  return new Promise((selesai) => {
    if (signal.aborted) return selesai();
    const batal = () => { clearTimeout(t); selesai(); };
    const t = setTimeout(() => { signal.removeEventListener("abort", batal); selesai(); }, ms);
    signal.addEventListener("abort", batal, { once: true });
  });
}

/** Bertanya ke server terus-menerus (long-poll) dan menjalankan tugas milik akun tab ini.
 * `akun` diikat saat pekerja dipasang: kalau cookie sudah milik akun lain, server menolak. */
export async function putaranJembatan(
  signal: AbortSignal,
  akun: number,
  onSibuk: (sistem: string | null) => void,
  onTertunda: (ada: boolean) => void = () => {},
): Promise<void> {
  const milikTab = { "X-app-User": String(akun) };
  let diketahui = false;
  const tertunda = (ada: boolean) => {
    diketahui = ada;
    onTertunda(ada);
  };
  while (!signal.aborted) {
    let res: Response;
    try {
      res = await fetch("/api/jembatan/ambil", {
        method: "POST",
        signal,
        cache: "no-store",
        // Server segera menjawab kalau status sibuk berubah dari yang diketahui tab ini.
        headers: { ...milikTab, "Content-Type": "application/json", "X-Jembatan-Diketahui": diketahui ? "1" : "0" },
        body: "{}",
      });
    } catch {
      await tidur(5000, signal);
      continue;
    }
    const sibuk = res.headers.get("x-jembatan-sibuk");
    if (sibuk !== null) tertunda(sibuk === "1");
    if (res.status === 204) continue;
    if (!res.ok) {
      // Sesi atau akun tab ditolak: tab ini tidak lagi menjalankan apa pun.
      if (res.status === 401 || res.status === 403 || res.status === 409) tertunda(false);
      // 409: akun di tab ini sudah berganti; pekerja baru dipasang saat halaman dimuat ulang.
      if (res.status === 409) return;
      await tidur(res.status === 401 || res.status === 403 ? 60_000 : 5000, signal);
      continue;
    }
    let t: Tugas;
    try {
      t = await res.json() as Tugas;
    } catch {
      continue;
    }
    onSibuk(t.sistem);
    const hasil = await jalankan(t);
    onSibuk(null);
    const balas = await fetch("/api/jembatan/" + encodeURIComponent(t.id), {
      method: "POST",
      signal: AbortSignal.any([signal, AbortSignal.timeout(BATAS_KIRIM_BALIK)]),
      headers: {
        ...milikTab,
        "Content-Type": "application/octet-stream",
        ...(hasil ? { "X-Jembatan-Status": String(hasil.status) } : { "X-Jembatan-Gagal": "1" }),
      },
      body: hasil?.isi ?? new Uint8Array(0),
    }).catch(() => null);
    const masihSibuk = balas?.headers.get("x-jembatan-sibuk");
    if (masihSibuk != null) tertunda(masihSibuk === "1");
  }
}
