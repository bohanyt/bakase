//! Akun lokal: daftar, masuk, keluar, dan sesi.
//!
//! User mendaftar sendiri lalu menunggu persetujuan admin, karena tanpa
//! server email kepemilikan alamat email tidak bisa diverifikasi.
//! Sesi disimpan di server; cookie hanya membawa token acak, dan database
//! hanya menyimpan hash SHA-256 token itu.

use crate::{
    AppState,
    acl::{AuthUser, Role},
    db::now,
    error::ApiError,
};
use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use axum::{
    Json,
    extract::{FromRequestParts, State},
    http::{StatusCode, request::Parts},
};
use axum_extra::extract::cookie::{Cookie, CookieJar, SameSite};
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

pub const SESSION_COOKIE: &str = "app_session";
/// ID user yang sedang tampil di tab pengirim.
pub(crate) const TAB_USER_HEADER: &str = "x-app-user";
const MIN_PASSWORD: usize = 10;
const MAX_PASSWORD: usize = 200;
const MAX_FAILURES: u32 = 5;
const LOCK_SECS: i64 = 15 * 60;
/// Email, atau perangkat, yang dicatat tiap pembatas sekaligus.
const MAX_TRACKED: usize = 10_000;
/// Batas alamat email di RFC 5321.
const MAX_EMAIL: usize = 254;
/// Satu hitungan Argon2 memakai sekitar 19 MiB. Test berjalan paralel dan berbagi jatah ini.
const ARGON_PARALLEL: usize = if cfg!(test) { 64 } else { 4 };
const ARGON_WAIT: Duration = Duration::from_secs(5);

static ARGON_SLOTS: Semaphore = Semaphore::const_new(ARGON_PARALLEL);

/// Pendaftaran yang menunggu persetujuan admin paling banyak sekian.
pub(crate) const MAX_PENDING: i64 = 200;

// ---------- password ----------

pub fn hash_password(password: &str) -> anyhow::Result<String> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|h| h.to_string())
        .map_err(|e| anyhow::anyhow!("gagal membuat hash password: {e}"))
}

pub fn verify_password(password: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|parsed| {
        Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok()
    })
}

/// Hash pengganti untuk email yang tidak terdaftar, supaya waktu respons
/// tidak membocorkan email mana yang ada.
fn dummy_hash() -> &'static str {
    static HASH: OnceLock<String> = OnceLock::new();
    HASH.get_or_init(|| hash_password("bukan-password-siapa-pun").unwrap_or_default())
}

/// Menjalankan Argon2 di luar worker async, paling banyak `ARGON_PARALLEL` sekaligus.
/// Izin ikut ke closure, jadi tetap terpakai sampai hitungan selesai walau klien putus.
async fn argon<T: Send + 'static>(
    slots: &'static Semaphore,
    job: impl FnOnce() -> T + Send + 'static,
) -> Result<T, ApiError> {
    let permit = tokio::time::timeout(ARGON_WAIT, slots.acquire())
        .await
        .ok()
        .and_then(Result::ok)
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "Server sibuk. Coba lagi sebentar lagi.",
            )
        })?;
    let done = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        job()
    });
    Ok(done.await.map_err(anyhow::Error::from)?)
}

pub async fn hash_blocking(password: String) -> Result<String, ApiError> {
    Ok(argon(&ARGON_SLOTS, move || hash_password(&password)).await??)
}

async fn verify_blocking(password: String, hash: String) -> Result<bool, ApiError> {
    argon(&ARGON_SLOTS, move || verify_password(&password, &hash)).await
}

pub fn validate_password(password: &str) -> Result<(), ApiError> {
    let len = password.chars().count();
    if len < MIN_PASSWORD {
        return Err(ApiError::bad_request(format!(
            "Password minimal {MIN_PASSWORD} karakter."
        )));
    }
    if len > MAX_PASSWORD {
        return Err(ApiError::bad_request("Password terlalu panjang."));
    }
    Ok(())
}

/// Mengembalikan email dalam huruf kecil kalau formatnya benar dan domainnya sesuai.
pub fn normalize_email(email: &str, domain: &str) -> Result<String, ApiError> {
    let email = email.trim().to_lowercase();
    let invalid = || ApiError::bad_request(format!("Pakai email kantor @{domain}."));
    let (local, host) = email.split_once('@').ok_or_else(invalid)?;
    let local_ok = !local.is_empty()
        && local
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._%+-".contains(c));
    if !local_ok || email.len() > MAX_EMAIL || !host.eq_ignore_ascii_case(domain) {
        return Err(invalid());
    }
    Ok(email)
}

/// Mengembalikan nama departemen sesuai penulisan di config, atau error.
pub fn canonical_department(name: &str, allowed: &[String]) -> Result<String, ApiError> {
    allowed
        .iter()
        .find(|d| d.eq_ignore_ascii_case(name.trim()))
        .cloned()
        .ok_or_else(|| ApiError::bad_request("Departemen tidak dikenal."))
}

// ---------- sesi ----------

pub(crate) fn new_token() -> String {
    let mut bytes = [0u8; 32];
    rand::fill(&mut bytes);
    hex::encode(bytes)
}

pub fn token_hash(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

pub(crate) fn session_cookie(token: String, state: &AppState) -> Cookie<'static> {
    Cookie::build((SESSION_COOKIE, token))
        .path("/")
        .http_only(true)
        .same_site(SameSite::Lax)
        .secure(state.auth.secure_cookie)
        .max_age(time_duration(state.auth.session_ttl()))
        .build()
}

fn time_duration(secs: i64) -> time::Duration {
    time::Duration::seconds(secs)
}

/// Membuat sesi hanya kalau password yang tadi diverifikasi masih berlaku dan
/// akun masih aktif. Verifikasi Argon2 berjalan di luar database, jadi reset
/// password oleh admin bisa terjadi di antaranya.
pub(crate) async fn create_session(
    state: &AppState,
    user_id: i64,
    verified_hash: String,
) -> Result<Option<String>, ApiError> {
    let token = new_token();
    let hash = token_hash(&token);
    let ttl = state.auth.session_ttl();
    let admins_only = state.auth.microsoft_full();
    let created = state
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            let created =
                insert_session(&tx, &hash, user_id, ttl, Some(&verified_hash), admins_only)?;
            tx.commit()?;
            Ok(created)
        })
        .await?;
    Ok(created.then_some(token))
}

pub(crate) fn insert_session(
    tx: &rusqlite::Transaction<'_>,
    hash: &str,
    user_id: i64,
    ttl: i64,
    password: Option<&str>,
    admins_only: bool,
) -> rusqlite::Result<bool> {
    let now = now();
    tx.execute("DELETE FROM sessions WHERE expires_at <= ?1", [now])?;
    let n = tx.execute(
        "INSERT INTO sessions (token_hash, user_id, created_at, expires_at)
         SELECT ?1, id, ?3, ?4 FROM users
         WHERE id = ?2 AND status = 'active' AND (?5 IS NULL OR password_hash = ?5)
           AND (NOT ?6 OR role = 'admin')",
        params![hash, user_id, now, now + ttl, password, admins_only],
    )?;
    Ok(n == 1)
}

/// Larangan impor yang menutup grant Big Five. Dipakai bersama oleh `BIG_FIVE_SESSION` dan
/// `BIG_FIVE_ACCOUNT` supaya aturannya tidak berbeda; membutuhkan alias `p` (email utama) dan `u`.
macro_rules! big_five_bans {
    () => {
        "SELECT 1 FROM imported_access_bans b WHERE b.email IN (p.email, u.email)
          UNION ALL
          SELECT 1 FROM microsoft_addresses a JOIN imported_access_bans b ON b.email = a.email
          WHERE a.user_id = u.id"
    };
}

const BIG_FIVE_SESSION: &str = concat!(
    "EXISTS (
    SELECT 1 FROM microsoft_identities i
    JOIN microsoft_primary_emails p ON p.user_id = i.user_id
    JOIN big_five_grants g ON g.email = p.email
    WHERE i.user_id = u.id AND i.tenant_id = s.microsoft_tenant AND i.object_id = s.microsoft_oid
      AND p.email = s.microsoft_email
      AND s.microsoft_verified_emails IS NOT NULL
      AND NOT EXISTS (
          SELECT 1 FROM json_each(s.microsoft_verified_emails) e
          JOIN imported_access_bans b ON b.email = e.value
          UNION ALL
          ",
    big_five_bans!(),
    "
      )
)"
);

/// Departemen user untuk sesi, dibaca lewat `access::current_departments`. Label Big Five tidak
/// pernah menjadi departemen; aksesnya hanya dari grant ARCHIVE (`BIG_FIVE_SESSION`).
fn session_departments(row: &rusqlite::Row<'_>, column: usize) -> rusqlite::Result<Vec<String>> {
    Ok(crate::access::current_departments(crate::access::from_row(
        row, column,
    )?))
}

/// Grant Big Five yang tercatat untuk akun, tanpa syarat sesi. Hanya untuk tampilan admin;
/// akses tetap memakai `BIG_FIVE_SESSION`.
pub(crate) const BIG_FIVE_ACCOUNT: &str = concat!(
    "EXISTS (
    SELECT 1 FROM microsoft_primary_emails p
    JOIN big_five_grants g ON g.email = p.email
    WHERE p.user_id = u.id
      AND NOT EXISTS (
          ",
    big_five_bans!(),
    "
      )
)"
);

/// Mencari user aktif pemilik token. Masa sesi diperpanjang kalau sudah lewat
/// separuh, tetapi tidak melewati umur maksimum sejak masuk; nilai kedua bernilai
/// `true` kalau perpanjangan itu terjadi.
pub(crate) async fn session_user(
    state: &AppState,
    token: &str,
) -> Result<(Option<AuthUser>, bool), ApiError> {
    let hash = token_hash(token);
    let ttl = state.auth.session_ttl();
    let max_age = state.auth.session_max_age();
    let user = state
        .db
        .call(move |c| {
            let now = now();
            let row = c
                .query_row(
                    &format!(
                        "SELECT u.id, u.email, u.name, u.departments, u.role, s.expires_at, {BIG_FIVE_SESSION}, s.created_at + ?3
                     FROM sessions s JOIN users_with_access u ON u.id = s.user_id
                     WHERE s.token_hash = ?1 AND s.expires_at > ?2 AND u.status = 'active'"
                    ),
                    params![hash, now, max_age],
                    |r| {
                        Ok((
                            AuthUser {
                                id: r.get(0)?,
                                email: r.get(1)?,
                                name: r.get(2)?,
                                departments: session_departments(r, 3)?,
                                big_five: r.get(6)?,
                                role: Role::parse(&r.get::<_, String>(4)?).unwrap_or(Role::User),
                            },
                            r.get::<_, i64>(5)?,
                            r.get::<_, i64>(7)?,
                        ))
                    },
                )
                .optional()?;
            let mut extended = false;
            // Batas `created_at + umur maksimum` membuat sesi tetap berakhir walaupun dipakai
            // setiap hari. Setelah mencapai batas itu tidak ada lagi perpanjangan.
            if let Some((_, expires_at, cap)) = &row {
                let renewed = (now + ttl).min(*cap);
                if expires_at - now < ttl / 2 && renewed > *expires_at {
                    extended = c.execute(
                        "UPDATE sessions SET expires_at = ?1 WHERE token_hash = ?2 AND expires_at < ?1",
                        params![renewed, hash],
                    )? == 1;
                }
            }
            Ok((row.map(|(u, ..)| u), extended))
        })
        .await?;
    Ok(user)
}

/// Hash token sesi dari cookie, untuk memeriksa lagi sesinya di tengah giliran.
pub struct SessionHash(pub String);

impl FromRequestParts<Arc<AppState>> for SessionHash {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        _: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        CookieJar::from_headers(&parts.headers)
            .get(SESSION_COOKIE)
            .map(|c| Self(token_hash(c.value())))
            .ok_or_else(ApiError::unauthorized)
    }
}

/// Sesi masih berlaku dan hak akses user belum berubah sejak `user` dibaca. Membaca database
/// bersama, jadi perubahan lewat slot lain ikut terlihat.
pub async fn access_unchanged(
    db: &crate::db::Db,
    user: &AuthUser,
    session: &str,
) -> anyhow::Result<bool> {
    let (id, session) = (user.id, session.to_string());
    let current = db
        .call(move |c| {
            Ok(c.query_row(
                &format!(
                    "SELECT u.departments, u.role, {BIG_FIVE_SESSION}
                 FROM sessions s JOIN users_with_access u ON u.id = s.user_id
                 WHERE s.token_hash = ?1 AND s.expires_at > ?2 AND u.id = ?3 AND u.status = 'active'"
                ),
                params![session, now(), id],
                |r| {
                    Ok((
                        session_departments(r, 0)?,
                        Role::parse(&r.get::<_, String>(1)?).unwrap_or(Role::User),
                        r.get::<_, bool>(2)?,
                    ))
                },
            )
            .optional()?)
        })
        .await?;
    Ok(current.is_some_and(|(departments, role, big_five)| {
        departments == user.departments && role == user.role && big_five == user.big_five
    }))
}

/// Tempat extractor `AuthUser` menitipkan token yang sesinya baru diperpanjang,
/// supaya middleware `refresh_session_cookie` mengirim ulang cookie-nya.
#[derive(Clone, Default)]
struct CookieRefresh(Arc<Mutex<Option<String>>>);

impl FromRequestParts<Arc<AppState>> for AuthUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let jar = CookieJar::from_headers(&parts.headers);
        let token = jar
            .get(SESSION_COOKIE)
            .map(|c| c.value().to_string())
            .ok_or_else(ApiError::unauthorized)?;
        let (user, extended) = session_user(state, &token).await?;
        let user = user.ok_or_else(ApiError::unauthorized)?;
        if let Some(seen) = parts.extensions.get::<crate::request_log::SeenUser>() {
            seen.set(user.id);
        }
        // Cookie dipakai bersama semua tab. Tab yang masih menampilkan akun lain tidak boleh
        // menulis ke akun yang baru masuk.
        if let Some(expected) = parts.headers.get(TAB_USER_HEADER)
            && expected.to_str().ok().and_then(|id| id.parse().ok()) != Some(user.id)
        {
            return Err(ApiError::new(
                StatusCode::CONFLICT,
                "Akun di tab ini sudah berganti. Muat ulang halaman.",
            ));
        }
        if extended
            && let Some(slot) = parts.extensions.get::<CookieRefresh>()
            && let Ok(mut slot) = slot.0.lock()
        {
            *slot = Some(token);
        }
        Ok(user)
    }
}

/// User aktif dengan role admin.
pub struct AdminUser(pub AuthUser);

impl FromRequestParts<Arc<AppState>> for AdminUser {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, Self::Rejection> {
        let user = AuthUser::from_request_parts(parts, state).await?;
        if user.role != Role::Admin {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "Halaman ini khusus admin.",
            ));
        }
        Ok(AdminUser(user))
    }
}

// ---------- batas percobaan masuk ----------

#[derive(Default)]
pub struct LoginLimiter {
    attempts: Mutex<HashMap<String, (u32, i64)>>,
    logins: Mutex<Buckets>,
    registrations: Mutex<Buckets>,
    microsoft_starts: Mutex<Buckets>,
    rates: Rates,
}

/// Token bucket: `burst` percobaan sekaligus, lalu terisi `per_minute` per menit.
#[derive(Clone, Copy)]
struct Rate {
    burst: f64,
    per_minute: f64,
}

/// Jatah per perangkat dan jatah semua perangkat, dicek sebelum database dan Argon2, supaya
/// alamat email yang berganti-ganti tidak bisa menyibukkan slot Argon2 atau memenuhi antrean
/// pendaftaran. Masuk dan daftar punya jatah sendiri-sendiri.
///
/// Satu "perangkat" adalah satu alamat klien. Klien di belakang NAT atau proxy
/// bisa tiba dari alamat yang sama, jadi jatah per perangkat harus cukup untuk banyak orang
/// sekaligus. Tebakan password untuk satu akun tetap ditahan `MAX_FAILURES`.
#[derive(Clone, Copy)]
struct Rates {
    login: Rate,
    /// Di bawah kemampuan empat slot Argon2, tetapi jauh di atas pemakaian kantor, supaya
    /// beberapa perangkat yang membanjir tidak mengunci semua orang.
    login_total: Rate,
    /// Cukup untuk beberapa orang di alamat yang sama, tetapi satu alamat tetap butuh hampir
    /// sehari untuk memenuhi `MAX_PENDING`.
    register: Rate,
    register_total: Rate,
    /// Mulai login Microsoft menulis satu baris `microsoft_flows` yang hidup 10 menit dan bisa
    /// memanggil Microsoft untuk kunci token, tanpa login. Jatahnya sendiri dan longgar, supaya
    /// banyak orang di balik satu alamat tetap bisa masuk di jam sibuk, tetapi banjir tertahan.
    microsoft: Rate,
    microsoft_total: Rate,
}

impl Default for Rates {
    fn default() -> Self {
        let rate = |burst, per_minute| Rate { burst, per_minute };
        Self {
            login: rate(60.0, 30.0),
            login_total: rate(600.0, 600.0),
            register: rate(10.0, 10.0 / 60.0),
            register_total: rate(60.0, 1.0),
            microsoft: rate(300.0, 120.0),
            microsoft_total: rate(600.0, 600.0),
        }
    }
}

impl Rate {
    /// Isi bucket pada `now`. Bucket yang belum pernah dipakai penuh.
    fn level(self, bucket: Option<(f64, f64)>, now: f64) -> f64 {
        bucket.map_or(self.burst, |(tokens, at)| {
            (tokens + (now - at).max(0.0) * self.per_minute / 60.0).min(self.burst)
        })
    }

    /// Detik sampai satu percobaan tersedia lagi.
    fn wait(self, level: f64) -> u64 {
        ((1.0 - level) * 60.0 / self.per_minute).ceil().max(1.0) as u64
    }
}

#[derive(Debug, PartialEq)]
enum Throttle {
    Source(u64),
    Total(u64),
}

/// Isi bucket total dan per perangkat: (sisa, detik terakhir dipakai).
#[derive(Default)]
struct Buckets {
    total: Option<(f64, f64)>,
    sources: HashMap<String, (f64, f64)>,
}

impl Buckets {
    fn take(
        &mut self,
        source: &str,
        now: f64,
        per_source: Rate,
        total: Rate,
    ) -> Result<(), Throttle> {
        let own = per_source.level(self.sources.get(source).copied(), now);
        if own < 1.0 {
            return Err(Throttle::Source(per_source.wait(own)));
        }
        let all = total.level(self.total, now);
        if all < 1.0 {
            return Err(Throttle::Total(total.wait(all)));
        }
        self.total = Some((all - 1.0, now));
        if self.sources.len() >= MAX_TRACKED && !self.sources.contains_key(source) {
            // Perangkat yang jatahnya sudah penuh lagi tidak perlu diingat.
            self.sources
                .retain(|_, bucket| per_source.level(Some(*bucket), now) < per_source.burst);
        }
        // Kalau masih penuh, perangkat baru hanya dibatasi jatah total.
        if self.sources.len() < MAX_TRACKED || self.sources.contains_key(source) {
            self.sources.insert(source.to_string(), (own - 1.0, now));
        }
        Ok(())
    }
}

/// Detik monoton sejak pembatas pertama dipakai.
fn clock() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

impl LoginLimiter {
    /// Pembatas tanpa jatah per perangkat, untuk test yang tidak menguji jatah itu.
    #[cfg(test)]
    pub(crate) fn unlimited() -> Self {
        let open = Rate {
            burst: 1e9,
            per_minute: 1e9,
        };
        Self {
            rates: Rates {
                login: open,
                login_total: open,
                register: open,
                register_total: open,
                microsoft: open,
                microsoft_total: open,
            },
            ..Self::default()
        }
    }

    /// Memakai satu jatah perangkat dan satu jatah total untuk percobaan masuk.
    fn take_login(&self, device: &str) -> Result<(), ApiError> {
        Self::take(
            &self.logins,
            device,
            self.rates.login,
            self.rates.login_total,
        )
    }

    /// Memakai satu jatah perangkat dan satu jatah total untuk mulai login Microsoft.
    pub(crate) fn take_microsoft_start(&self, device: &str) -> Result<(), ApiError> {
        let rates = &self.rates;
        Self::take(
            &self.microsoft_starts,
            device,
            rates.microsoft,
            rates.microsoft_total,
        )
    }

    /// Memakai satu jatah perangkat dan satu jatah total untuk pendaftaran.
    fn take_registration(&self, device: &str) -> Result<(), ApiError> {
        let rates = &self.rates;
        Self::take(
            &self.registrations,
            device,
            rates.register,
            rates.register_total,
        )
    }

    fn take(
        buckets: &Mutex<Buckets>,
        device: &str,
        per_source: Rate,
        total: Rate,
    ) -> Result<(), ApiError> {
        let taken = match buckets.lock() {
            Ok(mut buckets) => buckets.take(device, clock(), per_source, total),
            Err(_) => Err(Throttle::Total(60)),
        };
        taken.map_err(|throttle| match throttle {
            Throttle::Source(secs) => ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                format!(
                    "Terlalu banyak percobaan dari perangkat ini. Coba lagi dalam {}.",
                    if secs < 120 {
                        format!("{secs} detik")
                    } else {
                        format!("{} menit", secs.div_ceil(60))
                    }
                ),
            ),
            Throttle::Total(_) => ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "Server sedang menerima terlalu banyak percobaan. Coba lagi sebentar lagi.",
            ),
        })
    }

    /// Memesan satu percobaan sebelum password diverifikasi. Pemeriksaan dan
    /// penambahan terjadi dalam satu kunci, jadi request paralel tidak bisa
    /// melewati batas. Mengembalikan detik tersisa kalau email ini dikunci.
    fn try_reserve(&self, email: &str) -> Result<(), i64> {
        let Ok(mut map) = self.attempts.lock() else {
            return Err(LOCK_SECS);
        };
        let now = now();
        map.retain(|_, (_, since)| now - *since < LOCK_SECS);
        // Saat penuh, yang belum terkunci dan paling lama dikeluarkan dulu, supaya banjir email
        // palsu tidak membuka kunci. Menolak email baru akan mengunci semua orang.
        if map.len() >= MAX_TRACKED
            && !map.contains_key(email)
            && let Some(oldest) = map
                .iter()
                .min_by_key(|(_, (failures, since))| (*failures >= MAX_FAILURES, *since))
                .map(|(email, _)| email.clone())
        {
            map.remove(&oldest);
        }
        let entry = map.entry(email.to_string()).or_insert((0, now));
        if entry.0 >= MAX_FAILURES {
            return Err(entry.1 + LOCK_SECS - now);
        }
        entry.0 += 1;
        Ok(())
    }

    /// Percobaan yang tidak sempat diverifikasi bukan kesalahan user.
    fn refund(&self, email: &str) {
        if let Ok(mut map) = self.attempts.lock()
            && let Some((failures, _)) = map.get_mut(email)
        {
            *failures = failures.saturating_sub(1);
        }
    }

    fn success(&self, email: &str) {
        if let Ok(mut map) = self.attempts.lock() {
            map.remove(email);
        }
    }
}

/// Alamat perangkat pengirim request, sama seperti pembatas pertanyaan tanpa login.
pub struct Device(pub(crate) String);

impl<S: Send + Sync> FromRequestParts<S> for Device {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        let peer = parts
            .extensions
            .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
            .map(|info| info.0);
        Ok(Device(crate::guest::device_key(peer, &parts.headers)))
    }
}

// ---------- handler ----------

#[derive(Serialize)]
pub struct Options {
    email_domain: String,
    departments: Vec<String>,
    /// Pertanyaan tanpa login di halaman masuk aktif.
    guest: bool,
    /// Nomor WhatsApp IT untuk tombol bantuan, kalau diatur.
    support_whatsapp: Option<String>,
    /// ID extension Edge Bakase yang sah. Web di panel extension hanya menjawab induk ini.
    extension_ids: Vec<String>,
    extension_version: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    microsoft: Option<&'static str>,
}

pub async fn options(State(state): State<Arc<AppState>>) -> Json<Options> {
    Json(Options {
        email_domain: state.auth.email_domain.clone(),
        departments: state.auth.departments.clone(),
        guest: state.guest.enabled,
        support_whatsapp: state.support_whatsapp.clone(),
        extension_ids: state
            .auth
            .extension_ids
            .iter()
            .filter(|id| crate::valid_extension_id(id))
            .cloned()
            .collect(),
        extension_version: crate::extension::version(),
        microsoft: state
            .auth
            .microsoft
            .as_ref()
            .filter(|m| m.enabled)
            .map(|m| if m.pilot.is_empty() { "full" } else { "pilot" }),
    })
}

#[derive(Deserialize)]
pub struct RegisterRequest {
    name: String,
    email: String,
    password: String,
    #[serde(default)]
    department: Option<String>,
}

pub async fn register(
    State(state): State<Arc<AppState>>,
    Device(device): Device,
    Json(req): Json<RegisterRequest>,
) -> Result<(StatusCode, Json<serde_json::Value>), ApiError> {
    if state.auth.microsoft_full() {
        return Err(ApiError::new(
            StatusCode::FORBIDDEN,
            "Gunakan akun Microsoft kantor.",
        ));
    }
    state.limiter.take_registration(&device)?;
    let name = req.name.trim().to_string();
    if !(2..=100).contains(&name.chars().count()) {
        return Err(ApiError::bad_request("Isi nama lengkap."));
    }
    let email = normalize_email(&req.email, &state.auth.email_domain)?;
    validate_password(&req.password)?;
    let department = match req.department.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(d) => Some(canonical_department(d, &state.auth.departments)?),
    };
    // Antrean persetujuan yang penuh ditolak sebelum Argon2, lalu dicek lagi saat menyimpan.
    if state.db.call(|c| Ok(pending_full(c)?)).await? {
        return Err(registration_full());
    }
    let hash = hash_blocking(req.password).await?;

    // Jawaban sama untuk email baru maupun yang sudah terdaftar, supaya halaman
    // daftar tidak bisa dipakai menebak siapa yang punya akun. Akun lama tidak diubah.
    // Pengecualian yang diterima: tepat di batas antrean, pendaftaran berikutnya ditolak
    // hanya kalau alamat sebelumnya memang baru.
    let saved = state
        .db
        .call(move |c| {
            if pending_full(c)? {
                return Ok(false);
            }
            c.execute(
                "INSERT INTO users (email, name, password_hash, requested_department, created_at)
                 SELECT ?1, ?2, ?3, ?4, ?5
                 WHERE NOT EXISTS (SELECT 1 FROM microsoft_addresses WHERE email = ?1)
                 ON CONFLICT(email) DO NOTHING",
                params![email, name, hash, department, now()],
            )?;
            Ok(true)
        })
        .await?;
    if !saved {
        return Err(registration_full());
    }
    Ok((
        StatusCode::CREATED,
        Json(serde_json::json!({ "message": REGISTER_MESSAGE })),
    ))
}

fn pending_full(c: &rusqlite::Connection) -> rusqlite::Result<bool> {
    let pending: i64 = c.query_row(
        "SELECT count(*) FROM users WHERE status = 'pending'",
        [],
        |r| r.get(0),
    )?;
    Ok(pending >= MAX_PENDING)
}

fn registration_full() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "Pendaftaran sedang penuh. Hubungi IT.",
    )
}

const REGISTER_MESSAGE: &str = "Pendaftaran terkirim. Kamu bisa masuk setelah disetujui admin. \
Kalau email ini sudah punya akun, pakai akun itu atau minta admin mereset password.";

#[derive(Deserialize)]
pub struct LoginRequest {
    email: String,
    password: String,
}

pub async fn login(
    State(state): State<Arc<AppState>>,
    Device(device): Device,
    jar: CookieJar,
    Json(req): Json<LoginRequest>,
) -> Result<(CookieJar, Json<UserResponse>), ApiError> {
    state.limiter.take_login(&device)?;
    // Alamat yang tidak mungkin punya akun ditolak sebelum dicatat dan sebelum Argon2.
    let email =
        normalize_email(&req.email, &state.auth.email_domain).map_err(|_| wrong_credentials())?;
    let admins_only = state.auth.microsoft_full();
    if let Err(secs) = state.limiter.try_reserve(&email) {
        return Err(ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            format!(
                "Terlalu banyak percobaan. Coba lagi dalam {} menit.",
                (secs + 59) / 60
            ),
        ));
    }

    let lookup = email.clone();
    let row = state
        .db
        .call(move |c| {
            Ok(c.query_row(
                "SELECT id, email, name, departments, role, status, password_hash FROM users_with_access WHERE email = ?1",
                params![lookup],
                |r| {
                    Ok((
                        AuthUser {
                            id: r.get(0)?,
                            email: r.get(1)?,
                            name: r.get(2)?,
                            departments: session_departments(r, 3)?,
                            // Big Five hanya berlaku di sesi Microsoft, bukan sesi password.
                            big_five: false,
                            role: Role::parse(&r.get::<_, String>(4)?).unwrap_or(Role::User),
                        },
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                    ))
                },
            )
            .optional()?)
        })
        .await?;

    let hash = row
        .as_ref()
        .filter(|(user, _, hash)| !hash.is_empty() && (!admins_only || user.role == Role::Admin))
        .map(|(_, _, h)| h.clone())
        .unwrap_or_else(|| dummy_hash().to_string());
    let ok = match verify_blocking(req.password, hash).await {
        Ok(ok) => ok,
        Err(busy) => {
            state.limiter.refund(&email);
            return Err(busy);
        }
    };
    let Some((user, status, verified_hash)) = row.filter(|(user, _, hash)| {
        ok && !hash.is_empty() && (!admins_only || user.role == Role::Admin)
    }) else {
        return Err(wrong_credentials());
    };
    state.limiter.success(&email);

    match status.as_str() {
        "active" => {}
        "pending" => {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "Akun belum disetujui admin.",
            ));
        }
        _ => {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "Akun dinonaktifkan. Hubungi admin.",
            ));
        }
    }

    let Some(token) = create_session(&state, user.id, verified_hash).await? else {
        // Password atau status berubah selagi diverifikasi.
        return Err(wrong_credentials());
    };
    Ok((
        jar.add(session_cookie(token, &state)),
        Json(UserResponse::new(user, &state)),
    ))
}

fn wrong_credentials() -> ApiError {
    ApiError::new(StatusCode::UNAUTHORIZED, "Email atau password salah.")
}

pub async fn logout(
    State(state): State<Arc<AppState>>,
    jar: CookieJar,
    Json(_): Json<serde_json::Value>,
) -> Result<(CookieJar, StatusCode), ApiError> {
    if let Some(c) = jar.get(SESSION_COOKIE) {
        let hash = token_hash(c.value());
        state
            .db
            .call(move |c| {
                c.execute("DELETE FROM sessions WHERE token_hash = ?1", params![hash])?;
                Ok(())
            })
            .await?;
    }
    Ok((
        jar.remove(Cookie::build(SESSION_COOKIE).path("/")),
        StatusCode::NO_CONTENT,
    ))
}

#[derive(Serialize)]
pub struct UserResponse {
    #[serde(flatten)]
    user: AuthUser,
    department: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    microsoft_secret_days: Option<i64>,
}

impl UserResponse {
    fn new(user: AuthUser, state: &AppState) -> Self {
        let microsoft_secret_days = state
            .auth
            .microsoft
            .as_ref()
            .filter(|m| m.enabled && user.role == Role::Admin)
            .and_then(|m| m.expiry_warning(time::OffsetDateTime::now_utc().date()));
        Self {
            department: user.departments.first().cloned(),
            user,
            microsoft_secret_days,
        }
    }
}

pub async fn me(State(state): State<Arc<AppState>>, user: AuthUser) -> Json<UserResponse> {
    Json(UserResponse::new(user, &state))
}

#[derive(Deserialize)]
pub struct ChangePasswordRequest {
    current: String,
    new: String,
}

pub async fn change_password(
    State(state): State<Arc<AppState>>,
    user: AuthUser,
    jar: CookieJar,
    Json(req): Json<ChangePasswordRequest>,
) -> Result<StatusCode, ApiError> {
    validate_password(&req.new)?;
    let id = user.id;
    let current_hash = state
        .db
        .call(move |c| {
            Ok(c.query_row(
                "SELECT password_hash FROM users WHERE id = ?1",
                params![id],
                |r| r.get::<_, String>(0),
            )?)
        })
        .await?;
    if !verify_blocking(req.current, current_hash.clone()).await? {
        return Err(ApiError::bad_request("Password lama salah."));
    }
    let new_hash = hash_blocking(req.new).await?;
    let keep = jar
        .get(SESSION_COOKIE)
        .map(|c| token_hash(c.value()))
        .unwrap_or_default();
    let changed = state
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            // Hanya kalau password belum diganti orang lain (misalnya reset admin)
            // dan sesi ini masih berlaku selama hash dihitung.
            let n = tx.execute(
                "UPDATE users SET password_hash = ?1
                 WHERE id = ?2 AND password_hash = ?3 AND status = 'active'
                   AND EXISTS (SELECT 1 FROM sessions
                               WHERE token_hash = ?4 AND user_id = ?2 AND expires_at > ?5)",
                params![new_hash, id, current_hash, keep, now()],
            )?;
            if n == 1 {
                // Sesi di perangkat lain ikut keluar.
                tx.execute(
                    "DELETE FROM sessions WHERE user_id = ?1 AND token_hash <> ?2",
                    params![id, keep],
                )?;
            }
            tx.commit()?;
            Ok(n == 1)
        })
        .await?;
    if !changed {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            "Password atau sesimu berubah selagi diproses. Masuk lagi lalu coba ulang.",
        ));
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Menolak request yang mengubah data kalau datang dari origin lain. SameSite=Lax
/// masih mengirim cookie dari port atau subdomain lain yang dianggap same-site.
pub async fn reject_cross_origin(
    req: axum::extract::Request,
    next: axum::middleware::Next,
) -> Result<axum::response::Response, ApiError> {
    use axum::http::{Method, header};
    let mutating = !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if mutating && let Some(origin) = req.headers().get(header::ORIGIN) {
        let host = req
            .headers()
            .get(header::HOST)
            .and_then(|h| h.to_str().ok());
        let same = origin
            .to_str()
            .ok()
            .zip(host)
            .is_some_and(|(o, h)| same_origin(o, h));
        if !same {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "Permintaan dari situs lain ditolak.",
            ));
        }
    }
    Ok(next.run(req).await)
}

/// Membandingkan header `Origin` dengan `Host`: nama host (tanpa beda huruf
/// besar/kecil) dan port efektif. Port kosong berarti port bawaan skema origin.
fn same_origin(origin: &str, host: &str) -> bool {
    let Some((scheme, authority)) = origin.split_once("://") else {
        return false;
    };
    let default_port = match scheme.to_ascii_lowercase().as_str() {
        "http" => 80,
        "https" => 443,
        _ => return false,
    };
    // Origin dan Host hanya berisi host[:port]. Userinfo, path, query, fragment,
    // dan spasi berarti header itu bukan bentuk yang sah.
    let parse = |s: &str| -> Option<(String, u16)> {
        if s.is_empty() || s.contains(['@', '/', '?', '#', ' ', '\\']) {
            return None;
        }
        let (name, port) = if let Some(rest) = s.strip_prefix('[') {
            let (name, after) = rest.split_once(']')?;
            let port = match after {
                "" => None,
                p => Some(p.strip_prefix(':')?),
            };
            (format!("[{name}]"), port)
        } else {
            match s.rsplit_once(':') {
                Some((name, port)) => (name.to_string(), Some(port)),
                None => (s.to_string(), None),
            }
        };
        let port = match port {
            Some(p) if !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()) => p.parse().ok()?,
            Some(_) => return None,
            None => default_port,
        };
        // Titik dua di luar kurung siku berarti ada lebih dari satu port.
        let valid_name = name.starts_with('[') || (!name.is_empty() && !name.contains(':'));
        valid_name.then(|| (name.to_ascii_lowercase(), port))
    };
    matches!((parse(authority), parse(host)), (Some(a), Some(b)) if a == b)
}

/// Mengirim ulang cookie sesi dengan masa berlaku baru saat sesi di server baru
/// saja diperpanjang. Hanya token yang sudah divalidasi extractor `AuthUser`
/// yang dikirim ulang, jadi token palsu atau yang sudah dicabut tidak pernah
/// diperpanjang di browser.
pub async fn refresh_session_cookie(
    State(state): State<Arc<AppState>>,
    mut req: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::http::header;
    let slot = CookieRefresh::default();
    req.extensions_mut().insert(slot.clone());
    let mut res = next.run(req).await;
    let token = slot.0.lock().ok().and_then(|mut s| s.take());
    // Juga untuk respons gagal: sesinya sah dan sudah diperpanjang di database,
    // jadi cookie harus ikut supaya keduanya tetap sinkron.
    if let Some(token) = token
        && !res.headers().contains_key(header::SET_COOKIE)
        && let Ok(value) = session_cookie(token, &state).to_string().parse()
    {
        res.headers_mut().append(header::SET_COOKIE, value);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_rules() {
        let d = "example.com";
        assert_eq!(
            normalize_email(" Alex.S@example.com ", d).unwrap(),
            "alex.s@example.com"
        );
        for bad in [
            "alex@example.net",
            "alex",
            "@example.com",
            "demo user@example.com",
            "alex@example.com.evil.com",
            "a@b@example.com",
        ] {
            assert!(normalize_email(bad, d).is_err(), "{bad} seharusnya ditolak");
        }
        let host = "@example.com";
        let longest = "a".repeat(MAX_EMAIL - host.len());
        assert!(normalize_email(&format!("{longest}{host}"), d).is_ok());
        assert!(normalize_email(&format!("{longest}a{host}"), d).is_err());
    }

    #[test]
    fn password_hash_roundtrip() {
        let h = hash_password("rahasia-panjang-123").unwrap();
        assert!(verify_password("rahasia-panjang-123", &h));
        assert!(!verify_password("salah", &h));
        assert!(!verify_password("apa saja", "bukan-hash"));
    }

    #[test]
    fn department_must_be_listed() {
        let allowed = vec!["Umum".to_string(), "Review".to_string()];
        assert_eq!(
            canonical_department(" review ", &allowed).unwrap(),
            "Review"
        );
        assert!(canonical_department("Keuangan", &allowed).is_err());
    }

    #[test]
    fn origin_matches_host() {
        let ok = [
            ("http://hub.local", "hub.local"),
            ("http://hub.local", "hub.local:80"),
            ("https://hub.local", "hub.local:443"),
            ("http://HUB.local:8100", "hub.local:8100"),
            ("http://localhost:5173", "localhost:5173"),
            ("http://[::1]:8100", "[::1]:8100"),
            ("http://192.0.2.200:8100", "192.0.2.200:8100"),
        ];
        for (o, h) in ok {
            assert!(same_origin(o, h), "{o} seharusnya sama dengan {h}");
        }
        let bad = [
            ("http://hub.local:9000", "hub.local:8100"),
            ("http://evil.local", "hub.local"),
            ("https://hub.local", "hub.local:80"),
            ("null", "hub.local"),
            ("file://hub.local", "hub.local"),
            ("http://", "hub.local"),
            ("http://localhost:5173", "127.0.0.1:8100"),
            ("http://[::1]@evil.local", "[::1]"),
            ("http://[::1]/tail", "[::1]"),
            ("http://[::1]?x=evil", "[::1]"),
            ("http://[::1]x", "[::1]"),
            ("http://user@hub.local", "hub.local"),
            ("http://hub.local/path", "hub.local"),
            ("http://hub.local:+80", "hub.local:80"),
            ("http://hub.local:", "hub.local:80"),
            ("http://a:b:80", "a:b:80"),
        ];
        for (o, h) in bad {
            assert!(!same_origin(o, h), "{o} seharusnya beda dengan {h}");
        }
    }

    #[test]
    fn source_buckets_limit_each_device_and_all_devices() {
        let one = Rate {
            burst: 2.0,
            per_minute: 60.0,
        };
        let all = Rate {
            burst: 3.0,
            per_minute: 6.0,
        };
        let mut b = Buckets::default();
        assert_eq!(b.take("10.0.0.1", 0.0, one, all), Ok(()));
        assert_eq!(b.take("10.0.0.1", 0.0, one, all), Ok(()));
        assert_eq!(b.take("10.0.0.1", 0.0, one, all), Err(Throttle::Source(1)));
        // Perangkat yang ditolak tidak memakai jatah total.
        assert_eq!(b.take("10.0.0.2", 0.0, one, all), Ok(()));
        assert_eq!(b.take("10.0.0.3", 0.0, one, all), Err(Throttle::Total(10)));
        // Satu detik mengisi satu jatah perangkat, tetapi jatah total baru terisi setelah 10 detik.
        assert_eq!(b.take("10.0.0.1", 1.0, one, all), Err(Throttle::Total(9)));
        assert_eq!(b.take("10.0.0.3", 10.0, one, all), Ok(()));
    }

    #[test]
    fn source_buckets_stay_bounded() {
        let one = Rate {
            burst: 1.0,
            per_minute: 60.0,
        };
        let all = Rate {
            burst: 1e9,
            per_minute: 1e9,
        };
        let mut b = Buckets::default();
        for i in 0..MAX_TRACKED {
            assert_eq!(b.take(&format!("d{i}"), 0.0, one, all), Ok(()));
        }
        // Semua perangkat masih tertahan: perangkat baru hanya dibatasi jatah total.
        assert_eq!(b.take("baru", 0.0, one, all), Ok(()));
        assert_eq!(b.sources.len(), MAX_TRACKED);
        assert_eq!(b.take("d0", 0.5, one, all), Err(Throttle::Source(1)));
        // Setelah jatahnya penuh lagi, perangkat lama dilupakan dan yang baru dicatat.
        assert_eq!(b.take("baru", 2.0, one, all), Ok(()));
        assert_eq!(b.sources.len(), 1);
        assert_eq!(b.take("baru", 2.0, one, all), Err(Throttle::Source(1)));
    }

    #[test]
    fn microsoft_start_has_its_own_device_quota() {
        let l = LoginLimiter::default();
        for _ in 0..300 {
            assert!(l.take_microsoft_start("192.0.2.1").is_ok());
        }
        let err = l.take_microsoft_start("192.0.2.1").unwrap_err();
        assert_eq!(
            axum::response::IntoResponse::into_response(err).status(),
            StatusCode::TOO_MANY_REQUESTS
        );
        assert!(
            l.take_microsoft_start("192.0.2.2").is_ok(),
            "perangkat lain tidak ikut"
        );
        assert!(
            l.take_login("192.0.2.1").is_ok(),
            "jatah masuk password terpisah"
        );
    }

    #[test]
    fn limiter_reserves_before_verifying() {
        let l = LoginLimiter::default();
        for _ in 0..MAX_FAILURES {
            assert!(l.try_reserve("a@example.com").is_ok());
        }
        assert!(
            l.try_reserve("a@example.com").is_err(),
            "percobaan ke-6 ditolak sebelum verifikasi"
        );
        assert!(
            l.try_reserve("b@example.com").is_ok(),
            "email lain tidak ikut terkunci"
        );
        l.success("a@example.com");
        assert!(l.try_reserve("a@example.com").is_ok());
    }

    #[test]
    fn limiter_forgets_old_emails_and_stays_bounded() {
        let l = LoginLimiter::default();
        {
            let mut map = l.attempts.lock().unwrap();
            map.insert("lama@example.com".into(), (MAX_FAILURES, now() - LOCK_SECS));
            map.insert(
                "terkunci@example.com".into(),
                (MAX_FAILURES, now() - LOCK_SECS + 30),
            );
            map.insert("tertua@example.com".into(), (1, now() - LOCK_SECS + 60));
            for n in 2..MAX_TRACKED {
                map.insert(format!("u{n}@example.com"), (1, now()));
            }
        }
        assert!(l.try_reserve("baru@example.com").is_ok());
        let map = l.attempts.lock().unwrap();
        assert_eq!(map.len(), MAX_TRACKED);
        assert!(!map.contains_key("lama@example.com"), "sudah lewat masanya");
        assert!(!map.contains_key("tertua@example.com"), "dikeluarkan");
        assert!(
            map.contains_key("terkunci@example.com"),
            "kunci tidak lepas karena banjir email"
        );
        drop(map);
        l.refund("baru@example.com");
        assert_eq!(l.attempts.lock().unwrap()["baru@example.com"].0, 0);
    }

    #[tokio::test(start_paused = true)]
    async fn busy_argon_answers_503_instead_of_piling_up() {
        static SLOTS: Semaphore = Semaphore::const_new(1);
        let held = SLOTS.acquire().await.unwrap();
        let busy = argon(&SLOTS, || ()).await.err().unwrap();
        assert_eq!(
            axum::response::IntoResponse::into_response(busy).status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        drop(held);
        assert_eq!(argon(&SLOTS, || 7).await.ok(), Some(7));
    }
}
