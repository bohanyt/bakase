import { useEffect, useRef, useState, type Dispatch, type SetStateAction } from "react";
import { api, ApiError } from "./api";
import { LAPORAN_IT, PEKERJAAN, unggahLaporan, type Pekerjaan } from "./laporanItApi";
import { daftarChatWa, tarikChatWa } from "./waBridge";
import {
  CATATAN_LAMA,
  catatanDokumen,
  GagalWa,
  labelRentang,
  labelTanggal,
  mulaiUnggah,
  nasibPekerjaanLama,
  ringkasTarik,
  type ChatWa,
  type HasilTarik,
  type KonfigurasiWa,
  type NasibLama,
} from "./waData";
import { PEMILIK_WA, rentangCepat, zipEkspor } from "./waEkspor";

const WA_WEB = LAPORAN_IT + "/wa-web";
type Cepat = "kemarin" | "akhir-pekan" | "tujuh-hari";
const CEPAT: [Cepat, string][] = [["kemarin", "Kemarin"], ["akhir-pekan", "Jumat–Minggu"], ["tujuh-hari", "7 hari"]];

/** Dokumen satu tarikan untuk laporan ke server: yang terambil dan yang tidak per alasan. */
interface StatDokumen { diambil: number; gagal: Record<string, number> }
/** Chat dan urutan tanggal dari tarikan terakhir di rentang ini, untuk Tarik ulang. */
export interface TarikanTerakhir { chats: string[]; urutan: string[] | null }
/** Ingatan tarikan di satu rentang, disimpan di halaman Laporan IT supaya Tarik ulang tetap ada
 * setelah sebuah pekerjaan dibuka lalu ditutup. `job`: pekerjaan terbaru per nama chat. */
export interface IngatanWa { dari: string; sampai: string; terakhir: TarikanTerakhir | null; job: Record<string, string> }

/** Hapus pekerjaan dari tarikan sebelumnya kalau belum mengirim tiket dan sedang diam.
 * Server memeriksa ulang (`ganti=true`) dan menolak pekerjaan yang pernah masuk tahap kirim. */
async function gantiPekerjaan(id: string): Promise<string> {
  try {
    const lama = (await api<Pekerjaan[]>(PEKERJAAN)).find((j) => j.id === id);
    const nasib: NasibLama = lama ? nasibPekerjaanLama(lama) : "diganti";
    if (lama && nasib === "diganti") await api(PEKERJAAN + "/" + id + "?ganti=true", { method: "DELETE" });
    return CATATAN_LAMA[nasib];
  } catch (e) {
    if (e instanceof ApiError && e.status === 404) return CATATAN_LAMA.diganti;
    return e instanceof ApiError && e.status === 409 && e.message ? `${CATATAN_LAMA.gagal}: ${e.message}` : CATATAN_LAMA.gagal;
  }
}

/** Baris di atas daftar chat: jumlah chat dan Tarik ulang (memuat ulang daftar di rentang yang
 * sama). Daftar memuat chat yang aktif sejak tanggal awal, karena WhatsApp Web hanya memberi tanggal
 * pesan terakhir; pesan di luar rentang dibuang saat diproses. */
export function KepalaDaftar({ sejak, jumlah, memuat, disabled, onUlang }: {
  sejak: string;
  jumlah: number;
  memuat: boolean;
  disabled: boolean;
  onUlang: () => void;
}) {
  return (
    <div className="laporan-wa-bawah">
      <p className="laporan-meta">
        {jumlah
          ? `${jumlah} chat aktif sejak ${sejak}.`
          : `Tidak ada chat yang aktif sejak ${sejak}.`}
      </p>
      <button type="button" className="laporan-tombol" disabled={disabled} onClick={onUlang}>
        {memuat ? "Membaca daftar chat…" : "Tarik ulang"}
      </button>
    </div>
  );
}

/** Tombol Proses ulang di bawah hasil: mengambil lagi pesan chat yang sama. */
export function UlangProses({ jumlah, rentang, disabled, onUlang }: { jumlah: number; rentang: string; disabled: boolean; onUlang: () => void }) {
  return (
    <div className="laporan-wa-bawah">
      <p className="laporan-meta">
        Ambil lagi pesan {rentang} dari {jumlah} chat yang sama. Draf sebelumnya yang belum dikirim diganti.
      </p>
      <button type="button" className="laporan-tombol" disabled={disabled} onClick={onUlang}>Proses ulang {jumlah} chat</button>
    </div>
  );
}

/** Satu chat di daftar: nama utuh di baris pertama, pesan terakhir dan "belum dibaca" di bawahnya. */
export function BarisChat({ chat, dicentang, disabled, onCentang }: {
  chat: ChatWa;
  dicentang: boolean;
  disabled: boolean;
  onCentang: (centang: boolean) => void;
}) {
  return (
    <label className="laporan-wa-chat">
      <input type="checkbox" checked={dicentang} disabled={disabled} onChange={(e) => onCentang(e.target.checked)} />
      <span className="laporan-wa-teks">
        <span className="laporan-wa-nama">{chat.nama}</span>
        {(chat.terakhir || chat.belumDibaca) && (
          <span className="laporan-meta">
            {chat.terakhir && "terakhir " + labelTanggal(chat.terakhir)}
            {chat.terakhir && chat.belumDibaca && " · "}
            {chat.belumDibaca && <span className="laporan-ragu">belum dibaca</span>}
          </span>
        )}
      </span>
    </label>
  );
}

function pesanGalat(e: unknown): string {
  return e instanceof Error && e.message ? e.message : "WhatsApp Web tidak bisa dibaca.";
}

function laporkan(berhasil: boolean, kode = "", dokumen?: StatDokumen) {
  const versi = new URLSearchParams(window.location.search).get("v") ?? "";
  const body = { berhasil, kode, versi_extension: versi, dokumen_diambil: dokumen?.diambil ?? 0, dokumen_gagal: dokumen?.gagal ?? {} };
  void api(WA_WEB + "/laporan", { body }).catch(() => undefined);
}

/** Tarik pesan per rentang tanggal dari WhatsApp Web di tab sebelah (panel Bakase). */
export function TarikWhatsApp({
  origin,
  ingatan,
  onIngat,
  onPekerjaan,
  onSelesai,
}: {
  origin: string;
  ingatan: IngatanWa | null;
  onIngat: Dispatch<SetStateAction<IngatanWa | null>>;
  onPekerjaan: (job: Pekerjaan) => void;
  onSelesai: () => void;
}) {
  // Rentang terakhir disimpan di halaman, supaya tetap sama setelah pekerjaan dibuka lalu ditutup.
  const awal = ingatan ?? rentangCepat("kemarin");
  const [dari, setDari] = useState(awal.dari);
  const [sampai, setSampai] = useState(awal.sampai);
  const [konfigurasi, setKonfigurasi] = useState<KonfigurasiWa | null>(null);
  const [pilihanLama, setPilihanLama] = useState<string[]>([]);
  const [chats, setChats] = useState<ChatWa[] | null>(null);
  const [centang, setCentang] = useState<Set<string>>(new Set());
  const [urutan, setUrutan] = useState<string[] | null>(null);
  const [ganda, setGanda] = useState(0);
  const [tahap, setTahap] = useState<"diam" | "memuat" | "menarik">("diam");
  const [progres, setProgres] = useState("");
  const [hasil, setHasil] = useState<HasilTarik[] | null>(null);
  const [galat, setGalat] = useState("");
  const terakhir = ingatan && ingatan.dari === dari && ingatan.sampai === sampai ? ingatan.terakhir : null;
  const batal = useRef<(() => void) | null>(null);

  useEffect(() => {
    let aktif = true;
    api<{ konfigurasi: KonfigurasiWa; pilihan: string[] }>(WA_WEB)
      .then((r) => { if (aktif) { setKonfigurasi(r.konfigurasi); setPilihanLama(r.pilihan); } })
      .catch((e: unknown) => { if (aktif) setGalat(pesanGalat(e)); });
    return () => { aktif = false; };
  }, []);

  useEffect(() => {
    if (tahap !== "menarik") return;
    const tahan = (e: BeforeUnloadEvent) => { e.preventDefault(); e.returnValue = ""; };
    window.addEventListener("beforeunload", tahan);
    return () => window.removeEventListener("beforeunload", tahan);
  }, [tahap]);

  const rentangSah = Boolean(dari && sampai && dari <= sampai);

  function ubahRentang(baru: { dari: string; sampai: string }) {
    setDari(baru.dari);
    setSampai(baru.sampai);
    setChats(null);
    setHasil(null);
    onIngat({ dari: baru.dari, sampai: baru.sampai, terakhir: null, job: {} });
  }

  /** Muat daftar chat. `ulang`: Tarik ulang di rentang yang sama, centang yang sudah dipilih tetap. */
  async function muatDaftar(ulang = false) {
    if (!konfigurasi || !rentangSah) return;
    setGalat("");
    setHasil(null);
    setTahap("memuat");
    try {
      const daftar = await daftarChatWa(origin, konfigurasi, dari);
      setChats(daftar.chats);
      setUrutan(daftar.urutan);
      setGanda(daftar.ganda);
      // Chat yang belum dibaca tidak dicentang otomatis: membukanya mengirim centang biru. Saat
      // Tarik ulang, chat yang sudah ada di daftar lama memakai centang pengguna (dilepas kalau
      // chat itu baru jadi belum dibaca); chat yang baru muncul memakai aturan muat pertama.
      const sebelum = new Map(ulang && chats ? chats.map((c) => [c.nama, c]) : []);
      setCentang((s) => new Set(daftar.chats
        .filter((c) => {
          const lama = sebelum.get(c.nama);
          if (!lama) return pilihanLama.includes(c.nama) && !c.belumDibaca;
          return s.has(c.nama) && (lama.belumDibaca || !c.belumDibaca);
        })
        .map((c) => c.nama)));
    } catch (e) {
      setGalat(pesanGalat(e));
      if (e instanceof GagalWa && e.kode !== "tab") laporkan(false, e.kode);
    } finally {
      setTahap("diam");
    }
  }

  function proses() {
    if (!konfigurasi || !chats || centang.size === 0) return;
    const pilihan = chats.filter((c) => centang.has(c.nama)).map((c) => c.nama);
    const ingat = [...new Set([...pilihan, ...pilihanLama.filter((n) => !chats.some((c) => c.nama === n))])];
    void api(WA_WEB + "/pilihan", { method: "PUT", body: { nama: ingat } }).then(() => setPilihanLama(ingat), () => undefined);
    void tarik(pilihan, urutan);
  }

  /** Tarik chat yang dipilih. Pekerjaan dari tarikan sebelumnya untuk chat yang sama di rentang
   * ini diganti setelah unggahan barunya berhasil, jadi tarikan yang gagal tidak menghapus apa pun. */
  async function tarik(pilihan: string[], urutanTarik: string[] | null) {
    if (!konfigurasi || pilihan.length === 0) return;
    setGalat("");
    setHasil([]);
    setTahap("menarik");
    setProgres("Menyiapkan…");
    const ini = { chats: pilihan, urutan: urutanTarik };
    // Salinan lokal untuk mencari pekerjaan lama; yang baru juga dicatat ke halaman.
    const peta: Record<string, string> = { ...(ingatan && ingatan.dari === dari && ingatan.sampai === sampai ? ingatan.job : {}) };
    onIngat({ dari, sampai, terakhir: ini, job: { ...peta } });
    const terkumpul: HasilTarik[] = [];
    const statDokumen: StatDokumen = { diambil: 0, gagal: {} };
    const tarikan = tarikChatWa(
      origin,
      { konfigurasi, chats: pilihan, dari, sampai, urutan: urutanTarik },
      (ke, total, nama) => setProgres(`Membaca ${nama} (${ke} dari ${total})…`),
      async (h) => {
        statDokumen.diambil += h.dokumen.length;
        for (const [kode, n] of Object.entries(h.dokumenGagal)) statDokumen.gagal[kode] = (statDokumen.gagal[kode] ?? 0) + n;
        const catatan = h.riwayatSejak
          ? `WhatsApp Web hanya memuat pesan sejak ${labelTanggal(h.riwayatSejak)}; hari itu dilewati karena bisa terpotong`
          : undefined;
        const mulai = mulaiUnggah(dari, sampai, h.riwayatSejak);
        if (h.pesan.length === 0 || !mulai) {
          terkumpul.push({ nama: h.nama, pesan: 0, foto: 0, dokumen: 0, catatan: catatan ?? "Tidak ada pesan di rentang ini" });
        } else {
          setProgres(`Mengunggah ${h.nama}…`);
          let job: Pekerjaan;
          try {
            const file = zipEkspor(h);
            job = await unggahLaporan(file, `WhatsApp Web · ${h.nama}`, onPekerjaan, () => undefined, mulai, { sampai, pemilik: PEMILIK_WA });
          } catch (e) {
            // Chat berikutnya tidak perlu dibaca kalau hub tidak bisa menerima unggahan.
            batal.current?.();
            throw e;
          }
          const idLama = peta[h.nama];
          peta[h.nama] = job.id;
          onIngat((i) => (i && i.dari === dari && i.sampai === sampai ? { ...i, job: { ...i.job, [h.nama]: job.id } } : i));
          const lama = idLama && idLama !== job.id ? await gantiPekerjaan(idLama) : undefined;
          const semua = [catatan, catatanDokumen(h.dokumenGagal, konfigurasi.maksByteDokumen), lama].filter(Boolean).join("; ") || undefined;
          terkumpul.push({ nama: h.nama, pesan: h.pesan.length, foto: h.gambar.length, dokumen: h.dokumen.length, catatan: semua });
        }
        setHasil([...terkumpul]);
      },
    );
    batal.current = tarikan.batal;
    try {
      await tarikan.selesai;
      laporkan(true, "", statDokumen);
    } catch (e) {
      setGalat(pesanGalat(e));
      if (e instanceof GagalWa && !["batal", "tab", "sibuk"].includes(e.kode)) laporkan(false, e.kode, statDokumen);
    } finally {
      batal.current = null;
      setTahap("diam");
      setProgres("");
      setChats(null);
      onSelesai();
    }
  }

  const sibuk = tahap !== "diam";
  // Selama daftar chat tampil, kemajuan dan Batal ada di baris Proses yang menempel di bawah.
  const kemajuan = (
    <div className="laporan-wa-progres" role="status">
      <span>{progres}</span>
      <button type="button" className="laporan-tautan" onClick={() => batal.current?.()}>Batal</button>
    </div>
  );
  const lama = chats?.filter((c) => pilihanLama.includes(c.nama)) ?? [];
  const lain = chats?.filter((c) => !pilihanLama.includes(c.nama)) ?? [];

  function barisChat(c: ChatWa) {
    return (
      <BarisChat
        key={c.nama}
        chat={c}
        dicentang={centang.has(c.nama)}
        disabled={sibuk}
        onCentang={(dicentang) => setCentang((s) => {
          const baru = new Set(s);
          if (dicentang) baru.add(c.nama); else baru.delete(c.nama);
          return baru;
        })}
      />
    );
  }

  return (
    <div className="laporan-wa" aria-label="Tarik dari WhatsApp Web">
      <div className="laporan-wa-kepala">
        <strong>Tarik dari WhatsApp Web</strong>
        <span className="laporan-meta">dari tab WhatsApp Web di sebelah panel ini</span>
      </div>
      <div className="laporan-wa-rentang">
        <input type="date" aria-label="Dari tanggal" value={dari} max={sampai} disabled={sibuk} onChange={(e) => ubahRentang({ dari: e.target.value, sampai })} />
        <span className="laporan-meta">sampai</span>
        <input type="date" aria-label="Sampai tanggal" value={sampai} min={dari} disabled={sibuk} onChange={(e) => ubahRentang({ dari, sampai: e.target.value })} />
      </div>
      <div className="laporan-wa-cepat">
        {CEPAT.map(([jenis, label]) => {
          const r = rentangCepat(jenis);
          return (
            <button key={jenis} type="button" className="laporan-wa-chip" aria-pressed={r.dari === dari && r.sampai === sampai} disabled={sibuk} onClick={() => ubahRentang(r)}>
              {label}
            </button>
          );
        })}
      </div>
      {!chats && (
        <button type="button" className="laporan-tombol" disabled={sibuk || !konfigurasi || !rentangSah} onClick={() => void muatDaftar()}>
          {tahap === "memuat" ? "Membaca daftar chat…" : "Tampilkan daftar chat"}
        </button>
      )}
      {chats && (
        <KepalaDaftar
          sejak={labelTanggal(dari)}
          jumlah={chats.length}
          memuat={tahap === "memuat"}
          disabled={sibuk || !konfigurasi || !rentangSah}
          onUlang={() => void muatDaftar(true)}
        />
      )}
      {chats && chats.length > 0 && (
        <div className="laporan-wa-daftar">
          {lama.length > 0 && <p className="laporan-wa-kelompok">Pernah kamu pilih</p>}
          {lama.map(barisChat)}
          {lain.length > 0 && <p className="laporan-wa-kelompok">{lama.length ? "Chat lain" : "Semua chat"}</p>}
          {lain.map(barisChat)}
        </div>
      )}
      {ganda > 0 && <p className="laporan-meta">{ganda} chat dilewati karena namanya sama dengan chat lain. Tarik lewat ekspor chat.</p>}
      {chats?.some((c) => c.belumDibaca && centang.has(c.nama)) && (
        <p className="laporan-meta">Chat yang belum dibaca akan ditandai terbaca di WhatsApp (centang biru) saat ditarik.</p>
      )}
      {chats && chats.length > 0 && (
        <>
          <p className="laporan-meta">Isi chat baru dikirim ke server untuk chat yang dicentang; chat lain tidak keluar dari browser ini.</p>
          {/* Menempel di bawah supaya Proses tetap terlihat walau daftarnya panjang. */}
          <div className="laporan-bawah">
            {tahap === "menarik" ? kemajuan : <span className="laporan-meta">Pesan {labelRentang(dari, sampai)} saja</span>}
            <button type="button" className="laporan-tombol utama" disabled={sibuk || centang.size === 0} onClick={() => void proses()}>
              Proses {centang.size} chat
            </button>
          </div>
        </>
      )}
      {tahap === "menarik" && !chats?.length && kemajuan}
      {hasil && hasil.length > 0 && (
        <ul className="laporan-wa-hasil">
          {hasil.map((h) => (
            <li key={h.nama}>
              <span className="laporan-wa-nama">{h.nama}</span>
              <span className="laporan-meta">{ringkasTarik(h)}</span>
            </li>
          ))}
        </ul>
      )}
      {galat && <p className="form-error" role="alert">{galat}</p>}
      {terakhir && !sibuk && !chats && (
        <UlangProses
          jumlah={terakhir.chats.length}
          rentang={labelRentang(dari, sampai)}
          disabled={!konfigurasi || !rentangSah}
          onUlang={() => void tarik(terakhir.chats, terakhir.urutan)}
        />
      )}
    </div>
  );
}
