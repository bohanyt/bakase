//! Pekerjaan Laporan IT disimpan terpisah dari folder sumber dan file chat.

mod pekerja;
mod pekerjaan;
mod rekaman;

pub use pekerja::pekerja;
pub use pekerjaan::siapkan as siapkan_db;
pub use rekaman::{Alat, pekerja_transkrip};

use std::{
    collections::{BTreeMap, HashSet},
    path::{Path as Jalur, PathBuf},
    sync::Arc,
};

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{FromRequestParts, Path, State, rejection::JsonRejection},
    http::{HeaderMap, StatusCode, header, request::Parts},
    response::IntoResponse,
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{
    AppState,
    acl::{AuthUser, Role},
    attachments::PART_BYTES,
    config::GlpiConfig,
    error::ApiError,
    secret::{self, SimpanTokenGlpi, TokenGlpi, TokenGlpiWindows},
};

use super::glpi::{BrowserTidakTersambung, GLPI_KANTOR, Glpi, Jalur as JalurGlpi, MAKS_LAMPIRAN};
use crate::db::Db;
use pekerjaan::Tahap;

const MAKS_ZIP: u64 = 512 * 1024 * 1024;
const MAKS_TEKS: u64 = 32 * 1024 * 1024;
const TINJAUAN_BERUBAH: &str =
    "Draf berbeda dari yang ditinjau. Buat pekerjaan baru dan periksa draf sebelum mengirim.";
const PENYIMPANAN_TOKEN_GAGAL: &str = "Penyimpanan token di server belum siap. Hubungi admin IT.";

pub struct LaporanIt {
    dasar: PathBuf,
    config: GlpiConfig,
    token: Arc<dyn SimpanTokenGlpi>,
    alamat_glpi: String,
    bangun: tokio::sync::Notify,
    transkrip: Option<rekaman::Alat>,
    bangun_transkrip: tokio::sync::Notify,
    /// Ada kalau GLPI dihubungi lewat browser user (`[glpi] lewat_browser`).
    jembatan: Option<Arc<crate::jembatan::Jembatan>>,
}

impl LaporanIt {
    pub async fn instansi(db: &crate::db::Db) -> anyhow::Result<String> {
        db.call(|c| {
            Ok(c.query_row(
                "SELECT id FROM laporan_it_instansi WHERE tunggal=1",
                [],
                |r| r.get(0),
            )?)
        })
        .await
    }

    pub fn new(dasar: PathBuf, config: GlpiConfig, token: TokenGlpiWindows) -> Self {
        Self {
            dasar,
            config,
            token: Arc::new(token),
            alamat_glpi: GLPI_KANTOR.into(),
            bangun: tokio::sync::Notify::new(),
            transkrip: None,
            bangun_transkrip: tokio::sync::Notify::new(),
            jembatan: None,
        }
    }

    pub fn dengan_jembatan(mut self, jembatan: Option<Arc<crate::jembatan::Jembatan>>) -> Self {
        self.jembatan = jembatan;
        self
    }

    /// GLPI bisa dihubungi untuk user ini sekarang: langsung, atau ada tab hub miliknya yang
    /// terbuka.
    pub(super) fn glpi_terjangkau(&self, user: i64) -> bool {
        self.jembatan
            .as_ref()
            .is_none_or(|j| j.aktif(user) && !j.kering())
    }

    /// Alat transkrip dari `[transkrip]`. Tanpa itu rekaman ditolak saat diunggah.
    pub fn dengan_transkrip(mut self, alat: Option<rekaman::Alat>) -> Self {
        self.transkrip = alat;
        self
    }

    fn bangunkan(&self, tahap: Tahap) {
        match tahap {
            Tahap::Transkrip => self.bangun_transkrip.notify_one(),
            Tahap::Baca | Tahap::Draf | Tahap::Rangkum | Tahap::Kirim | Tahap::Bersihkan => {
                self.bangun.notify_one()
            }
            _ => {}
        }
    }

    async fn token(&self, user: i64) -> Result<Option<TokenGlpi>, ApiError> {
        let simpan = self.token.clone();
        tokio::task::spawn_blocking(move || simpan.baca(user))
            .await
            .map_err(penyimpanan_token_gagal)?
            .map_err(penyimpanan_token_gagal)
    }

    async fn app_token(&self) -> Result<String, ApiError> {
        if let Some(token) = self
            .config
            .app_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return Ok(token.to_string());
        }
        tokio::task::spawn_blocking(secret::load_glpi_app_token)
            .await
            .map_err(penyimpanan_token_gagal)?
            .map_err(penyimpanan_token_gagal)?
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                ApiError::new(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "GLPI belum disiapkan di server. Hubungi IT.",
                )
            })
    }

    /// Masuk ke GLPI lewat jalur yang diatur. Error `BrowserTidakTersambung` berarti belum ada
    /// permintaan yang sampai ke GLPI.
    pub(super) async fn masuk(&self, user: i64, token: &str) -> anyhow::Result<Glpi> {
        let app = self
            .app_token()
            .await
            .map_err(|_| anyhow::anyhow!("App token GLPI belum disiapkan."))?;
        let jalur = match &self.jembatan {
            Some(jembatan) => JalurGlpi::Browser {
                jembatan: jembatan.clone(),
                user,
            },
            None => JalurGlpi::langsung()?,
        };
        Glpi::masuk_lewat(jalur, &self.alamat_glpi, &app, token).await
    }

    async fn masuk_glpi(&self, user: i64, token: &str) -> Result<Glpi, ApiError> {
        // App token yang belum ada dilaporkan dengan pesannya sendiri.
        self.app_token().await?;
        self.masuk(user, token).await.map_err(|e| {
            if e.is::<BrowserTidakTersambung>()
                && self.jembatan.as_ref().is_some_and(|j| j.kering())
            {
                ApiError::new(StatusCode::SERVICE_UNAVAILABLE, HUB_DIPERBARUI)
            } else if e.is::<BrowserTidakTersambung>() {
                ApiError::new(StatusCode::SERVICE_UNAVAILABLE, BROWSER_BELUM)
            } else {
                glpi_gagal()
            }
        })
    }

    async fn hubungkan(&self, db: &Db, user: i64, token: String) -> Result<StatusGlpi, ApiError> {
        let token = token.trim().to_string();
        if token.is_empty() || token.len() > 512 || !token.bytes().all(|b| b.is_ascii_graphic()) {
            return Err(ApiError::bad_request("Token API GLPI tidak valid."));
        }
        let glpi = self.masuk_glpi(user, &token).await?;
        let pemilik = glpi.pemilik().await;
        // Kategori disimpan supaya draf bisa disusun walau nanti tidak ada tab hub yang terbuka.
        let kategori = match &pemilik {
            Ok(_) => glpi.pilihan("ITILCategory").await.ok(),
            Err(_) => None,
        };
        glpi.keluar().await;
        let (id, nama) = pemilik.map_err(|_| glpi_gagal())?;
        if let Some(kategori) = kategori.map(|k| nama_kategori(&k))
            && db
                .call(move |c| pekerjaan::simpan_kategori(c, user, id, &kategori))
                .await
                .is_err()
        {
            tracing::warn!("Kategori GLPI belum bisa disimpan.");
        }
        let status = StatusGlpi {
            terhubung: true,
            nama: Some(nama.clone()),
        };
        let simpan = self.token.clone();
        tokio::task::spawn_blocking(move || simpan.simpan(user, &TokenGlpi { token, id, nama }))
            .await
            .map_err(penyimpanan_token_gagal)?
            .map_err(penyimpanan_token_gagal)?;
        Ok(status)
    }

    async fn putuskan(&self, user: i64) -> Result<(), ApiError> {
        let simpan = self.token.clone();
        tokio::task::spawn_blocking(move || simpan.hapus(user))
            .await
            .map_err(penyimpanan_token_gagal)?
            .map_err(penyimpanan_token_gagal)
    }
}

pub fn boleh(role: Role, departemen: &[String]) -> bool {
    role == Role::Admin
        || departemen
            .iter()
            .any(|d| d.trim().eq_ignore_ascii_case("IT"))
}

struct Pengguna(i64);

impl FromRequestParts<Arc<AppState>> for Pengguna {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, ApiError> {
        let user = AuthUser::from_request_parts(parts, state).await?;
        if !boleh(user.role, &user.departments) {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "Kamu tidak punya akses ke Laporan IT.",
            ));
        }
        Ok(Self(user.id))
    }
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route(
            "/glpi",
            get(status_glpi).post(hubungkan_glpi).delete(putuskan_glpi),
        )
        .route("/pekerjaan", get(daftar).post(mulai))
        .route("/wa-web", get(wa_web))
        .route("/wa-web/pilihan", axum::routing::put(simpan_pilihan_wa))
        .route("/wa-web/laporan", post(laporan_wa_web))
        .route("/pekerjaan/{id}", get(tinjau).delete(hapus))
        .route("/pekerjaan/{id}/parts", post(potongan))
        .route("/pekerjaan/{id}/pemilik", post(pilih))
        .route("/pekerjaan/{id}/kirim", post(kirim))
        .route("/pekerjaan/{id}/ulang", post(ulang))
        .route("/pekerjaan/{id}/foto/{tiket}", get(foto))
        .route("/pekerjaan/{id}/simpan", post(rekaman::simpan))
        .route("/pekerjaan/{id}/transkrip", get(rekaman::unduh_transkrip))
        .route("/pekerjaan/{id}/kartu", get(rekaman::unduh_kartu))
        .route("/pekerjaan/{id}/audio", get(rekaman::audio))
        .layer(axum::middleware::map_response(
            |mut res: axum::response::Response| async move {
                res.headers_mut().insert(
                    header::CACHE_CONTROL,
                    header::HeaderValue::from_static("private, no-store"),
                );
                res
            },
        ))
}

/// Penyebabnya hanya ke log: error database atau file, tanpa isi chat atau dokumen.
fn internal(error: impl std::fmt::Display) -> ApiError {
    tracing::error!("Laporan IT gagal: {error:#}");
    ApiError::new(
        StatusCode::INTERNAL_SERVER_ERROR,
        "Pekerjaan tidak bisa dibuka atau disimpan. Coba lagi.",
    )
}

fn tidak_ada() -> ApiError {
    ApiError::not_found("Pekerjaan tidak ditemukan.")
}

fn konflik(pesan: &str) -> ApiError {
    ApiError::new(StatusCode::CONFLICT, pesan)
}

fn glpi_gagal() -> ApiError {
    ApiError::new(
        StatusCode::UNPROCESSABLE_ENTITY,
        "Sambungan GLPI gagal. Periksa token API GLPI dan coba lagi.",
    )
}

fn penyimpanan_token_gagal(_: impl std::fmt::Display) -> ApiError {
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, PENYIMPANAN_TOKEN_GAGAL)
}

/// Nama kategori GLPI yang dipakai draf, tanpa duplikat.
pub(super) fn nama_kategori(pilihan: &[crate::laporan::glpi::Pilihan]) -> Vec<String> {
    let mut unik = HashSet::new();
    pilihan
        .iter()
        .map(|p| p.nama().trim().to_string())
        .filter(|n| !n.is_empty() && unik.insert(n.clone()))
        .collect()
}

const HUB_DIPERBARUI: &str = "Hub sedang diperbarui. Coba lagi beberapa menit lagi.";
const BROWSER_BELUM: &str = "Hub di browser ini belum tersambung untuk menghubungi GLPI. Muat ulang halaman, lalu coba lagi.";

fn masuk_dulu() -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "Hubungkan GLPI dulu.")
}

fn input<T>(data: Result<Json<T>, JsonRejection>) -> Result<T, ApiError> {
    data.map(|Json(data)| data)
        .map_err(|_| ApiError::bad_request("Data permintaan tidak valid."))
}

#[derive(Serialize)]
struct StatusGlpi {
    terhubung: bool,
    nama: Option<String>,
}

async fn status_glpi(
    Pengguna(user): Pengguna,
    State(state): State<Arc<AppState>>,
) -> Result<Json<StatusGlpi>, ApiError> {
    let token = state.laporan_it.token(user).await?;
    Ok(Json(StatusGlpi {
        terhubung: token.is_some(),
        nama: token.map(|t| t.nama),
    }))
}

#[derive(Deserialize)]
struct Hubungkan {
    token: String,
}

async fn hubungkan_glpi(
    Pengguna(user): Pengguna,
    State(state): State<Arc<AppState>>,
    data: Result<Json<Hubungkan>, JsonRejection>,
) -> Result<Json<StatusGlpi>, ApiError> {
    Ok(Json(
        state
            .laporan_it
            .hubungkan(&state.db, user, input(data)?.token)
            .await?,
    ))
}

async fn putuskan_glpi(
    Pengguna(user): Pengguna,
    State(state): State<Arc<AppState>>,
) -> Result<StatusCode, ApiError> {
    state.laporan_it.putuskan(user).await?;
    if state
        .db
        .call(move |c| pekerjaan::hapus_kategori(c, user))
        .await
        .is_err()
    {
        tracing::warn!("Kategori GLPI tersimpan belum bisa dihapus.");
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn daftar(
    Pengguna(user): Pengguna,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, ApiError> {
    let jobs = state
        .db
        .call(move |c| pekerjaan::daftar(c, user))
        .await
        .map_err(internal)?;
    Ok(Json(json!(
        jobs.iter().map(|job| job.ringkasan()).collect::<Vec<_>>()
    )))
}

#[derive(Deserialize)]
struct Mulai {
    nama_file: String,
    keterangan: Option<String>,
    /// Ekspor WhatsApp: hari sebelum tanggal ini (YYYY-MM-DD) tidak disusun.
    #[serde(default)]
    mulai_tanggal: Option<String>,
    /// Ekspor WhatsApp: hari sesudah tanggal ini (YYYY-MM-DD) tidak disusun.
    #[serde(default)]
    sampai_tanggal: Option<String>,
    /// Ekspor WhatsApp: nama pengirim yang menandai pesan user sendiri (tarikan WhatsApp Web).
    #[serde(default)]
    pemilik_chat: Option<String>,
    ukuran: u64,
}

fn nama_tampil(teks: &str) -> String {
    teks.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(240)
        .collect()
}

fn jenis_file(nama: &str) -> Result<(&'static str, u64), ApiError> {
    match nama
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .as_deref()
    {
        Some("zip") => Ok(("zip", MAKS_ZIP)),
        Some("txt") => Ok(("txt", MAKS_TEKS)),
        Some("vtt") => Ok(("vtt", MAKS_TEKS)),
        Some(ext) if rekaman::REKAMAN.contains(&ext) => Ok(("rekaman", rekaman::MAKS_REKAMAN)),
        Some("docx") => Err(ApiError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Transkrip Teams .docx belum didukung. Unduh transkripnya dari Teams sebagai .vtt.",
        )),
        _ => Err(ApiError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Pilih ekspor WhatsApp (.zip, .txt), rekaman rapat (.mp4, .mkv, .m4a), atau transkrip Teams (.vtt).",
        )),
    }
}

async fn mulai(
    Pengguna(user): Pengguna,
    State(state): State<Arc<AppState>>,
    data: Result<Json<Mulai>, JsonRejection>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let data = input(data)?;
    let file = data
        .nama_file
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim();
    let (jenis, maks) = jenis_file(file)?;
    if data.ukuran == 0 || data.ukuran > maks {
        return Err(ApiError::bad_request(format!(
            "Pilih file dengan ukuran 1 byte sampai {} MB.",
            maks / 1024 / 1024
        )));
    }
    // File utuh ditambah ruang pemrosesan (isi zip, audio hasil potong) harus muat tanpa
    // memakan cadangan disk, supaya unggahan besar tidak ditolak di tengah jalan.
    if !crate::disk::cukup(&state.laporan_it.dasar, data.ukuran.saturating_mul(2)) {
        return Err(crate::disk::penuh(&state.laporan_it.dasar));
    }
    if jenis == "rekaman" && state.laporan_it.transkrip.is_none() {
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "Transkrip rekaman belum disiapkan di server. Hubungi IT.",
        ));
    }
    let ekspor = matches!(jenis, "zip" | "txt");
    let tanggal = |isi: &Option<String>, pesan: &'static str| -> Result<Option<String>, ApiError> {
        match isi.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            Some(t) if ekspor && crate::docdate::iso_date(t).is_some() => Ok(Some(t.to_string())),
            Some(_) if ekspor => Err(ApiError::bad_request(pesan)),
            _ => Ok(None),
        }
    };
    let mulai = tanggal(
        &data.mulai_tanggal,
        "Tanggal mulai harus berbentuk YYYY-MM-DD.",
    )?;
    let sampai = tanggal(
        &data.sampai_tanggal,
        "Tanggal akhir harus berbentuk YYYY-MM-DD.",
    )?;
    if let (Some(m), Some(s)) = (&mulai, &sampai)
        && s < m
    {
        return Err(ApiError::bad_request(
            "Tanggal akhir tidak boleh sebelum tanggal mulai.",
        ));
    }
    let pemilik = match data
        .pemilik_chat
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        Some(p) if ekspor && p.chars().count() <= 80 && !p.contains([':', '\n', '\r']) => {
            Some(p.to_string())
        }
        Some(_) if ekspor => return Err(ApiError::bad_request("Nama pemilik chat tidak valid.")),
        _ => None,
    };
    let file = nama_tampil(file);
    let mut nama = nama_tampil(data.keterangan.as_deref().unwrap_or(""));
    if nama.is_empty() {
        nama = if matches!(jenis, "rekaman" | "vtt") {
            file.rsplit_once('.')
                .map_or(file.as_str(), |(n, _)| n)
                .trim()
                .to_string()
        } else {
            super::nama_chat(std::path::Path::new(&file))
        };
        if nama.is_empty() {
            nama = file.clone();
        }
    }
    let job = state
        .db
        .call(move |c| {
            let mut job = pekerjaan::buat(c, user, jenis, &nama, &file, data.ukuran)?;
            if mulai.is_some() || sampai.is_some() || pemilik.is_some() {
                pekerjaan::atur_awal(
                    c,
                    &job.id,
                    mulai.as_deref(),
                    sampai.as_deref(),
                    pemilik.as_deref(),
                )?;
                job.mulai_tanggal = mulai;
                job.sampai_tanggal = sampai;
                job.pemilik_chat = pemilik;
            }
            Ok(job)
        })
        .await
        .map_err(internal)?;
    Ok((StatusCode::CREATED, Json(json!(job.ringkasan()))))
}

/// Alamat elemen WhatsApp Web untuk pembaca di extension. Disimpan di hub supaya perubahan
/// tampilan WhatsApp cukup diperbaiki dengan deploy hub, tanpa memasang ulang extension.
const KONFIGURASI_WA_WEB: &str = include_str!("aplikasi/waweb.json");
const MAKS_PILIHAN_WA: usize = 200;

async fn wa_web(
    Pengguna(user): Pengguna,
    State(state): State<Arc<AppState>>,
) -> Result<Json<Value>, ApiError> {
    let pilihan = state
        .db
        .call(move |c| pekerjaan::pilihan_wa(c, user))
        .await
        .map_err(internal)?;
    let mut konfigurasi: Value = serde_json::from_str(KONFIGURASI_WA_WEB).map_err(internal)?;
    // Dokumen yang lebih besar dari batas lampiran GLPI tidak diambil dari WhatsApp Web.
    konfigurasi["maksByteDokumen"] = json!(MAKS_LAMPIRAN);
    Ok(Json(
        json!({ "konfigurasi": konfigurasi, "pilihan": pilihan }),
    ))
}

#[derive(Deserialize)]
struct PilihanWa {
    nama: Vec<String>,
}

async fn simpan_pilihan_wa(
    Pengguna(user): Pengguna,
    State(state): State<Arc<AppState>>,
    data: Result<Json<PilihanWa>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let data = input(data)?;
    let mut nama: Vec<String> = data
        .nama
        .iter()
        .map(|n| nama_tampil(n))
        .filter(|n| !n.is_empty())
        .collect();
    nama.sort();
    nama.dedup();
    if nama.len() > MAKS_PILIHAN_WA {
        return Err(ApiError::bad_request("Terlalu banyak chat dipilih."));
    }
    state
        .db
        .call(move |c| pekerjaan::simpan_pilihan_wa(c, user, &nama))
        .await
        .map_err(internal)?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct LaporanWa {
    berhasil: bool,
    #[serde(default)]
    kode: String,
    #[serde(default)]
    versi_extension: String,
    /// Dokumen yang terambil, dan yang tidak per alasan (misalnya `menu`, `besar`). Tanpa nama file.
    #[serde(default)]
    dokumen_diambil: usize,
    #[serde(default)]
    dokumen_gagal: BTreeMap<String, usize>,
}

fn kode_aman(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(40)
        .collect()
}

/// Alasan dokumen tidak terambil yang dikirim extension (`extension/lib/waweb.js`).
const KODE_DOKUMEN_GAGAL: &[&str] = &[
    "baca",
    "batas",
    "beda",
    "berhenti",
    "besar",
    "hilang",
    "jenis",
    "kosong",
    "lapisan",
    "menu",
    "menu-unduh",
    "peringatan-wa",
    "simpan",
    "tidak-tersedia",
    "url",
    "waktu-habis",
];

/// Ringkasan dokumen yang tidak terambil untuk log: `besar=1,menu=2`. Hanya kode yang dikenal;
/// kunci lain (bisa berisi nama file atau potongan pesan) dijumlah sebagai `lain`.
fn ringkas_gagal(gagal: &BTreeMap<String, usize>) -> String {
    let mut hitung = BTreeMap::<&str, usize>::new();
    for (kode, n) in gagal.iter().filter(|(_, n)| **n > 0) {
        let kode = KODE_DOKUMEN_GAGAL
            .iter()
            .find(|k| **k == kode.as_str())
            .copied()
            .unwrap_or("lain");
        let total = hitung.entry(kode).or_default();
        *total = total.saturating_add(*n);
    }
    hitung
        .iter()
        .map(|(kode, n)| format!("{kode}={n}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// Hasil tarikan WhatsApp Web, tanpa isi chat, supaya perubahan tampilan WhatsApp cepat
/// ketahuan dari log server.
async fn laporan_wa_web(
    Pengguna(user): Pengguna,
    data: Result<Json<LaporanWa>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let data = input(data)?;
    let (kode, versi) = (kode_aman(&data.kode), kode_aman(&data.versi_extension));
    let dokumen = data.dokumen_diambil;
    let dokumen_gagal = ringkas_gagal(&data.dokumen_gagal);
    if data.berhasil {
        tracing::info!(
            user,
            versi,
            dokumen,
            dokumen_gagal,
            "tarik WhatsApp Web berhasil"
        );
    } else {
        tracing::warn!(user, kode, versi, "tarik WhatsApp Web gagal");
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn potongan(
    Pengguna(user): Pengguna,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Result<Json<Value>, ApiError> {
    if headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        != Some("application/octet-stream")
    {
        return Err(ApiError::new(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "Kirim file lewat kotak unggah Laporan IT.",
        ));
    }
    let ofset = headers
        .get("x-upload-offset")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| ApiError::bad_request("Posisi potongan tidak valid."))?;
    let bytes = to_bytes(body, PART_BYTES).await.map_err(|_| {
        ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            "Potongan unggahan melebihi 8 MB.",
        )
    })?;
    if bytes.is_empty() {
        return Err(ApiError::bad_request("Potongan unggahan kosong."));
    }
    if !crate::disk::cukup(&state.laporan_it.dasar, bytes.len() as u64) {
        return Err(crate::disk::penuh(&state.laporan_it.dasar));
    }
    let dasar = state.laporan_it.dasar.clone();
    let job = state
        .db
        .call(move |c| pekerjaan::tulis_potongan(c, &dasar, user, &id, ofset, &bytes))
        .await
        .map_err(internal)??;
    state.laporan_it.bangunkan(job.tahap);
    Ok(Json(json!(job.ringkasan())))
}

#[derive(Deserialize)]
struct Pemilik {
    nama: String,
}

async fn pilih(
    Pengguna(user): Pengguna,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    data: Result<Json<Pemilik>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let nama = input(data)?.nama;
    let job = pekerjaan::milik(&state.db, user, id).await?;
    state.laporan_it.token(user).await?.ok_or_else(masuk_dulu)?;
    state
        .db
        .call(move |c| pekerjaan::pilih(c, user, &job.id, &nama))
        .await
        .map_err(internal)??;
    state.laporan_it.bangun.notify_one();
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, Deserialize)]
struct Kartu {
    id: String,
    tanggal: String,
    judul: String,
    mulai: String,
    selesai: String,
    kategori: String,
    status: String,
    ragu: bool,
    #[serde(default)]
    alasan_ragu: String,
    foto: bool,
    link: usize,
    /// Dokumen tarikan WhatsApp Web yang ikut dilampirkan.
    #[serde(default)]
    dokumen: usize,
}

#[derive(Default, Serialize, Deserialize)]
struct Tinjauan {
    kartu: Vec<Kartu>,
    sidik_draf: BTreeMap<String, String>,
    /// Hari di ekspor yang dilewati karena tiketnya sudah dibuat dari unggahan lain.
    #[serde(default)]
    hari_terkirim: usize,
    /// Bagian dari `hari_terkirim` yang cocok lewat nama chat saja (awal isinya berbeda).
    #[serde(default)]
    hari_nama_sama: usize,
    /// Per hari di tinjauan: sidik isi awal (tanpa entri kalau hari itu tanpa pesan teks).
    #[serde(default)]
    kunci: BTreeMap<String, String>,
    /// Hari pertama yang belum disusun karena belum tentu selesai (hari terakhir ekspor atau
    /// hari unggah); pesan sejak hari itu ikut di unggahan berikutnya.
    #[serde(default)]
    ditunda: Option<String>,
    /// Per hari di tinjauan: banyaknya media atau foto yang tidak ikut di ekspor.
    #[serde(default)]
    media_hilang: BTreeMap<String, usize>,
    /// Disusun oleh versi yang mencatat hari terkirim; tinjauan lama tidak dikirim.
    #[serde(default)]
    pencatatan_hari: bool,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum BerkasTinjauan {
    Baru(Tinjauan),
    Lama(Vec<Kartu>),
}

fn jalur_tinjau(folder: &Jalur) -> PathBuf {
    folder.join("tinjau.json")
}

async fn tinjau(
    Pengguna(user): Pengguna,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<Json<Value>, ApiError> {
    let job = pekerjaan::milik(&state.db, user, id).await?;
    let pilihan = if job.tahap == Tahap::Pilih {
        state
            .db
            .call(move |c| pekerjaan::pemilik_diingat(c, user))
            .await
            .map_err(internal)?
            .filter(|nama| job.pengirim.contains(nama))
    } else {
        None
    };
    let rapat = if job.rapat() && matches!(job.tahap, Tahap::Cek | Tahap::Tersimpan) {
        Some(rekaman::baca_rapat(&job.folder(&state.laporan_it.dasar)).await?)
    } else {
        None
    };
    // Tinjauan tanpa kartu tetap dibaca supaya jumlah hari yang dilewati terlihat.
    let ada_tinjauan = job.jumlah > 0 || job.tahap == Tahap::Cek;
    let tinjauan = if !job.rapat() && ada_tinjauan {
        match baca_tinjauan(&state, &job).await {
            Ok(BerkasTinjauan::Baru(tinjauan)) => tinjauan,
            Ok(BerkasTinjauan::Lama(kartu)) => Tinjauan {
                kartu,
                ..Default::default()
            },
            Err(e) if job.jumlah > 0 => return Err(e),
            Err(_) => Tinjauan::default(),
        }
    } else {
        Tinjauan::default()
    };
    Ok(Json(json!({
        "pekerjaan": job.ringkasan(),
        "pengirim": job.pengirim,
        "pilihan_awal": pilihan,
        "kartu": tinjauan.kartu,
        "buang": job.buang,
        "hasil": job.hasil,
        "bisa_diulang": job.ulang.is_some(),
        "rapat": rapat,
        "hari_terkirim": tinjauan.hari_terkirim,
        "hari_nama_sama": tinjauan.hari_nama_sama,
        "hari_media_hilang": tinjauan.media_hilang.len(),
        "ditunda": tinjauan.ditunda,
        "mulai_tanggal": job.mulai_tanggal,
        "sampai_tanggal": job.sampai_tanggal,
    })))
}

async fn baca_tinjauan(
    state: &AppState,
    job: &pekerjaan::Pekerjaan,
) -> Result<BerkasTinjauan, ApiError> {
    let isi = tokio::fs::read(jalur_tinjau(&job.folder(&state.laporan_it.dasar)))
        .await
        .map_err(internal)?;
    serde_json::from_slice(&isi).map_err(internal)
}

fn jalur_foto(folder: &std::path::Path, tiket: &str) -> PathBuf {
    folder.join("foto").join(format!("{tiket}.jpg"))
}

async fn foto(
    Pengguna(user): Pengguna,
    State(state): State<Arc<AppState>>,
    Path((id, tiket)): Path<(String, String)>,
) -> Result<impl IntoResponse, ApiError> {
    if tiket.len() != 27 || !tiket.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
        return Err(tidak_ada());
    }
    let job = pekerjaan::milik(&state.db, user, id).await?;
    if job.jumlah == 0 {
        return Err(tidak_ada());
    }
    let isi = tokio::fs::read(jalur_foto(&job.folder(&state.laporan_it.dasar), &tiket))
        .await
        .map_err(|_| ApiError::not_found("Foto tidak ditemukan."))?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        isi,
    ))
}

#[derive(Deserialize)]
struct Kirim {
    buang: Vec<String>,
}

async fn kirim(
    Pengguna(user): Pengguna,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    data: Result<Json<Kirim>, JsonRejection>,
) -> Result<StatusCode, ApiError> {
    let pilihan: HashSet<_> = input(data)?.buang.into_iter().collect();
    let job = pekerjaan::milik(&state.db, user, id).await?;
    if job.tahap != Tahap::Cek || job.jumlah == 0 || job.rapat() {
        return Err(konflik("Pekerjaan belum siap dikirim."));
    }
    let BerkasTinjauan::Baru(tinjauan) = baca_tinjauan(&state, &job).await? else {
        return Err(konflik(TINJAUAN_BERUBAH));
    };
    let buang: Vec<_> = tinjauan
        .kartu
        .into_iter()
        .filter(|k| pilihan.contains(&k.id))
        .map(|k| k.id)
        .collect();
    if buang.len() != pilihan.len() || buang.len() >= job.jumlah {
        return Err(ApiError::bad_request(
            "Pilih minimal satu tiket dari pekerjaan ini.",
        ));
    }
    let pemilik = state
        .laporan_it
        .token(user)
        .await?
        .ok_or_else(masuk_dulu)?
        .id;
    if !state
        .db
        .call(move |c| pekerjaan::antre_kirim(c, &job, &buang, pemilik))
        .await
        .map_err(internal)?
    {
        return Err(konflik(
            "Pekerjaan sudah berubah. Buka ulang untuk melihat statusnya.",
        ));
    }
    state.laporan_it.bangun.notify_one();
    Ok(StatusCode::NO_CONTENT)
}

async fn ulang(
    Pengguna(user): Pengguna,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let job = pekerjaan::milik(&state.db, user, id).await?;
    if matches!(job.ulang.as_deref(), Some("kirim" | "draf")) {
        let pemilik = state
            .laporan_it
            .token(user)
            .await?
            .ok_or_else(masuk_dulu)?
            .id;
        if job.pemilik_glpi.is_some_and(|id| id != pemilik) {
            return Err(konflik(
                "Hubungkan kembali akun GLPI yang dipakai untuk kiriman ini.",
            ));
        }
    }
    if !state
        .db
        .call(move |c| pekerjaan::ulang(c, user, &job.id))
        .await
        .map_err(internal)?
    {
        return Err(konflik("Pekerjaan belum bisa diulang."));
    }
    state.laporan_it.bangun.notify_one();
    state.laporan_it.bangun_transkrip.notify_one();
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct OpsiHapus {
    /// Penggantian otomatis oleh Tarik ulang WhatsApp Web.
    #[serde(default)]
    ganti: bool,
}

async fn hapus(
    Pengguna(user): Pengguna,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    axum::extract::Query(opsi): axum::extract::Query<OpsiHapus>,
) -> Result<StatusCode, ApiError> {
    let dasar = state.laporan_it.dasar.clone();
    state
        .db
        .call(move |c| pekerjaan::hapus(c, &dasar, user, &id, opsi.ganti))
        .await
        .map_err(internal)??;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests;
