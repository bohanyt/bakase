//! Rekaman rapat di Laporan IT. Audio tiap track diambil dengan ffmpeg. Track yang
//! sunyi, kembar, atau berisi campuran track lain dilewati. Track sisanya ditranskrip dua mesin
//! lokal di GPU server: Qwen3-ASR lewat CrispASR dan Whisper lewat whisper.cpp. Hasilnya digabung
//! per menit, lalu model menyusun kartu seperti `laporan-wa rapat`. Video dihapus setelah audionya
//! diambil. Yang disimpan hanya audio ringkas untuk diputar, transkrip, dan kartu.

use std::{
    collections::HashSet,
    fs::{self, File},
    io::{BufReader, ErrorKind, Read},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use anyhow::{Result, anyhow, ensure};
use axum::{
    Json,
    body::Body,
    extract::{Path as UrlPath, Request, State, rejection::JsonRejection},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::laporan::{catatan, draf, minta, rapat};
use crate::{AppState, config::TranskripConfig, error::ApiError, usage};

use super::{
    Pengguna, input, internal, konflik,
    pekerja::{AKSES_BERUBAH, Gagal, akses, kunci_antrean},
    pekerjaan::{self, Pekerjaan, Tahap},
    tidak_ada,
};

/// Ekstensi rekaman yang diterima kotak unggah.
pub const REKAMAN: [&str; 7] = ["mp4", "mkv", "m4a", "mp3", "wav", "webm", "mov"];
pub const MAKS_REKAMAN: u64 = 8 * 1024 * 1024 * 1024;
/// Track yang diambil dari satu file. OBS menulis paling banyak enam.
const MAKS_TRACK: usize = 6;
const MAKS_DITRANSKRIP: usize = 4;
const MAKS_DURASI: f64 = 6.0 * 3600.0;
/// Rata-rata energi di bawah ini dianggap sunyi. Mic yang pelan di uji coba masih sekitar -30 dB.
const SUNYI_DB: f64 = -55.0;
const KEMBAR: f64 = 0.98;
const CAMPURAN_R2: f64 = 0.9;
const SAMPEL_PER_DETIK: usize = 16_000;
/// Energi dihitung per 100 ms.
const FRAME: usize = SAMPEL_PER_DETIK / 10;

/// Demuxer yang boleh dipakai untuk unggahan: wadah mandiri saja. Format daftar putar (DASH,
/// HLS, concat) bisa merujuk file lain di server, jadi ditolak.
const FORMAT_REKAMAN: &str = "mov,matroska,mp3,wav";
/// Teks gabungan paling panjang yang dikirim ke model untuk satu pekerjaan.
const MAKS_TEKS_RAPAT: usize = 4 * 1024 * 1024;
/// Penanda: server diminta berhenti saat alat jalan. Pekerjaan tidak ditandai gagal dan slot
/// berikutnya melanjutkan.
const DIHENTIKAN: &str = "Server berhenti saat transkrip berjalan.";

const ALAT_BELUM_LENGKAP: &str = "Alat transkrip di server belum lengkap. Hubungi IT.";
const AUDIO_GAGAL: &str = "Audio rekaman tidak bisa diambil. Pastikan file rekaman utuh.";
const TRANSKRIP_GAGAL: &str = "Transkrip belum berhasil. Coba lagi atau hubungi IT.";
const RANGKUM_GAGAL: &str = "Kartu rapat belum bisa disusun. Coba lagi.";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum JenisMesin {
    Qwen,
    Whisper,
}

#[derive(Clone, Debug)]
pub struct Mesin {
    jenis: JenisMesin,
    exe: PathBuf,
    model: PathBuf,
    backend: String,
    gpu: Option<u32>,
}

impl Mesin {
    /// Huruf sumber di transkrip gabungan: A untuk Qwen3-ASR, B untuk Whisper.
    fn huruf(&self) -> &'static str {
        match self.jenis {
            JenisMesin::Qwen => "A",
            JenisMesin::Whisper => "B",
        }
    }

    fn siap(&self) -> bool {
        self.exe.is_file() && self.model.is_file()
    }
}

/// Jalur alat transkrip di server. File diperiksa saat pekerjaan jalan, jadi alat bisa dipasang
/// atau diganti tanpa restart.
#[derive(Clone, Debug)]
pub struct Alat {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
    vad: PathBuf,
    mesin: Vec<Mesin>,
    bahasa: String,
    thread: u32,
}

fn jalur_bawaan(bagian: &[&str]) -> PathBuf {
    bagian.iter().collect()
}

fn exe(nama: &str) -> String {
    format!("{nama}{}", std::env::consts::EXE_SUFFIX)
}

impl Alat {
    pub fn dari(cfg: &TranskripConfig) -> Self {
        let jalur = |isi: &Option<PathBuf>, bawaan: PathBuf| {
            let p = isi.clone().unwrap_or(bawaan);
            if p.is_absolute() { p } else { cfg.alat.join(p) }
        };
        let bahasa = cfg
            .bahasa
            .as_deref()
            .map(str::trim)
            .filter(|b| (2..=4).contains(&b.len()) && b.bytes().all(|c| c.is_ascii_lowercase()))
            .unwrap_or("id")
            .to_string();
        Self {
            ffmpeg: jalur(
                &cfg.ffmpeg,
                jalur_bawaan(&["ffmpeg", "bin", &exe("ffmpeg")]),
            ),
            ffprobe: jalur(
                &cfg.ffprobe,
                jalur_bawaan(&["ffmpeg", "bin", &exe("ffprobe")]),
            ),
            vad: jalur(&cfg.vad, jalur_bawaan(&["model", "ggml-silero-v5.1.2.bin"])),
            mesin: vec![
                Mesin {
                    jenis: JenisMesin::Qwen,
                    exe: jalur(
                        &cfg.crispasr,
                        jalur_bawaan(&[
                            "crispasr",
                            "crispasr-windows-x86_64-cuda126",
                            &exe("crispasr"),
                        ]),
                    ),
                    model: jalur(
                        &cfg.model_qwen,
                        jalur_bawaan(&["model", "qwen3-asr-1.7b-q8_0.gguf"]),
                    ),
                    backend: cfg
                        .backend_qwen
                        .clone()
                        .filter(|b| !b.trim().is_empty())
                        .unwrap_or_else(|| "qwen3-1.7b".into()),
                    gpu: cfg.gpu_qwen,
                },
                Mesin {
                    jenis: JenisMesin::Whisper,
                    exe: jalur(
                        &cfg.whisper,
                        jalur_bawaan(&["whisper", "Release", &exe("whisper-cli")]),
                    ),
                    model: jalur(
                        &cfg.model_whisper,
                        jalur_bawaan(&["model", "ggml-large-v3-turbo.bin"]),
                    ),
                    backend: String::new(),
                    gpu: cfg.gpu_whisper,
                },
            ],
            bahasa,
            thread: cfg.thread.unwrap_or(6).clamp(1, 32),
        }
    }

    fn mesin_siap(&self) -> Vec<&Mesin> {
        self.mesin.iter().filter(|m| m.siap()).collect()
    }

    fn vad(&self) -> Option<&Path> {
        Some(self.vad.as_path()).filter(|p| p.is_file())
    }
}

/// Proses anak tanpa jendela konsol yang dimatikan kalau pekerjaan dibatalkan (server berhenti).
fn perintah(exe: &Path) -> tokio::process::Command {
    let mut cmd = tokio::process::Command::new(exe);
    cmd.stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000);
    cmd
}

type Henti = tokio::sync::watch::Receiver<bool>;

/// Menjalankan alat dengan batas waktu. Kalau waktunya habis atau server berhenti, alat dimatikan
/// dan ditunggu sampai benar-benar keluar, jadi kunci antrean baru lepas setelah tidak ada yang
/// menulis ke folder pekerjaan. stdout dibuang (whisper menulis teks transkrip ke sana). stderr
/// hanya disimpan untuk ffmpeg dengan `-loglevel error`, yang tidak menulis isi rekaman.
async fn jalankan(
    mut cmd: tokio::process::Command,
    log: Option<&Path>,
    batas: Duration,
    henti: &Henti,
) -> Result<()> {
    let stderr = match log {
        Some(log) => {
            if let Some(folder) = log.parent() {
                fs::create_dir_all(folder)?;
            }
            Stdio::from(File::create(log)?)
        }
        None => Stdio::null(),
    };
    if *henti.borrow() {
        return Err(anyhow!(DIHENTIKAN));
    }
    let mut anak = cmd.stdout(Stdio::null()).stderr(stderr).spawn()?;
    // Ikut mati kalau server mati mendadak, supaya tidak memegang GPU dan folder pekerjaan.
    let _job = crate::worker_job::WorkerJob::mati_bersama(&anak).ok();
    enum Akhir {
        Keluar(std::io::Result<std::process::ExitStatus>),
        Waktu,
        Henti,
    }
    let akhir = tokio::select! {
        s = anak.wait() => Akhir::Keluar(s),
        () = tokio::time::sleep(batas) => Akhir::Waktu,
        () = crate::stop_requested(henti.clone()) => Akhir::Henti,
    };
    match akhir {
        Akhir::Keluar(s) => {
            let s = s?;
            ensure!(s.success(), "alat berhenti dengan kode {s}");
            Ok(())
        }
        Akhir::Waktu => {
            let _ = anak.kill().await;
            Err(anyhow!("alat melewati batas waktu"))
        }
        Akhir::Henti => {
            let _ = anak.kill().await;
            Err(anyhow!(DIHENTIKAN))
        }
    }
}

fn dihentikan(e: &anyhow::Error) -> bool {
    e.to_string() == DIHENTIKAN
}

/// Error alat menjadi alasan gagal; server yang berhenti tidak dihitung gagal.
fn gagal_alat(e: anyhow::Error, alasan: &'static str, ulang: Option<&'static str>) -> Gagal {
    if dihentikan(&e) {
        Gagal(DIHENTIKAN, Some("transkrip"))
    } else {
        Gagal(alasan, ulang)
    }
}

fn hapus_jika_ada(path: &Path) {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(_) => tracing::warn!("File sementara rekaman belum bisa dihapus."),
    }
}

#[derive(Deserialize)]
struct Probe {
    #[serde(default)]
    streams: Vec<serde_json::Value>,
    format: Option<ProbeFormat>,
}

#[derive(Deserialize)]
struct ProbeFormat {
    duration: Option<String>,
}

/// Jumlah track audio dan durasi (detik, kalau tercatat di file).
async fn periksa(
    alat: &Alat,
    file: &Path,
    keluar: &Path,
    henti: &Henti,
) -> Result<(usize, Option<f64>)> {
    if let Some(folder) = keluar.parent() {
        fs::create_dir_all(folder)?;
    }
    let mut cmd = perintah(&alat.ffprobe);
    cmd.args([
        "-v",
        "error",
        "-protocol_whitelist",
        "file",
        "-format_whitelist",
        FORMAT_REKAMAN,
        "-select_streams",
        "a",
        "-show_entries",
        "stream=index:format=duration",
        "-of",
        "json",
        "-o",
    ])
    .arg(keluar)
    .arg(file);
    jalankan(cmd, None, Duration::from_secs(120), henti).await?;
    let probe: Probe = serde_json::from_slice(&fs::read(keluar)?)?;
    let durasi = probe
        .format
        .and_then(|f| f.duration?.trim().parse::<f64>().ok())
        .filter(|d| d.is_finite() && *d > 0.0);
    Ok((probe.streams.len(), durasi))
}

fn jalur_wav(audio: &Path, nomor: usize) -> PathBuf {
    audio.join(format!("t{nomor}.wav"))
}

pub(super) fn jalur_audio(folder: &Path) -> PathBuf {
    folder.join("audio").join("rapat.ogg")
}

fn jalur_info(folder: &Path) -> PathBuf {
    folder.join("audio").join("trek.json")
}

pub(super) fn jalur_rapat(folder: &Path) -> PathBuf {
    folder.join("rapat.json")
}

pub(super) fn jalur_transkrip(folder: &Path) -> PathBuf {
    folder.join("transkrip.txt")
}

/// Semua track audio diambil sekali jalan sebagai WAV 16 kHz mono.
async fn ambil_audio(
    alat: &Alat,
    export: &Path,
    audio: &Path,
    jumlah: usize,
    log: &Path,
    durasi: f64,
    henti: &Henti,
) -> Result<()> {
    fs::create_dir_all(audio)?;
    let mut cmd = perintah(&alat.ffmpeg);
    cmd.args([
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-y",
        "-protocol_whitelist",
        "file",
        "-format_whitelist",
        FORMAT_REKAMAN,
        "-i",
    ])
    .arg(export);
    // Durasi di metadata bisa salah, jadi hasilnya juga dipotong di enam jam lebih sedikit.
    let batas_detik = format!("{}", MAKS_DURASI as u64 + 1);
    for i in 0..jumlah {
        cmd.args(["-map", &format!("0:a:{i}"), "-t", &batas_detik])
            .args([
                "-vn",
                "-sn",
                "-dn",
                "-ac",
                "1",
                "-ar",
                "16000",
                "-c:a",
                "pcm_s16le",
            ])
            .arg(jalur_wav(audio, i + 1));
    }
    let batas = Duration::from_secs_f64(1200.0 + durasi.min(MAKS_DURASI) / 4.0);
    jalankan(cmd, Some(log), batas, henti).await
}

/// Energi satu track WAV: rata-rata dalam dB dan deret energi per 100 ms.
#[derive(Debug)]
pub(super) struct Gelombang {
    pub db: f64,
    pub energi: Vec<f32>,
    pub detik: f64,
}

fn isi_penuh(f: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match f.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// WAV PCM 16-bit mono 16 kHz seperti yang ditulis `ambil_audio`.
pub(super) fn baca_wav(f: impl Read) -> Result<Gelombang> {
    let mut f = BufReader::with_capacity(1 << 20, f);
    let mut kepala = [0u8; 12];
    f.read_exact(&mut kepala)?;
    ensure!(
        &kepala[..4] == b"RIFF" && &kepala[8..] == b"WAVE",
        "bukan WAV"
    );
    let mut format_benar = false;
    loop {
        let mut chunk = [0u8; 8];
        f.read_exact(&mut chunk)?;
        let ukuran = u64::from(u32::from_le_bytes(chunk[4..].try_into()?));
        match &chunk[..4] {
            b"fmt " => {
                ensure!((16..=64).contains(&ukuran), "format WAV tidak dikenal");
                let mut isi = vec![0u8; ukuran as usize];
                f.read_exact(&mut isi)?;
                let angka = |a: usize| u16::from_le_bytes([isi[a], isi[a + 1]]);
                let laju = u32::from_le_bytes(isi[4..8].try_into()?);
                format_benar = matches!(angka(0), 1 | 0xFFFE)
                    && angka(2) == 1
                    && laju as usize == SAMPEL_PER_DETIK
                    && angka(14) == 16;
                if ukuran % 2 == 1 {
                    std::io::copy(&mut (&mut f).take(1), &mut std::io::sink())?;
                }
            }
            b"data" => break,
            _ => {
                let lewati = ukuran + ukuran % 2;
                ensure!(
                    std::io::copy(&mut (&mut f).take(lewati), &mut std::io::sink())? == lewati,
                    "WAV terpotong"
                );
            }
        }
    }
    ensure!(format_benar, "format WAV tidak sesuai");
    let mut energi = Vec::new();
    let mut total = 0f64;
    let mut sampel = 0u64;
    let mut buf = vec![0u8; FRAME * 2];
    loop {
        let n = isi_penuh(&mut f, &mut buf)? / 2;
        if n == 0 {
            break;
        }
        let jumlah: f64 = buf[..n * 2]
            .chunks_exact(2)
            .map(|s| {
                let v = f64::from(i16::from_le_bytes([s[0], s[1]])) / 32768.0;
                v * v
            })
            .sum();
        total += jumlah;
        sampel += n as u64;
        energi.push((jumlah / n as f64) as f32);
        if n < FRAME {
            break;
        }
    }
    let rata = if sampel > 0 {
        total / sampel as f64
    } else {
        0.0
    };
    Ok(Gelombang {
        db: if rata > 0.0 {
            10.0 * rata.log10()
        } else {
            -120.0
        },
        energi,
        detik: sampel as f64 / SAMPEL_PER_DETIK as f64,
    })
}

/// Korelasi Pearson dua deret energi, hanya di frame yang dipilih.
fn korelasi(a: &[f32], b: &[f32], pilih: impl Fn(usize) -> bool) -> f64 {
    let idx: Vec<usize> = (0..a.len().min(b.len())).filter(|i| pilih(*i)).collect();
    if idx.len() < 2 {
        return 0.0;
    }
    let n = idx.len() as f64;
    let ra = idx.iter().map(|i| f64::from(a[*i])).sum::<f64>() / n;
    let rb = idx.iter().map(|i| f64::from(b[*i])).sum::<f64>() / n;
    let (mut ab, mut aa, mut bb) = (0f64, 0f64, 0f64);
    for &i in &idx {
        let (x, y) = (f64::from(a[i]) - ra, f64::from(b[i]) - rb);
        ab += x * y;
        aa += x * x;
        bb += y * y;
    }
    if aa <= 0.0 || bb <= 0.0 {
        0.0
    } else {
        ab / (aa * bb).sqrt()
    }
}

/// Frame yang berisi suara: energinya jauh di atas lantai derau track itu.
fn bersuara(e: &[f32]) -> Vec<bool> {
    let mut urut = e.to_vec();
    urut.sort_by(f32::total_cmp);
    let lantai = urut.get(urut.len() / 5).copied().unwrap_or(0.0);
    let ambang = (lantai * 10.0).max(1e-6);
    e.iter().map(|v| *v > ambang).collect()
}

/// Track `a` memuat track `b`: hampir setiap kali `b` bersuara, `a` juga bersuara sekeras itu
/// dan naik turunnya mengikuti `b`. Campuran memuat semua bagiannya, tetapi satu bagian tidak
/// memuat campurannya karena bagian lain bersuara saat ia diam.
fn memuat(a: &[f32], b: &[f32], suara_b: &[bool]) -> bool {
    let n = a.len().min(b.len());
    let aktif: Vec<usize> = (0..n).filter(|i| suara_b[*i]).collect();
    let cukup = aktif.iter().filter(|i| a[**i] >= 0.25 * b[**i]).count();
    aktif.len() >= 10
        && cukup as f64 >= 0.95 * aktif.len() as f64
        && korelasi(a, b, |i| i < n && suara_b[i]) >= 0.3
}

/// Kuadrat terkecil `y ≈ Σ c_j x_j` tanpa konstanta: bobot dan R². `None` kalau tidak bisa
/// diselesaikan.
fn kuadrat_terkecil(y: &[f32], x: &[&[f32]]) -> Option<(Vec<f64>, f64)> {
    let n = x.iter().map(|v| v.len()).chain([y.len()]).min()?;
    let k = x.len();
    if n < 2 || k == 0 {
        return None;
    }
    let v = |s: &[f32], t: usize| f64::from(s[t]);
    let mut a = vec![vec![0f64; k + 1]; k];
    for r in 0..k {
        for c in 0..k {
            a[r][c] = (0..n).map(|t| v(x[r], t) * v(x[c], t)).sum();
        }
        a[r][k] = (0..n).map(|t| v(x[r], t) * v(y, t)).sum();
    }
    for kol in 0..k {
        let p = (kol..k).max_by(|&i, &j| a[i][kol].abs().total_cmp(&a[j][kol].abs()))?;
        if a[p][kol].abs() < 1e-24 {
            return None;
        }
        a.swap(kol, p);
        let poros = a[kol].clone();
        for (r, baris) in a.iter_mut().enumerate() {
            if r != kol {
                let f = baris[kol] / poros[kol];
                for (sel, p) in baris.iter_mut().zip(&poros).skip(kol) {
                    *sel -= f * p;
                }
            }
        }
    }
    let bobot: Vec<f64> = (0..k).map(|r| a[r][k] / a[r][r]).collect();
    let rata = (0..n).map(|t| v(y, t)).sum::<f64>() / n as f64;
    let (mut sisa, mut total) = (0f64, 0f64);
    for t in 0..n {
        let tebak: f64 = (0..k).map(|j| bobot[j] * v(x[j], t)).sum();
        sisa += (v(y, t) - tebak).powi(2);
        total += (v(y, t) - rata).powi(2);
    }
    (total > 0.0).then(|| (bobot, 1.0 - sisa / total))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Peran {
    Dipakai,
    Sunyi,
    Kembar,
    Campuran,
    Lebih,
}

/// Track mana yang ditranskrip. OBS di kantor menulis campuran di track 1 dan salinannya di
/// track 6, aplikasi rapat dan mic di track terpisah, dan sisanya sunyi. Track terpisah memberi
/// pembicara yang lebih jelas, jadi campuran hanya dipakai kalau tidak ada pemisahnya.
pub(super) fn pilih_trek(trek: &[Gelombang]) -> Vec<Peran> {
    let mut peran: Vec<_> = trek
        .iter()
        .map(|t| {
            if t.db < SUNYI_DB {
                Peran::Sunyi
            } else {
                Peran::Dipakai
            }
        })
        .collect();
    let suara: Vec<_> = trek.iter().map(|t| bersuara(&t.energi)).collect();
    let muat = |i: usize, j: usize| memuat(&trek[i].energi, &trek[j].energi, &suara[j]);
    for i in 0..trek.len() {
        if peran[i] == Peran::Dipakai
            && (0..i).any(|j| {
                peran[j] == Peran::Dipakai
                    && korelasi(&trek[i].energi, &trek[j].energi, |_| true) > KEMBAR
                    && muat(i, j)
                    && muat(j, i)
            })
        {
            peran[i] = Peran::Kembar;
        }
    }
    let aktif: Vec<_> = (0..trek.len())
        .filter(|i| peran[*i] == Peran::Dipakai)
        .collect();
    // Campuran: energinya sama dengan jumlah energi track lain (suara orang berbeda tidak saling
    // menguatkan), dengan bobot positif untuk tiap track. Satu bagian tidak lolos karena butuh
    // bobot negatif untuk bagian lain.
    let campuran: Vec<_> = aktif
        .iter()
        .copied()
        .filter(|&i| {
            let lain: Vec<&[f32]> = aktif
                .iter()
                .filter(|j| **j != i)
                .map(|j| trek[*j].energi.as_slice())
                .collect();
            lain.len() >= 2
                && kuadrat_terkecil(&trek[i].energi, &lain).is_some_and(|(bobot, r2)| {
                    r2 >= CAMPURAN_R2 && bobot.iter().all(|b| *b >= 0.25)
                })
        })
        .collect();
    for i in campuran {
        peran[i] = Peran::Campuran;
    }
    let mut dipakai = 0;
    for p in peran.iter_mut().filter(|p| **p == Peran::Dipakai) {
        dipakai += 1;
        if dipakai > MAKS_DITRANSKRIP {
            *p = Peran::Lebih;
        }
    }
    peran
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct InfoTrek {
    pub nomor: usize,
    pub db: f64,
    pub peran: Peran,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct InfoAudio {
    pub durasi: f64,
    pub trek: Vec<InfoTrek>,
    pub audio: bool,
}

impl InfoAudio {
    fn dipakai(&self) -> Vec<usize> {
        self.trek
            .iter()
            .filter(|t| t.peran == Peran::Dipakai)
            .map(|t| t.nomor)
            .collect()
    }
}

/// Audio ringkas untuk diputar dari kartu: campuran kalau ada, kalau tidak track yang dipakai
/// dicampur. Gagal di sini tidak menggagalkan transkrip.
async fn buat_audio(
    alat: &Alat,
    audio: &Path,
    info: &InfoAudio,
    log: &Path,
    henti: &Henti,
) -> Result<bool> {
    let sumber: Vec<_> = match info.trek.iter().find(|t| t.peran == Peran::Campuran) {
        Some(t) => vec![t.nomor],
        None => info.dipakai(),
    };
    if sumber.is_empty() {
        return Ok(false);
    }
    let mut cmd = perintah(&alat.ffmpeg);
    cmd.args(["-nostdin", "-hide_banner", "-loglevel", "error", "-y"]);
    for nomor in &sumber {
        cmd.args([
            "-protocol_whitelist",
            "file",
            "-format_whitelist",
            "wav",
            "-i",
        ])
        .arg(jalur_wav(audio, *nomor));
    }
    if sumber.len() > 1 {
        cmd.args([
            "-filter_complex",
            &format!("amix=inputs={}:normalize=0", sumber.len()),
        ]);
    }
    cmd.args([
        "-ac",
        "1",
        "-c:a",
        "libopus",
        "-b:a",
        "24k",
        "-application",
        "voip",
    ])
    .arg(audio.join("rapat.ogg"));
    let batas = Duration::from_secs_f64(600.0 + info.durasi / 4.0);
    match jalankan(cmd, Some(log), batas, henti).await {
        Ok(()) => Ok(true),
        Err(e) if dihentikan(&e) => Err(e),
        Err(_) => Ok(false),
    }
}

fn argumen_mesin(
    alat: &Alat,
    m: &Mesin,
    wav: &Path,
    keluar: &Path,
) -> (Vec<std::ffi::OsString>, Option<String>) {
    let mut a: Vec<std::ffi::OsString> = Vec::new();
    let mut tambah = |x: &dyn AsRef<std::ffi::OsStr>| a.push(x.as_ref().to_owned());
    let mut env = None;
    if m.jenis == JenisMesin::Qwen {
        tambah(&"--backend");
        tambah(&m.backend);
    }
    tambah(&"-m");
    tambah(&m.model);
    tambah(&"-f");
    tambah(&wav);
    tambah(&"-l");
    tambah(&alat.bahasa);
    match (m.jenis, m.gpu) {
        (JenisMesin::Qwen, Some(gpu)) => {
            tambah(&"--device");
            tambah(&gpu.to_string());
        }
        (JenisMesin::Whisper, Some(gpu)) => env = Some(gpu.to_string()),
        _ => {}
    }
    if m.jenis == JenisMesin::Whisper {
        // Beam search mengulang kalimat di audio berderau; greedy tanpa konteks sebelumnya tidak.
        for x in ["-bs", "1", "-bo", "1", "-mc", "0", "-np"] {
            tambah(&x);
        }
    }
    if let Some(vad) = alat.vad() {
        tambah(&"--vad");
        tambah(&"-vm");
        tambah(&vad);
    }
    tambah(&"-t");
    tambah(&alat.thread.to_string());
    tambah(&"-oj");
    tambah(&"-of");
    tambah(&keluar);
    (a, env)
}

fn transkrip_valid(json: &Path) -> bool {
    fs::read_to_string(json).is_ok_and(|isi| rapat::baca_transkrip(&isi).is_ok())
}

async fn langkah(state: &AppState, id: &str, teks: String) {
    let id = id.to_string();
    if state
        .db
        .call(move |c| pekerjaan::langkah(c, &id, &teks))
        .await
        .is_err()
    {
        tracing::warn!("Langkah pekerjaan rekaman tidak bisa dicatat.");
    }
}

struct Giliran<'a> {
    state: &'a AppState,
    job: &'a Pekerjaan,
    alat: &'a Alat,
    folder: &'a Path,
    trek: &'a [usize],
    batas: Duration,
    selesai: &'a AtomicUsize,
    total: usize,
    henti: &'a Henti,
}

/// Satu mesin mengerjakan track satu per satu. Hasil yang sudah utuh dari percobaan sebelumnya
/// dipakai lagi. Mengembalikan `true` kalau server diminta berhenti.
async fn transkrip_mesin(g: &Giliran<'_>, m: &Mesin) -> bool {
    for &nomor in g.trek {
        if *g.henti.borrow() {
            return true;
        }
        let dasar = g
            .folder
            .join("transkrip")
            .join(format!("{}-t{nomor}", m.huruf()));
        let json = dasar.with_extension("json");
        let ok = if transkrip_valid(&json) {
            true
        } else {
            let wav = jalur_wav(&g.folder.join("audio"), nomor);
            let (argumen, gpu) = argumen_mesin(g.alat, m, &wav, &dasar);
            let mut cmd = perintah(&m.exe);
            cmd.args(argumen);
            if let Some(gpu) = gpu {
                cmd.env("CUDA_VISIBLE_DEVICES", gpu);
            }
            // stderr mesin transkrip bisa memuat teks yang dikenali, jadi tidak disimpan.
            let jalan = if wav.is_file() && fs::create_dir_all(g.folder.join("transkrip")).is_ok() {
                jalankan(cmd, None, g.batas, g.henti).await
            } else {
                Err(anyhow!("audio track tidak ada"))
            };
            if jalan.as_ref().is_err_and(dihentikan) {
                hapus_jika_ada(&json);
                return true;
            }
            let ok = jalan.is_ok() && transkrip_valid(&json);
            if !ok {
                hapus_jika_ada(&json);
                tracing::warn!(job_id = %g.job.id, mesin = m.huruf(), trek = nomor, "Transkrip satu track gagal.");
            }
            ok
        };
        if !ok {
            tracing::debug!(job_id = %g.job.id, trek = nomor, "Track belum punya transkrip dari mesin ini.");
        }
        let n = g.selesai.fetch_add(1, Ordering::SeqCst) + 1;
        langkah(g.state, &g.job.id, format!("Transkrip {n}/{}", g.total)).await;
    }
    false
}

async fn siapkan_audio(
    state: &AppState,
    alat: &Alat,
    job: &Pekerjaan,
    dasar: &Path,
    henti: &Henti,
) -> Result<InfoAudio, Gagal> {
    let folder = job.folder(dasar);
    let path = jalur_info(&folder);
    if let Ok(info) = fs::read(&path)
        .map_err(anyhow::Error::from)
        .and_then(|isi| Ok(serde_json::from_slice::<InfoAudio>(&isi)?))
    {
        // Percobaan sebelumnya mungkin gagal menghapus video.
        hapus_jika_ada(&job.export(dasar));
        return Ok(info);
    }
    if !alat.ffmpeg.is_file() || !alat.ffprobe.is_file() {
        return Err(Gagal(ALAT_BELUM_LENGKAP, Some("transkrip")));
    }
    let export = job.export(dasar);
    if !export.is_file() {
        return Err(Gagal(
            "File rekaman sudah tidak ada. Unggah ulang rekamannya.",
            None,
        ));
    }
    langkah(state, &job.id, "Mengambil audio".into()).await;
    let audio = folder.join("audio");
    let log = folder.join("log");
    let (jumlah, durasi) = periksa(alat, &export, &audio.join("probe.json"), henti)
        .await
        .map_err(|e| gagal_alat(e, AUDIO_GAGAL, None))?;
    if jumlah == 0 {
        return Err(Gagal("Rekaman tidak berisi audio.", None));
    }
    if durasi.is_some_and(|d| d > MAKS_DURASI) {
        return Err(Gagal(
            "Rekaman lebih dari 6 jam. Potong dulu sebelum diunggah.",
            None,
        ));
    }
    let jumlah = jumlah.min(MAKS_TRACK);
    ambil_audio(
        alat,
        &export,
        &audio,
        jumlah,
        &log.join("ffmpeg.log"),
        durasi.unwrap_or(MAKS_DURASI),
        henti,
    )
    .await
    .map_err(|e| gagal_alat(e, AUDIO_GAGAL, None))?;
    langkah(state, &job.id, "Memeriksa track audio".into()).await;
    let gelombang = tokio::task::spawn_blocking({
        let audio = audio.clone();
        move || {
            (1..=jumlah)
                .map(|n| baca_wav(File::open(jalur_wav(&audio, n))?))
                .collect::<Result<Vec<_>>>()
        }
    })
    .await
    .ok()
    .and_then(Result::ok)
    .ok_or(Gagal(AUDIO_GAGAL, None))?;
    let peran = pilih_trek(&gelombang);
    let mut info = InfoAudio {
        durasi: gelombang.iter().map(|g| g.detik).fold(0.0, f64::max),
        trek: gelombang
            .iter()
            .zip(&peran)
            .enumerate()
            .map(|(i, (g, p))| InfoTrek {
                nomor: i + 1,
                db: (g.db * 10.0).round() / 10.0,
                peran: *p,
            })
            .collect(),
        audio: false,
    };
    if info.durasi > MAKS_DURASI {
        return Err(Gagal(
            "Rekaman lebih dari 6 jam. Potong dulu sebelum diunggah.",
            None,
        ));
    }
    if info.dipakai().is_empty() {
        return Err(Gagal("Audio rekaman kosong atau terlalu pelan.", None));
    }
    info.audio = buat_audio(alat, &audio, &info, &log.join("ffmpeg-audio.log"), henti)
        .await
        .map_err(|e| gagal_alat(e, AUDIO_GAGAL, Some("transkrip")))?;
    let isi = serde_json::to_vec(&info).map_err(|_| Gagal(AUDIO_GAGAL, Some("transkrip")))?;
    catatan::tulis_atomik(&path, &isi).map_err(|_| Gagal(AUDIO_GAGAL, Some("transkrip")))?;
    // Video tidak dibutuhkan lagi: transkrip memakai WAV dan kartu memutar audio ringkas.
    hapus_jika_ada(&export);
    Ok(info)
}

async fn transkrip(
    state: &AppState,
    alat: &Alat,
    job: &Pekerjaan,
    dasar: &Path,
    henti: &Henti,
) -> Result<(), Gagal> {
    let info = siapkan_audio(state, alat, job, dasar, henti).await?;
    let folder = job.folder(dasar);
    let trek = info.dipakai();
    // Transkrip yang sudah utuh dihitung dari semua mesin, termasuk mesin yang sekarang tidak
    // siap, supaya "Coba lagi" tidak gagal hanya karena satu alat sedang dilepas.
    let jadi = || -> HashSet<usize> {
        trek.iter()
            .copied()
            .filter(|t| {
                alat.mesin.iter().any(|m| {
                    transkrip_valid(
                        &folder
                            .join("transkrip")
                            .join(format!("{}-t{t}.json", m.huruf())),
                    )
                })
            })
            .collect()
    };
    let mesin = alat.mesin_siap();
    if mesin.is_empty() && jadi().len() < trek.len() {
        return Err(Gagal(ALAT_BELUM_LENGKAP, Some("transkrip")));
    }
    let total = trek.len() * mesin.len();
    let selesai = AtomicUsize::new(0);
    langkah(state, &job.id, format!("Transkrip 0/{total}")).await;
    let giliran = Giliran {
        state,
        job,
        alat,
        folder: &folder,
        trek: &trek,
        batas: Duration::from_secs_f64(900.0 + info.durasi * 2.0),
        selesai: &selesai,
        total,
        henti,
    };
    // Tiap mesin di GPU-nya sendiri, jadi keduanya jalan bersamaan.
    let hasil = futures::future::join_all(mesin.iter().map(|m| transkrip_mesin(&giliran, m))).await;
    if hasil.into_iter().any(|berhenti| berhenti) {
        return Err(Gagal(DIHENTIKAN, Some("transkrip")));
    }
    // Setiap track harus punya minimal satu transkrip. Kalau belum, WAV-nya disimpan supaya
    // "Coba lagi" hanya mengerjakan yang belum jadi.
    let jadi = jadi();
    if trek.iter().any(|t| !jadi.contains(t)) {
        return Err(Gagal(TRANSKRIP_GAGAL, Some("transkrip")));
    }
    for t in &info.trek {
        hapus_jika_ada(&jalur_wav(&folder.join("audio"), t.nomor));
    }
    let _ = fs::remove_dir_all(folder.join("log"));
    Ok(())
}

/// Rekaman yang gagal permanen tidak akan diproses lagi; file besarnya dibuang. Transkrip dan
/// kartu tidak ada di tahap ini.
fn bersihkan_gagal(job: &Pekerjaan, dasar: &Path) {
    hapus_jika_ada(&job.export(dasar));
    let audio = job.folder(dasar).join("audio");
    if let Ok(isi) = fs::read_dir(&audio) {
        for e in isi.flatten() {
            hapus_jika_ada(&e.path());
        }
    }
}

pub async fn pekerja_transkrip(state: Arc<AppState>, stop: tokio::sync::watch::Receiver<bool>) {
    let dasar = state.laporan_it.dasar.clone();
    loop {
        if *stop.borrow() {
            break;
        }
        // Kalau server berhenti, alat yang jalan dimatikan dan ditunggu keluar sebelum kunci
        // lepas. Tahapnya tetap transkrip, jadi slot berikutnya melanjutkan dari hasil yang utuh.
        match satu_transkrip(&state, &dasar, &stop).await {
            Ok(true) => continue,
            Ok(false) => {}
            Err(_) => tracing::warn!("Antrean transkrip Laporan IT tidak bisa dibuka."),
        }
        tokio::select! {
            () = crate::stop_requested(stop.clone()) => break,
            () = state.laporan_it.bangun_transkrip.notified() => {},
            () = tokio::time::sleep(Duration::from_secs(5)) => {},
        }
    }
}

pub(super) async fn satu_transkrip(state: &AppState, dasar: &Path, henti: &Henti) -> Result<bool> {
    let Some(_kunci) = kunci_antrean(dasar, "transkrip.lock")? else {
        return Ok(false);
    };
    let Some(job) = state.db.call(|c| pekerjaan::berikut_transkrip(c)).await? else {
        return Ok(false);
    };
    let hasil = if !akses(&state.db, job.user_id).await? {
        Err(Gagal(AKSES_BERUBAH, None))
    } else if let Some(alat) = &state.laporan_it.transkrip {
        transkrip(state, alat, &job, dasar, henti).await
    } else {
        Err(Gagal(
            "Transkrip rekaman belum disiapkan di server. Hubungi IT.",
            Some("transkrip"),
        ))
    };
    let id = job.id.clone();
    match hasil {
        Ok(()) => {
            state
                .db
                .call(move |c| pekerjaan::transkrip_selesai(c, &id))
                .await?;
            state.laporan_it.bangun.notify_one();
        }
        Err(Gagal(DIHENTIKAN, _)) => return Ok(false),
        Err(Gagal(alasan, ulang)) => {
            tracing::warn!(job_id = %job.id, user_id = job.user_id, "Transkrip Laporan IT gagal.");
            if ulang.is_none() {
                bersihkan_gagal(&job, dasar);
            }
            state
                .db
                .call(move |c| pekerjaan::gagal_dari(c, &id, "transkrip", alasan, ulang))
                .await?;
        }
    }
    Ok(true)
}

fn detik_vtt(teks: &str) -> Option<f64> {
    let teks = teks.trim().replace(',', ".");
    let mut bagian: Vec<&str> = teks.split(':').collect();
    let detik: f64 = bagian.pop()?.parse().ok()?;
    let mut total = detik;
    for (i, b) in bagian.iter().rev().enumerate() {
        let n: f64 = b.parse().ok()?;
        total += n * 60f64.powi(i as i32 + 1);
    }
    (total.is_finite() && total >= 0.0).then_some(total)
}

/// Transkrip Teams (WebVTT). Nama pembicara dari tag `<v Nama>` ikut di depan kalimat.
pub(super) fn baca_vtt(isi: &str) -> Vec<rapat::Segmen> {
    let isi = isi.replace("\r\n", "\n");
    let mut hasil = Vec::new();
    for blok in isi.split("\n\n") {
        let baris: Vec<&str> = blok.lines().collect();
        let Some(i) = baris.iter().position(|b| b.contains("-->")) else {
            continue;
        };
        let mut waktu = baris[i].split("-->");
        let (Some(mulai), Some(selesai)) = (
            waktu.next().and_then(detik_vtt),
            waktu
                .next()
                .and_then(|s| s.split_whitespace().next())
                .and_then(detik_vtt),
        ) else {
            continue;
        };
        let mut nama = None;
        let mut teks = String::new();
        for b in &baris[i + 1..] {
            let mut bersih = String::new();
            let mut sisa = *b;
            while let Some(a) = sisa.find('<') {
                bersih.push_str(&sisa[..a]);
                let Some(z) = sisa[a..].find('>') else {
                    sisa = "";
                    break;
                };
                let tag = &sisa[a + 1..a + z];
                if let Some(n) = tag.strip_prefix("v ") {
                    nama.get_or_insert_with(|| n.trim().to_string());
                }
                sisa = &sisa[a + z + 1..];
            }
            bersih.push_str(sisa);
            let bersih = bersih.trim();
            if !bersih.is_empty() {
                if !teks.is_empty() {
                    teks.push(' ');
                }
                teks.push_str(bersih);
            }
        }
        if teks.is_empty() {
            continue;
        }
        if let Some(nama) = nama.filter(|n| !n.is_empty()) {
            teks = format!("{nama}: {teks}");
        }
        hasil.push(rapat::Segmen {
            mulai,
            selesai: selesai.max(mulai),
            teks,
        });
    }
    hasil
}

/// Transkrip per sumber, urut per track supaya dua mesin untuk track yang sama berdampingan.
type Sumber = Vec<(String, Vec<rapat::Segmen>)>;

fn baca_sumber(jenis: &str, export: &Path, folder: &Path) -> Result<(Sumber, Option<InfoAudio>)> {
    if jenis == "vtt" {
        let isi = fs::read(export)?;
        return Ok((
            vec![("Teams".into(), baca_vtt(&String::from_utf8_lossy(&isi)))],
            None,
        ));
    }
    let info: InfoAudio = serde_json::from_slice(&fs::read(jalur_info(folder))?)?;
    let mut file: Vec<(usize, String, PathBuf)> = Vec::new();
    for e in fs::read_dir(folder.join("transkrip"))? {
        let e = e?;
        let nama = e.file_name().to_string_lossy().into_owned();
        let Some((huruf, trek)) = nama.strip_suffix(".json").and_then(|n| n.split_once("-t"))
        else {
            continue;
        };
        let Ok(trek) = trek.parse::<usize>() else {
            continue;
        };
        file.push((trek, huruf.to_string(), e.path()));
    }
    file.sort();
    let mut sumber = Vec::new();
    // Aturannya sama dengan tahap transkrip: file yang rusak (misalnya terpotong saat server
    // mati) dilewati, karena tiap track sudah dipastikan punya minimal satu transkrip utuh.
    for (trek, huruf, path) in file {
        let Ok(isi) = fs::read_to_string(path) else {
            continue;
        };
        if let Ok(segmen) = rapat::baca_transkrip(&isi) {
            sumber.push((format!("{huruf}/track{trek}"), segmen));
        }
    }
    Ok((sumber, Some(info)))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct KartuRapat {
    pub id: String,
    pub jenis: String,
    pub judul: String,
    pub isi: String,
    pub menit_mulai: u32,
    pub menit_selesai: u32,
    pub ragu: bool,
    pub alasan_ragu: String,
    pub sensitif: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Rapat {
    pub ringkasan: Vec<String>,
    pub kartu: Vec<KartuRapat>,
    pub tidak_jelas: Vec<rapat::Rentang>,
    pub sumber: Vec<String>,
    pub durasi: Option<f64>,
    pub audio: bool,
}

fn kartu_rapat(hasil: rapat::Hasil) -> Vec<KartuRapat> {
    hasil
        .kartu
        .into_iter()
        .enumerate()
        .map(|(i, k)| KartuRapat {
            id: format!("k{:03}", i + 1),
            ragu: k.yakin < rapat::YAKIN_MIN,
            jenis: k.jenis,
            judul: k.judul,
            isi: k.isi,
            menit_mulai: k.menit_mulai,
            menit_selesai: k.menit_selesai,
            alasan_ragu: k.alasan_ragu,
            sensitif: k.sensitif,
        })
        .collect()
}

/// model menyusun kartu dari transkrip gabungan. Jawaban tiap bagian disimpan per sidik teks,
/// jadi "Coba lagi" tidak membayar bagian yang sudah berhasil.
pub(super) async fn rangkum(state: &AppState, job: &Pekerjaan, dasar: &Path) -> Result<(), Gagal> {
    fn gagal<E>(_: E) -> Gagal {
        Gagal(RANGKUM_GAGAL, Some("rangkum"))
    }
    let folder = job.folder(dasar);
    let (sumber, info) = tokio::task::spawn_blocking({
        let jenis = job.jenis.clone();
        let export = job.export(dasar);
        let folder = folder.clone();
        move || baca_sumber(&jenis, &export, &folder)
    })
    .await
    .map_err(|_| gagal(()))?
    .map_err(|_| {
        Gagal(
            "Transkrip tidak bisa dibaca. Unggah ulang rekamannya.",
            None,
        )
    })?;
    let blok = rapat::gabung(&sumber);
    if blok.is_empty() {
        return Err(Gagal("Tidak ada ucapan yang terbaca dari rekaman.", None));
    }
    if blok.iter().map(|(_, b)| b.len()).sum::<usize>() > MAKS_TEKS_RAPAT {
        return Err(Gagal(
            "Transkrip terlalu panjang untuk disusun jadi kartu. Potong rekamannya dulu.",
            None,
        ));
    }
    let teks_transkrip = format!(
        "Transkrip otomatis: {}\nSumber: {}. A = Qwen3-ASR, B = Whisper, Teams = transkrip Teams.\n\n{}",
        job.nama,
        sumber
            .iter()
            .map(|(label, _)| label.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        blok.iter().map(|(_, b)| b.as_str()).collect::<String>()
    );
    catatan::tulis_atomik(&jalur_transkrip(&folder), teks_transkrip.as_bytes()).map_err(gagal)?;
    let bagian = rapat::bagi(&blok, draf::BATAS_TEKS);
    let instruksi = rapat::instruksi(&job.nama);
    let extra = json!({
        "instructions": instruksi,
        "max_output_tokens": 16_000,
        "reasoning": {"effort": "medium"},
        "text": {"format": {"type": "json_schema", "name": "kartu_rapat", "strict": true, "schema": rapat::skema()}},
    });
    let simpanan = folder.join("rangkum");
    fs::create_dir_all(&simpanan).map_err(gagal)?;
    let mut gabungan = rapat::Hasil::default();
    for (i, teks) in bagian.iter().enumerate() {
        langkah(
            state,
            &job.id,
            format!("Menyusun kartu {}/{}", i + 1, bagian.len()),
        )
        .await;
        let path = simpanan.join(format!(
            "{}.json",
            catatan::sidik(format!("{instruksi}\n{teks}").as_bytes())
        ));
        let tersimpan = fs::read(&path)
            .ok()
            .and_then(|isi| serde_json::from_slice::<rapat::Hasil>(&isi).ok());
        let hasil = match tersimpan {
            Some(h) => h,
            None => {
                if !akses(&state.db, job.user_id).await.map_err(gagal)? {
                    return Err(Gagal(AKSES_BERUBAH, None));
                }
                let mut used = usage::Usage::default();
                let h = minta::<rapat::Hasil>(&state.llm, teks, &extra, &mut used).await;
                usage::record(&state.db, usage::LAPORAN_IT, Some(job.user_id), None, used).await;
                let h = h.ok_or(Gagal(
                    "Kartu dari Bakase belum selesai. Coba lagi.",
                    Some("rangkum"),
                ))?;
                let isi = serde_json::to_vec(&h).map_err(gagal)?;
                catatan::tulis_atomik(&path, &isi).map_err(gagal)?;
                h
            }
        };
        gabungan.ringkasan.extend(hasil.ringkasan);
        gabungan.kartu.extend(hasil.kartu);
        gabungan.tidak_jelas.extend(hasil.tidak_jelas);
    }
    let hasil = rapat::rapikan(gabungan);
    let ringkasan = hasil.ringkasan.clone();
    let tidak_jelas = hasil.tidak_jelas.clone();
    let kartu = kartu_rapat(hasil);
    let jumlah = kartu.iter().filter(|k| !k.sensitif).count();
    let ragu = kartu.iter().filter(|k| !k.sensitif && k.ragu).count();
    let rapat = Rapat {
        ringkasan,
        kartu,
        tidak_jelas,
        sumber: sumber.into_iter().map(|(label, _)| label).collect(),
        durasi: info.as_ref().map(|i| i.durasi),
        audio: info.as_ref().is_some_and(|i| i.audio) && jalur_audio(&folder).is_file(),
    };
    let isi = serde_json::to_vec(&rapat).map_err(gagal)?;
    let id = job.id.clone();
    state
        .db
        .call(move |c| {
            catatan::tulis_atomik(&jalur_rapat(&folder), &isi)?;
            pekerjaan::rapat_siap(c, &id, jumlah, ragu)
        })
        .await
        .map_err(gagal)
}

pub(super) async fn baca_rapat(folder: &Path) -> Result<Rapat, ApiError> {
    let isi = tokio::fs::read(jalur_rapat(folder))
        .await
        .map_err(internal)?;
    serde_json::from_slice(&isi).map_err(internal)
}

#[derive(Deserialize)]
pub(super) struct Simpan {
    buang: Vec<String>,
}

pub(super) async fn simpan(
    Pengguna(user): Pengguna,
    State(state): State<Arc<AppState>>,
    UrlPath(id): UrlPath<String>,
    data: Result<Json<Simpan>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let pilihan: HashSet<String> = input(data)?.buang.into_iter().collect();
    let job = pekerjaan::milik(&state.db, user, id).await?;
    if !job.rapat() || job.tahap != Tahap::Cek {
        return Err(konflik("Kartu rapat belum siap disimpan."));
    }
    let rapat = baca_rapat(&job.folder(&state.laporan_it.dasar)).await?;
    let boleh: HashSet<&str> = rapat
        .kartu
        .iter()
        .filter(|k| !k.sensitif)
        .map(|k| k.id.as_str())
        .collect();
    if !pilihan.iter().all(|id| boleh.contains(id.as_str())) {
        return Err(ApiError::bad_request("Pilih kartu dari rekaman ini."));
    }
    let mut buang: Vec<_> = pilihan.into_iter().collect();
    buang.sort();
    if !state
        .db
        .call(move |c| pekerjaan::simpan_rapat(c, &job, &buang))
        .await
        .map_err(internal)?
    {
        return Err(konflik(
            "Pekerjaan sudah berubah. Buka ulang untuk melihat statusnya.",
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn rapat_selesai(state: &AppState, user: i64, id: String) -> Result<Pekerjaan, ApiError> {
    let job = pekerjaan::milik(&state.db, user, id).await?;
    if !job.rapat() || !matches!(job.tahap, Tahap::Cek | Tahap::Tersimpan) {
        return Err(tidak_ada());
    }
    Ok(job)
}

/// Nama file unduhan dari nama pekerjaan, tanpa karakter yang ditolak Windows.
fn nama_unduhan(awal: &str, nama: &str, ext: &str) -> String {
    let bersih: String = nama
        .chars()
        .map(|c| {
            if "/\\:*?\"<>|".contains(c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .take(120)
        .collect();
    format!("{awal} {}.{ext}", bersih.trim())
}

pub(super) async fn unduh_transkrip(
    Pengguna(user): Pengguna,
    State(state): State<Arc<AppState>>,
    UrlPath(id): UrlPath<String>,
) -> Result<impl IntoResponse, ApiError> {
    let job = rapat_selesai(&state, user, id).await?;
    let isi = tokio::fs::read(jalur_transkrip(&job.folder(&state.laporan_it.dasar)))
        .await
        .map_err(|_| ApiError::not_found("Transkrip tidak ditemukan."))?;
    Ok((
        [
            (
                header::CONTENT_TYPE,
                "text/plain; charset=utf-8".to_string(),
            ),
            (
                header::CONTENT_DISPOSITION,
                crate::files::content_disposition(&nama_unduhan("Transkrip", &job.nama, "txt")),
            ),
        ],
        isi,
    ))
}

/// Kartu yang disimpan sebagai Markdown, tanpa kartu yang dibuang dan kartu sensitif.
pub(super) fn markdown(nama: &str, rapat: &Rapat, buang: &[String]) -> String {
    let mut s = format!("# {nama}\n\n");
    if let Some(d) = rapat.durasi {
        s.push_str(&format!("Durasi sekitar {} menit. ", (d / 60.0).round()));
    }
    s.push_str(
        "Disusun otomatis dari transkrip; kartu bertanda Ragu perlu dicek.\n\n## Inti rapat\n\n",
    );
    for r in &rapat.ringkasan {
        s.push_str(&format!("- {r}\n"));
    }
    s.push_str("\n## Kartu\n");
    for k in rapat
        .kartu
        .iter()
        .filter(|k| !k.sensitif && !buang.contains(&k.id))
    {
        let menit = if k.menit_selesai > k.menit_mulai {
            format!("menit {}–{}", k.menit_mulai, k.menit_selesai)
        } else {
            format!("menit {}", k.menit_mulai)
        };
        s.push_str(&format!(
            "\n### {}\n\n*{} · {}*\n\n{}\n",
            k.judul,
            rapat::label_jenis(&k.jenis),
            menit,
            k.isi
        ));
        if k.ragu {
            s.push_str(&format!("\nRagu: {}\n", k.alasan_ragu));
        }
    }
    s
}

pub(super) async fn unduh_kartu(
    Pengguna(user): Pengguna,
    State(state): State<Arc<AppState>>,
    UrlPath(id): UrlPath<String>,
) -> Result<impl IntoResponse, ApiError> {
    let job = rapat_selesai(&state, user, id).await?;
    let rapat = baca_rapat(&job.folder(&state.laporan_it.dasar)).await?;
    let buang = job.buang.clone().unwrap_or_default();
    Ok((
        [
            (
                header::CONTENT_TYPE,
                "text/markdown; charset=utf-8".to_string(),
            ),
            (
                header::CONTENT_DISPOSITION,
                crate::files::content_disposition(&nama_unduhan("Kartu", &job.nama, "md")),
            ),
        ],
        markdown(&job.nama, &rapat, &buang),
    ))
}

/// Audio ringkas dengan dukungan Range, supaya pemutar bisa langsung lompat ke menit kartu.
pub(super) async fn audio(
    Pengguna(user): Pengguna,
    State(state): State<Arc<AppState>>,
    UrlPath(id): UrlPath<String>,
    req: Request,
) -> Result<Response, ApiError> {
    let job = rapat_selesai(&state, user, id).await?;
    let path = jalur_audio(&job.folder(&state.laporan_it.dasar));
    if !path.is_file() {
        return Err(ApiError::not_found("Audio rekaman tidak tersedia."));
    }
    let res = tower_http::services::ServeFile::new(path)
        .try_call(req)
        .await
        .map_err(internal)?;
    Ok(res.map(Body::new).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(sampel: &[i16]) -> Vec<u8> {
        let data: Vec<u8> = sampel.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut v = Vec::new();
        v.extend_from_slice(b"RIFF");
        v.extend_from_slice(&(36 + 26 + data.len() as u32).to_le_bytes());
        v.extend_from_slice(b"WAVE");
        // Chunk lain sebelum fmt dan data, seperti LIST yang ditulis ffmpeg.
        v.extend_from_slice(b"LIST");
        v.extend_from_slice(&17u32.to_le_bytes());
        v.extend_from_slice(&[0u8; 18]);
        v.extend_from_slice(b"fmt ");
        v.extend_from_slice(&16u32.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&1u16.to_le_bytes());
        v.extend_from_slice(&16_000u32.to_le_bytes());
        v.extend_from_slice(&32_000u32.to_le_bytes());
        v.extend_from_slice(&2u16.to_le_bytes());
        v.extend_from_slice(&16u16.to_le_bytes());
        v.extend_from_slice(b"data");
        v.extend_from_slice(&(data.len() as u32).to_le_bytes());
        v.extend_from_slice(&data);
        v
    }

    /// Ucapan sintetis: frame 100 ms menyala sesuai pola dengan kekerasan yang naik turun.
    fn suara(pola: &[f64], keras: f64, nada: f64) -> Vec<i16> {
        pola.iter()
            .flat_map(|tingkat| {
                (0..FRAME)
                    .map(move |i| (keras * tingkat * 32767.0 * ((i as f64) * nada).sin()) as i16)
            })
            .collect()
    }

    /// Satu dari tiga frame bersuara, kekerasannya acak 0,3 sampai 1.
    fn pola(benih: u64, n: usize) -> Vec<f64> {
        let mut x = benih;
        let mut acak = move || {
            x = x
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            x >> 33
        };
        (0..n)
            .map(|_| {
                if acak() % 3 == 0 {
                    0.3 + (acak() % 70) as f64 / 100.0
                } else {
                    0.0
                }
            })
            .collect()
    }

    #[test]
    fn wav_dibaca_per_100_ms_dan_format_lain_ditolak() {
        let g = baca_wav(wav(&suara(&[1.0, 0.0, 1.0], 0.5, 0.3)).as_slice()).unwrap();
        assert_eq!(g.energi.len(), 3);
        assert!(g.energi[1] == 0.0 && g.energi[0] > 0.05);
        assert!((g.detik - 0.3).abs() < 1e-9);
        assert!(g.db < -9.0 && g.db > -15.0, "{}", g.db);
        let sunyi = baca_wav(wav(&vec![0; FRAME * 2]).as_slice()).unwrap();
        assert_eq!(sunyi.db, -120.0);
        let mut stereo = wav(&[0; 10]);
        stereo[22 + 26] = 2;
        assert!(baca_wav(stereo.as_slice()).is_err());
        assert!(baca_wav(&b"bukan wav sama sekali"[..]).is_err());
    }

    #[test]
    fn track_obs_sunyi_kembar_dan_campuran_dilewati() {
        let n = 600;
        let aplikasi = suara(&pola(1, n), 0.4, 0.3);
        let mic = suara(&pola(2, n), 0.05, 0.71);
        let campuran: Vec<i16> = aplikasi
            .iter()
            .zip(&mic)
            .map(|(a, b)| a.saturating_add(*b))
            .collect();
        let sunyi = vec![0i16; aplikasi.len()];
        let g = |s: &[i16]| baca_wav(wav(s).as_slice()).unwrap();
        let trek = [
            g(&campuran),
            g(&aplikasi),
            g(&mic),
            g(&sunyi),
            g(&sunyi),
            g(&campuran),
        ];
        assert_eq!(
            pilih_trek(&trek),
            [
                Peran::Campuran,
                Peran::Dipakai,
                Peran::Dipakai,
                Peran::Sunyi,
                Peran::Sunyi,
                Peran::Kembar
            ]
        );
        // Rekaman Teams biasa: satu track dipakai apa adanya.
        assert_eq!(pilih_trek(&[g(&aplikasi)]), [Peran::Dipakai]);
        // Dua orang di dua track tidak dianggap campuran.
        assert_eq!(
            pilih_trek(&[g(&aplikasi), g(&mic)]),
            [Peran::Dipakai, Peran::Dipakai]
        );
        // Paling banyak empat track ditranskrip.
        let banyak: Vec<_> = (10..16)
            .map(|b| g(&suara(&pola(b, 300), 0.3, 0.2 + b as f64 / 20.0)))
            .collect();
        let peran = pilih_trek(&banyak);
        assert!(!peran.contains(&Peran::Campuran));
        assert_eq!(peran.iter().filter(|p| **p == Peran::Dipakai).count(), 4);
        assert_eq!(&peran[4..], [Peran::Lebih, Peran::Lebih]);
    }

    #[test]
    fn argumen_mesin_mengikuti_uji_coba() {
        let alat = Alat::dari(&TranskripConfig {
            alat: PathBuf::from("alat"),
            gpu_whisper: Some(0),
            gpu_qwen: Some(1),
            ..Default::default()
        });
        let teks = |m: &Mesin| {
            let (a, env) = argumen_mesin(&alat, m, Path::new("t2.wav"), Path::new("keluar/A-t2"));
            (
                a.iter()
                    .map(|x| x.to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join(" "),
                env,
            )
        };
        let (qwen, env) = teks(&alat.mesin[0]);
        assert_eq!(
            qwen,
            format!(
                "--backend qwen3-1.7b -m {} -f t2.wav -l id --device 1 -t 6 -oj -of {}",
                alat.mesin[0].model.display(),
                Path::new("keluar/A-t2").display()
            )
        );
        assert!(env.is_none());
        let (whisper, env) = teks(&alat.mesin[1]);
        assert!(
            whisper.contains("-l id -bs 1 -bo 1 -mc 0 -np -t 6 -oj"),
            "{whisper}"
        );
        assert_eq!(env.as_deref(), Some("0"));
        assert!(alat.mesin[1].exe.starts_with("alat"));
        assert!(alat.mesin_siap().is_empty());
        // Bahasa yang aneh tidak diteruskan ke alat.
        let lain = Alat::dari(&TranskripConfig {
            bahasa: Some("id --x".into()),
            ..Default::default()
        });
        assert_eq!(lain.bahasa, "id");
    }

    #[test]
    fn vtt_teams_dibaca_dengan_nama_pembicara() {
        let vtt = "WEBVTT\r\n\r\nNOTE catatan\r\n\r\nabc/1-0\r\n00:00:03.120 --> 00:00:05.000\r\n<v Akun A>Selamat pagi</v>\r\n\r\n\
00:01:02.000 --> 00:01:04.500 align:start\n<v Akun B>Lanjut <b>ke</b>\nagenda dua</v>\n\n00:02:00.000 --> 00:02:01.000\n\n";
        let s = baca_vtt(vtt);
        assert_eq!(s.len(), 2);
        assert_eq!((s[0].mulai, s[0].selesai), (3.12, 5.0));
        assert_eq!(s[0].teks, "Akun A: Selamat pagi");
        assert_eq!(s[1].teks, "Akun B: Lanjut ke agenda dua");
        assert_eq!(s[1].mulai, 62.0);
        assert_eq!(detik_vtt("01:00:00.5"), Some(3600.5));
        assert_eq!(detik_vtt("x"), None);
    }

    #[test]
    fn transkrip_rusak_dilewati_saat_merangkum() {
        let folder =
            std::env::temp_dir().join(format!("rapat-rusak-{:016x}", rand::random::<u64>()));
        fs::create_dir_all(folder.join("audio")).unwrap();
        fs::create_dir_all(folder.join("transkrip")).unwrap();
        fs::write(
            jalur_info(&folder),
            r#"{"durasi":60.0,"trek":[{"nomor":1,"db":-20.0,"peran":"dipakai"}],"audio":false}"#,
        )
        .unwrap();
        fs::write(
            folder.join("transkrip").join("A-t1.json"),
            r#"{"transcription":[{"offsets":{"from":0,"to":1000},"text":"halo"}]}"#,
        )
        .unwrap();
        fs::write(
            folder.join("transkrip").join("B-t1.json"),
            b"{\"transcription\":[{\"text\":\"\xC3",
        )
        .unwrap();
        let (sumber, info) = baca_sumber("rekaman", &folder.join("x.mkv"), &folder).unwrap();
        assert_eq!(sumber.len(), 1);
        assert_eq!(sumber[0].0, "A/track1");
        assert_eq!(info.unwrap().durasi, 60.0);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn markdown_tanpa_kartu_dibuang_dan_sensitif() {
        let kartu = |id: &str, judul: &str, sensitif: bool, ragu: bool| KartuRapat {
            id: id.into(),
            jenis: "keputusan".into(),
            judul: judul.into(),
            isi: "Isi kartu.".into(),
            menit_mulai: 2,
            menit_selesai: 4,
            ragu,
            alasan_ragu: "satu sumber".into(),
            sensitif,
        };
        let rapat = Rapat {
            ringkasan: vec!["Poin satu".into()],
            kartu: vec![
                kartu("k001", "Dipakai", false, true),
                kartu("k002", "Dibuang", false, false),
                kartu("k003", "Rahasia", true, false),
            ],
            tidak_jelas: vec![],
            sumber: vec!["A/track2".into()],
            durasi: Some(3000.0),
            audio: false,
        };
        let md = markdown("Rapat uji", &rapat, &["k002".into()]);
        assert!(md.starts_with("# Rapat uji\n\nDurasi sekitar 50 menit."));
        assert!(
            md.contains(
                "### Dipakai\n\n*Keputusan · menit 2–4*\n\nIsi kartu.\n\nRagu: satu sumber"
            )
        );
        assert!(!md.contains("Dibuang") && !md.contains("Rahasia"));
        assert_eq!(nama_unduhan("Kartu", "a/b: c", "md"), "Kartu a_b_ c.md");
    }

    /// Uji dengan alat sungguhan, dijalankan manual: `APP_UJI_ALAT` (folder alat),
    /// `APP_UJI_MODEL` (folder model), `APP_UJI_REKAMAN` (file rekaman uji), dan
    /// `APP_UJI_BAHASA` (bawaan id). Rekamannya harus sintetis, bukan rapat kantor.
    #[tokio::test]
    #[ignore = "butuh ffmpeg, whisper.cpp, CrispASR, dan model"]
    async fn alat_sungguhan_mentranskrip_rekaman_uji() {
        let env = |k: &str| std::env::var(k).ok();
        let (Some(alat), Some(model), Some(rekaman)) = (
            env("APP_UJI_ALAT"),
            env("APP_UJI_MODEL"),
            env("APP_UJI_REKAMAN"),
        ) else {
            return;
        };
        let model = PathBuf::from(model);
        let mut state = crate::tests::app_state();
        Arc::get_mut(&mut state).unwrap().laporan_it.transkrip =
            Some(Alat::dari(&TranskripConfig {
                alat: alat.into(),
                model_whisper: Some(model.join("ggml-large-v3-turbo.bin")),
                model_qwen: Some(model.join("qwen3-asr-1.7b-q8_0.gguf")),
                vad: Some(model.join("ggml-silero-v5.1.2.bin")),
                bahasa: env("APP_UJI_BAHASA"),
                gpu_whisper: Some(0),
                gpu_qwen: Some(0),
                ..Default::default()
            }));
        state
            .db
            .call(|c| {
                c.execute(
                    "INSERT INTO users (id,email,name,password_hash,role,status,created_at,department)
                     VALUES (2,'uji@example.test','Uji','x','user','active',0,'IT')",
                    [],
                )?;
                Ok(())
            })
            .await
            .unwrap();
        let dasar = state.laporan_it.dasar.clone();
        let ukuran = fs::metadata(&rekaman).unwrap().len();
        let job = state
            .db
            .call(move |c| {
                let job = pekerjaan::buat(c, 2, "rekaman", "Rapat uji", "rapat-uji.mkv", ukuran)?;
                c.execute(
                    "UPDATE laporan_it_pekerjaan SET tahap='transkrip', diterima=ukuran WHERE id=?",
                    [&job.id],
                )?;
                Ok(job)
            })
            .await
            .unwrap();
        fs::create_dir_all(job.folder(&dasar)).unwrap();
        fs::copy(&rekaman, job.export(&dasar)).unwrap();
        let mulai = std::time::Instant::now();
        assert!(
            satu_transkrip(&state, &dasar, &tokio::sync::watch::channel(false).1)
                .await
                .unwrap()
        );
        let folder = job.folder(&dasar);
        let id = job.id.clone();
        let (tahap, alasan): (String, Option<String>) = state
            .db
            .call(move |c| {
                Ok(c.query_row(
                    "SELECT tahap, alasan FROM laporan_it_pekerjaan WHERE id=?",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?)
            })
            .await
            .unwrap();
        println!(
            "{tahap} {alasan:?} dalam {:.0} detik",
            mulai.elapsed().as_secs_f64()
        );
        println!(
            "{}",
            fs::read_to_string(jalur_info(&folder)).unwrap_or_default()
        );
        let (sumber, _) = baca_sumber("rekaman", &job.export(&dasar), &folder).unwrap();
        for (label, segmen) in &sumber {
            println!(
                "{label}: {}",
                segmen
                    .iter()
                    .map(|s| s.teks.as_str())
                    .collect::<Vec<_>>()
                    .join(" ")
            );
        }
        assert_eq!(tahap, "rangkum");
        assert!(!job.export(&dasar).exists() && jalur_audio(&folder).is_file());
        assert!(!jalur_wav(&folder.join("audio"), 1).exists());
        let _ = fs::remove_dir_all(dasar.parent().unwrap());
    }
}
