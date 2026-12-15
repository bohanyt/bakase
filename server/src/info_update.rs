//! Info Update: yang baru di Bakase dalam 30 hari terakhir. Entri Sumber Data dicatat
//! ingest, satu per sumber per hari (WIB). Entri Aplikasi, Chat, dan File Saya ditulis di
//! `info_update.toml` dan ikut binary. Hak akses dicek setiap kali daftar dibaca.

use crate::acl::{AuthUser, Role, Visibility, can_read};
use crate::config::SourceConfig;
use crate::db::{self, Db};
use crate::error::ApiError;
use anyhow::{Context, Result};
use axum::{Json, extract::State};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, LazyLock};

/// Tabel ditambah tanpa menaikkan `user_version`, jadi binary lama tetap bisa membuka database ini
/// (juga saat ingest binary baru berjalan sebelum `slot deploy`) dan mengabaikannya.
/// - `info_update_sumber`: satu baris per sumber per tanggal WIB; ingest kedua di hari yang sama
///   menambah hitungannya. `visibility` adalah label sumber saat ingest.
/// - `info_update_catatan`: kapan `key` catatan pertama kali tampil, untuk menghitung "baru".
/// - `info_update_dilihat`: kapan user terakhir membuka Info Update. Tanpa foreign key, supaya
///   pemeriksaan relasi saat migrasi tidak bergantung pada tabel ini.
pub(crate) const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS info_update_sumber (
    source TEXT NOT NULL,
    tanggal TEXT NOT NULL,
    baru INTEGER NOT NULL DEFAULT 0,
    diubah INTEGER NOT NULL DEFAULT 0,
    dihapus INTEGER NOT NULL DEFAULT 0,
    sumber_baru INTEGER NOT NULL DEFAULT 0,
    contoh TEXT NOT NULL DEFAULT '[]',
    visibility TEXT NOT NULL,
    dibuat_at INTEGER NOT NULL,
    diubah_at INTEGER NOT NULL,
    PRIMARY KEY (source, tanggal)
);
CREATE TABLE IF NOT EXISTS info_update_catatan (
    key TEXT PRIMARY KEY,
    muncul_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS info_update_dilihat (
    user_id INTEGER PRIMARY KEY,
    dilihat_at INTEGER NOT NULL
);
"#;

/// Rentang yang ditampilkan.
const HARI: i64 = 30;
/// Contoh judul dokumen per entri Sumber Data.
const MAKS_CONTOH: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Grup {
    Aplikasi,
    Sumber,
    Chat,
    FileSaya,
    /// Hanya untuk admin, juga tanpa `peran`.
    Admin,
}

/// Peran yang boleh melihat catatan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Peran {
    Admin,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Catatan {
    key: String,
    tanggal: String,
    grup: Grup,
    judul: String,
    teks: String,
    #[serde(default)]
    aplikasi: Option<String>,
    #[serde(default)]
    peran: Option<Peran>,
    #[serde(default)]
    departemen: Option<Vec<String>>,
}

impl Catatan {
    /// Semua batasan yang ada harus terpenuhi. Departemen dicek seperti label dokumen
    /// (`acl::can_read`): admin ikut melihat, kecuali Big Five yang butuh grant.
    fn boleh_dilihat(&self, user: &AuthUser) -> bool {
        let admin_saja = self.grup == Grup::Admin || self.peran == Some(Peran::Admin);
        (!admin_saja || user.role == Role::Admin)
            && self.departemen.as_ref().is_none_or(|departemen| {
                can_read(user, Some(&Visibility::Departemen(departemen.clone())))
            })
            && self
                .aplikasi
                .as_deref()
                .is_none_or(|app| crate::apps::boleh_dipakai(app, user))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BerkasCatatan {
    catatan: Vec<Catatan>,
}

fn baca_catatan(text: &str) -> Result<Vec<Catatan>> {
    let berkas: BerkasCatatan = toml::from_str(text)?;
    let mut keys = HashSet::new();
    for c in &berkas.catatan {
        anyhow::ensure!(keys.insert(c.key.as_str()), "key {} dobel", c.key);
        anyhow::ensure!(
            parse_tanggal(&c.tanggal).is_some(),
            "tanggal {} tidak valid",
            c.key
        );
        anyhow::ensure!(
            c.grup != Grup::Sumber,
            "{}: entri Sumber Data dibuat ingest",
            c.key
        );
        anyhow::ensure!(
            !c.key.trim().is_empty() && !c.judul.trim().is_empty() && !c.teks.trim().is_empty(),
            "{}: key, judul, dan teks wajib diisi",
            c.key
        );
        if let Some(app) = &c.aplikasi {
            anyhow::ensure!(
                crate::apps::dikenal(app),
                "{}: aplikasi {app} tidak dikenal",
                c.key
            );
        }
        if let Some(departemen) = &c.departemen {
            anyhow::ensure!(
                !departemen.is_empty() && departemen.iter().all(|d| !d.trim().is_empty()),
                "{}: departemen tidak boleh kosong",
                c.key
            );
        }
        // Catatan aplikasi tanpa aplikasi akan terlihat oleh semua user.
        anyhow::ensure!(
            c.grup != Grup::Aplikasi || c.aplikasi.is_some(),
            "{}: catatan grup aplikasi wajib menyebut aplikasi",
            c.key
        );
    }
    Ok(berkas.catatan)
}

fn catatan() -> &'static [Catatan] {
    static CATATAN: LazyLock<Vec<Catatan>> = LazyLock::new(|| {
        baca_catatan(include_str!("info_update.toml")).unwrap_or_else(|e| {
            tracing::error!("info_update.toml tidak valid: {e:#}");
            Vec::new()
        })
    });
    &CATATAN
}

fn wib() -> time::UtcOffset {
    time::UtcOffset::from_hms(7, 0, 0).expect("offset WIB valid")
}

/// Tanggal WIB hari ini. Ingest menghitungnya sekali saat mulai, supaya semua catatannya masuk
/// ke entri tanggal yang sama walau ingest melewati tengah malam.
pub(crate) fn hari_ini() -> time::Date {
    tanggal_wib(db::now_millis())
}

/// Tanggal WIB dari milidetik Unix.
fn tanggal_wib(millis: i64) -> time::Date {
    time::OffsetDateTime::from_unix_timestamp(millis.div_euclid(1000))
        .unwrap_or(time::OffsetDateTime::UNIX_EPOCH)
        .to_offset(wib())
        .date()
}

fn parse_tanggal(text: &str) -> Option<time::Date> {
    let mut parts = text.split('-');
    let (y, m, d) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return None;
    }
    crate::docdate::date(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?)
}

/// Perubahan dokumen satu sumber dalam satu kali ingest.
#[derive(Debug, Default)]
pub(crate) struct Perubahan {
    pub baru: usize,
    pub diubah: usize,
    pub dihapus: usize,
    /// Sumber belum punya dokumen sebelum ingest ini.
    pub sumber_baru: bool,
    /// Judul dokumen baru lalu yang berubah, paling banyak `MAKS_CONTOH`. Dokumen yang dihapus
    /// tidak dijadikan contoh karena sudah tidak bisa dibuka.
    pub contoh: Vec<String>,
}

impl Perubahan {
    pub fn tambah_baru(&mut self, judul: &str) {
        self.baru += 1;
        self.contoh_dari(judul);
    }

    pub fn tambah_diubah(&mut self, judul: &str) {
        self.diubah += 1;
        self.contoh_dari(judul);
    }

    fn contoh_dari(&mut self, judul: &str) {
        let judul = crate::documents::display_title(judul);
        if self.contoh.len() < MAKS_CONTOH && !self.contoh.contains(&judul) {
            self.contoh.push(judul);
        }
    }

    fn kosong(&self) -> bool {
        self.baru + self.diubah + self.dihapus == 0
    }
}

/// Mencatat perubahan satu sumber ke entri tanggal `tanggal` (WIB, dari awal ingest).
/// `visibility`: label sumber di config ingest, dalam JSON yang sama dengan kolom `visibility`
/// dokumen.
pub(crate) async fn catat_sumber(
    db: &Db,
    source: &str,
    visibility: &str,
    tanggal: time::Date,
    perubahan: Perubahan,
) -> Result<()> {
    catat_sumber_dengan(db, source, visibility, tanggal, perubahan, db::now_millis).await
}

/// Seperti `catat_sumber`, dengan jam yang bisa diganti di uji.
pub(crate) async fn catat_sumber_dengan(
    db: &Db,
    source: &str,
    visibility: &str,
    tanggal: time::Date,
    perubahan: Perubahan,
    jam: impl FnOnce() -> i64 + Send + 'static,
) -> Result<()> {
    if perubahan.kosong() {
        return Ok(());
    }
    let (source, visibility) = (source.to_owned(), visibility.to_owned());
    db.call(move |c| simpan_sumber(c, &source, &visibility, tanggal, &perubahan, jam))
        .await
}

/// Label semua entri `source` mengikuti config ingest ini, juga kalau ingest tidak mencatat
/// perubahan apa pun. Sumber yang aksesnya diperketat langsung tertutup di server yang masih
/// memakai config lama, karena server memeriksa config-nya dan label ini.
pub(crate) async fn perbarui_label(db: &Db, source: &str, visibility: &str) -> Result<()> {
    let (source, visibility) = (source.to_owned(), visibility.to_owned());
    db.call(move |c| ganti_label(c, &source, &visibility)).await
}

fn ganti_label(c: &Connection, source: &str, visibility: &str) -> Result<()> {
    c.execute(
        "UPDATE info_update_sumber SET visibility = ?2 WHERE source = ?1 AND visibility <> ?2",
        params![source, visibility],
    )?;
    Ok(())
}

fn simpan_sumber(
    c: &mut Connection,
    source: &str,
    visibility: &str,
    tanggal: time::Date,
    p: &Perubahan,
    jam: impl FnOnce() -> i64,
) -> Result<()> {
    let tanggal = tanggal.to_string();
    let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    // Dibaca setelah kunci tulis didapat: tanda "dilihat" yang ditulis lebih dulu selalu lebih
    // awal dari waktu entri ini, jadi entri ini tetap baru.
    let now = jam();
    let lama: Option<String> = tx
        .query_row(
            "SELECT contoh FROM info_update_sumber WHERE source = ?1 AND tanggal = ?2",
            params![source, tanggal],
            |r| r.get(0),
        )
        .optional()?;
    let mut contoh: Vec<String> = lama
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    for judul in &p.contoh {
        if contoh.len() < MAKS_CONTOH && !contoh.contains(judul) {
            contoh.push(judul.clone());
        }
    }
    tx.execute(
        "INSERT INTO info_update_sumber
             (source, tanggal, baru, diubah, dihapus, sumber_baru, contoh, visibility, dibuat_at, diubah_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)
         ON CONFLICT (source, tanggal) DO UPDATE SET
             baru = baru + excluded.baru,
             diubah = diubah + excluded.diubah,
             dihapus = dihapus + excluded.dihapus,
             sumber_baru = max(sumber_baru, excluded.sumber_baru),
             contoh = excluded.contoh,
             visibility = excluded.visibility,
             diubah_at = excluded.diubah_at",
        params![
            source,
            tanggal,
            p.baru as i64,
            p.diubah as i64,
            p.dihapus as i64,
            p.sumber_baru,
            serde_json::to_string(&contoh)?,
            visibility,
            now,
        ],
    )?;
    tx.commit()?;
    Ok(())
}

/// Satu baris di popup Info Update.
#[derive(Debug, Serialize)]
pub struct Entri {
    id: String,
    grup: Grup,
    /// `YYYY-MM-DD` (WIB).
    tanggal: String,
    judul: String,
    teks: String,
    /// Contoh judul dokumen (Sumber Data saja).
    contoh: Vec<String>,
    /// Muncul atau berubah sejak user terakhir membuka Info Update.
    baru: bool,
    #[serde(skip)]
    waktu: i64,
}

#[derive(Debug, Serialize)]
pub struct InfoUpdate {
    /// Jumlah entri yang `baru`.
    baru: usize,
    /// Terbaru dulu.
    entri: Vec<Entri>,
}

fn angka(n: i64) -> String {
    crate::ingest::thousands(usize::try_from(n).unwrap_or(0))
}

fn teks_sumber(baru: i64, diubah: i64, dihapus: i64, sumber_baru: bool) -> String {
    if sumber_baru {
        return format!("Sumber baru: {} dokumen.", angka(baru));
    }
    let mut parts = Vec::new();
    for (n, kata) in [(baru, "baru"), (diubah, "diperbarui"), (dihapus, "dihapus")] {
        if n > 0 {
            parts.push(if parts.is_empty() {
                format!("{} dokumen {kata}", angka(n))
            } else {
                format!("{} {kata}", angka(n))
            });
        }
    }
    format!("{}.", parts.join(", "))
}

/// Entri 30 hari terakhir yang boleh dilihat `user`, dan jumlah yang baru sejak `dilihat_at`.
pub(crate) fn daftar(
    c: &Connection,
    user: &AuthUser,
    sources: &[SourceConfig],
    now: i64,
) -> Result<InfoUpdate> {
    let dari = (tanggal_wib(now) - time::Duration::days(HARI)).to_string();
    let dilihat_at: i64 = c
        .query_row(
            "SELECT dilihat_at FROM info_update_dilihat WHERE user_id = ?1",
            [user.id],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(i64::MIN);
    let mut entri = Vec::new();

    let mut stmt = c.prepare(
        "SELECT source, tanggal, baru, diubah, dihapus, sumber_baru, contoh, visibility, diubah_at
         FROM info_update_sumber WHERE tanggal >= ?1",
    )?;
    let rows = stmt
        .query_map([&dari], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                (
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, bool>(5)?,
                ),
                r.get::<_, String>(6)?,
                r.get::<_, String>(7)?,
                r.get::<_, i64>(8)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(stmt);
    for row in rows {
        let (source, tanggal, (baru, diubah, dihapus, sumber_baru), contoh, visibility, waktu) =
            row;
        // Config server yang sedang jalan dan label saat ingest harus sama-sama mengizinkan,
        // seperti dokumennya di Sumber Data. Sumber yang tidak ada di config tidak ditampilkan.
        let label = serde_json::from_str::<Visibility>(&visibility).ok();
        let Some(config) = sources.iter().find(|s| s.name == source) else {
            continue;
        };
        if !can_read(user, Some(&config.visibility)) || !can_read(user, label.as_ref()) {
            continue;
        }
        entri.push(Entri {
            id: format!("sumber:{source}:{tanggal}"),
            grup: Grup::Sumber,
            teks: teks_sumber(baru, diubah, dihapus, sumber_baru),
            judul: source,
            tanggal,
            contoh: serde_json::from_str(&contoh).unwrap_or_default(),
            baru: waktu > dilihat_at,
            waktu,
        });
    }

    let muncul = muncul_catatan(c, now)?;
    for catatan in catatan() {
        if catatan.tanggal < dari || !catatan.boleh_dilihat(user) {
            continue;
        }
        let waktu = muncul.get(&catatan.key).copied().unwrap_or(now);
        entri.push(Entri {
            id: format!("catatan:{}", catatan.key),
            grup: catatan.grup,
            tanggal: catatan.tanggal.clone(),
            judul: catatan.judul.clone(),
            teks: catatan.teks.clone(),
            contoh: Vec::new(),
            baru: waktu > dilihat_at,
            waktu,
        });
    }
    entri.sort_by(|a, b| {
        b.tanggal
            .cmp(&a.tanggal)
            .then(b.waktu.cmp(&a.waktu))
            .then(a.id.cmp(&b.id))
    });
    Ok(InfoUpdate {
        baru: entri.iter().filter(|e| e.baru).count(),
        entri,
    })
}

/// Kapan setiap catatan pertama kali tampil di hub ini. Catatan dari build baru dicatat saat
/// pertama dibaca, jadi tetap "baru" walau tanggalnya sebelum user terakhir membuka.
fn muncul_catatan(c: &Connection, now: i64) -> Result<HashMap<String, i64>> {
    let read = |c: &Connection| -> Result<HashMap<String, i64>> {
        let mut stmt = c.prepare("SELECT key, muncul_at FROM info_update_catatan")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    };
    let known = read(c)?;
    if catatan().iter().all(|n| known.contains_key(&n.key)) {
        return Ok(known);
    }
    for n in catatan() {
        c.execute(
            "INSERT OR IGNORE INTO info_update_catatan (key, muncul_at) VALUES (?1, ?2)",
            params![n.key, now],
        )?;
    }
    read(c)
}

/// `GET /api/info-update`: entri 30 hari terakhir yang boleh dilihat user.
pub async fn lihat(
    State(state): State<Arc<crate::AppState>>,
    user: AuthUser,
) -> Result<Json<InfoUpdate>, ApiError> {
    let sources = state.sources.clone();
    let list = state
        .db
        .call(move |c| daftar(c, &user, &sources, db::now_millis()))
        .await
        .context("Info Update gagal dibaca")?;
    Ok(Json(list))
}

/// `POST /api/info-update/dilihat`: menandai semua entri sudah dilihat. Mengembalikan daftar
/// seperti sebelum ditandai, supaya popup bisa menyebut berapa yang baru.
pub async fn dilihat(
    State(state): State<Arc<crate::AppState>>,
    user: AuthUser,
    Json(_): Json<serde_json::Value>,
) -> Result<Json<InfoUpdate>, ApiError> {
    let sources = state.sources.clone();
    let list = state
        .db
        .call(move |c| tandai_dilihat(c, &user, &sources, db::now_millis))
        .await
        .context("Info Update gagal ditandai")?;
    Ok(Json(list))
}

fn tandai_dilihat(
    c: &mut Connection,
    user: &AuthUser,
    sources: &[SourceConfig],
    jam: impl FnOnce() -> i64,
) -> Result<InfoUpdate> {
    // Satu transaksi, dan jamnya dibaca setelah kunci tulis didapat: entri yang dicatat ingest
    // sesudah daftar ini dibaca waktunya lebih akhir, jadi tetap baru.
    let tx = c.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let now = jam();
    let list = daftar(&tx, user, sources, now)?;
    let sampai = list
        .entri
        .iter()
        .map(|e| e.waktu)
        .max()
        .unwrap_or(now)
        .max(now);
    tx.execute(
        "INSERT INTO info_update_dilihat (user_id, dilihat_at) VALUES (?1, ?2)
         ON CONFLICT (user_id) DO UPDATE SET dilihat_at = max(dilihat_at, excluded.dilihat_at)",
        params![user.id, sampai],
    )?;
    tx.commit()?;
    Ok(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(id: i64, departments: &[&str], role: Role) -> AuthUser {
        AuthUser {
            id,
            email: format!("u{id}@example.com"),
            name: "Uji".into(),
            departments: departments.iter().map(|d| d.to_string()).collect(),
            big_five: false,
            role,
        }
    }

    fn source(name: &str, visibility: Visibility) -> SourceConfig {
        SourceConfig {
            name: name.into(),
            path: std::env::temp_dir().join(name),
            visibility,
            rujukan: false,
        }
    }

    fn review() -> Visibility {
        Visibility::Departemen(vec!["Review".into()])
    }

    fn conn() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(SCHEMA).unwrap();
        c
    }

    /// 15 Des 2026 10.00 WIB.
    const SIANG: i64 = 1_797_303_600_000;
    const JAM: i64 = 3_600_000;

    /// Mencatat dengan tanggal dan jam dari `now`.
    fn simpan(
        c: &mut Connection,
        source: &str,
        visibility: &str,
        p: &Perubahan,
        now: i64,
    ) -> Result<()> {
        simpan_sumber(c, source, visibility, tanggal_wib(now), p, || now)
    }

    fn perubahan(baru: &[&str], diubah: &[&str], dihapus: usize) -> Perubahan {
        let mut p = Perubahan {
            dihapus,
            ..Perubahan::default()
        };
        for judul in baru {
            p.tambah_baru(judul);
        }
        for judul in diubah {
            p.tambah_diubah(judul);
        }
        p
    }

    /// Jumlah catatan di `info_update.toml` yang terlihat oleh `u` pada `now`. Tes memakai ini,
    /// bukan angka tetap, karena setiap PR yang terlihat user menambah catatan.
    fn jumlah_catatan(u: &AuthUser, now: i64) -> usize {
        let dari = (tanggal_wib(now) - time::Duration::days(HARI)).to_string();
        catatan()
            .iter()
            .filter(|c| c.tanggal >= dari && c.boleh_dilihat(u))
            .count()
    }

    fn sumber_saja(list: &InfoUpdate) -> Vec<(&str, &str, &str, Vec<&str>)> {
        list.entri
            .iter()
            .filter(|e| e.grup == Grup::Sumber)
            .map(|e| {
                (
                    e.judul.as_str(),
                    e.tanggal.as_str(),
                    e.teks.as_str(),
                    e.contoh.iter().map(String::as_str).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn tanggal_mengikuti_wib() {
        assert_eq!(tanggal_wib(SIANG).to_string(), "2026-12-15");
        // 16 Des 00.30 WIB masih 15 Des di UTC.
        assert_eq!(
            tanggal_wib(SIANG + 14 * JAM + JAM / 2).to_string(),
            "2026-12-16"
        );
        assert_eq!(
            parse_tanggal("2026-12-15"),
            crate::docdate::date(2026, 12, 15)
        );
        assert!(parse_tanggal("2026-2-15").is_none());
        assert!(parse_tanggal("2026-02-30").is_none());
    }

    #[test]
    fn dua_ingest_di_hari_yang_sama_jadi_satu_entri() {
        let mut c = conn();
        let umum = serde_json::to_string(&Visibility::Umum).unwrap();
        let p = |b: &[&str], d: &[&str], h| perubahan(b, d, h);
        simpan(&mut c, "SOP", &umum, &p(&["a_1", "SOP B"], &[], 0), SIANG).unwrap();
        simpan(
            &mut c,
            "SOP",
            &umum,
            &p(&["SOP B", "SOP C", "SOP D"], &["SOP E"], 2),
            SIANG + 5 * JAM,
        )
        .unwrap();
        // Hari berikutnya (WIB) entri baru.
        simpan(
            &mut c,
            "SOP",
            &umum,
            &p(&[], &["SOP F"], 0),
            SIANG + 14 * JAM,
        )
        .unwrap();
        let sources = [source("SOP", Visibility::Umum)];
        let list = daftar(&c, &user(1, &[], Role::User), &sources, SIANG + 15 * JAM).unwrap();
        assert_eq!(
            sumber_saja(&list),
            [
                ("SOP", "2026-12-16", "1 dokumen diperbarui.", vec!["SOP F"]),
                (
                    "SOP",
                    "2026-12-15",
                    "5 dokumen baru, 1 diperbarui, 2 dihapus.",
                    vec!["a_1", "SOP B", "SOP C"]
                ),
            ]
        );
        let dibuat: Vec<(i64, i64)> = c
            .prepare("SELECT dibuat_at, diubah_at FROM info_update_sumber ORDER BY tanggal")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(
            dibuat,
            [
                (SIANG, SIANG + 5 * JAM),
                (SIANG + 14 * JAM, SIANG + 14 * JAM)
            ]
        );
    }

    #[test]
    fn sumber_baru_dan_rentang_30_hari() {
        let mut c = conn();
        let umum = serde_json::to_string(&Visibility::Umum).unwrap();
        let mut docs = perubahan(&["Docs satu"], &[], 0);
        docs.baru = 7_318;
        docs.sumber_baru = true;
        simpan(&mut c, "app-Docs", &umum, &docs, SIANG).unwrap();
        // Ingest kedua di hari yang sama tetap "Sumber baru" dengan jumlah totalnya.
        simpan(
            &mut c,
            "app-Docs",
            &umum,
            &perubahan(&["Docs dua"], &[], 0),
            SIANG + JAM,
        )
        .unwrap();
        simpan(
            &mut c,
            "Lama",
            &umum,
            &perubahan(&["X"], &[], 0),
            SIANG - 31 * 24 * JAM,
        )
        .unwrap();
        let sources = [
            source("app-Docs", Visibility::Umum),
            source("Lama", Visibility::Umum),
        ];
        let list = daftar(&c, &user(1, &[], Role::User), &sources, SIANG + JAM).unwrap();
        assert_eq!(
            sumber_saja(&list),
            [(
                "app-Docs",
                "2026-12-15",
                "Sumber baru: 7.319 dokumen.",
                vec!["Docs satu", "Docs dua"]
            )]
        );
    }

    #[test]
    fn entri_sumber_mengikuti_akses_sumber_termasuk_contoh_judul() {
        let mut c = conn();
        let label_review = serde_json::to_string(&review()).unwrap();
        let umum = serde_json::to_string(&Visibility::Umum).unwrap();
        simpan(
            &mut c,
            "Review",
            &label_review,
            &perubahan(&["Rahasia Review"], &[], 0),
            SIANG,
        )
        .unwrap();
        simpan(
            &mut c,
            "Umum",
            &umum,
            &perubahan(&["Pengumuman"], &[], 0),
            SIANG,
        )
        .unwrap();
        // Label saat ingest lebih ketat dari config server: tetap tertutup.
        simpan(
            &mut c,
            "Ketat",
            &label_review,
            &perubahan(&["Ketat"], &[], 0),
            SIANG,
        )
        .unwrap();
        simpan(
            &mut c,
            "Dicabut",
            &umum,
            &perubahan(&["Lama"], &[], 0),
            SIANG,
        )
        .unwrap();
        let sources = [
            source("Review", review()),
            source("Umum", Visibility::Umum),
            source("Ketat", Visibility::Umum),
        ];
        let now = SIANG + JAM;
        let judul = |u: &AuthUser| {
            let list = daftar(&c, u, &sources, now).unwrap();
            let json = serde_json::to_string(&list).unwrap();
            (
                sumber_saja(&list)
                    .iter()
                    .map(|e| e.0.to_string())
                    .collect::<Vec<_>>(),
                json,
            )
        };
        let (operasional, json) = judul(&user(1, &["Operasional"], Role::User));
        assert_eq!(operasional, ["Umum"]);
        assert!(
            !json.contains("Rahasia Review") && !json.contains("Ketat") && !json.contains("Lama")
        );
        let (review_user, _) = judul(&user(2, &["Review"], Role::User));
        assert_eq!(review_user, ["Ketat", "Review", "Umum"]);
        // Admin melihat semua sumber di config; sumber yang sudah tidak ada di config tidak.
        let (admin, json) = judul(&user(3, &[], Role::Admin));
        assert_eq!(admin, ["Ketat", "Review", "Umum"]);
        assert!(json.contains("Rahasia Review") && !json.contains("Dicabut"));
    }

    #[test]
    fn catatan_aplikasi_hanya_untuk_yang_boleh_memakai_aplikasinya() {
        let c = conn();
        let ids = |u: &AuthUser| -> Vec<String> {
            daftar(&c, u, &[], SIANG)
                .unwrap()
                .entri
                .into_iter()
                .map(|e| e.id)
                .collect()
        };
        let counting = "catatan:counting-app-tiga-langkah".to_string();
        assert!(!ids(&user(1, &["Review"], Role::User)).contains(&counting));
        assert!(ids(&user(2, &["PPIC"], Role::User)).contains(&counting));
        assert!(ids(&user(3, &[], Role::Admin)).contains(&counting));
        // Catatan Chat untuk semua user aktif.
        assert!(
            ids(&user(1, &["Review"], Role::User))
                .contains(&"catatan:preview-excel-pilih-baris-kolom".to_string())
        );
        // 30 hari setelah tanggalnya catatan tidak tampil lagi.
        assert!(
            daftar(&c, &user(3, &[], Role::Admin), &[], SIANG + 31 * 24 * JAM)
                .unwrap()
                .entri
                .is_empty()
        );
    }

    #[test]
    fn tanda_dilihat_per_user_dan_entri_baru_sesudahnya() {
        let mut c = conn();
        let umum = serde_json::to_string(&Visibility::Umum).unwrap();
        let sources = [source("SOP", Visibility::Umum)];
        simpan(&mut c, "SOP", &umum, &perubahan(&["SOP A"], &[], 0), SIANG).unwrap();
        let alex = user(1, &[], Role::User);
        let sam = user(2, &[], Role::User);
        // Belum pernah dibuka: semua entri 30 hari terakhir baru (1 sumber + catatan untuk user
        // biasa).
        let semua = 1 + jumlah_catatan(&alex, SIANG + JAM);
        assert!(semua >= 3);
        let awal = daftar(&c, &alex, &sources, SIANG + JAM).unwrap();
        assert_eq!(awal.baru, semua);
        assert!(awal.entri.iter().all(|e| e.baru));
        // Membuka mengembalikan daftar seperti sebelum ditandai, lalu tidak ada yang baru.
        let dibuka = tandai_dilihat(&mut c, &alex, &sources, || SIANG + JAM).unwrap();
        assert_eq!(dibuka.baru, semua);
        assert_eq!(
            daftar(&c, &alex, &sources, SIANG + 2 * JAM).unwrap().baru,
            0
        );
        assert_eq!(
            daftar(&c, &sam, &sources, SIANG + 2 * JAM).unwrap().baru,
            semua
        );
        // Ingest lagi di hari yang sama: entri yang sama jadi baru lagi.
        simpan(
            &mut c,
            "SOP",
            &umum,
            &perubahan(&["SOP B"], &[], 0),
            SIANG + 3 * JAM,
        )
        .unwrap();
        let lagi = daftar(&c, &alex, &sources, SIANG + 4 * JAM).unwrap();
        assert_eq!(lagi.baru, 1);
        assert!(
            lagi.entri
                .iter()
                .find(|e| e.grup == Grup::Sumber)
                .unwrap()
                .baru
        );
        // Catatan dari build baru tetap baru walau tanggalnya sebelum user terakhir membuka.
        tandai_dilihat(&mut c, &alex, &sources, || SIANG + 4 * JAM).unwrap();
        c.execute(
            "DELETE FROM info_update_catatan WHERE key = 'jawaban-dihentikan-tetap'",
            [],
        )
        .unwrap();
        let build_baru = daftar(&c, &alex, &sources, SIANG + 5 * JAM).unwrap();
        let baru: Vec<&str> = build_baru
            .entri
            .iter()
            .filter(|e| e.baru)
            .map(|e| e.id.as_str())
            .collect();
        assert_eq!(baru, ["catatan:jawaban-dihentikan-tetap"]);
    }

    #[test]
    fn urutan_terbaru_dulu() {
        let mut c = conn();
        let umum = serde_json::to_string(&Visibility::Umum).unwrap();
        let sources = [source("A", Visibility::Umum), source("B", Visibility::Umum)];
        simpan(
            &mut c,
            "A",
            &umum,
            &perubahan(&["a"], &[], 0),
            SIANG + 24 * JAM,
        )
        .unwrap();
        simpan(
            &mut c,
            "B",
            &umum,
            &perubahan(&["b"], &[], 0),
            SIANG + 25 * JAM,
        )
        .unwrap();
        simpan(
            &mut c,
            "A",
            &umum,
            &perubahan(&["c"], &[], 0),
            SIANG - 24 * JAM,
        )
        .unwrap();
        let list = daftar(&c, &user(1, &[], Role::User), &sources, SIANG + 26 * JAM).unwrap();
        let order: Vec<&str> = list.entri.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(order[..2], ["sumber:B:2026-12-16", "sumber:A:2026-12-16"]);
        assert_eq!(order.last(), Some(&"sumber:A:2026-12-14"));
    }

    #[test]
    fn ingest_lewat_tengah_malam_tetap_di_tanggal_mulainya() {
        let mut c = conn();
        let umum = serde_json::to_string(&Visibility::Umum).unwrap();
        let mulai = tanggal_wib(SIANG + 13 * JAM);
        // Batch pertama 23.00 WIB, batch kedua 00.30 WIB hari berikutnya.
        for (judul, jam) in [("a", SIANG + 13 * JAM), ("b", SIANG + 14 * JAM + JAM / 2)] {
            simpan_sumber(
                &mut c,
                "SOP",
                &umum,
                mulai,
                &perubahan(&[judul], &[], 0),
                move || jam,
            )
            .unwrap();
        }
        let sources = [source("SOP", Visibility::Umum)];
        let list = daftar(&c, &user(1, &[], Role::User), &sources, SIANG + 15 * JAM).unwrap();
        assert_eq!(
            sumber_saja(&list),
            [("SOP", "2026-12-15", "2 dokumen baru.", vec!["a", "b"])]
        );
    }

    #[test]
    fn label_diperketat_menutup_entri_lama_di_server_dengan_config_lama() {
        let mut c = conn();
        let umum = serde_json::to_string(&Visibility::Umum).unwrap();
        simpan(&mut c, "SOP", &umum, &perubahan(&["Gaji"], &[], 0), SIANG).unwrap();
        simpan(
            &mut c,
            "SOP",
            &umum,
            &perubahan(&["Cuti"], &[], 0),
            SIANG - 24 * JAM,
        )
        .unwrap();
        // Server masih memakai config lama (umum); ingest dengan config baru memperketat label.
        let sources = [source("SOP", Visibility::Umum)];
        let review_user = user(1, &["Review"], Role::User);
        assert_eq!(
            daftar(&c, &review_user, &sources, SIANG + JAM)
                .unwrap()
                .entri
                .len(),
            2 + jumlah_catatan(&review_user, SIANG + JAM)
        );
        let hr = serde_json::to_string(&Visibility::Departemen(vec!["HR".into()])).unwrap();
        ganti_label(&c, "SOP", &hr).unwrap();
        let json = serde_json::to_string(&daftar(&c, &review_user, &sources, SIANG + JAM).unwrap())
            .unwrap();
        assert!(!json.contains("Gaji") && !json.contains("Cuti"), "{json}");
        let hr_user = user(2, &["HR"], Role::User);
        assert_eq!(
            sumber_saja(&daftar(&c, &hr_user, &sources, SIANG + JAM).unwrap()).len(),
            2
        );
    }

    #[test]
    fn big_five_hanya_untuk_yang_punya_grant_juga_admin() {
        let mut c = conn();
        let big_five = Visibility::Departemen(vec![crate::acl::BIG_FIVE.into()]);
        let label = serde_json::to_string(&big_five).unwrap();
        simpan(
            &mut c,
            "Big Five",
            &label,
            &perubahan(&["Laporan ARCHIVE"], &[], 0),
            SIANG,
        )
        .unwrap();
        let sources = [source("Big Five", big_five)];
        let lihat = |u: &AuthUser| {
            serde_json::to_string(&daftar(&c, u, &sources, SIANG + JAM).unwrap()).unwrap()
        };
        let admin = user(1, &[], Role::Admin);
        assert!(!lihat(&admin).contains("Laporan ARCHIVE"));
        // Label "Big Five" di daftar departemen tidak memberi akses.
        assert!(!lihat(&user(2, &["Big Five"], Role::User)).contains("Laporan ARCHIVE"));
        let dengan_grant = AuthUser {
            big_five: true,
            ..admin
        };
        assert!(lihat(&dengan_grant).contains("Laporan ARCHIVE"));
        let user_grant = AuthUser {
            big_five: true,
            ..user(3, &["Review"], Role::User)
        };
        assert!(lihat(&user_grant).contains("Laporan ARCHIVE"));
    }

    #[test]
    fn catatan_mengikuti_peran_departemen_dan_grup_admin() {
        let list = baca_catatan(
            r#"
[[catatan]]
key = "admin-saja"
tanggal = "2026-12-15"
grup = "chat"
peran = "admin"
judul = "Admin saja"
teks = "x"

[[catatan]]
key = "it-saja"
tanggal = "2026-12-15"
grup = "chat"
departemen = ["IT"]
judul = "IT saja"
teks = "x"

[[catatan]]
key = "grup-admin"
tanggal = "2026-12-15"
grup = "admin"
judul = "Kelola user"
teks = "x"

[[catatan]]
key = "ppic-dan-aplikasi"
tanggal = "2026-12-15"
grup = "aplikasi"
aplikasi = "counting-app"
departemen = ["PPIC"]
judul = "Counting"
teks = "x"
"#,
        )
        .unwrap();
        let terlihat = |u: &AuthUser| -> Vec<&str> {
            list.iter()
                .filter(|c| c.boleh_dilihat(u))
                .map(|c| c.key.as_str())
                .collect()
        };
        assert!(terlihat(&user(1, &["Review"], Role::User)).is_empty());
        assert_eq!(terlihat(&user(2, &["IT"], Role::User)), ["it-saja"]);
        assert_eq!(
            terlihat(&user(3, &["PPIC"], Role::User)),
            ["ppic-dan-aplikasi"]
        );
        // Admin melihat catatan departemen seperti dokumen berlabel departemen (acl::can_read).
        assert_eq!(
            terlihat(&user(4, &[], Role::Admin)),
            ["admin-saja", "it-saja", "grup-admin", "ppic-dan-aplikasi"]
        );
    }

    #[test]
    fn batasan_catatan_yang_tidak_valid_ditolak() {
        let catatan = |extra: &str| {
            baca_catatan(&format!(
                "[[catatan]]\nkey='a'\ntanggal='2026-12-15'\ngrup='chat'\njudul='x'\nteks='y'\n{extra}"
            ))
        };
        assert!(catatan("").is_ok());
        assert!(catatan("peran='superadmin'").is_err());
        assert!(catatan("peran='user'").is_err());
        assert!(catatan("departemen=[]").is_err());
        assert!(catatan("departemen=['IT', ' ']").is_err());
        assert!(catatan("departemen='IT'").is_err());
        assert!(catatan("aplikasi='tidak-ada'").is_err());
        assert!(catatan("peran='admin'\ndepartemen=['IT']").is_ok());
    }

    #[test]
    fn berkas_catatan_valid() {
        let list = baca_catatan(include_str!("info_update.toml")).unwrap();
        assert!(list.len() >= 3);
        assert!(
            baca_catatan(
                "[[catatan]]\nkey='a'\ntanggal='2026-12-15'\ngrup='sumber'\njudul='x'\nteks='y'"
            )
            .is_err()
        );
        assert!(baca_catatan("[[catatan]]\nkey='a'\ntanggal='2026-12-15'\ngrup='aplikasi'\naplikasi='tidak-ada'\njudul='x'\nteks='y'").is_err());
        // Catatan aplikasi tanpa aplikasi akan terlihat oleh semua user.
        assert!(
            baca_catatan(
                "[[catatan]]\nkey='a'\ntanggal='2026-12-15'\ngrup='aplikasi'\njudul='x'\nteks='y'"
            )
            .is_err()
        );
        assert!(
            list.iter()
                .filter(|c| c.grup == Grup::Aplikasi)
                .all(|c| c.aplikasi.is_some())
        );
        assert!(
            baca_catatan(
                "[[catatan]]\nkey='a'\ntanggal='15-12-2026'\ngrup='chat'\njudul='x'\nteks='y'"
            )
            .is_err()
        );
        let dobel =
            "[[catatan]]\nkey='a'\ntanggal='2026-12-15'\ngrup='chat'\njudul='x'\nteks='y'\n";
        assert!(baca_catatan(&format!("{dobel}{dobel}")).is_err());
    }
}
