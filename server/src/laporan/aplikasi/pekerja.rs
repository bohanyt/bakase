use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs::{self, File, TryLockError},
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Result, anyhow};
use rusqlite::OptionalExtension;
use serde_json::json;

use crate::{AppState, acl::Role, db::Db, usage};

use super::{
    Kartu, MAKS_TEKS, PENYIMPANAN_TOKEN_GAGAL, TINJAUAN_BERUBAH, Tinjauan, boleh, jalur_foto,
    jalur_tinjau,
    pekerjaan::{self, Hasil, Pekerjaan, Tahap},
};
use crate::laporan::{
    MAKS_FOTO, PengaturanKirim, arsip, asal_kejadian, baca_draf, baca_export_batas, baca_foto_zip,
    baca_kejadian_bersidik, catatan, draf, draf_hari, glpi::MAKS_LAMPIRAN, hari_dipilih,
    instruksi_draf, kejadian, kirim, kirim_tiket, minta_draf, nama_chat, thumbnail,
};

const PILIHAN_PENGIRIM: usize = 20;
const GLPI_DRAF: &str = "Kategori GLPI tidak bisa dibaca. Periksa sambungan GLPI dan coba lagi.";
const COBA_KIRIM: &str = "Kiriman GLPI belum selesai. Periksa sambungan GLPI dan coba lagi.";
pub(super) const AKSES_BERUBAH: &str = "Akses ke Laporan IT sudah berubah.";
/// Penanda: GLPI dihubungi lewat browser dan tidak ada tab hub milik user yang terbuka.
/// Pekerjaan menunggu, bukan gagal.
pub(super) const MENUNGGU_BROWSER: &str = "Menunggu hub dibuka di browser untuk menghubungi GLPI";
const HUBUNGKAN_ULANG: &str = "Hubungkan kembali akun GLPI yang dipakai untuk kiriman ini.";
const HARI_SUDAH_TERKIRIM: &str = "Sebagian hari di ekspor ini sudah dikirim dari unggahan lain. Unggah ulang ekspornya supaya hari itu dilewati.";

pub async fn pekerja(state: Arc<AppState>, stop: tokio::sync::watch::Receiver<bool>) {
    // Dua slot bisa hidup bersamaan. Kunci OS dilepas jika proses berhenti dan antrean
    // SQLite tetap bisa dilanjutkan oleh slot lain.
    let dasar = state.laporan_it.dasar.clone();
    let mut bersihkan = Instant::now();
    loop {
        if *stop.borrow() {
            break;
        }
        if Instant::now() >= bersihkan {
            let dasar = dasar.clone();
            let sebelum = crate::db::now() - 24 * 60 * 60;
            if state
                .db
                .call(move |c| pekerjaan::hapus_unggahan_lama(c, &dasar, sebelum))
                .await
                .is_err()
            {
                tracing::warn!("Unggahan Laporan IT yang kedaluwarsa belum bisa dihapus.");
            }
            bersihkan = Instant::now() + Duration::from_secs(60 * 60);
        }
        match satu_pekerjaan(&state, &dasar).await {
            Ok(true) => continue,
            Ok(false) => {}
            Err(_) => tracing::warn!("Antrean Laporan IT tidak bisa dibuka."),
        }
        tokio::select! {
            () = crate::stop_requested(stop.clone()) => break,
            () = state.laporan_it.bangun.notified() => {},
            () = tokio::time::sleep(Duration::from_secs(2)) => {},
        }
    }
}

pub(super) fn kunci_antrean(dasar: &Path, nama: &str) -> Result<Option<File>> {
    fs::create_dir_all(dasar)?;
    let file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dasar.join(nama))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

pub(super) async fn satu_pekerjaan(state: &AppState, dasar: &Path) -> Result<bool> {
    let Some(_kunci) = kunci_antrean(dasar, "pekerja.lock")? else {
        return Ok(false);
    };
    // Pekerjaan yang menunggu tab hub dilewati, supaya tidak menahan pekerjaan lain.
    let mut pilihan = None;
    let mut ofset = 0;
    'cari: loop {
        let calon = state
            .db
            .call(move |c| pekerjaan::calon(c, 20, ofset))
            .await?;
        let habis = calon.len() < 20;
        for job in calon {
            if !perlu_menunggu(state, &job).await {
                pilihan = Some(job);
                break 'cari;
            }
            if job.langkah.as_deref() != Some(MENUNGGU_BROWSER) {
                let id = job.id.clone();
                state
                    .db
                    .call(move |c| pekerjaan::tandai_menunggu(c, &id, MENUNGGU_BROWSER))
                    .await?;
            }
        }
        if habis {
            break;
        }
        ofset += 20;
    }
    let Some(job) = pilihan else {
        return Ok(false);
    };
    if job.langkah.as_deref() == Some(MENUNGGU_BROWSER) {
        let id = job.id.clone();
        state
            .db
            .call(move |c| pekerjaan::hapus_langkah(c, &id))
            .await?;
    }
    // Kiriman lewat jembatan membuat tab pemilik menampilkan penanda dan peringatan tutup tab.
    let _pakai = match (&state.laporan_it.jembatan, job.tahap) {
        (Some(j), Tahap::Kirim) => Some(j.pakai(job.user_id)),
        _ => None,
    };
    let hasil = if job.tahap == Tahap::Bersihkan || akses(&state.db, job.user_id).await? {
        proses(state, &job, dasar).await
    } else {
        Err(Gagal(AKSES_BERUBAH, None))
    };
    if let Err(Gagal(MENUNGGU_BROWSER, _)) = hasil {
        let id = job.id.clone();
        state
            .db
            .call(move |c| pekerjaan::tunggu(c, &id, MENUNGGU_BROWSER))
            .await?;
        return Ok(true);
    }
    if let Err(Gagal(alasan, ulang)) = hasil {
        tracing::warn!(job_id = %job.id, user_id = job.user_id, "Pekerjaan Laporan IT gagal.");
        state
            .db
            .call(move |c| pekerjaan::gagal(c, &job.id, alasan, ulang))
            .await?;
    }
    Ok(true)
}

/// GLPI lewat browser tidak bisa dipakai sekarang: tidak ada tab, atau tab ditutup saat
/// panggilan persiapan (baca) berjalan. Panggilan seperti itu aman diulang.
fn tab_putus(e: &anyhow::Error) -> bool {
    e.is::<crate::laporan::glpi::BrowserTidakTersambung>()
        || e.is::<crate::laporan::glpi::BrowserTerputus>()
}

/// Pekerjaan ini butuh GLPI sekarang, tetapi GLPI hanya bisa dihubungi lewat tab hub milik user
/// dan tidak ada yang terbuka.
async fn perlu_menunggu(state: &AppState, job: &Pekerjaan) -> bool {
    let app = &state.laporan_it;
    if app.glpi_terjangkau(job.user_id) {
        return false;
    }
    match job.tahap {
        Tahap::Kirim => true,
        Tahap::Draf => {
            let Ok(Some(token)) = app.token(job.user_id).await else {
                return false;
            };
            let user = job.user_id;
            !state
                .db
                .call(move |c| pekerjaan::kategori_tersimpan(c, user, token.id))
                .await
                .is_ok_and(|k| k.is_some_and(|k| !k.is_empty()))
        }
        _ => false,
    }
}

pub(super) async fn akses(db: &Db, id: i64) -> Result<bool> {
    db.call(move |c| {
        let akun = c
            .query_row(
                "SELECT role, departments FROM users_with_access WHERE id=? AND status='active'",
                [id],
                |r| Ok((r.get::<_, String>(0)?, crate::access::from_row(r, 1)?)),
            )
            .optional()?;
        Ok(akun.is_some_and(|(role, departemen)| {
            boleh(Role::parse(&role).unwrap_or(Role::User), &departemen)
        }))
    })
    .await
}

#[derive(Debug)]
pub(super) struct Gagal(pub &'static str, pub Option<&'static str>);

async fn proses(state: &AppState, job: &Pekerjaan, dasar: &Path) -> Result<(), Gagal> {
    let folder = job.folder(dasar);
    match job.tahap {
        Tahap::Baca => {
            let export = job.export(dasar);
            let diingat = state
                .db
                .call({
                    let user = job.user_id;
                    move |c| pekerjaan::pemilik_diingat(c, user)
                })
                .await
                .map_err(|_| Gagal("Nama pengirim belum bisa dibaca.", Some("baca")))?;
            let utama: Vec<String> = job.pemilik_chat.iter().cloned().chain(diingat).collect();
            let nama = tokio::task::spawn_blocking(move || daftar_pengirim(&export, &utama))
                .await
                .ok()
                .and_then(Result::ok)
                .filter(|nama| !nama.is_empty())
                .ok_or(Gagal(
                    "Ekspor WhatsApp tidak terbaca atau tidak berisi pesan.",
                    None,
                ))?;
            let (id, pemilik) = (job.id.clone(), job.pemilik_chat.clone());
            state
                .db
                .call(move |c| pekerjaan::pengirim(c, &id, &nama, pemilik.as_deref()))
                .await
                .map_err(|_| Gagal("Nama pengirim belum bisa disimpan.", Some("baca")))?;
        }
        Tahap::Draf => buat_draf(state, job, dasar).await?,
        Tahap::Rangkum => super::rekaman::rangkum(state, job, dasar).await?,
        Tahap::Kirim => kirim_job(state, job, folder).await?,
        Tahap::Bersihkan => {
            let export = job.export(dasar);
            let id = job.id.clone();
            state
                .db
                .call(move |c| {
                    hapus_file(&export)?;
                    match fs::remove_dir_all(folder.join("kejadian")) {
                        Ok(()) => {}
                        Err(e) if e.kind() == ErrorKind::NotFound => {}
                        Err(e) => return Err(e.into()),
                    }
                    pekerjaan::selesai(c, &id)
                })
                .await
                .map_err(|_| {
                    Gagal(
                        "Tiket sudah dikirim. File ekspor belum bisa dibersihkan.",
                        Some("bersihkan"),
                    )
                })?;
        }
        _ => unreachable!("Tahap antrean tidak dikenal."),
    }
    Ok(())
}

fn hapus_file(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// Pengirim terbanyak, ditambah nama yang diutamakan (pemilik bawaan dari unggahan, lalu nama
/// yang diingat) kalau ada di chat walaupun jarang menulis.
fn daftar_pengirim(export: &Path, utama: &[String]) -> Result<Vec<String>> {
    let chat = baca_export_batas(export, Some(MAKS_TEKS))?
        .ok_or_else(|| anyhow!("Ekspor tidak terbaca."))?;
    let mut hitung = HashMap::<_, usize>::new();
    for nama in chat.pesan.into_iter().filter_map(|p| p.pengirim) {
        *hitung.entry(nama).or_default() += 1;
    }
    let utama: Vec<String> = utama
        .iter()
        .filter(|nama| hitung.contains_key(*nama))
        .cloned()
        .collect();
    let mut urut: Vec<_> = hitung.into_iter().collect();
    urut.sort_unstable_by(|(a, n), (b, m)| m.cmp(n).then_with(|| a.cmp(b)));
    let mut nama: Vec<_> = urut
        .into_iter()
        .take(PILIHAN_PENGIRIM)
        .map(|(nama, _)| nama)
        .collect();
    for n in utama {
        if !nama.contains(&n) {
            nama.push(n);
        }
    }
    Ok(nama)
}

fn buka_zip(export: &Path) -> Result<Option<arsip::Arsip>> {
    if export.extension().is_some_and(|e| e == "zip") {
        return Ok(Some(arsip::buka(export)?));
    }
    Ok(None)
}

/// Kunci nama chat untuk mencocokkan hari terkirim. Salinan unduhan ("Nama (1).zip"), ekspor
/// tanpa media, dan awalan ekspor Android/iPhone tetap chat yang sama. Nama umum (file
/// `_chat.txt` hasil ekstrak) tidak dipakai.
fn kunci_chat(file: &str) -> Option<String> {
    let mut nama = nama_chat(Path::new(file));
    if let Some(sisa) = nama.strip_prefix("WhatsApp Chat - ") {
        nama = sisa.trim().to_string();
    }
    while let Some((awal, akhir)) = nama.rsplit_once(" (") {
        let salinan = akhir.strip_suffix(')').is_some_and(|n| {
            n == "tanpa media" || (!n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        });
        if !salinan {
            break;
        }
        nama = awal.trim_end().to_string();
    }
    let nama = nama.to_lowercase();
    (!matches!(nama.as_str(), "" | "_chat" | "chat")).then_some(nama)
}

/// Tanggal (WIB) dari detik Unix.
fn tanggal_wib(detik: i64) -> Option<String> {
    let t = time::OffsetDateTime::from_unix_timestamp(detik)
        .ok()?
        .to_offset(time::UtcOffset::from_hms(7, 0, 0).ok()?);
    Some(format!(
        "{:04}-{:02}-{:02}",
        t.year(),
        u8::from(t.month()),
        t.day()
    ))
}

/// Sidik isi awal per hari: jam dan teks tiga pesan teks pertama. Pesan bermedia, media yang
/// tidak ikut diekspor, pesan terhapus, dan nama pengirim (bisa berubah setelah kontak
/// disimpan) tidak dipakai, supaya ekspor lain dari chat yang sama memberi sidik yang sama.
/// Hari yang teksnya terlalu sedikit (misalnya hanya "ok") tidak diberi sidik, karena bisa sama
/// dengan hari di chat lain; hari itu hanya dicocokkan lewat nama chat.
fn sidik_per_hari(pesan: &[crate::laporan::wa::Pesan]) -> BTreeMap<String, String> {
    const MIN_HURUF: usize = 20;
    let mut hari = BTreeMap::<String, (usize, usize, Vec<u8>)>::new();
    for p in pesan {
        if p.pengirim.is_none() || !p.media.is_empty() {
            continue;
        }
        let teks = p.teks.replace("<This message was edited>", "");
        let teks = teks.trim();
        if teks.is_empty()
            || matches!(
                teks,
                "<Media omitted>"
                    | "This message was deleted"
                    | "You deleted this message"
                    | "null"
            )
        {
            continue;
        }
        let (n, huruf, isi) = hari.entry(p.waktu.tanggal()).or_default();
        if *n == 3 {
            continue;
        }
        *n += 1;
        *huruf += teks.chars().filter(|c| c.is_alphanumeric()).count();
        for bagian in [p.waktu.jam_menit().as_str(), teks] {
            isi.extend_from_slice(bagian.as_bytes());
            isi.push(0);
        }
    }
    hari.into_iter()
        .filter(|(_, (_, huruf, _))| *huruf >= MIN_HURUF)
        .map(|(tanggal, (_, _, isi))| (tanggal, catatan::sidik(&isi)))
        .collect()
}

/// Hari yang punya foto atau media yang tidak ikut di ekspor (ekspor tanpa media, atau file
/// `.txt` saja). Kejadian yang buktinya hanya foto di hari itu tidak jadi tiket.
fn hari_media_hilang(chat: &crate::laporan::Chat) -> BTreeMap<String, usize> {
    let mut hari = BTreeMap::new();
    for p in &chat.pesan {
        let hilang = usize::from(p.teks.trim() == "<Media omitted>")
            + p.media
                .iter()
                .filter(|m| !chat.lampiran.contains(*m))
                .count();
        if hilang > 0 {
            *hari.entry(p.waktu.tanggal()).or_insert(0) += hilang;
        }
    }
    hari
}

/// Hari yang sudah dilaporkan lewat akun GLPI ini, dicari lewat nama chat atau isi awal hari.
/// Nilainya pekerjaan pencatat dan jumlah media hilang kalau hari itu dicatat tanpa tiket.
#[derive(Default)]
struct Dilaporkan {
    nama: HashMap<(String, String), Vec<(String, usize)>>,
    isi: HashMap<(String, String), Vec<(String, usize)>>,
}

impl Dilaporkan {
    fn dari(baris: Vec<pekerjaan::HariDilaporkan>) -> Self {
        let mut d = Self::default();
        for b in baris {
            let nilai = (b.pekerjaan, b.media_hilang);
            if !b.chat.is_empty() {
                d.nama
                    .entry((b.tanggal.clone(), b.chat))
                    .or_default()
                    .push(nilai.clone());
            }
            if !b.sidik.is_empty() {
                d.isi.entry((b.tanggal, b.sidik)).or_default().push(nilai);
            }
        }
        d
    }

    /// Semua catatan yang cocok, dan apakah cocoknya hanya lewat nama chat (awal isi berbeda).
    fn cari(
        &self,
        tanggal: &str,
        chat: Option<&str>,
        sidik: Option<&str>,
    ) -> (Vec<&(String, usize)>, bool) {
        fn satu<'a>(
            peta: &'a HashMap<(String, String), Vec<(String, usize)>>,
            tanggal: &str,
            kunci: Option<&str>,
        ) -> Option<&'a Vec<(String, usize)>> {
            kunci.and_then(|k| peta.get(&(tanggal.to_string(), k.to_string())))
        }
        let nama = satu(&self.nama, tanggal, chat);
        let isi = satu(&self.isi, tanggal, sidik);
        let semua = nama.into_iter().chain(isi).flatten().collect();
        (semua, nama.is_some() && isi.is_none() && sidik.is_some())
    }

    /// Pekerjaan yang sudah membuat tiket untuk hari ini (atau menyelesaikannya tanpa tiket),
    /// dan apakah cocoknya hanya lewat nama chat.
    fn oleh(&self, tanggal: &str, chat: Option<&str>, sidik: Option<&str>) -> (Vec<&str>, bool) {
        let (semua, nama_saja) = self.cari(tanggal, chat, sidik);
        let oleh = semua
            .into_iter()
            .filter(|(_, hilang)| *hilang == 0)
            .map(|(oleh, _)| oleh.as_str())
            .collect();
        (oleh, nama_saja)
    }

    /// Hari ini pernah dicatat tanpa tiket karena medianya tidak ikut di ekspor: jumlah media
    /// hilang paling sedikit di catatan itu.
    fn media_hilang(
        &self,
        tanggal: &str,
        chat: Option<&str>,
        sidik: Option<&str>,
    ) -> Option<usize> {
        self.cari(tanggal, chat, sidik)
            .0
            .iter()
            .map(|(_, hilang)| *hilang)
            .filter(|n| *n > 0)
            .min()
    }
}

/// Hari yang disusun: tidak sebelum tanggal mulai, belum dilaporkan, dan sebelum hari terakhir
/// ekspor maupun hari unggah (keduanya belum tentu selesai; pesannya ikut di ekspor berikutnya).
struct SaringHari {
    mulai: Option<String>,
    /// Batas akhir inklusif pilihan user. Kalau ada, hari terakhir ekspor tidak ditunda.
    sampai: Option<String>,
    hari_ini: Option<String>,
    dilaporkan: Dilaporkan,
}

/// Hasil penyaringan untuk tinjauan.
#[derive(Default)]
struct Tersaring {
    kunci: BTreeMap<String, String>,
    hari_terkirim: usize,
    hari_nama_sama: usize,
    ditunda: Option<String>,
    media_hilang: BTreeMap<String, usize>,
}

fn siapkan(
    export: &Path,
    folder: &Path,
    file: &str,
    pemilik: &str,
    saring: &SaringHari,
) -> Result<(Vec<(String, PathBuf)>, Tersaring)> {
    let chat = baca_export_batas(export, Some(MAKS_TEKS))?
        .ok_or_else(|| anyhow!("Ekspor tidak terbaca."))?;
    let mut zip = buka_zip(export)?;
    let mut bukti_valid = HashMap::new();
    let kunci = sidik_per_hari(&chat.pesan);
    let nama = kunci_chat(file);
    let terakhir = chat.pesan.iter().map(|p| p.waktu.tanggal()).max();
    // Hari yang belum tentu selesai: hari unggah, dan hari terakhir ekspor kalau user tidak
    // menentukan batas akhir sendiri.
    let tunda = match &saring.sampai {
        Some(_) => saring.hari_ini.clone(),
        None => terakhir.into_iter().chain(saring.hari_ini.clone()).min(),
    };
    let ditunda = tunda.clone().filter(|t| {
        chat.pesan.iter().any(|p| {
            let tanggal = p.waktu.tanggal();
            tanggal >= *t && saring.sampai.as_ref().is_none_or(|s| tanggal <= *s)
        })
    });
    let media_hilang = hari_media_hilang(&chat);
    let dilewati = std::cell::RefCell::new((BTreeSet::new(), BTreeSet::new()));
    let (mut daftar, _) = kejadian::kelompokkan(
        &nama_chat(Path::new(file)),
        &export.to_string_lossy(),
        &chat.pesan,
        pemilik,
        |tanggal| {
            if saring.mulai.as_deref().is_some_and(|m| tanggal < m)
                || saring.sampai.as_deref().is_some_and(|s| tanggal > s)
                || tunda.as_deref().is_some_and(|t| tanggal >= t)
            {
                return false;
            }
            let sidik = kunci.get(tanggal).map(String::as_str);
            let (oleh, nama_saja) = saring.dilaporkan.oleh(tanggal, nama.as_deref(), sidik);
            // Hari yang dulu dicatat tanpa tiket karena medianya hilang disusun lagi kalau
            // ekspor ini kehilangan lebih sedikit media di hari itu.
            let hilang_kini = media_hilang.get(tanggal).copied().unwrap_or(0);
            let lewati = !oleh.is_empty()
                || saring
                    .dilaporkan
                    .media_hilang(tanggal, nama.as_deref(), sidik)
                    .is_some_and(|dulu| hilang_kini >= dulu);
            if !lewati {
                return true;
            }
            let mut d = dilewati.borrow_mut();
            d.0.insert(tanggal.to_string());
            if nama_saja {
                d.1.insert(tanggal.to_string());
            }
            false
        },
    );
    let (terkirim, nama_sama) = dilewati.into_inner();
    let mut hari = BTreeMap::<_, Vec<String>>::new();
    for k in &mut daftar {
        k.foto.retain(|f| {
            chat.lampiran.contains(f)
                && *bukti_valid.entry(f.clone()).or_insert_with(|| {
                    let Some(zip) = zip.as_mut() else {
                        return false;
                    };
                    // Dokumen dikirim apa adanya ke GLPI, jadi batasnya batas lampiran GLPI dan
                    // dicek sebelum dibaca. Foto boleh lebih besar karena bisa diperkecil.
                    if kejadian::dokumen(f) {
                        baca_foto_zip(zip, f, MAKS_LAMPIRAN as u64)
                            .is_some_and(|isi| kejadian::isi_dokumen_wajar(f, &isi))
                    } else {
                        baca_foto_zip(zip, f, MAKS_FOTO)
                            .and_then(|isi| kirim::baca_gambar(&isi))
                            .is_some()
                    }
                })
        });
        for baris in &mut k.pesan {
            baris.media.retain(|f| k.foto.contains(f));
        }
        hari.entry(k.tanggal.clone())
            .or_default()
            .push(serde_json::to_string(k)?);
    }
    let folder = folder.join("kejadian");
    fs::create_dir_all(&folder)?;
    let hari: Vec<(String, PathBuf)> = hari
        .into_iter()
        .map(|(tanggal, baris)| {
            let path = folder.join(format!("{tanggal}.jsonl"));
            catatan::tulis_atomik(&path, baris.join("\n").as_bytes())?;
            Ok((tanggal, path))
        })
        .collect::<Result<_>>()?;
    // Hari dari susunan sebelumnya yang kini disaring tidak boleh ikut terkirim.
    let dipakai: HashSet<&PathBuf> = hari.iter().map(|(_, p)| p).collect();
    for entri in fs::read_dir(&folder)? {
        let path = entri?.path();
        if path.extension().is_some_and(|e| e == "jsonl") && !dipakai.contains(&path) {
            fs::remove_file(&path)?;
        }
    }
    Ok((
        hari,
        Tersaring {
            kunci,
            hari_terkirim: terkirim.len(),
            hari_nama_sama: nama_sama.len(),
            ditunda,
            media_hilang,
        },
    ))
}

async fn buat_draf(state: &AppState, job: &Pekerjaan, dasar: &Path) -> Result<(), Gagal> {
    let gagal = |_| Gagal("Draf belum bisa disusun. Coba lagi.", Some("draf"));
    let folder = job.folder(dasar);
    let export = job.export(dasar);
    let file = job.nama_file.clone();
    let nama = job
        .pemilik_chat
        .clone()
        .ok_or(Gagal("Nama pengirim belum dipilih.", None))?;
    let dilaporkan = match state.laporan_it.token(job.user_id).await {
        Ok(Some(token)) => {
            let user = job.user_id;
            Dilaporkan::dari(
                state
                    .db
                    .call(move |c| pekerjaan::hari_dilaporkan(c, user, token.id))
                    .await
                    .map_err(|_| gagal(()))?,
            )
        }
        Ok(None) => Dilaporkan::default(),
        Err(_) => return Err(Gagal(PENYIMPANAN_TOKEN_GAGAL, Some("draf"))),
    };
    let saring = SaringHari {
        mulai: job.mulai_tanggal.clone(),
        sampai: job.sampai_tanggal.clone(),
        hari_ini: tanggal_wib(job.dibuat),
        dilaporkan,
    };
    let (hari, mut tersaring) = tokio::task::spawn_blocking({
        let folder = folder.clone();
        let export = export.clone();
        move || siapkan(&export, &folder, &file, &nama, &saring)
    })
    .await
    .map_err(|_| gagal(()))?
    .map_err(|_| gagal(()))?;

    let mut kartu = Vec::new();
    let mut sidik_draf = BTreeMap::new();
    let mut extra = None;
    let mut ada = HashSet::new();
    tokio::fs::create_dir_all(folder.join("draf"))
        .await
        .map_err(|_| gagal(()))?;
    for (tanggal, path) in hari {
        let (kejadian, sidik) = tokio::task::spawn_blocking(move || baca_kejadian_bersidik(&path))
            .await
            .map_err(|_| gagal(()))?
            .map_err(|_| gagal(()))?;
        let tujuan = folder.join("draf").join(format!("{tanggal}.json"));
        let tersimpan = tokio::fs::read_to_string(&tujuan)
            .await
            .ok()
            .and_then(|isi| {
                let (tiket, sha) = baca_draf(&isi, &tanggal).ok()?;
                (sha.as_ref() == Some(&sidik)).then(|| (tiket, catatan::sidik(isi.as_bytes())))
            });
        let (tiket, sidik_hari) = if let Some(tersimpan) = tersimpan {
            tersimpan
        } else {
            if extra.is_none() {
                let kategori = kategori_glpi(state, job.user_id).await?;
                extra = Some(instruksi_draf(&kategori, "Lokasi 1", false));
            }
            let mut tiket = Vec::new();
            for teks in draf::bagi(&kejadian, draf::BATAS_TEKS) {
                if !akses(&state.db, job.user_id).await.map_err(|_| gagal(()))? {
                    return Err(Gagal(AKSES_BERUBAH, None));
                }
                let mut used = usage::Usage::default();
                let hasil = minta_draf(
                    &state.llm,
                    &teks,
                    extra.as_ref().expect("Instruksi draf siap."),
                    &mut used,
                )
                .await;
                usage::record(&state.db, usage::LAPORAN_IT, Some(job.user_id), None, used).await;
                tiket.extend(hasil.ok_or(Gagal(
                    "Draf dari Bakase belum selesai. Coba lagi.",
                    Some("draf"),
                ))?);
            }
            let mut tiket = draf::rapikan(tiket, &kejadian, true);
            let mut unik = HashSet::new();
            tiket.retain_mut(|t| {
                t.tautan.retain(|link| kirim::link_aman(link));
                (!t.foto_sebelum.is_empty() || !t.foto_sesudah.is_empty() || !t.tautan.is_empty())
                    && unik.insert(kirim::kunci(&tanggal, t))
            });
            let isi = serde_json::to_vec(
                &json!({ "tanggal": tanggal, "kejadian_sha": sidik, "tiket": tiket }),
            )
            .map_err(|_| gagal(()))?;
            let sidik_hari = catatan::sidik(&isi);
            tokio::task::spawn_blocking(move || catatan::tulis_atomik(&tujuan, &isi))
                .await
                .map_err(|_| gagal(()))?
                .map_err(|_| gagal(()))?;
            (tiket, sidik_hari)
        };
        sidik_draf.insert(tanggal.clone(), sidik_hari);
        let hasil = tokio::task::spawn_blocking({
            let folder = folder.clone();
            let export = export.clone();
            move || kartu_harian(&folder, &export, &tanggal, tiket, &kejadian)
        })
        .await
        .map_err(|_| gagal(()))?
        .map_err(|_| gagal(()))?;
        kartu.extend(hasil.into_iter().filter(|k| ada.insert(k.id.clone())));
    }
    let jumlah = kartu.len();
    let ragu = kartu.iter().filter(|k| k.ragu).count();
    tersaring.kunci.retain(|t, _| sidik_draf.contains_key(t));
    tersaring
        .media_hilang
        .retain(|t, _| sidik_draf.contains_key(t));
    let isi = serde_json::to_vec(&Tinjauan {
        kartu,
        sidik_draf,
        hari_terkirim: tersaring.hari_terkirim,
        hari_nama_sama: tersaring.hari_nama_sama,
        kunci: tersaring.kunci,
        ditunda: tersaring.ditunda,
        media_hilang: tersaring.media_hilang,
        pencatatan_hari: true,
    })
    .map_err(|_| gagal(()))?;
    let id = job.id.clone();
    state
        .db
        .call(move |c| {
            catatan::tulis_atomik(&jalur_tinjau(&folder), &isi)?;
            pekerjaan::siap(c, &id, jumlah, ragu)
        })
        .await
        .map_err(|_| gagal(()))
}

/// Kategori GLPI untuk draf: dari GLPI kalau bisa dihubungi (lalu disimpan), kalau tidak dari
/// simpanan terakhir. Tanpa keduanya, pekerjaan menunggu tab hub terbuka.
pub(super) async fn kategori_glpi(state: &AppState, user: i64) -> Result<Vec<String>, Gagal> {
    let token = state
        .laporan_it
        .token(user)
        .await
        .map_err(|_| Gagal(PENYIMPANAN_TOKEN_GAGAL, Some("draf")))?
        .ok_or(Gagal("Hubungkan GLPI untuk menyusun draf.", Some("draf")))?;
    let glpi_id = token.id;
    let tersimpan = state
        .db
        .call(move |c| pekerjaan::kategori_tersimpan(c, user, glpi_id))
        .await
        .ok()
        .flatten()
        .filter(|k| !k.is_empty());
    if !state.laporan_it.glpi_terjangkau(user) {
        return tersimpan.ok_or(Gagal(MENUNGGU_BROWSER, Some("draf")));
    }
    match kategori_langsung(state, user, &token.token).await {
        Ok(kategori) => {
            let simpan = kategori.clone();
            if state
                .db
                .call(move |c| pekerjaan::simpan_kategori(c, user, glpi_id, &simpan))
                .await
                .is_err()
            {
                tracing::warn!("Kategori GLPI belum bisa disimpan.");
            }
            Ok(kategori)
        }
        Err(e) => tersimpan.ok_or(e),
    }
}

async fn kategori_langsung(state: &AppState, user: i64, token: &str) -> Result<Vec<String>, Gagal> {
    let app = &state.laporan_it;
    let gagal = Gagal(GLPI_DRAF, Some("draf"));
    let glpi = match app.masuk(user, token).await {
        Ok(glpi) => glpi,
        Err(e) if tab_putus(&e) => {
            return Err(Gagal(MENUNGGU_BROWSER, Some("draf")));
        }
        Err(_) => return Err(gagal),
    };
    let pilihan = glpi.pilihan("ITILCategory").await;
    glpi.keluar().await;
    match pilihan {
        Ok(pilihan) => Ok(super::nama_kategori(&pilihan)),
        Err(e) if tab_putus(&e) => Err(Gagal(MENUNGGU_BROWSER, Some("draf"))),
        Err(_) => Err(gagal),
    }
}

fn kartu_harian(
    folder: &Path,
    export: &Path,
    tanggal: &str,
    tiket: Vec<draf::Tiket>,
    kejadian: &[kejadian::Kejadian],
) -> Result<Vec<Kartu>> {
    let mut zip = buka_zip(export)?;
    tiket
        .into_iter()
        .map(|t| {
            let id = kirim::kunci(tanggal, &t);
            let asal = asal_kejadian(&t, kejadian);
            let bukti: Vec<&String> = t
                .foto_sebelum
                .iter()
                .chain(&t.foto_sesudah)
                .filter(|nama| asal.iter().any(|k| k.foto.contains(nama)))
                .collect();
            let dokumen = bukti.iter().filter(|nama| kejadian::dokumen(nama)).count();
            let foto = zip.as_mut().and_then(|zip| {
                bukti
                    .iter()
                    .filter(|nama| !kejadian::dokumen(nama))
                    .find_map(|nama| {
                        baca_foto_zip(zip, nama, MAKS_FOTO).and_then(|isi| thumbnail(&isi))
                    })
            });
            if let Some(isi) = &foto {
                fs::create_dir_all(folder.join("foto"))?;
                catatan::tulis_atomik(&jalur_foto(folder, &id), isi)?;
            }
            Ok(Kartu {
                id,
                tanggal: tanggal.to_string(),
                judul: t.judul,
                mulai: t.mulai,
                selesai: t.selesai,
                kategori: t.kategori,
                status: t.status,
                ragu: t.yakin < draf::YAKIN_MIN,
                alasan_ragu: t.alasan_ragu,
                foto: foto.is_some(),
                link: t.tautan.len(),
                dokumen,
            })
        })
        .collect()
}

fn periksa_tinjauan(
    folder: &Path,
    hari: &[(String, PathBuf)],
    jumlah: usize,
    buang: &HashSet<String>,
) -> Result<BTreeMap<String, String>> {
    let salah = || anyhow!(TINJAUAN_BERUBAH);
    let tinjauan: Tinjauan = serde_json::from_slice(&fs::read(jalur_tinjau(folder))?)?;
    let kartu: HashSet<_> = tinjauan.kartu.iter().map(|k| k.id.clone()).collect();
    anyhow::ensure!(
        tinjauan.kartu.len() == jumlah
            && kartu.len() == jumlah
            && buang.len() < jumlah
            && buang.is_subset(&kartu)
            && tinjauan.sidik_draf.len() == hari.len(),
        TINJAUAN_BERUBAH
    );
    let mut tiket = HashSet::new();
    for (tanggal, _) in hari {
        let isi = fs::read_to_string(folder.join("draf").join(format!("{tanggal}.json")))?;
        anyhow::ensure!(
            tinjauan.sidik_draf.get(tanggal) == Some(&catatan::sidik(isi.as_bytes())),
            TINJAUAN_BERUBAH
        );
        let (daftar, _) = draf_hari(folder, tanggal, &isi)?.ok_or_else(salah)?;
        for t in daftar {
            anyhow::ensure!(tiket.insert(kirim::kunci(tanggal, &t)), TINJAUAN_BERUBAH);
        }
    }
    anyhow::ensure!(tiket == kartu, TINJAUAN_BERUBAH);
    Ok(tinjauan.sidik_draf)
}

async fn kirim_job(state: &AppState, job: &Pekerjaan, folder: PathBuf) -> Result<(), Gagal> {
    let app = &state.laporan_it;
    let gagal = |_| Gagal(COBA_KIRIM, Some("kirim"));
    let buang: HashSet<_> = job.buang.iter().flatten().cloned().collect();
    let (hari, sidik) = tokio::task::spawn_blocking({
        let folder = folder.clone();
        let jumlah = job.jumlah;
        let buang = buang.clone();
        move || {
            let hari = hari_dipilih(&folder.join("kejadian"), None, None)?;
            let sidik = periksa_tinjauan(&folder, &hari, jumlah, &buang)?;
            Ok::<_, anyhow::Error>((hari, sidik))
        }
    })
    .await
    .map_err(|_| gagal(()))?
    .map_err(|_| Gagal(TINJAUAN_BERUBAH, None))?;
    if !akses(&state.db, job.user_id).await.map_err(|_| gagal(()))? {
        return Err(Gagal(AKSES_BERUBAH, None));
    }
    if !app.glpi_terjangkau(job.user_id) {
        return Err(Gagal(MENUNGGU_BROWSER, Some("kirim")));
    }
    let token = app
        .token(job.user_id)
        .await
        .map_err(|_| Gagal(PENYIMPANAN_TOKEN_GAGAL, Some("kirim")))?
        .filter(|t| Some(t.id) == job.pemilik_glpi)
        .ok_or(Gagal(HUBUNGKAN_ULANG, Some("kirim")))?;
    let user = job.user_id;
    let glpi_id = token.id;
    let dilaporkan = state
        .db
        .call(move |c| pekerjaan::hari_dilaporkan(c, user, glpi_id))
        .await
        .map_err(|_| gagal(()))?;
    let bentrok = tokio::task::spawn_blocking({
        let folder = folder.clone();
        let id = job.id.clone();
        let nama = kunci_chat(&job.nama_file);
        let buang = buang.clone();
        move || {
            let dilaporkan = Dilaporkan::dari(dilaporkan);
            hari_bentrok(&folder, &id, nama.as_deref(), &dilaporkan, &buang)
        }
    })
    .await
    .map_err(|_| gagal(()))?
    .map_err(|_| gagal(()))?;
    if let Some(alasan) = bentrok {
        return Err(Gagal(alasan, None));
    }
    // Hari dari percobaan sebelumnya (misalnya proses mati di tengah kiriman) dicatat dulu.
    catat_hari(state, job, &folder, token.id, &buang).await?;
    let glpi = match app.masuk(job.user_id, &token.token).await {
        Ok(glpi) => glpi,
        Err(e) if tab_putus(&e) => {
            return Err(Gagal(MENUNGGU_BROWSER, Some("kirim")));
        }
        Err(_) => return Err(gagal(())),
    };
    let dikirim_isi = std::sync::atomic::AtomicUsize::new(0);
    // Referensi saja, supaya bisa disalin ke tiap pemeriksaan.
    let (dikirim, token) = (&dikirim_isi, &token);
    let total = job.jumlah.saturating_sub(buang.len());
    let hasil = kirim_tiket(
        &glpi,
        &folder,
        &hari,
        PengaturanKirim {
            coba: false,
            termasuk_ragu: true,
            ulang_lampiran: false,
            ulang_saat_kirim: true,
            sumber_nama: "Helpdesk",
            tutup_hari: 7,
            buang: &buang,
            pemilik_glpi: job.pemilik_glpi,
            sidik_tinjauan: Some(&sidik),
        },
        |tiket_baru| async move {
            // Hanya sebelum tiket baru dibuat; pemeriksaan sebelum lampiran tidak dihitung.
            if tiket_baru {
                let n = dikirim.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                let id = job.id.clone();
                let teks = format!("Mengirim tiket {n} dari {}", total.max(n));
                if state
                    .db
                    .call(move |c| pekerjaan::langkah(c, &id, &teks))
                    .await
                    .is_err()
                {
                    tracing::warn!("Kemajuan kiriman belum bisa dicatat.");
                }
            }
            match akses(&state.db, job.user_id).await {
                Ok(true) => {}
                Ok(false) => return Some(AKSES_BERUBAH),
                Err(_) => return Some(COBA_KIRIM),
            }
            if !app.glpi_terjangkau(job.user_id) {
                return Some(crate::laporan::BROWSER_TERPUTUS);
            }
            match app.token(job.user_id).await {
                Ok(Some(kini)) if kini.id == token.id && kini.token == token.token => None,
                Ok(_) => Some(HUBUNGKAN_ULANG),
                Err(_) => Some(PENYIMPANAN_TOKEN_GAGAL),
            }
        },
    )
    .await;
    glpi.keluar().await;
    // Dicatat sebelum hasil diperiksa, juga kalau kiriman berhenti di tengah: hari yang sudah
    // punya tiket di GLPI tidak boleh disusun lagi oleh unggahan lain.
    catat_hari(state, job, &folder, token.id, &buang).await?;
    let hasil = match hasil {
        Ok(hasil) => hasil,
        Err(e) if tab_putus(&e) => {
            return Err(Gagal(MENUNGGU_BROWSER, Some("kirim")));
        }
        Err(_) => return Err(gagal(())),
    };
    // Tab tertutup di tengah kiriman: tiket yang belum dibuat tidak ditahan, jadi pekerjaan
    // cukup menunggu dan dilanjutkan saat hub dibuka lagi.
    if hasil.berhenti == Some(crate::laporan::BROWSER_TERPUTUS) {
        return Err(Gagal(MENUNGGU_BROWSER, Some("kirim")));
    }
    let dilewati = hasil.bukti_hilang + hasil.tidak_valid + hasil.hari_dilewati + hasil.berubah;
    let berhenti = hasil.berhenti;
    let hasil = Hasil {
        tiket: hasil.nomor,
        dibuang: buang.len(),
        ditolak: hasil.gagal,
        tertunda: hasil.tertunda_total,
        dilewati,
        foto: hasil.lampiran_total.0,
        link: hasil.lampiran_total.1,
        lampiran_gagal: hasil.lampiran_gagal,
    };
    let alasan = if hasil.tertunda > 0 {
        Some("Sebagian kiriman belum pasti. Hubungi IT untuk memeriksa GLPI sebelum mencoba lagi.")
    } else if let Some(alasan) = berhenti {
        Some(alasan)
    } else if hasil.ditolak > 0 {
        Some("Sebagian tiket ditolak GLPI. Coba kirim lagi.")
    } else if hasil.lampiran_gagal > 0 {
        Some("Sebagian lampiran belum masuk ke GLPI. Coba kirim lagi.")
    } else if hasil.dilewati > 0 || hasil.tiket.len() + hasil.dibuang != job.jumlah {
        Some("Sebagian tiket tidak bisa dikirim. Hubungi IT.")
    } else {
        None
    };
    let id = job.id.clone();
    state
        .db
        .call(move |c| pekerjaan::hasil_kirim(c, &id, &hasil, alasan))
        .await
        .map_err(|_| gagal(()))
}

/// Mencatat hari pekerjaan ini yang sudah punya tiket di GLPI (terkirim atau belum pasti),
/// atau yang semua kartunya terkirim atau dibuang.
async fn catat_hari(
    state: &AppState,
    job: &Pekerjaan,
    folder: &Path,
    glpi_id: i64,
    buang: &HashSet<String>,
) -> Result<(), Gagal> {
    let gagal = || Gagal(COBA_KIRIM, Some("kirim"));
    let hari = tokio::task::spawn_blocking({
        let folder = folder.to_path_buf();
        let buang = buang.clone();
        move || hari_selesai(&folder, &buang)
    })
    .await
    .map_err(|_| gagal())?
    .map_err(|_| gagal())?;
    if hari.is_empty() {
        return Ok(());
    }
    let (id, user) = (job.id.clone(), job.user_id);
    let chat = kunci_chat(&job.nama_file).unwrap_or_default();
    state
        .db
        .call(move |c| pekerjaan::catat_hari_dilaporkan(c, user, glpi_id, &chat, &id, &hari))
        .await
        .map_err(|_| gagal())
}

/// Hari di tinjauan yang perlu dicatat, dengan sidik isinya dan tanda media hilang: ada
/// tiketnya di GLPI (menurut catatan kiriman folder ini, terkirim atau belum pasti), atau semua
/// kartunya terkirim atau dibuang (termasuk hari tanpa kartu). Hari tanpa tiket yang medianya
/// tidak ikut di ekspor ditandai, supaya disusun lagi hanya dari ekspor yang membawa medianya.
fn hari_selesai(folder: &Path, buang: &HashSet<String>) -> Result<Vec<(String, String, usize)>> {
    let tinjauan: Tinjauan = serde_json::from_slice(&fs::read(jalur_tinjau(folder))?)?;
    let terkirim = catatan::baca_terkirim(folder)?;
    let tertunda = catatan::baca_tertunda(folder)?;
    let keluar = |id: &String| terkirim.contains(id) || tertunda.contains(id);
    Ok(tinjauan
        .sidik_draf
        .keys()
        .filter_map(|tanggal| {
            let mut kartu = tinjauan.kartu.iter().filter(|k| &k.tanggal == tanggal);
            let ada_tiket = kartu.clone().any(|k| keluar(&k.id));
            if !ada_tiket && !kartu.all(|k| keluar(&k.id) || buang.contains(&k.id)) {
                return None;
            }
            let sidik = tinjauan.kunci.get(tanggal).cloned().unwrap_or_default();
            let hilang = if ada_tiket {
                0
            } else {
                tinjauan.media_hilang.get(tanggal).copied().unwrap_or(0)
            };
            Some((tanggal.clone(), sidik, hilang))
        })
        .collect())
}

/// Alasan pekerjaan ini tidak boleh dikirim: ada hari dengan kartu yang belum terkirim yang
/// sudah dilaporkan pekerjaan lain setelah tinjauan disusun (misalnya ekspor yang sama diunggah
/// dua kali), atau tinjauan dari versi sebelum pencatatan hari.
fn hari_bentrok(
    folder: &Path,
    id: &str,
    nama: Option<&str>,
    dilaporkan: &Dilaporkan,
    buang: &HashSet<String>,
) -> Result<Option<&'static str>> {
    let tinjauan: Tinjauan = serde_json::from_slice(&fs::read(jalur_tinjau(folder))?)?;
    if !tinjauan.pencatatan_hari {
        return Ok(Some(TINJAUAN_BERUBAH));
    }
    let terkirim = catatan::baca_terkirim(folder)?;
    let tertunda = catatan::baca_tertunda(folder)?;
    let bentrok = tinjauan.sidik_draf.keys().any(|tanggal| {
        let terbuka = tinjauan.kartu.iter().any(|k| {
            &k.tanggal == tanggal
                && !terkirim.contains(&k.id)
                && !tertunda.contains(&k.id)
                && !buang.contains(&k.id)
        });
        let sidik = tinjauan.kunci.get(tanggal).map(String::as_str);
        terbuka
            && dilaporkan
                .oleh(tanggal, nama, sidik)
                .0
                .iter()
                .any(|oleh| *oleh != id)
    });
    Ok(bentrok.then_some(HARI_SUDAH_TERKIRIM))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::laporan::wa::{Pesan, Waktu};

    fn pesan(hari: u8, jam: u8, dari: &str, teks: &str) -> Pesan {
        Pesan {
            waktu: Waktu {
                tahun: 2026,
                bulan: 11,
                hari,
                jam,
                menit: 0,
            },
            pengirim: Some(dari.into()),
            teks: teks.into(),
            media: vec![],
        }
    }

    fn baris(tanggal: &str, chat: &str, sidik: &str, oleh: &str) -> pekerjaan::HariDilaporkan {
        pekerjaan::HariDilaporkan {
            tanggal: tanggal.into(),
            chat: chat.into(),
            sidik: sidik.into(),
            pekerjaan: oleh.into(),
            media_hilang: 0,
        }
    }

    fn baris_hilang(tanggal: &str, chat: &str, oleh: &str, n: usize) -> pekerjaan::HariDilaporkan {
        pekerjaan::HariDilaporkan {
            media_hilang: n,
            ..baris(tanggal, chat, "", oleh)
        }
    }

    #[test]
    fn sidik_hari_tahan_terhadap_media_hapus_sunting_dan_nama_kontak() {
        let asli = [
            pesan(19, 8, "+62 800", "Printer error"),
            pesan(19, 9, "Akun A", "Sudah dicek"),
            pesan(19, 10, "Akun A", "Selesai"),
        ];
        let s = sidik_per_hari(&asli);
        let mut lain = asli.to_vec();
        // Kontak disimpan dengan nama, satu pesan disunting, ada foto dan media yang tidak
        // ikut diekspor, pesan terhapus, dan pesan keempat.
        lain[0].pengirim = Some("Akun B".into());
        lain[1].teks = "Sudah dicek <This message was edited>".into();
        let mut foto = pesan(19, 7, "Akun B", "");
        foto.media = vec!["IMG-1.jpg".into()];
        lain.insert(0, foto);
        lain.insert(1, pesan(19, 7, "Akun B", "<Media omitted>"));
        lain.insert(2, pesan(19, 7, "Akun B", "This message was deleted"));
        lain.push(pesan(19, 11, "Akun A", "Tambahan"));
        assert_eq!(sidik_per_hari(&lain), s);
        let beda = [
            pesan(19, 8, "+62 800", "Printer lain"),
            asli[1].clone(),
            asli[2].clone(),
        ];
        assert_ne!(sidik_per_hari(&beda), s);
        // Hari yang teksnya hanya balasan pendek tidak diberi sidik.
        let tipis = [pesan(19, 8, "Akun A", "ok"), pesan(19, 9, "Akun A", "siap")];
        assert!(sidik_per_hari(&tipis).is_empty());
        assert_eq!(tanggal_wib(1_796_058_000).as_deref(), Some("2026-12-01"));
        assert_eq!(tanggal_wib(1_796_057_999).as_deref(), Some("2026-11-30"));
    }

    #[test]
    fn pemilik_bawaan_yang_jarang_menulis_tetap_ada_di_daftar_pengirim() {
        let dir = std::env::temp_dir().join(format!("app-pengirim-{}", rand::random::<u64>()));
        fs::create_dir_all(&dir).unwrap();
        let export = dir.join("export.txt");
        let mut baris: Vec<String> = (0..25)
            .flat_map(|i| {
                (0..3).map(move |n| format!("11/28/26, 09:{n:02} - Anggota {i:02}: pesan"))
            })
            .collect();
        baris.push("11/28/26, 10:00 - Saya: siap".into());
        fs::write(&export, baris.join("\n")).unwrap();
        let nama = daftar_pengirim(&export, &["Saya".into(), "Tidak Ada".into()]).unwrap();
        assert_eq!(nama.len(), PILIHAN_PENGIRIM + 1);
        assert_eq!(nama.last().map(String::as_str), Some("Saya"));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn kunci_chat_menyatukan_salinan_dan_mengabaikan_nama_umum() {
        for f in [
            "WhatsApp Chat with Pengujian.zip",
            "WhatsApp Chat with Pengujian (1).zip",
            "WhatsApp Chat - Pengujian.zip",
            "WhatsApp Chat with Pengujian (tanpa media) (2).txt",
            "pengujian.txt",
        ] {
            assert_eq!(kunci_chat(f).as_deref(), Some("pengujian"), "{f}");
        }
        assert_eq!(
            kunci_chat("Pengujian (Cabang).zip").as_deref(),
            Some("pengujian (cabang)")
        );
        assert_eq!(kunci_chat("_chat.txt"), None);
    }

    #[test]
    fn hari_dicocokkan_lewat_nama_atau_isi() {
        let d = Dilaporkan::dari(vec![
            baris("2026-11-19", "pengujian", "s1", "p1"),
            baris("2026-11-20", "", "s2", "p2"),
        ]);
        // Nama sama dan isi sama.
        assert_eq!(
            d.oleh("2026-11-19", Some("pengujian"), Some("s1")),
            (vec!["p1", "p1"], false)
        );
        // File diganti nama: cocok lewat isi.
        assert_eq!(
            d.oleh("2026-11-19", Some("lain"), Some("s1")),
            (vec!["p1"], false)
        );
        assert_eq!(d.oleh("2026-11-20", None, Some("s2")), (vec!["p2"], false));
        // Nama sama tapi isi awal berbeda: dilewati dan dilaporkan terpisah.
        assert_eq!(
            d.oleh("2026-11-19", Some("pengujian"), Some("s9")),
            (vec!["p1"], true)
        );
        // Chat lain dan tanggal lain.
        assert!(d.oleh("2026-11-19", Some("lain"), Some("s9")).0.is_empty());
        assert!(
            d.oleh("2026-11-21", Some("pengujian"), Some("s1"))
                .0
                .is_empty()
        );
        // Hari yang dicatat tanpa tiket karena medianya hilang bukan milik pekerjaan mana pun.
        let d = Dilaporkan::dari(vec![
            baris_hilang("2026-11-19", "pengujian", "p1", 3),
            baris_hilang("2026-11-19", "pengujian", "p2", 2),
        ]);
        assert!(d.oleh("2026-11-19", Some("pengujian"), None).0.is_empty());
        assert_eq!(
            d.media_hilang("2026-11-19", Some("pengujian"), None),
            Some(2)
        );
        assert_eq!(d.media_hilang("2026-11-19", Some("lain"), None), None);
    }

    #[test]
    fn hari_terakhir_ekspor_dan_hari_yang_sudah_dilaporkan_tidak_disusun() {
        let dir = std::env::temp_dir().join(format!("app-saring-{}", rand::random::<u64>()));
        fs::create_dir_all(&dir).unwrap();
        let export = dir.join("export.txt");
        let teks = [
            "11/17/26, 09:00 - Akun A: Hari sebelum tanggal mulai",
            "11/18/26, 09:00 - Akun A: Hari yang sudah dilaporkan",
            "11/19/26, 09:00 - Akun A: Hari baru",
            "11/19/26, 09:05 - Akun A: IMG-1.jpg (file attached)",
            "11/20/26, 09:00 - Akun A: Hari terakhir di ekspor",
        ]
        .join("\n");
        fs::write(&export, teks).unwrap();
        let chat = baca_export_batas(&export, None).unwrap().unwrap();
        let s18 = sidik_per_hari(&chat.pesan)["2026-11-18"].clone();
        let saring = SaringHari {
            mulai: Some("2026-11-18".into()),
            sampai: None,
            hari_ini: Some("2026-12-01".into()),
            dilaporkan: Dilaporkan::dari(vec![baris("2026-11-18", "", &s18, "p1")]),
        };
        let (hari, hasil) = siapkan(
            &export,
            &dir.join("job"),
            "Nama lain.txt",
            "Akun A",
            &saring,
        )
        .unwrap();
        assert_eq!(
            hari.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(),
            ["2026-11-19"]
        );
        assert_eq!(hasil.hari_terkirim, 1);
        assert_eq!(hasil.hari_nama_sama, 0);
        assert_eq!(hasil.ditunda.as_deref(), Some("2026-11-20"));
        // Batas akhir dari user (tarikan WhatsApp Web): hari terakhir tidak ditunda.
        let dengan_sampai = SaringHari {
            mulai: Some("2026-11-18".into()),
            sampai: Some("2026-11-20".into()),
            hari_ini: Some("2026-12-01".into()),
            dilaporkan: Dilaporkan::dari(vec![baris("2026-11-18", "", &s18, "p1")]),
        };
        let (hari_sampai, hasil_sampai) = siapkan(
            &export,
            &dir.join("job-sampai"),
            "Nama lain.txt",
            "Akun A",
            &dengan_sampai,
        )
        .unwrap();
        assert_eq!(
            hari_sampai
                .iter()
                .map(|(t, _)| t.as_str())
                .collect::<Vec<_>>(),
            ["2026-11-19", "2026-11-20"]
        );
        assert_eq!(hasil_sampai.ditunda, None);
        let sampai_19 = SaringHari {
            sampai: Some("2026-11-19".into()),
            ..dengan_sampai
        };
        let (hari_sampai, _) = siapkan(
            &export,
            &dir.join("job-sampai"),
            "Nama lain.txt",
            "Akun A",
            &sampai_19,
        )
        .unwrap();
        assert_eq!(
            hari_sampai
                .iter()
                .map(|(t, _)| t.as_str())
                .collect::<Vec<_>>(),
            ["2026-11-19"]
        );
        // Ekspor .txt saja: foto tanggal 19 tidak ikut.
        assert_eq!(
            hasil.media_hilang,
            BTreeMap::from([("2026-11-19".to_string(), 1)])
        );
        // Hari 19 pernah dicatat tanpa tiket dengan satu media hilang, dan ekspor ini juga
        // kehilangan satu: tidak disusun lagi. Kalau dulu hilang dua, ekspor ini lebih lengkap.
        let hilang = SaringHari {
            mulai: Some("2026-11-18".into()),
            sampai: None,
            hari_ini: Some("2026-12-01".into()),
            dilaporkan: Dilaporkan::dari(vec![
                baris("2026-11-18", "", &s18, "p1"),
                baris_hilang("2026-11-19", "nama lain", "p1", 1),
            ]),
        };
        let (hari, hasil) = siapkan(
            &export,
            &dir.join("job"),
            "Nama lain.txt",
            "Akun A",
            &hilang,
        )
        .unwrap();
        assert!(hari.is_empty());
        assert_eq!(hasil.hari_terkirim, 2);
        let lebih_lengkap = SaringHari {
            dilaporkan: Dilaporkan::dari(vec![
                baris("2026-11-18", "", &s18, "p1"),
                baris_hilang("2026-11-19", "nama lain", "p1", 2),
            ]),
            ..hilang
        };
        let (hari, _) = siapkan(
            &export,
            &dir.join("job"),
            "Nama lain.txt",
            "Akun A",
            &lebih_lengkap,
        )
        .unwrap();
        assert_eq!(
            hari.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(),
            ["2026-11-19"]
        );
        // Hari unggah lebih awal dari hari terakhir ekspor (jam HP salah): hari unggah yang dipakai.
        let saring = SaringHari {
            hari_ini: Some("2026-11-19".into()),
            ..saring
        };
        let (hari, hasil) = siapkan(
            &export,
            &dir.join("job"),
            "Nama lain.txt",
            "Akun A",
            &saring,
        )
        .unwrap();
        assert!(hari.is_empty());
        assert_eq!(hasil.ditunda.as_deref(), Some("2026-11-19"));
        // File hari yang kini disaring dibuang dari folder pekerjaan.
        assert_eq!(
            fs::read_dir(dir.join("job").join("kejadian"))
                .unwrap()
                .count(),
            0
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn dokumen_tarikan_lolos_ke_draf_kalau_isi_dan_ukurannya_wajar() {
        use std::io::Write;

        let dir = std::env::temp_dir().join(format!("app-dokumen-{}", rand::random::<u64>()));
        fs::create_dir_all(&dir).unwrap();
        let export = dir.join("WhatsApp Chat with Uji.zip");
        let mut zip = zip::ZipWriter::new(File::create(&export).unwrap());
        let mut tulis = |nama: &str, isi: &[u8]| {
            zip.start_file(nama, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(isi).unwrap();
        };
        tulis(
            "WhatsApp Chat with Uji.txt",
            [
                "11/19/26, 09:00 - Akun B: tolong kirim laporan uji",
                "11/19/26, 09:05 - Akun A: DOC-20261119-WA0001.pdf (file attached)",
                "11/19/26, 09:06 - Akun A: DOC-20261119-WA0002.txt (file attached)",
                "11/19/26, 09:07 - Akun A: DOC-20261119-WA0003.docx (file attached)",
                "11/19/26, 09:08 - Akun A: DOC-20261119-WA0004.pdf (file attached)",
                "11/19/26, 09:09 - Akun A: sudah dikirim",
            ]
            .join("\n")
            .as_bytes(),
        );
        tulis("DOC-20261119-WA0001.pdf", b"%PDF-1.7 uji");
        tulis("DOC-20261119-WA0002.txt", b"catatan uji");
        // Bukan ZIP walau bernama .docx, dan PDF yang melebihi batas lampiran GLPI.
        tulis("DOC-20261119-WA0003.docx", b"bukan dokumen");
        let mut besar = b"%PDF-1.7".to_vec();
        besar.resize(MAKS_LAMPIRAN + 1, b' ');
        tulis("DOC-20261119-WA0004.pdf", &besar);
        drop(zip.finish().unwrap());

        let chat = baca_export_batas(&export, Some(MAKS_TEKS))
            .unwrap()
            .unwrap();
        assert!(chat.lampiran.contains("DOC-20261119-WA0002.txt"));
        assert_eq!(chat.pesan.len(), 6, "dokumen .txt bukan teks chat");
        let saring = SaringHari {
            mulai: None,
            sampai: Some("2026-11-19".into()),
            hari_ini: Some("2026-12-01".into()),
            dilaporkan: Dilaporkan::default(),
        };
        let (hari, _) = siapkan(
            &export,
            &dir.join("job"),
            "WhatsApp Chat with Uji.zip",
            "Akun A",
            &saring,
        )
        .unwrap();
        assert_eq!(hari.len(), 1);
        let baris = fs::read_to_string(&hari[0].1).unwrap();
        let kejadian: Vec<serde_json::Value> = baris
            .lines()
            .map(|b| serde_json::from_str(b).unwrap())
            .collect();
        let foto: Vec<&str> = kejadian
            .iter()
            .flat_map(|k| k["foto"].as_array().unwrap())
            .map(|f| f.as_str().unwrap())
            .collect();
        assert_eq!(foto, ["DOC-20261119-WA0001.pdf", "DOC-20261119-WA0002.txt"]);
        let media: Vec<&str> = kejadian
            .iter()
            .flat_map(|k| k["pesan"].as_array().unwrap())
            .flat_map(|p| p["media"].as_array().into_iter().flatten())
            .map(|f| f.as_str().unwrap())
            .collect();
        assert_eq!(media, foto);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hari_dicatat_begitu_ada_tiketnya_dan_bentrok_dibaca_dari_tinjauan() {
        let folder = std::env::temp_dir().join(format!("app-tinjau-{}", rand::random::<u64>()));
        fs::create_dir_all(&folder).unwrap();
        let kartu = |id: &str, tanggal: &str| {
            json!({"id":id,"tanggal":tanggal,"judul":"","mulai":"","selesai":"","kategori":"",
                "status":"","ragu":false,"foto":false,"link":0})
        };
        let hari = ["2026-11-19", "2026-11-20", "2026-11-21", "2026-11-22"];
        let tinjauan = json!({
            "kartu": [
                kartu("2026-11-19-a", "2026-11-19"), kartu("2026-11-19-b", "2026-11-19"),
                kartu("2026-11-20-c", "2026-11-20"), kartu("2026-11-22-d", "2026-11-22"),
            ],
            "sidik_draf": hari.map(|t| (t, "x")).into_iter().collect::<BTreeMap<_, _>>(),
            "kunci": {"2026-11-19": "s19", "2026-11-20": "s20", "2026-11-22": "s22"},
            "pencatatan_hari": true,
            "media_hilang": {"2026-11-19": 1},
        });
        fs::write(jalur_tinjau(&folder), tinjauan.to_string()).unwrap();
        {
            let mut c = catatan::Catatan::buka(&folder, "https://glpi.uji", true).unwrap();
            // 19: satu terkirim, satu ditolak. 22: belum pasti. 20: belum ada tiket.
            c.terkirim("2026-11-19-a", 5, "2026-11-19", "x").unwrap();
            c.tunda("2026-11-22-d").unwrap();
        }
        let hari_ = |t: &str, s: &str, hilang: usize| (t.to_string(), s.to_string(), hilang);
        // 21 tanpa kartu (dan tanpa pesan teks) ikut; 20 belum punya tiket sehingga boleh
        // disusun lagi.
        assert_eq!(
            hari_selesai(&folder, &HashSet::new()).unwrap(),
            [
                hari_("2026-11-19", "s19", 0),
                hari_("2026-11-21", "", 0),
                hari_("2026-11-22", "s22", 0)
            ]
        );
        let semua_dibuang = HashSet::from(["2026-11-20-c".to_string()]);
        assert_eq!(hari_selesai(&folder, &semua_dibuang).unwrap().len(), 4);
        // Media hari 19 dan 21 tidak ikut: 19 tetap dicatat biasa karena sudah ada tiketnya,
        // 21 dicatat dengan tanda media hilang.
        let mut tanpa_media = tinjauan.clone();
        tanpa_media["media_hilang"] = json!({"2026-11-19": 1, "2026-11-21": 2});
        fs::write(jalur_tinjau(&folder), tanpa_media.to_string()).unwrap();
        assert_eq!(
            hari_selesai(&folder, &HashSet::new()).unwrap(),
            [
                hari_("2026-11-19", "s19", 0),
                hari_("2026-11-21", "", 2),
                hari_("2026-11-22", "s22", 0)
            ]
        );
        fs::write(jalur_tinjau(&folder), tinjauan.to_string()).unwrap();

        let cek = |baris_: Vec<pekerjaan::HariDilaporkan>| {
            hari_bentrok(
                &folder,
                "p1",
                Some("pengujian"),
                &Dilaporkan::dari(baris_),
                &HashSet::new(),
            )
            .unwrap()
        };
        // Catatan pekerjaan ini sendiri bukan bentrok, juga setelah kartu ditolak lalu dicoba lagi.
        assert_eq!(
            cek(vec![baris("2026-11-19", "pengujian", "s19", "p1")]),
            None
        );
        assert_eq!(
            cek(vec![baris("2026-11-19", "pengujian", "s19", "p2")]),
            Some(HARI_SUDAH_TERKIRIM)
        );
        // Diunggah dengan nama lain: tetap ketahuan lewat isi.
        assert_eq!(
            cek(vec![baris("2026-11-20", "lain", "s20", "p2")]),
            Some(HARI_SUDAH_TERKIRIM)
        );
        // Chat lain di tanggal yang sama.
        assert_eq!(cek(vec![baris("2026-11-20", "lain", "s99", "p2")]), None);
        // Hari yang tidak punya kartu terbuka lagi (22: satu-satunya kartu belum pasti) tidak
        // bentrok; begitu juga catatan media hilang.
        assert_eq!(
            cek(vec![baris("2026-11-22", "pengujian", "s22", "p2")]),
            None
        );
        assert_eq!(
            cek(vec![baris_hilang("2026-11-20", "pengujian", "p2", 1)]),
            None
        );
        // Tinjauan versi lama tidak dikirim.
        let mut lama = tinjauan.clone();
        lama.as_object_mut().unwrap().remove("pencatatan_hari");
        fs::write(jalur_tinjau(&folder), lama.to_string()).unwrap();
        assert_eq!(cek(vec![]), Some(TINJAUAN_BERUBAH));
        fs::remove_dir_all(&folder).unwrap();
    }
}
