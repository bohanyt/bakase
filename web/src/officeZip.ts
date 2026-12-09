import { Unzip, UnzipInflate, unzipSync } from "fflate";

/** File rusak, bukan Office, atau isinya terlalu besar untuk dibuka di browser. */
export class OfficeFileError extends Error {}

/** Potongan kecil supaya hasil dekompresi keluar bertahap (deflate bisa membesar ~1000x). */
const CHUNK = 16 * 1024;

/** Isi zip dibuka sekali sambil dihitung byte yang benar-benar keluar (ukuran yang tertulis di
 * zip bisa bohong), dan dihentikan begitu melewati batas. Potongan hasilnya langsung dibuang.
 * Zip yang tidak bisa diperiksa sampai tuntas dianggap tidak bisa dibuka. */
export function checkZip(bytes: Uint8Array, maxBytes: number, maxEntries: number) {
  let total = 0;
  let count = 0;
  let done = 0;
  let listed = 0;
  try {
    // Daftar isi di direktori pusat, yang dibaca pembaca dokumen; isinya tidak dibuka di sini.
    unzipSync(bytes, {
      filter: () => {
        listed += 1;
        if (listed > maxEntries) throw new OfficeFileError("terlalu banyak isi");
        return false;
      },
    });
    const unzip = new Unzip((file) => {
      count += 1;
      if (count > maxEntries) throw new OfficeFileError("terlalu banyak isi");
      file.ondata = (error, chunk, final) => {
        if (error) throw error;
        total += chunk.length;
        if (total > maxBytes) throw new OfficeFileError("isi file terlalu besar");
        if (final) done += 1;
      };
      file.start();
    });
    unzip.register(UnzipInflate);
    for (let at = 0; at < bytes.length; at += CHUNK) unzip.push(bytes.subarray(at, at + CHUNK), at + CHUNK >= bytes.length);
  } catch (error) {
    if (error instanceof OfficeFileError) throw error;
    throw new OfficeFileError("isi file tidak bisa diperiksa");
  }
  // Setiap isi harus terbaca sampai habis, dan tidak ada isi di daftar yang terlewat.
  if (listed === 0 || done !== count || count < listed) throw new OfficeFileError("isi file tidak bisa diperiksa");
}
