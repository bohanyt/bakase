import { api, discardAttachment, uploadAttachment } from "./api";
import { checkFile } from "./attachment";
import { antrean } from "./unggahFileSaya";

/** Upload langsung ke File Saya: lewat jalur lampiran (cek isi, batas ukuran, kuota yang sama),
 * lalu disimpan ke perpustakaan. Satu antrean untuk seluruh aplikasi, dihentikan lewat
 * `hentikanUnggahan` saat user keluar atau akun berganti. */
export const fileSaya = antrean({
  cek: checkFile,
  upload: (file, onProgress) => uploadAttachment(file, file.name, onProgress),
  simpan: (id) => api<void>("/api/files/perpustakaan", { body: { ids: [id] } }),
  buang: discardAttachment,
  hapus: (id) => {
    api<void>(`/api/files/${id}`, { method: "DELETE" }).catch(() => {});
  },
});

export function hentikanUnggahan() {
  fileSaya.hentikan();
}
