//! Jembatan browser. Server kadang tidak bisa menjangkau sistem internal yang
//! bisa dijangkau browser user. Server tetap mengolah semuanya;
//! permintaan HTTP ke sistem itu diantrekan per user dan dijalankan browser user yang sedang
//! membuka hub, lalu jawabannya dikembalikan ke server.
//!
//! Antrean hanya di memori proses, supaya token sistem kantor tidak pernah tertulis ke database
//! atau ikut backup. Pasangan metode dan endpoint yang boleh dipanggil dikunci di sini dan di
//! kode web (`jembatan.ts`); server hanya mengirim nama sistem, metode, jalur, header yang
//! diizinkan, dan isi.

use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::post,
};
use base64::Engine;
use serde_json::json;
use tokio::sync::{Notify, oneshot};

use crate::{AppState, acl::AuthUser, error::ApiError};

/// Sistem yang boleh dihubungi lewat browser dan alamat dasarnya. Daftar yang sama ada di
/// `web/src/jembatan.ts`.
pub const SISTEM: &[(&str, &str)] = &[("glpi", "https://glpi.example.com/apirest.php/")];
/// Header yang boleh diteruskan ke sistem kantor.
pub const HEADER_BOLEH: [&str; 4] = [
    "app-token",
    "session-token",
    "authorization",
    "content-type",
];
pub const MAKS_ISI: usize = 4 * 1024 * 1024;
pub const MAKS_JAWABAN: usize = 4 * 1024 * 1024;
/// Permintaan yang belum diambil tab mana pun selama ini dianggap belum terkirim.
const TUNGGU_AMBIL: Duration = Duration::from_secs(30);
/// Setelah diambil, browser punya waktu sebanyak ini untuk menjawab.
const TUNGGU_JAWAB: Duration = Duration::from_secs(150);
/// Batas waktu yang diberikan ke browser, lebih pendek dari `TUNGGU_JAWAB`.
const BATAS_BROWSER: Duration = Duration::from_secs(120);
/// Satu long-poll dari browser paling lama selama ini.
const LONG_POLL: Duration = Duration::from_secs(20);
/// Tab dianggap terbuka kalau terakhir menanyakan antrean dalam rentang ini.
const TAB_AKTIF: Duration = Duration::from_secs(45);
/// Permintaan menunggu per user paling banyak sekian.
const MAKS_ANTRE: usize = 32;

/// Satu permintaan HTTP ke sistem kantor.
#[derive(Debug, Clone)]
pub struct Permintaan {
    pub sistem: &'static str,
    pub metode: &'static str,
    /// Relatif ke alamat dasar sistem, misalnya `initSession` atau `Ticket/`.
    pub jalur: String,
    pub header: Vec<(&'static str, String)>,
    pub isi: Option<Vec<u8>>,
}

#[derive(Debug, Clone)]
pub struct Jawaban {
    pub status: u16,
    pub isi: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Gagal {
    /// Tidak ada browser yang mengambil permintaan; pasti belum sampai ke sistem kantor.
    BelumTerkirim,
    /// Browser sudah mengambilnya tetapi jawabannya tidak datang; permintaan mungkin sudah
    /// sampai.
    Putus,
    /// Browser menjawab bahwa fetch ke sistem kantor gagal (misalnya sistemnya mati). Permintaan
    /// mungkin sudah sampai, tetapi tab masih hidup, jadi bukan alasan untuk menunggu tab.
    SistemTakTerjangkau,
}

impl std::fmt::Display for Gagal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::BelumTerkirim => "tidak ada tab hub yang terbuka untuk menjalankan permintaan",
            Self::Putus => "jawaban dari browser tidak datang",
            Self::SistemTakTerjangkau => "browser tidak bisa menghubungi sistem kantor",
        })
    }
}

impl std::error::Error for Gagal {}

type Balasan = oneshot::Sender<Result<Jawaban, Gagal>>;

struct Tugas {
    id: String,
    permintaan: Permintaan,
    dibuat: Instant,
    balas: Balasan,
}

#[derive(Default)]
pub struct Jembatan {
    antre: Mutex<HashMap<i64, VecDeque<Tugas>>>,
    diambil: Mutex<HashMap<String, (i64, Balasan)>>,
    tab: Mutex<HashMap<i64, Instant>>,
    /// Pekerjaan per user yang sedang memakai jembatan (misalnya kiriman tiket), supaya tab bisa
    /// memperingatkan sebelum ditutup.
    pakai: Mutex<HashMap<i64, usize>>,
    bangun: Notify,
    /// File `draining` slot ini. Selama file itu ada, atau `jembatan-kering` di sebelahnya
    /// masih baru, slot ini tidak menyerahkan atau menerima permintaan baru.
    drain_file: Option<std::path::PathBuf>,
}

/// Penanda dari skrip deploy: dipasang di slot lama sampai permintaannya habis, dan di slot
/// baru sampai slot lama mati, supaya jawaban browser tidak pernah tiba di slot lain.
pub const PENANDA_KERING: &str = "jembatan-kering";
/// Penanda yang tertinggal (deploy terputus) tidak menahan jembatan selamanya.
const KERING_MAKS: Duration = Duration::from_secs(900);

/// Selama ada, user dianggap punya pekerjaan yang butuh tab hub-nya.
pub struct Pakai {
    jembatan: Arc<Jembatan>,
    user: i64,
}

impl Drop for Pakai {
    fn drop(&mut self) {
        if let Ok(mut pakai) = self.jembatan.pakai.lock()
            && let Some(n) = pakai.get_mut(&self.user)
        {
            *n = n.saturating_sub(1);
            if *n == 0 {
                pakai.remove(&self.user);
            }
        }
        self.jembatan.bangun.notify_waiters();
    }
}

/// Pasangan metode dan endpoint yang dipakai hub. GLPI: hanya sesi sendiri, daftar pilihan form
/// tiket, membuat tiket, dan mengunggah lampiran (create-only).
pub fn izin(sistem: &str, metode: &str, jalur: &str) -> bool {
    match (sistem, metode) {
        ("glpi", "GET") => {
            matches!(jalur, "initSession" | "getFullSession" | "killSession")
                || ["ITILCategory/", "Location/", "RequestType/"]
                    .iter()
                    .any(|d| jalur.strip_prefix(d) == Some("?range=0-9999"))
        }
        ("glpi", "POST") => matches!(jalur, "Ticket/" | "Document/"),
        _ => false,
    }
}

/// Akun yang boleh memakai sistem itu lewat jembatan.
fn boleh_sistem(sistem: &str, user: &AuthUser) -> bool {
    match sistem {
        "glpi" => crate::laporan::aplikasi::boleh(user.role, &user.departments),
        _ => false,
    }
}

fn valid(p: &Permintaan) -> bool {
    SISTEM.iter().any(|(s, _)| *s == p.sistem)
        && izin(p.sistem, p.metode, &p.jalur)
        && p.header
            .iter()
            .all(|(k, v)| HEADER_BOLEH.contains(k) && !v.contains(['\r', '\n']))
        && p.isi.as_ref().is_none_or(|isi| isi.len() <= MAKS_ISI)
}

/// Membersihkan tugas kalau pemanggil `kirim` berhenti di tengah jalan (misalnya permintaan
/// HTTP-nya dibatalkan), supaya token tidak tertinggal di antrean.
struct Penjaga<'a> {
    jembatan: &'a Jembatan,
    user: i64,
    id: String,
}

impl Drop for Penjaga<'_> {
    fn drop(&mut self) {
        if let Ok(mut antre) = self.jembatan.antre.lock()
            && let Some(q) = antre.get_mut(&self.user)
        {
            q.retain(|t| t.id != self.id);
        }
        if let Ok(mut diambil) = self.jembatan.diambil.lock() {
            diambil.remove(&self.id);
        }
    }
}

impl Jembatan {
    pub fn baru(drain_file: Option<std::path::PathBuf>) -> Self {
        Self {
            drain_file,
            ..Default::default()
        }
    }

    /// Slot ini sedang dikeringkan: permintaan baru ditolak sebagai belum terkirim, jadi
    /// pekerjaan menunggu dan dilanjutkan setelah deploy selesai.
    pub fn kering(&self) -> bool {
        let Some(drain) = &self.drain_file else {
            return false;
        };
        drain.exists()
            || std::fs::metadata(drain.with_file_name(PENANDA_KERING))
                .and_then(|m| m.modified())
                .is_ok_and(|t| t.elapsed().is_ok_and(|umur| umur < KERING_MAKS))
    }

    /// Permintaan yang belum diambil tab dijawab belum terkirim, supaya slot yang dikeringkan
    /// tidak menunggu masa ambilnya habis.
    fn tolak_antre(&self, user: i64) {
        if let Some(q) = self
            .antre
            .lock()
            .expect("kunci antrean jembatan")
            .get_mut(&user)
        {
            for tugas in q.drain(..) {
                let _ = tugas.balas.send(Err(Gagal::BelumTerkirim));
            }
        }
    }

    /// Permintaan yang belum selesai di slot ini (antre dan sudah diambil tab), untuk skrip
    /// deploy.
    pub fn berjalan(&self) -> usize {
        let antre: usize = self
            .antre
            .lock()
            .expect("kunci antrean jembatan")
            .values()
            .map(VecDeque::len)
            .sum();
        antre + self.diambil.lock().expect("kunci jembatan").len()
    }

    /// Menandai pekerjaan yang memakai jembatan sampai penandanya dilepas.
    pub fn pakai(self: &Arc<Self>, user: i64) -> Pakai {
        *self
            .pakai
            .lock()
            .expect("kunci jembatan")
            .entry(user)
            .or_default() += 1;
        self.bangun.notify_waiters();
        Pakai {
            jembatan: self.clone(),
            user,
        }
    }

    /// User punya pekerjaan atau permintaan yang masih butuh tab hub-nya.
    pub fn sibuk(&self, user: i64) -> bool {
        self.pakai
            .lock()
            .expect("kunci jembatan")
            .get(&user)
            .is_some_and(|n| *n > 0)
            || self
                .antre
                .lock()
                .expect("kunci antrean jembatan")
                .get(&user)
                .is_some_and(|q| !q.is_empty())
            || self
                .diambil
                .lock()
                .expect("kunci jembatan")
                .values()
                .any(|(pemilik, _)| *pemilik == user)
    }

    /// Ada tab hub milik user ini yang sedang terbuka.
    pub fn aktif(&self, user: i64) -> bool {
        self.tab
            .lock()
            .expect("kunci tab jembatan")
            .get(&user)
            .is_some_and(|t| t.elapsed() < TAB_AKTIF)
    }

    /// Menjalankan permintaan lewat browser user ini.
    pub async fn kirim(&self, user: i64, permintaan: Permintaan) -> Result<Jawaban, Gagal> {
        if !valid(&permintaan) || self.kering() {
            return Err(Gagal::BelumTerkirim);
        }
        // Halaman yang baru dimuat butuh sebentar sebelum pekerjanya bertanya.
        for _ in 0..20 {
            if self.aktif(user) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        if !self.aktif(user) {
            return Err(Gagal::BelumTerkirim);
        }
        let (balas, mut terima) = oneshot::channel();
        let id = hex::encode(rand::random::<[u8; 16]>());
        {
            let mut antre = self.antre.lock().expect("kunci antrean jembatan");
            let q = antre.entry(user).or_default();
            // Diperiksa lagi: penanda bisa muncul selama menunggu tab.
            if q.len() >= MAKS_ANTRE || self.kering() {
                return Err(Gagal::BelumTerkirim);
            }
            q.push_back(Tugas {
                id: id.clone(),
                permintaan,
                dibuat: Instant::now(),
                balas,
            });
        }
        let _penjaga = Penjaga {
            jembatan: self,
            user,
            id: id.clone(),
        };
        self.bangun.notify_waiters();
        if let Ok(hasil) = tokio::time::timeout(TUNGGU_AMBIL, &mut terima).await {
            return hasil.unwrap_or(Err(Gagal::Putus));
        }
        // Masih di antrean setelah menunggu: tidak ada tab yang mengambilnya.
        {
            let mut antre = self.antre.lock().expect("kunci antrean jembatan");
            if let Some(q) = antre.get_mut(&user)
                && let Some(i) = q.iter().position(|t| t.id == id)
            {
                q.remove(i);
                return Err(Gagal::BelumTerkirim);
            }
        }
        match tokio::time::timeout(TUNGGU_JAWAB, terima).await {
            Ok(Ok(hasil)) => hasil,
            _ => Err(Gagal::Putus),
        }
    }

    fn antre_kosong(&self, user: i64) -> bool {
        self.antre
            .lock()
            .expect("kunci antrean jembatan")
            .get(&user)
            .is_none_or(VecDeque::is_empty)
    }

    fn tandai_tab(&self, user: i64) {
        let mut tab = self.tab.lock().expect("kunci tab jembatan");
        tab.retain(|_, t| t.elapsed() < TAB_AKTIF);
        tab.insert(user, Instant::now());
    }

    fn ambil_satu(&self, user: i64) -> Option<(String, Permintaan)> {
        let mut antre = self.antre.lock().expect("kunci antrean jembatan");
        let q = antre.get_mut(&user)?;
        // Tugas yang sudah lewat masa ambilnya tidak diserahkan lagi dan pasti belum terkirim.
        while let Some(tugas) = q.pop_front() {
            if tugas.dibuat.elapsed() >= TUNGGU_AMBIL {
                let _ = tugas.balas.send(Err(Gagal::BelumTerkirim));
                continue;
            }
            self.diambil
                .lock()
                .expect("kunci jembatan")
                .insert(tugas.id.clone(), (user, tugas.balas));
            return Some((tugas.id, tugas.permintaan));
        }
        None
    }

    /// Permintaan berikutnya untuk tab user ini; menunggu sampai `batas` kalau antrean kosong.
    /// `boleh` diperiksa setiap kali sebelum tugas dikeluarkan dari antrean.
    async fn ambil(
        &self,
        user: i64,
        batas: Duration,
        boleh: impl Fn() -> bool,
        diketahui: Option<bool>,
    ) -> Option<(String, Permintaan)> {
        let akhir = tokio::time::Instant::now() + batas;
        // Status yang terakhir diketahui tab; kalau tab tidak menyebutnya, status saat ini.
        let sibuk_awal = diketahui.unwrap_or_else(|| self.sibuk(user));
        loop {
            self.tandai_tab(user);
            let bangun = self.bangun.notified();
            tokio::pin!(bangun);
            bangun.as_mut().enable();
            if !boleh() {
                return None;
            }
            // Status sibuk berubah: kembali lebih awal supaya tab segera tahu.
            if self.sibuk(user) != sibuk_awal && self.antre_kosong(user) {
                return None;
            }
            if let Some(tugas) = self.ambil_satu(user) {
                return Some(tugas);
            }
            if tokio::time::timeout_at(akhir, bangun).await.is_err() {
                self.tandai_tab(user);
                return None;
            }
        }
    }

    /// Jawaban dari browser. `false` kalau ID tidak dikenal atau milik user lain.
    fn jawab(&self, user: i64, id: &str, hasil: Result<Jawaban, Gagal>) -> bool {
        let mut diambil = self.diambil.lock().expect("kunci jembatan");
        if diambil.get(id).is_none_or(|(pemilik, _)| *pemilik != user) {
            return false;
        }
        let (_, balas) = diambil.remove(id).expect("baru dicek ada");
        let _ = balas.send(hasil);
        true
    }
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/ambil", post(ambil))
        .route("/{id}", post(jawab))
        .layer(axum::middleware::map_response(
            |mut res: Response| async move {
                res.headers_mut().insert(
                    header::CACHE_CONTROL,
                    header::HeaderValue::from_static("private, no-store"),
                );
                res
            },
        ))
}

/// Tab wajib menyebut akun yang ia tampilkan. `AuthUser` menolak kalau berbeda dari cookie,
/// jadi tab lama milik akun lain tidak pernah menerima atau menjawab permintaan akun baru.
fn akun_tab(headers: &HeaderMap) -> Result<(), ApiError> {
    if headers.contains_key(crate::auth::TAB_USER_HEADER) {
        Ok(())
    } else {
        Err(ApiError::new(
            StatusCode::CONFLICT,
            "Akun di tab ini tidak diketahui. Muat ulang halaman.",
        ))
    }
}

async fn ambil(
    user: AuthUser,
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    akun_tab(&headers)?;
    // Slot yang sedang dikeringkan tidak menyerahkan permintaan baru; jawabannya bisa saja
    // tiba di slot lain dan hilang. Diperiksa juga setiap kali poll bangun. Poll tetap ditahan
    // sampai batas long-poll supaya tab tidak bertanya berulang tanpa jeda.
    let kering = || state.jembatan.kering();
    if kering() {
        state.jembatan.tolak_antre(user.id);
        tokio::time::sleep(LONG_POLL).await;
        return Ok(dengan_status(
            StatusCode::NO_CONTENT.into_response(),
            state.jembatan.sibuk(user.id),
        ));
    }
    let token = axum_extra::extract::CookieJar::from_headers(&headers)
        .get(crate::auth::SESSION_COOKIE)
        .map(|c| c.value().to_string())
        .ok_or_else(ApiError::unauthorized)?;
    let diketahui = match headers
        .get("x-jembatan-diketahui")
        .and_then(|v| v.to_str().ok())
    {
        Some("1") => Some(true),
        Some("0") => Some(false),
        _ => None,
    };
    let akhir = tokio::time::Instant::now() + LONG_POLL;
    loop {
        let sisa = akhir.saturating_duration_since(tokio::time::Instant::now());
        let Some((id, p)) = state
            .jembatan
            .ambil(user.id, sisa, || !kering(), diketahui)
            .await
        else {
            return Ok(dengan_status(
                StatusCode::NO_CONTENT.into_response(),
                state.jembatan.sibuk(user.id),
            ));
        };
        // Sampai tugas benar-benar diserahkan, pembatalan handler (koneksi putus) membuat tugas
        // dijawab belum terkirim, bukan menggantung sampai dianggap belum pasti.
        let mut serah = Serah {
            jembatan: &state.jembatan,
            user: user.id,
            id: Some(id.clone()),
        };
        // Poll bisa menunggu sampai 20 detik: sesi dan hak akses dicek ulang dari database
        // (tanpa memperpanjang sesi) tepat sebelum tugas diserahkan. Kalau berubah, tugas pasti
        // belum terkirim.
        let tetap =
            crate::auth::access_unchanged(&state.db, &user, &crate::auth::token_hash(&token))
                .await
                .unwrap_or(false);
        if !tetap || !boleh_sistem(p.sistem, &user) || kering() {
            serah.id = None;
            state
                .jembatan
                .jawab(user.id, &id, Err(Gagal::BelumTerkirim));
            if kering() {
                return Ok(StatusCode::NO_CONTENT.into_response());
            }
            continue;
        }
        serah.id = None;
        return Ok(dengan_status(
            Json(json!({
                "id": id,
                "sistem": p.sistem,
                "metode": p.metode,
                "jalur": p.jalur,
                "header": p.header,
                "isi": p.isi.map(|isi| base64::engine::general_purpose::STANDARD.encode(isi)),
                "batas_ms": BATAS_BROWSER.as_millis() as u64,
            }))
            .into_response(),
            true,
        ));
    }
}

/// Tab membaca `x-jembatan-sibuk` untuk menampilkan penanda dan memperingatkan sebelum ditutup.
fn dengan_status(mut res: Response, sibuk: bool) -> Response {
    res.headers_mut().insert(
        "x-jembatan-sibuk",
        header::HeaderValue::from_static(if sibuk { "1" } else { "0" }),
    );
    res
}

/// Menjawab tugas dengan belum terkirim kalau handler berhenti sebelum menyerahkannya.
struct Serah<'a> {
    jembatan: &'a Jembatan,
    user: i64,
    id: Option<String>,
}

impl Drop for Serah<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.id.take() {
            self.jembatan
                .jawab(self.user, &id, Err(Gagal::BelumTerkirim));
        }
    }
}

async fn jawab(
    user: AuthUser,
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    akun_tab(&headers)?;
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(ApiError::not_found("Permintaan tidak ditemukan."));
    }
    let nilai = |nama: &str| headers.get(nama).and_then(|v| v.to_str().ok());
    let hasil = if nilai("x-jembatan-gagal").is_some() {
        Err(Gagal::SistemTakTerjangkau)
    } else {
        let status = nilai("x-jembatan-status")
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|s| (100..600).contains(s))
            .ok_or_else(|| ApiError::bad_request("Status jawaban tidak valid."))?;
        let isi = to_bytes(body, MAKS_JAWABAN)
            .await
            .map_err(|_| ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, "Jawaban terlalu besar."))?;
        Ok(Jawaban {
            status,
            isi: isi.to_vec(),
        })
    };
    if state.jembatan.jawab(user.id, &id, hasil) {
        // Status terbaru ikut dikirim, supaya penanda di tab hilang begitu permintaan terakhir
        // selesai, tanpa menunggu long-poll berikutnya.
        Ok(dengan_status(
            StatusCode::NO_CONTENT.into_response(),
            state.jembatan.sibuk(user.id),
        ))
    } else {
        Err(ApiError::not_found("Permintaan tidak ditemukan."))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minta(jalur: &str) -> Permintaan {
        Permintaan {
            sistem: "glpi",
            metode: if matches!(jalur, "Ticket/" | "Document/") {
                "POST"
            } else {
                "GET"
            },
            jalur: jalur.into(),
            header: vec![("app-token", "uji".into())],
            isi: None,
        }
    }

    #[test]
    fn hanya_endpoint_create_only_dan_header_tertentu_yang_lolos() {
        for (metode, jalur) in [
            ("GET", "initSession"),
            ("GET", "getFullSession"),
            ("GET", "killSession"),
            ("GET", "ITILCategory/?range=0-9999"),
            ("GET", "Location/?range=0-9999"),
            ("POST", "Ticket/"),
            ("POST", "Document/"),
        ] {
            assert!(izin("glpi", metode, jalur), "{metode} {jalur}");
        }
        for (metode, jalur) in [
            ("GET", "Ticket/"),
            ("GET", "Ticket/12"),
            ("POST", "initSession"),
            ("DELETE", "Ticket/"),
            ("GET", "User/"),
            ("GET", "ITILCategory/?range=0-9999&x=1"),
            ("GET", "../initSession"),
            ("POST", "Document_Item/"),
        ] {
            assert!(!izin("glpi", metode, jalur), "{metode} {jalur}");
        }
        assert!(!izin("lain", "GET", "initSession"));
        let mut p = minta("initSession");
        assert!(valid(&p));
        p.header.push(("cookie", "x".into()));
        assert!(!valid(&p));
        let mut p = minta("initSession");
        p.header[0].1 = "a\r\nX: b".into();
        assert!(!valid(&p));
    }

    #[tokio::test(start_paused = true)]
    async fn permintaan_lewat_tab_user_sendiri_dan_belum_terkirim_tanpa_tab() {
        let j = Arc::new(Jembatan::default());
        // Tanpa tab terbuka, belum terkirim setelah menunggu sebentar.
        assert_eq!(
            j.kirim(2, minta("initSession")).await.unwrap_err(),
            Gagal::BelumTerkirim
        );
        // Tab user lain tidak mengambil permintaan user 2.
        assert!(
            j.ambil(3, Duration::from_millis(10), || true, None)
                .await
                .is_none()
        );
        assert!(
            j.ambil(2, Duration::from_millis(10), || true, None)
                .await
                .is_none()
        );
        let kirim = tokio::spawn({
            let j = j.clone();
            async move { j.kirim(2, minta("initSession")).await }
        });
        tokio::task::yield_now().await;
        assert!(
            j.ambil(3, Duration::from_millis(10), || true, None)
                .await
                .is_none()
        );
        let (id, p) = j
            .ambil(2, Duration::from_secs(1), || true, None)
            .await
            .unwrap();
        assert_eq!(p.jalur, "initSession");
        assert!(!j.jawab(
            3,
            &id,
            Ok(Jawaban {
                status: 200,
                isi: vec![]
            })
        ));
        assert!(j.jawab(
            2,
            &id,
            Ok(Jawaban {
                status: 200,
                isi: b"{}".to_vec()
            })
        ));
        let jawaban = kirim.await.unwrap().unwrap();
        assert_eq!(
            (jawaban.status, jawaban.isi.as_slice()),
            (200, b"{}".as_slice())
        );
        // ID yang sudah dijawab tidak bisa dijawab lagi.
        assert!(!j.jawab(2, &id, Err(Gagal::Putus)));
    }

    #[tokio::test(start_paused = true)]
    async fn tidak_diambil_berarti_belum_terkirim_dan_diambil_tanpa_jawaban_putus() {
        let j = Arc::new(Jembatan::default());
        j.tandai_tab(2);
        assert_eq!(
            j.kirim(2, minta("initSession")).await.unwrap_err(),
            Gagal::BelumTerkirim
        );
        assert!(
            j.antre
                .lock()
                .unwrap()
                .get(&2)
                .is_none_or(VecDeque::is_empty)
        );
        // Diambil tetapi tidak dijawab: putus, dan ID-nya dilupakan.
        j.tandai_tab(2);
        let kirim = tokio::spawn({
            let j = j.clone();
            async move { j.kirim(2, minta("Ticket/")).await }
        });
        tokio::task::yield_now().await;
        let (id, _) = j
            .ambil(2, Duration::from_secs(1), || true, None)
            .await
            .unwrap();
        assert_eq!(kirim.await.unwrap().unwrap_err(), Gagal::Putus);
        assert!(!j.jawab(
            2,
            &id,
            Ok(Jawaban {
                status: 200,
                isi: vec![]
            })
        ));
        // Fetch yang gagal di browser juga putus.
        j.tandai_tab(2);
        let kirim = tokio::spawn({
            let j = j.clone();
            async move { j.kirim(2, minta("Ticket/")).await }
        });
        tokio::task::yield_now().await;
        let (id, _) = j
            .ambil(2, Duration::from_secs(1), || true, None)
            .await
            .unwrap();
        assert!(j.jawab(2, &id, Err(Gagal::Putus)));
        assert_eq!(kirim.await.unwrap().unwrap_err(), Gagal::Putus);
    }

    #[tokio::test(start_paused = true)]
    async fn pekerjaan_yang_memakai_jembatan_membuat_user_sibuk_dan_membangunkan_poll() {
        let j = Arc::new(Jembatan::default());
        assert!(!j.sibuk(2));
        let poll = tokio::spawn({
            let j = j.clone();
            async move { j.ambil(2, Duration::from_secs(20), || true, None).await }
        });
        tokio::task::yield_now().await;
        let pakai = j.pakai(2);
        assert!(j.sibuk(2) && !j.sibuk(3));
        // Poll yang menunggu kembali lebih awal karena statusnya berubah.
        assert!(poll.await.unwrap().is_none());
        drop(pakai);
        assert!(!j.sibuk(2));
    }

    #[tokio::test(start_paused = true)]
    async fn poll_dengan_status_lama_langsung_kembali() {
        let j = Arc::new(Jembatan::default());
        let mulai = tokio::time::Instant::now();
        // Tab mengira sibuk, padahal server sudah tidak: langsung kembali tanpa jam maju.
        assert!(
            j.ambil(2, Duration::from_secs(20), || true, Some(true))
                .await
                .is_none()
        );
        assert_eq!(tokio::time::Instant::now(), mulai);
        // Status sama dengan server: menunggu sampai batas long-poll.
        assert!(
            j.ambil(2, Duration::from_secs(20), || true, Some(false))
                .await
                .is_none()
        );
        assert_eq!(tokio::time::Instant::now() - mulai, Duration::from_secs(20));
    }
    #[tokio::test(start_paused = true)]
    async fn pemanggil_yang_batal_membersihkan_antrean() {
        let j = Arc::new(Jembatan::default());
        j.tandai_tab(2);
        let kirim = tokio::spawn({
            let j = j.clone();
            async move { j.kirim(2, minta("initSession")).await }
        });
        tokio::task::yield_now().await;
        assert_eq!(j.antre.lock().unwrap()[&2].len(), 1);
        kirim.abort();
        let _ = kirim.await;
        assert!(j.antre.lock().unwrap()[&2].is_empty());
        // Yang sudah diambil juga dilupakan.
        let kirim = tokio::spawn({
            let j = j.clone();
            async move { j.kirim(2, minta("initSession")).await }
        });
        tokio::task::yield_now().await;
        let (id, _) = j
            .ambil(2, Duration::from_secs(1), || true, None)
            .await
            .unwrap();
        kirim.abort();
        let _ = kirim.await;
        assert!(!j.jawab(2, &id, Err(Gagal::Putus)));
    }

    #[tokio::test]
    async fn penanda_kering_menolak_permintaan_dan_kedaluwarsa() {
        let dir = std::env::temp_dir().join(format!("app-jembatan-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        let drain = dir.join("draining");
        let kering = dir.join(PENANDA_KERING);
        let j = Arc::new(Jembatan::baru(Some(drain.clone())));
        assert!(!j.kering());
        j.tandai_tab(1);
        let tugas = {
            let j = j.clone();
            tokio::spawn(async move { j.kirim(1, minta("initSession")).await })
        };
        for _ in 0..1000 {
            if j.berjalan() > 0 {
                break;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(j.berjalan(), 1);
        std::fs::write(&kering, "").unwrap();
        assert!(j.kering());
        // Tugas yang belum diambil langsung belum terkirim, tidak menunggu masa ambil.
        j.tolak_antre(1);
        assert_eq!(tugas.await.unwrap().unwrap_err(), Gagal::BelumTerkirim);
        assert_eq!(j.berjalan(), 0);
        assert_eq!(
            j.kirim(1, minta("initSession")).await.unwrap_err(),
            Gagal::BelumTerkirim
        );
        assert_eq!(j.berjalan(), 0);
        // Penanda yang tertinggal dari deploy yang terputus tidak menahan selamanya.
        std::fs::File::options()
            .write(true)
            .open(&kering)
            .unwrap()
            .set_modified(std::time::SystemTime::now() - KERING_MAKS - Duration::from_secs(1))
            .unwrap();
        assert!(!j.kering());
        std::fs::write(&drain, "").unwrap();
        assert!(j.kering());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
