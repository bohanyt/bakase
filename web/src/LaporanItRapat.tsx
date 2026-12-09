import { PlayIcon } from "@phosphor-icons/react";
import { useRef, useState } from "react";
import { fullDateTime } from "./time";
import { StatusJob } from "./LaporanItReview";
import { JENIS_KARTU, PEKERJAAN, labelJenis, rentangMenit } from "./laporanItApi";
import type { DetailPekerjaan, KartuRapat } from "./laporanItApi";

export function KartuRapatItem({
  kartu,
  dibuang,
  onBuang,
  onPutar,
}: {
  kartu: KartuRapat;
  dibuang: boolean;
  onBuang?: (buang: boolean) => void;
  onPutar?: (detik: number) => void;
}) {
  const menit = rentangMenit(kartu.menit_mulai, kartu.menit_selesai);
  return (
    <li className="laporan-kartu">
      <div className="laporan-kartu-teks">
        <span className="laporan-meta">{JENIS_KARTU[kartu.jenis] ?? "Info"}</span>
        <strong>{kartu.judul}</strong>
        <span>{kartu.isi}</span>
        <span className="laporan-meta">
          {onPutar ? (
            <button type="button" className="laporan-putar" onClick={() => onPutar(kartu.menit_mulai * 60)} aria-label={"Putar " + menit}>
              <PlayIcon size={12} weight="fill" aria-hidden /> {menit}
            </button>
          ) : menit}
        </span>
        {kartu.ragu && <span className="laporan-ragu">{kartu.alasan_ragu.trim() ? `Ragu: ${kartu.alasan_ragu.trim()}` : "Ragu"}</span>}
      </div>
      {onBuang && (
        <div className="laporan-kartu-aksi">
          <label><input type="checkbox" checked={dibuang} onChange={(e) => onBuang(e.target.checked)} /> Buang</label>
        </div>
      )}
    </li>
  );
}

/** Halaman kartu dari rekaman rapat atau transkrip Teams. */
export function TinjauRapat({
  detail,
  sibuk,
  onSimpan,
  onUlang,
  onHapus,
}: {
  detail: DetailPekerjaan;
  sibuk: boolean;
  onSimpan: (buang: string[]) => void;
  onUlang: () => void;
  onHapus: () => void;
}) {
  const [pilihan, setPilihan] = useState<string[]>([]);
  const [tab, setTab] = useState<"kartu" | "dibuang">("kartu");
  const pemutar = useRef<HTMLAudioElement>(null);
  const job = detail.pekerjaan;
  const rapat = detail.rapat;
  const url = PEKERJAAN + "/" + job.id;
  const bisaSimpan = job.status === "siap_dicek" && !!rapat;
  const buang = detail.buang ?? pilihan;
  const kartu = rapat?.kartu.filter((k) => !k.sensitif) ?? [];
  const sensitif = (rapat?.kartu.length ?? 0) - kartu.length;
  const tampil = kartu.filter((k) => buang.includes(k.id) === (tab === "dibuang"));
  const disimpan = kartu.length - buang.length;
  const durasi = rapat?.durasi ? Math.max(1, Math.round(rapat.durasi / 60)) + " menit" : "";

  function putar(detik: number) {
    const audio = pemutar.current;
    if (!audio) return;
    const mulai = () => {
      audio.currentTime = detik;
      void audio.play().catch(() => {});
    };
    if (audio.readyState >= 1) mulai();
    else {
      audio.addEventListener("loadedmetadata", mulai, { once: true });
      audio.load();
    }
  }

  return (
    <>
      <header className="laporan-kepala">
        <h2>{job.nama}</h2>
        <p className="laporan-meta">{[labelJenis(job), durasi, fullDateTime(job.dibuat)].filter(Boolean).join(" · ")}</p>
        <div className="laporan-meta" role="status"><StatusJob job={job} /></div>
      </header>
      {rapat && (
        <>
          {rapat.ringkasan.length > 0 && (
            <section className="laporan-isi laporan-inti">
              <h3>Inti rapat</h3>
              <ul>{rapat.ringkasan.map((r, i) => <li key={i}>{r}</li>)}</ul>
            </section>
          )}
          <div className="search-tabs docs-tabs laporan-tab" role="group" aria-label="Daftar kartu">
            <button type="button" aria-pressed={tab === "kartu"} onClick={() => setTab("kartu")}>Kartu ({disimpan})</button>
            <button type="button" aria-pressed={tab === "dibuang"} onClick={() => setTab("dibuang")}>Dibuang ({buang.length})</button>
          </div>
          <div className="laporan-isi">
            {rapat.audio && <audio ref={pemutar} className="laporan-audio" controls preload="none" src={url + "/audio"} />}
            {tampil.length === 0 && <p className="laporan-meta">{tab === "dibuang" ? "Belum ada kartu yang dibuang." : "Tidak ada kartu untuk disimpan."}</p>}
            <ul className="laporan-kartu-list">
              {tampil.map((k) => (
                <KartuRapatItem
                  key={k.id}
                  kartu={k}
                  dibuang={buang.includes(k.id)}
                  onPutar={rapat.audio ? putar : undefined}
                  onBuang={bisaSimpan && !sibuk ? (dibuang) => setPilihan((lama) => dibuang ? [...lama, k.id] : lama.filter((id) => id !== k.id)) : undefined}
                />
              ))}
            </ul>
            {(sensitif > 0 || rapat.tidak_jelas.length > 0) && (
              <p className="laporan-meta laporan-catatan">
                {sensitif > 0 && `${sensitif} bagian yang membahas kredensial disembunyikan otomatis. `}
                {rapat.tidak_jelas.length > 0 && "Tidak jelas di rekaman: " + rapat.tidak_jelas.map((r) => rentangMenit(r.menit_mulai, r.menit_selesai)).join(", ") + "."}
              </p>
            )}
          </div>
        </>
      )}
      <footer className="laporan-bawah">
        <div className="laporan-unduh">
          {rapat && <a href={url + "/transkrip"} download>Unduh transkrip</a>}
          {job.status === "tersimpan" && <a href={url + "/kartu"} download>Unduh kartu</a>}
          {job.status !== "diproses" && <button type="button" className="laporan-tautan" onClick={onHapus} disabled={sibuk}>Hapus pekerjaan</button>}
        </div>
        <div className="laporan-aksi">
          {detail.bisa_diulang && <button type="button" className="laporan-tombol utama" disabled={sibuk} onClick={onUlang}>Coba lagi</button>}
          {bisaSimpan && <button type="button" className="laporan-tombol utama" disabled={sibuk} onClick={() => onSimpan(buang)}>Simpan {disimpan} kartu</button>}
        </div>
      </footer>
    </>
  );
}
