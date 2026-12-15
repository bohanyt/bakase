import { PauseIcon, PlayIcon, XIcon } from "@phosphor-icons/react";
import { useRef, useState } from "react";
import { fullDateTime } from "./time";
import { CatatanRagu, StatusJob, TabBuang, TombolBuang } from "./LaporanItReview";
import { JENIS_KARTU, PEKERJAAN, labelJenis, rentangMenit, ubahPilihan } from "./laporanItApi";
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
  onPutar?: (detik: number, tombol: HTMLElement) => void;
}) {
  const menit = rentangMenit(kartu.menit_mulai, kartu.menit_selesai);
  return (
    <li className="laporan-kartu laporan-kartu-rapat">
      <span className="laporan-menit">
        {onPutar ? (
          <button type="button" className="laporan-putar" onClick={(e) => onPutar(kartu.menit_mulai * 60, e.currentTarget)} aria-label={"Putar " + menit}>
            <PlayIcon size={11} weight="fill" aria-hidden /> {menit}
          </button>
        ) : <span className="laporan-meta">{menit}</span>}
      </span>
      <div className="laporan-kartu-teks">
        <span className="laporan-meta">{JENIS_KARTU[kartu.jenis] ?? "Info"}</span>
        <strong>{kartu.judul}</strong>
        <span className="laporan-kartu-isi">{kartu.isi}</span>
        {kartu.ragu && <span className="laporan-ragu">{kartu.alasan_ragu.trim() ? `Ragu: ${kartu.alasan_ragu.trim()}` : "Ragu"}</span>}
      </div>
      {onBuang && (
        <div className="laporan-kartu-aksi">
          <TombolBuang dibuang={dibuang} onBuang={onBuang} />
        </div>
      )}
    </li>
  );
}

/** "12:03" atau "1:02:03". */
function waktu(detik: number) {
  const s = Math.max(0, Math.floor(detik));
  const jam = Math.floor(s / 3600);
  const mm = String(Math.floor(s / 60) % 60).padStart(jam ? 2 : 1, "0");
  return (jam ? jam + ":" : "") + mm + ":" + String(s % 60).padStart(2, "0");
}

/** Pemutar ringkas di baris aksi; muncul setelah salah satu menit diputar. */
function PemutarRingkas({ main, detik, durasi, onMainJeda, onGeser, onTutup }: {
  main: boolean;
  detik: number;
  durasi: number;
  onMainJeda: () => void;
  onGeser: (detik: number) => void;
  onTutup: () => void;
}) {
  return (
    <div className="laporan-pemutar" role="group" aria-label="Pemutar rekaman">
      <button type="button" className="icon-btn" aria-label={main ? "Jeda" : "Lanjut putar"} onClick={onMainJeda}>
        {main ? <PauseIcon size={16} weight="fill" aria-hidden /> : <PlayIcon size={16} weight="fill" aria-hidden />}
      </button>
      <input
        type="range"
        aria-label="Posisi rekaman"
        aria-valuetext={waktu(detik)}
        min={0}
        max={Math.max(1, Math.round(durasi))}
        step={1}
        value={Math.round(detik)}
        onChange={(e) => onGeser(Number(e.target.value))}
      />
      <span className="laporan-meta laporan-pemutar-waktu">{waktu(detik)} / {waktu(durasi)}</span>
      <button type="button" className="icon-btn" aria-label="Tutup pemutar" onClick={onTutup}>
        <XIcon size={16} aria-hidden />
      </button>
    </div>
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
  onHapus: (tombol: HTMLElement) => void;
}) {
  const [pilihan, setPilihan] = useState<string[]>([]);
  const [tab, setTab] = useState<"isi" | "dibuang">("isi");
  const [putaran, setPutaran] = useState<{ main: boolean; detik: number; durasi: number } | null>(null);
  const pemutar = useRef<HTMLAudioElement>(null);
  // Tombol menit yang terakhir memutar; menerima fokus lagi saat pemutar ditutup.
  const pemicu = useRef<HTMLElement | null>(null);
  const job = detail.pekerjaan;
  const rapat = detail.rapat;
  const url = PEKERJAAN + "/" + job.id;
  const bisaSimpan = job.status === "siap_dicek" && !!rapat;
  const buang = detail.buang ?? pilihan;
  const kartu = rapat?.kartu.filter((k) => !k.sensitif) ?? [];
  const sensitif = (rapat?.kartu.length ?? 0) - kartu.length;
  const tampil = kartu.filter((k) => buang.includes(k.id) === (tab === "dibuang"));
  const disimpan = kartu.length - buang.length;
  const ragu = kartu.filter((k) => k.ragu && !buang.includes(k.id)).length;
  const durasi = rapat?.durasi ? Math.max(1, Math.round(rapat.durasi / 60)) + " menit" : "";

  function putar(detik: number, tombol: HTMLElement) {
    const audio = pemutar.current;
    if (!audio) return;
    pemicu.current = tombol;
    setPutaran((p) => ({ main: p?.main ?? false, detik, durasi: p?.durasi || rapat?.durasi || 0 }));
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
        <div className="laporan-judul">
          <h2>{job.nama}</h2>
          {rapat && (
            <p className="laporan-meta laporan-unduh">
              <a href={url + "/transkrip"} download>Unduh transkrip</a>
              {job.status === "tersimpan" && <a href={url + "/kartu"} download>Unduh kartu</a>}
            </p>
          )}
        </div>
        <p className="laporan-meta">{[labelJenis(job), durasi, fullDateTime(job.dibuat)].filter(Boolean).join(" · ")}</p>
        <div className="laporan-meta" role="status"><StatusJob job={job} /></div>
      </header>
      {rapat && (
        <>
          {rapat.ringkasan.length > 0 && (
            <section className="laporan-inti">
              <h3>Inti rapat</h3>
              <ul>{rapat.ringkasan.map((r, i) => <li key={i}>{r}</li>)}</ul>
            </section>
          )}
          {rapat.audio && (
            <audio
              ref={pemutar}
              preload="none"
              src={url + "/audio"}
              onPlay={() => setPutaran((p) => p && { ...p, main: true })}
              onPause={() => setPutaran((p) => p && { ...p, main: false })}
              onTimeUpdate={(e) => { const detik = e.currentTarget.currentTime; setPutaran((p) => p && { ...p, detik }); }}
              onLoadedMetadata={(e) => { const lama = e.currentTarget.duration; if (Number.isFinite(lama)) setPutaran((p) => p && { ...p, durasi: lama }); }}
            />
          )}
          <TabBuang label="Kartu" nama="Daftar kartu" jumlah={disimpan} dibuang={buang.length} tab={tab} onTab={setTab} />
          {tampil.length === 0 && <p className="laporan-isi laporan-meta">{tab === "dibuang" ? "Belum ada kartu yang dibuang." : "Tidak ada kartu untuk disimpan."}</p>}
          <ul className="laporan-kartu-list">
            {tampil.map((k) => (
              <KartuRapatItem
                key={k.id}
                kartu={k}
                dibuang={buang.includes(k.id)}
                onPutar={rapat.audio ? putar : undefined}
                onBuang={bisaSimpan && !sibuk ? (dibuang) => setPilihan((lama) => ubahPilihan(lama, k.id, dibuang)) : undefined}
              />
            ))}
          </ul>
          {(sensitif > 0 || rapat.tidak_jelas.length > 0) && (
            <p className="laporan-meta laporan-catatan">
              {sensitif > 0 && `${sensitif} bagian yang membahas kredensial disembunyikan otomatis. `}
              {rapat.tidak_jelas.length > 0 && "Tidak jelas di rekaman: " + rapat.tidak_jelas.map((r) => rentangMenit(r.menit_mulai, r.menit_selesai)).join(", ") + "."}
            </p>
          )}
        </>
      )}
      <footer className="laporan-bawah">
        {putaran && (
          <PemutarRingkas
            main={putaran.main}
            detik={putaran.detik}
            durasi={putaran.durasi}
            onMainJeda={() => {
              const audio = pemutar.current;
              if (audio?.paused) void audio.play().catch(() => {});
              else audio?.pause();
            }}
            onGeser={(detik) => { if (pemutar.current) pemutar.current.currentTime = detik; }}
            onTutup={() => {
              pemutar.current?.pause();
              setPutaran(null);
              if (pemicu.current?.isConnected) pemicu.current.focus();
            }}
          />
        )}
        <div>
          {job.status !== "diproses" && <button type="button" className="laporan-tautan" onClick={(e) => onHapus(e.currentTarget)} disabled={sibuk}>Hapus pekerjaan</button>}
        </div>
        <div className="laporan-aksi">
          {bisaSimpan && <CatatanRagu jumlah={ragu} aksi="simpan" />}
          {detail.bisa_diulang && <button type="button" className="laporan-tombol utama" disabled={sibuk} onClick={onUlang}>Coba lagi</button>}
          {bisaSimpan && <button type="button" className="laporan-tombol utama" disabled={sibuk} onClick={() => onSimpan(buang)}>Simpan {disimpan} kartu</button>}
        </div>
      </footer>
    </>
  );
}
