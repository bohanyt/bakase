import { useId, useState, type ReactNode } from "react";
import { fullDateTime } from "./time";
import { PEKERJAAN, STATUS_PEKERJAAN, pekerjaanRapat, ubahPilihan, urlTiket } from "./laporanItApi";
import type { DetailPekerjaan, HasilKirim, KartuTiket, Pekerjaan } from "./laporanItApi";

const STATUS_TIKET = { selesai: "Selesai", proses: "Dalam proses", belum: "Belum selesai" };
const TANGGAL = new Intl.DateTimeFormat("id-ID", { dateStyle: "medium", timeZone: "UTC" });

export function StatusJob({ job, byte }: { job: Pekerjaan; byte?: number }) {
  if (job.mengirim) {
    const kemajuan = /^Mengirim tiket (\d+) dari (\d+)$/.exec(job.langkah ?? "");
    return (
      <span>
        {kemajuan ? job.langkah : "Mengirim tiket…" + (job.langkah ? " · " + job.langkah : "")}
        <progress aria-label="Kemajuan kiriman" max={kemajuan ? Number(kemajuan[2]) : undefined} value={kemajuan ? Number(kemajuan[1]) : undefined} />
      </span>
    );
  }
  if (job.status === "mengunggah") {
    const persen = Math.min(100, Math.floor(Math.max(byte ?? 0, job.diterima) * 100 / job.ukuran));
    return <span>Mengunggah {persen}%<progress aria-label="Kemajuan unggahan" max={100} value={persen} /></span>;
  }
  if (job.status === "gagal") return <span className="laporan-gagal">Gagal{job.alasan ? " · " + job.alasan : ""}</span>;
  const satuan = pekerjaanRapat(job) ? " kartu" : " tiket";
  return (
    <span>
      {STATUS_PEKERJAAN[job.status]}
      {job.status === "diproses" && job.langkah && " · " + job.langkah}
      {job.status === "siap_dicek" && " · " + job.jumlah + satuan}
      {job.status === "terkirim" && " · " + job.terkirim + " tiket"}
      {job.status === "tersimpan" && " · " + Math.max(0, job.jumlah - job.dibuang) + " kartu"}
      {job.status === "siap_dicek" && job.ragu > 0 && <> · <span className="laporan-ragu">{job.ragu} ragu</span></>}
    </span>
  );
}

export function KartuTinjau({
  job,
  kartu,
  nomor,
  dibuang,
  onBuang,
}: {
  job: string;
  kartu: KartuTiket;
  nomor?: number;
  dibuang: boolean;
  onBuang?: (buang: boolean) => void;
}) {
  const tanggal = new Date(kartu.tanggal + "T00:00:00Z");
  const jam = kartu.selesai && kartu.selesai !== kartu.mulai ? kartu.mulai + "–" + kartu.selesai : kartu.mulai;
  const bukti = [
    kartu.foto ? "Foto" : "",
    kartu.dokumen ? kartu.dokumen + " dokumen" : "",
    kartu.link ? kartu.link + " link" : "",
  ].filter(Boolean).join(" · ");
  return (
    <li className="laporan-kartu">
      {kartu.foto && <img loading="lazy" alt="Bukti foto" src={PEKERJAAN + "/" + job + "/foto/" + kartu.id} />}
      <div className="laporan-kartu-teks">
        <span className="laporan-meta">
          {kartu.kategori || "Tanpa kategori"} · {STATUS_TIKET[kartu.status] ?? "Belum selesai"}
          {" · "}{Number.isNaN(tanggal.valueOf()) ? kartu.tanggal : TANGGAL.format(tanggal)} · {jam}{bukti && " · " + bukti}
        </span>
        <strong>{kartu.judul}</strong>
        {kartu.ragu && <span className="laporan-ragu">
          {kartu.alasan_ragu?.trim() ? `Ragu: ${kartu.alasan_ragu.trim()}` : "Ragu"}
        </span>}
      </div>
      {(onBuang || nomor !== undefined) && (
        <div className="laporan-kartu-aksi">
          {onBuang && <TombolBuang dibuang={dibuang} onBuang={onBuang} />}
          {nomor !== undefined && <a href={urlTiket(nomor)} target="_blank" rel="noreferrer">Tiket #{nomor}</a>}
        </div>
      )}
    </li>
  );
}

/** Buang sebagai tombol tekan: tidak ditekan = ikut dikirim, ditekan = dibuang. Nama untuk
 * pembaca layar tetap "Buang"; keadaannya dari aria-pressed, teks yang terlihat hanya penanda. */
export function TombolBuang({ dibuang, onBuang }: { dibuang: boolean; onBuang: (buang: boolean) => void }) {
  return (
    <button type="button" className="laporan-buang" aria-label="Buang" aria-pressed={dibuang} onClick={() => onBuang(!dibuang)}>
      <span aria-hidden="true">{dibuang ? "Dibuang · Batal" : "Buang"}</span>
    </button>
  );
}

/** Tab Tiket/Kartu dan Dibuang dengan jumlahnya. */
export function TabBuang({ label, nama, jumlah, dibuang, tab, onTab }: {
  label: string;
  /** Nama kelompok tab untuk pembaca layar, misalnya "Daftar tiket". */
  nama: string;
  jumlah: number;
  dibuang: number;
  tab: "isi" | "dibuang";
  onTab: (tab: "isi" | "dibuang") => void;
}) {
  return (
    <div className="search-tabs docs-tabs laporan-tab" role="group" aria-label={nama}>
      <button type="button" aria-pressed={tab === "isi"} onClick={() => onTab("isi")}>{label} <span className="tab-count">{jumlah}</span></button>
      <button type="button" aria-pressed={tab === "dibuang"} onClick={() => onTab("dibuang")}>Dibuang <span className="tab-count">{dibuang}</span></button>
    </div>
  );
}

/** Jumlah tiket atau kartu ragu yang masih akan dikirim, di samping tombol kirim. */
export function CatatanRagu({ jumlah, aksi }: { jumlah: number; aksi: "kirim" | "simpan" }) {
  if (!jumlah) return null;
  return <span className="laporan-meta"><span className="laporan-ragu">{jumlah} ragu</span>, cek dulu sebelum {aksi}</span>;
}

export function RingkasanKirim({ hasil, id }: { hasil: HasilKirim; id: string }) {
  const terkirim = Object.keys(hasil.tiket).length;
  const rincian = [
    terkirim + " tiket terkirim",
    hasil.dibuang ? hasil.dibuang + " dibuang" : "",
    // Hitungan server mencakup foto dan dokumen.
    hasil.foto ? hasil.foto + " lampiran" : "",
    hasil.link ? hasil.link + " link" : "",
    hasil.ditolak ? hasil.ditolak + " ditolak" : "",
    hasil.tertunda ? hasil.tertunda + " tertunda" : "",
    hasil.dilewati ? hasil.dilewati + " dilewati" : "",
    hasil.lampiran_gagal ? hasil.lampiran_gagal + " lampiran gagal" : "",
  ].filter(Boolean);
  return (
    <div className="laporan-meta" role="status">
      {rincian.join(" · ")}
      {hasil.tertunda > 0 && <div>ID pekerjaan untuk IT <code>{id}</code></div>}
    </div>
  );
}

export function TinjauPekerjaan({
  detail,
  sibuk,
  terhubung,
  glpi,
  onPilih,
  onKirim,
  onUlang,
  onHapus,
}: {
  detail: DetailPekerjaan;
  sibuk: boolean;
  terhubung: boolean;
  /** Status GLPI di kanan judul. */
  glpi?: ReactNode;
  onPilih: (nama: string) => void;
  onKirim: (buang: string[]) => void;
  onUlang: () => void;
  onHapus: (tombol: HTMLElement) => void;
}) {
  const [nama, setNama] = useState<string | null>(null);
  const [pilihan, setPilihan] = useState<string[]>([]);
  const [tab, setTab] = useState<"isi" | "dibuang">("isi");
  const [rincian, setRincian] = useState(false);
  const rincianId = useId();
  const job = detail.pekerjaan;
  const pemilik = nama ?? detail.pilihan_awal ?? "";
  const buang = detail.buang ?? pilihan;
  const jumlah = detail.kartu.length - buang.length;
  const bisaKirim = job.status === "siap_dicek" && !job.mengirim;
  const bisaHapus = job.status !== "diproses" && !job.mengirim;
  const tampil = detail.kartu.filter((t) => buang.includes(t.id) === (tab === "dibuang"));
  const ragu = detail.kartu.filter((t) => t.ragu && !buang.includes(t.id)).length;
  const catatan = [
    detail.hari_nama_sama ? `${detail.hari_nama_sama} hari yang dilewati hanya cocok lewat nama chat. Kalau ini chat lain, ganti nama filenya lalu unggah ulang.` : "",
    detail.hari_media_hilang ? `${detail.hari_media_hilang} hari punya foto yang tidak ikut di ekspor ini, jadi kejadian yang buktinya hanya foto tidak muncul. Hari yang sudah punya tiket tidak disusun lagi setelah dikirim; unggah ekspor dengan media dulu kalau foto itu penting.` : "",
    detail.ditunda ? `Pesan sejak ${detail.ditunda} belum disusun karena harinya belum tentu selesai; ikut di unggahan berikutnya.` : "",
  ].filter(Boolean);

  return (
    <>
      <header className="laporan-kepala">
        <div className="laporan-judul">
          <h2>{job.nama}</h2>
          {glpi}
        </div>
        <p className="laporan-meta">
          Ekspor WhatsApp · {fullDateTime(job.dibuat)}{detail.mulai_tanggal ? " · mulai " + detail.mulai_tanggal : ""}{detail.sampai_tanggal ? " · sampai " + detail.sampai_tanggal : ""}
          {!!detail.hari_terkirim && ` · ${detail.hari_terkirim} hari sudah bertiket dilewati`}
          {catatan.length > 0 && (
            <> · <button type="button" className="laporan-tautan" aria-expanded={rincian} aria-controls={rincianId} onClick={() => setRincian(!rincian)}>Rincian</button></>
          )}
        </p>
        {catatan.length > 0 && (
          <ul id={rincianId} className="laporan-meta laporan-rincian" hidden={!rincian}>
            {catatan.map((teks) => <li key={teks}>{teks}</li>)}
          </ul>
        )}
        <div className="laporan-meta" role="status"><StatusJob job={job} /></div>
      </header>
      {job.status === "perlu_pilih_nama" && (
        <form className="laporan-isi" onSubmit={(e) => { e.preventDefault(); if (pemilik) onPilih(pemilik); }}>
          <fieldset className="laporan-nama" disabled={sibuk}>
            <legend>Nama kamu di chat ini</legend>
            {detail.pengirim.map((pengirim) => (
              <label key={pengirim}>
                <input type="radio" name="pemilik-wa" value={pengirim} checked={pemilik === pengirim} onChange={() => setNama(pengirim)} />
                {pengirim}
              </label>
            ))}
          </fieldset>
          {!terhubung && <p className="laporan-meta">Hubungkan GLPI untuk menyusun draf tiket.</p>}
          <button className="laporan-tombol utama" type="submit" disabled={sibuk || !pemilik || !terhubung}>Ini saya</button>
        </form>
      )}
      {(detail.kartu.length > 0 || bisaKirim) && (
        <>
          <TabBuang label="Tiket GLPI" nama="Daftar tiket" jumlah={jumlah} dibuang={buang.length} tab={tab} onTab={setTab} />
          {tampil.length === 0 && <p className="laporan-isi laporan-meta">{tab === "dibuang" ? "Belum ada tiket yang dibuang." : "Tidak ada tiket untuk dikirim."}</p>}
          <ul className="laporan-kartu-list">
            {tampil.map((t) => <KartuTinjau key={t.id} job={job.id} kartu={t} nomor={detail.hasil?.tiket[t.id]} dibuang={buang.includes(t.id)} onBuang={bisaKirim && !sibuk ? (dibuang) => setPilihan((lama) => ubahPilihan(lama, t.id, dibuang)) : undefined} />)}
          </ul>
        </>
      )}
      <footer className="laporan-bawah">
        <div>
          {detail.hasil && <RingkasanKirim hasil={detail.hasil} id={job.id} />}
          {bisaHapus && <button type="button" className="laporan-tautan" onClick={(e) => onHapus(e.currentTarget)} disabled={sibuk}>Hapus pekerjaan</button>}
        </div>
        <div className="laporan-aksi">
          {bisaKirim && <CatatanRagu jumlah={ragu} aksi="kirim" />}
          {detail.bisa_diulang && <button type="button" className="laporan-tombol utama" disabled={sibuk} onClick={onUlang}>Coba lagi</button>}
          {bisaKirim && <button type="button" className="laporan-tombol utama" disabled={!jumlah || sibuk || !terhubung} onClick={() => onKirim(buang)}>Kirim {jumlah} tiket</button>}
        </div>
      </footer>
    </>
  );
}
