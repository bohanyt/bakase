import { formatSize } from "./messages.ts";

/** Kemajuan membuka file asli: byte yang sudah diterima, ukuran dari Content-Length (`null` kalau
 * server tidak menyebutnya), dan apakah file sudah lengkap dan sedang digambar. */
export type OpenProgress = { received: number; total: number | null; preparing: boolean };

/** Membaca isi jawaban sambil melaporkan byte yang sudah diterima. `null` kalau melewati `max`
 * (sisanya tidak diunduh). */
export async function readWithProgress(
  response: Response,
  max: number,
  onProgress: (received: number) => void,
): Promise<Uint8Array | null> {
  const reader = response.body?.getReader();
  if (!reader) {
    const bytes = new Uint8Array(await response.arrayBuffer());
    onProgress(bytes.byteLength);
    return bytes.byteLength > max ? null : bytes;
  }
  const parts: Uint8Array[] = [];
  let received = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    received += value.byteLength;
    if (received > max) {
      await reader.cancel();
      return null;
    }
    parts.push(value);
    onProgress(received);
  }
  const bytes = new Uint8Array(received);
  let offset = 0;
  for (const part of parts) {
    bytes.set(part, offset);
    offset += part.byteLength;
  }
  return bytes;
}

/** Bagian yang sudah selesai (0–1), atau `null` kalau ukurannya belum diketahui. Isi yang dikompres
 * di jalan bisa lebih besar dari Content-Length, jadi angkanya tidak pernah lewat 99%. */
export function progressShare(progress: OpenProgress | null): number | null {
  if (!progress || progress.preparing || !progress.total) return null;
  return Math.min(0.99, progress.received / progress.total);
}

/** Teks di bawah bilah kemajuan. */
export function progressText(progress: OpenProgress | null): string {
  if (!progress) return "Membuka dokumen…";
  if (progress.preparing) return "Menyiapkan tampilan…";
  const share = progressShare(progress);
  const received = formatSize(progress.received);
  return share === null || !progress.total
    ? `Mengunduh ${received}…`
    : `Mengunduh ${Math.floor(share * 100)}% · ${received} dari ${formatSize(progress.total)}`;
}
