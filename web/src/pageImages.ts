/** Halaman PDF yang dikutip tampil di tiga tempat: di samping jawaban, di kartu chip sumber, dan
 * di kartu "N sumber". Halaman yang sudah digambar diingat supaya PDF-nya cukup diunduh sekali. */
const drawn = new Map<string, ImageBitmap>();
const MAX_DRAWN = 8;

/** Satu halaman dirender dalam satu waktu, supaya riwayat panjang tidak memenuhi jaringan. */
let queue: Promise<unknown> = Promise.resolve();

function remember(key: string, image: ImageBitmap) {
  drawn.delete(key);
  drawn.set(key, image);
  for (const [old, bitmap] of drawn) {
    if (drawn.size <= MAX_DRAWN) break;
    drawn.delete(old);
    bitmap.close();
  }
}

export function drawnPage(key: string): ImageBitmap | undefined {
  return drawn.get(key);
}

/** Gambar halaman `key` lewat antrean. Kalau tempat lain sudah menggambarnya selama menunggu,
 * gambar itu yang dipakai. `null` kalau peminta sudah tidak butuh saat gilirannya tiba. */
export function queuePage(key: string, render: () => Promise<ImageBitmap>, wanted: () => boolean): Promise<ImageBitmap | null> {
  const job = queue.then(async () => {
    if (!wanted()) return null;
    const ready = drawn.get(key);
    if (ready) return ready;
    const image = await render();
    remember(key, image);
    return image;
  });
  queue = job.catch(() => undefined);
  return job;
}
