use std::{
    io::{ErrorKind, Seek, Write},
    path::{Path, PathBuf},
};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use crate::{
    db::{Db, now as sekarang},
    error::ApiError,
};

use super::{internal, konflik, tidak_ada};

fn tabel(nama: &str) -> String {
    format!(
        "CREATE TABLE IF NOT EXISTS {nama} (
    id TEXT PRIMARY KEY,
    user_id INTEGER NOT NULL,
    jenis TEXT NOT NULL CHECK (jenis IN ('zip', 'txt', 'rekaman', 'vtt')),
    nama TEXT NOT NULL,
    nama_file TEXT NOT NULL,
    tahap TEXT NOT NULL DEFAULT 'unggah'
        CHECK (tahap IN ('unggah','baca','pilih','draf','cek','kirim','bersihkan','terkirim','gagal',
                         'transkrip','rangkum','tersimpan')),
    ukuran INTEGER NOT NULL,
    diterima INTEGER NOT NULL DEFAULT 0,
    pengirim TEXT NOT NULL DEFAULT '[]',
    pemilik_chat TEXT,
    jumlah INTEGER NOT NULL DEFAULT 0,
    ragu INTEGER NOT NULL DEFAULT 0,
    buang TEXT,
    pemilik_glpi INTEGER,
    hasil TEXT,
    alasan TEXT,
    ulang TEXT,
    dibuat INTEGER NOT NULL,
    diperbarui INTEGER NOT NULL,
    langkah TEXT
);"
    )
}

/// Kolom versi pertama (hanya ekspor WhatsApp), untuk menyalin isi saat tabel disusun ulang.
const KOLOM_LAMA: &str = "id,user_id,jenis,nama,nama_file,tahap,ukuran,diterima,pengirim,
    pemilik_chat,jumlah,ragu,buang,pemilik_glpi,hasil,alasan,ulang,dibuat,diperbarui";

/// Tabel pekerjaan, termasuk migrasi dari versi yang hanya menerima ekspor WhatsApp. CHECK di
/// SQLite tidak bisa diubah, jadi tabel lama disusun ulang. Biner lama tetap bisa membacanya
/// dan antreannya tidak mengambil tahap rekaman.
pub fn siapkan(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(&tabel("laporan_it_pekerjaan"))?;
    let sql: String = c.query_row(
        "SELECT sql FROM sqlite_schema WHERE type = 'table' AND name = 'laporan_it_pekerjaan'",
        [],
        |r| r.get(0),
    )?;
    if !sql.contains("'rekaman'") {
        c.execute_batch(&format!(
            "DROP TABLE IF EXISTS laporan_it_pekerjaan_baru;
             {baru}
             INSERT INTO laporan_it_pekerjaan_baru ({KOLOM_LAMA}) SELECT {KOLOM_LAMA} FROM laporan_it_pekerjaan;
             DROP TABLE laporan_it_pekerjaan;
             ALTER TABLE laporan_it_pekerjaan_baru RENAME TO laporan_it_pekerjaan;",
            baru = tabel("laporan_it_pekerjaan_baru")
        ))?;
    }
    // Simpanan kategori dari versi awal jembatan belum terikat ke akun GLPI; dibuang saja.
    let ada_glpi: i64 = c.query_row(
        "SELECT COUNT(*) FROM pragma_table_info('laporan_it_kategori') WHERE name='glpi_id'",
        [],
        |r| r.get(0),
    )?;
    let ada_tabel = crate::db::Db::table_exists(c, "laporan_it_kategori")?;
    if ada_tabel && ada_glpi == 0 {
        c.execute_batch("DROP TABLE laporan_it_kategori;")?;
    }
    // Tanggal awal pilihan user untuk ekspor WhatsApp; biner lama tidak membacanya.
    let ada_mulai: i64 = c.query_row(
        "SELECT COUNT(*) FROM pragma_table_info('laporan_it_pekerjaan') WHERE name='mulai_tanggal'",
        [],
        |r| r.get(0),
    )?;
    if ada_mulai == 0 {
        c.execute_batch("ALTER TABLE laporan_it_pekerjaan ADD COLUMN mulai_tanggal TEXT;")?;
    }
    // Tanggal akhir (inklusif) pilihan user, misalnya tarikan WhatsApp Web per rentang.
    let ada_sampai: i64 = c.query_row(
        "SELECT COUNT(*) FROM pragma_table_info('laporan_it_pekerjaan') WHERE name='sampai_tanggal'",
        [],
        |r| r.get(0),
    )?;
    if ada_sampai == 0 {
        c.execute_batch("ALTER TABLE laporan_it_pekerjaan ADD COLUMN sampai_tanggal TEXT;")?;
    }
    c.execute_batch(SCHEMA)
}

const SCHEMA: &str = "
CREATE INDEX IF NOT EXISTS laporan_it_pekerjaan_pemilik ON laporan_it_pekerjaan (user_id, dibuat DESC);
CREATE INDEX IF NOT EXISTS laporan_it_pekerjaan_antrean ON laporan_it_pekerjaan (diperbarui, id)
    WHERE tahap IN ('baca','draf','kirim','bersihkan','transkrip','rangkum');
CREATE TABLE IF NOT EXISTS laporan_it_hari_dilaporkan (
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    glpi_id INTEGER NOT NULL,
    tanggal TEXT NOT NULL,
    chat TEXT NOT NULL,
    sidik TEXT NOT NULL,
    pekerjaan TEXT NOT NULL,
    media_hilang INTEGER NOT NULL DEFAULT 0,
    dibuat INTEGER NOT NULL,
    PRIMARY KEY (user_id, glpi_id, tanggal, chat, sidik)
);
CREATE TABLE IF NOT EXISTS laporan_it_kategori (
    user_id INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    glpi_id INTEGER NOT NULL,
    isi TEXT NOT NULL,
    diperbarui INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS laporan_it_wa_pilihan (
    user_id INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    isi TEXT NOT NULL,
    diperbarui INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS laporan_it_pemilik (
    user_id INTEGER PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    nama TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS laporan_it_instansi (
    tunggal INTEGER PRIMARY KEY CHECK (tunggal = 1),
    id TEXT NOT NULL
);
INSERT OR IGNORE INTO laporan_it_instansi VALUES (1, lower(hex(randomblob(16))));
";

const PILIH: &str = "SELECT id,user_id,jenis,nama,nama_file,tahap,ukuran,diterima,pengirim,
    pemilik_chat,jumlah,ragu,buang,pemilik_glpi,hasil,alasan,ulang,dibuat,diperbarui,langkah,
    mulai_tanggal,sampai_tanggal
    FROM laporan_it_pekerjaan";
/// Tahap yang dikerjakan pekerja utama. Transkrip punya pekerja sendiri karena lama memakai GPU.
const ANTRE: &str = "('baca','draf','kirim','bersihkan','rangkum')";
const DIPROSES: &str = "('baca','draf','kirim','bersihkan','rangkum','transkrip')";
const SEDANG_DIKIRIM: &str = "Pekerjaan ini sedang dikirim; coba lagi nanti";
const PERNAH_DIKIRIM: &str =
    "Pekerjaan ini pernah masuk tahap kirim ke GLPI, jadi tidak diganti otomatis";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tahap {
    Unggah,
    Baca,
    Pilih,
    Draf,
    Cek,
    Kirim,
    Bersihkan,
    Terkirim,
    Gagal,
    Transkrip,
    Rangkum,
    Tersimpan,
}

impl Tahap {
    fn dari(tahap: &str) -> Option<Self> {
        Some(match tahap {
            "unggah" => Self::Unggah,
            "baca" => Self::Baca,
            "pilih" => Self::Pilih,
            "draf" => Self::Draf,
            "cek" => Self::Cek,
            "kirim" => Self::Kirim,
            "bersihkan" => Self::Bersihkan,
            "terkirim" => Self::Terkirim,
            "gagal" => Self::Gagal,
            "transkrip" => Self::Transkrip,
            "rangkum" => Self::Rangkum,
            "tersimpan" => Self::Tersimpan,
            _ => return None,
        })
    }

    pub fn status(self) -> &'static str {
        match self {
            Self::Unggah => "mengunggah",
            Self::Baca | Self::Draf | Self::Transkrip | Self::Rangkum => "diproses",
            Self::Pilih => "perlu_pilih_nama",
            Self::Cek | Self::Kirim | Self::Bersihkan => "siap_dicek",
            Self::Terkirim => "terkirim",
            Self::Gagal => "gagal",
            Self::Tersimpan => "tersimpan",
        }
    }

    pub fn mengirim(self) -> bool {
        matches!(self, Self::Kirim | Self::Bersihkan)
    }
}

#[derive(Serialize)]
pub struct Ringkasan<'a> {
    pub id: &'a str,
    pub jenis: &'a str,
    pub nama: &'a str,
    pub status: &'static str,
    pub mengirim: bool,
    pub ukuran: u64,
    pub diterima: u64,
    pub jumlah: usize,
    pub ragu: usize,
    pub terkirim: usize,
    pub dibuang: usize,
    pub alasan: &'a Option<String>,
    pub langkah: &'a Option<String>,
    pub dibuat: i64,
    pub diperbarui: i64,
}

#[derive(Serialize, Deserialize)]
pub struct Hasil {
    pub tiket: std::collections::BTreeMap<String, i64>,
    pub dibuang: usize,
    pub ditolak: usize,
    pub tertunda: usize,
    pub dilewati: usize,
    pub foto: usize,
    pub link: usize,
    pub lampiran_gagal: usize,
}

pub struct Pekerjaan {
    pub id: String,
    pub user_id: i64,
    pub jenis: String,
    pub nama: String,
    pub nama_file: String,
    pub tahap: Tahap,
    pub ukuran: u64,
    pub diterima: u64,
    pub pengirim: Vec<String>,
    pub pemilik_chat: Option<String>,
    pub jumlah: usize,
    pub ragu: usize,
    pub buang: Option<Vec<String>>,
    pub pemilik_glpi: Option<i64>,
    pub hasil: Option<Hasil>,
    pub alasan: Option<String>,
    pub ulang: Option<String>,
    pub dibuat: i64,
    pub diperbarui: i64,
    pub langkah: Option<String>,
    /// Ekspor WhatsApp: hari sebelum tanggal ini tidak disusun.
    pub mulai_tanggal: Option<String>,
    /// Ekspor WhatsApp: hari sesudah tanggal ini tidak disusun, dan hari terakhir ekspor tidak
    /// ditunda karena user sendiri yang menyatakan rentangnya sudah selesai.
    pub sampai_tanggal: Option<String>,
}

fn angka(n: i64) -> rusqlite::Result<u64> {
    u64::try_from(n).map_err(|_| rusqlite::Error::InvalidQuery)
}

/// Jenis pekerjaan yang dikenal versi ini. Jenis dari versi yang lebih baru tidak dibaca, supaya
/// slot lama tidak mengunggah atau memproses pekerjaan yang tidak ia mengerti.
const JENIS: [&str; 4] = ["zip", "txt", "rekaman", "vtt"];

/// Baris yang tidak bisa dibaca versi ini (jenis atau tahap dari versi yang lebih baru) dilewati,
/// supaya slot lama tetap menampilkan pekerjaan lain saat dua versi berjalan bersamaan.
fn terbaca(
    rows: impl Iterator<Item = rusqlite::Result<Pekerjaan>>,
) -> rusqlite::Result<Vec<Pekerjaan>> {
    rows.filter(|r| !matches!(r, Err(rusqlite::Error::InvalidQuery)))
        .collect()
}

fn json<T: serde::de::DeserializeOwned>(isi: &str) -> rusqlite::Result<T> {
    serde_json::from_str(isi).map_err(|_| rusqlite::Error::InvalidQuery)
}

impl Pekerjaan {
    fn dari(r: &Row<'_>) -> rusqlite::Result<Self> {
        let tahap: String = r.get(5)?;
        let jenis: String = r.get(2)?;
        if !JENIS.contains(&jenis.as_str()) {
            return Err(rusqlite::Error::InvalidQuery);
        }
        Ok(Self {
            id: r.get(0)?,
            user_id: r.get(1)?,
            jenis,
            nama: r.get(3)?,
            nama_file: r.get(4)?,
            tahap: Tahap::dari(&tahap).ok_or(rusqlite::Error::InvalidQuery)?,
            ukuran: angka(r.get(6)?)?,
            diterima: angka(r.get(7)?)?,
            pengirim: json(&r.get::<_, String>(8)?)?,
            pemilik_chat: r.get(9)?,
            jumlah: r.get::<_, u32>(10)? as usize,
            ragu: r.get::<_, u32>(11)? as usize,
            buang: r
                .get::<_, Option<String>>(12)?
                .as_deref()
                .map(json)
                .transpose()?,
            pemilik_glpi: r.get(13)?,
            hasil: r
                .get::<_, Option<String>>(14)?
                .as_deref()
                .map(json)
                .transpose()?,
            alasan: r.get(15)?,
            ulang: r.get(16)?,
            dibuat: r.get(17)?,
            diperbarui: r.get(18)?,
            langkah: r.get(19)?,
            mulai_tanggal: r.get(20)?,
            sampai_tanggal: r.get(21)?,
        })
    }

    pub fn ringkasan(&self) -> Ringkasan<'_> {
        Ringkasan {
            id: &self.id,
            jenis: &self.jenis,
            nama: &self.nama,
            status: self.tahap.status(),
            mengirim: self.tahap.mengirim(),
            ukuran: self.ukuran,
            diterima: self.diterima,
            jumlah: self.jumlah,
            ragu: self.ragu,
            terkirim: self.hasil.as_ref().map_or(0, |h| h.tiket.len()),
            dibuang: self.buang.as_ref().map_or(0, Vec::len),
            alasan: &self.alasan,
            langkah: &self.langkah,
            dibuat: self.dibuat,
            diperbarui: self.diperbarui,
        }
    }

    pub fn folder(&self, dasar: &Path) -> PathBuf {
        dasar.join(self.user_id.to_string()).join(&self.id)
    }

    /// File unggahan. Rekaman memakai ekstensi aslinya supaya ffmpeg mengenali wadahnya.
    pub fn export(&self, dasar: &Path) -> PathBuf {
        let ext = if self.jenis == "rekaman" {
            self.nama_file
                .rsplit_once('.')
                .map(|(_, e)| e.to_ascii_lowercase())
                .filter(|e| super::rekaman::REKAMAN.contains(&e.as_str()))
                .unwrap_or_else(|| "bin".into())
        } else {
            self.jenis.clone()
        };
        self.folder(dasar).join(format!("export.{ext}"))
    }

    /// Rekaman rapat atau transkrip Teams; hasilnya kartu ilmu, bukan tiket GLPI.
    pub fn rapat(&self) -> bool {
        matches!(self.jenis.as_str(), "rekaman" | "vtt")
    }
}

pub fn daftar(c: &Connection, user_id: i64) -> Result<Vec<Pekerjaan>> {
    let mut s = c.prepare(&format!(
        "{PILIH} WHERE user_id = ? ORDER BY dibuat DESC, rowid DESC"
    ))?;
    Ok(terbaca(s.query_map([user_id], Pekerjaan::dari)?)?)
}

/// Pekerjaan milik user. Baris dari versi yang lebih baru dianggap tidak ada.
fn cari(c: &Connection, user_id: i64, id: &str) -> Result<Option<Pekerjaan>> {
    match c.query_row(
        &format!("{PILIH} WHERE id = ? AND user_id = ?"),
        params![id, user_id],
        Pekerjaan::dari,
    ) {
        Ok(job) => Ok(Some(job)),
        Err(rusqlite::Error::QueryReturnedNoRows | rusqlite::Error::InvalidQuery) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub async fn milik(db: &Db, user_id: i64, id: String) -> Result<Pekerjaan, ApiError> {
    if !valid_id(&id) {
        return Err(tidak_ada());
    }
    db.call(move |c| cari(c, user_id, &id))
        .await
        .map_err(internal)?
        .ok_or_else(tidak_ada)
}

fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn berikut_transkrip(c: &Connection) -> Result<Option<Pekerjaan>> {
    Ok(c.query_row(
        &format!("{PILIH} WHERE tahap = 'transkrip' ORDER BY diperbarui, rowid LIMIT 1"),
        [],
        Pekerjaan::dari,
    )
    .optional()?)
}

pub fn buat(
    c: &Connection,
    user_id: i64,
    jenis: &str,
    nama: &str,
    nama_file: &str,
    ukuran: u64,
) -> Result<Pekerjaan> {
    let id = hex::encode(rand::random::<[u8; 16]>());
    c.execute(
        "INSERT INTO laporan_it_pekerjaan (id,user_id,jenis,nama,nama_file,ukuran,dibuat,diperbarui)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?7)",
        params![id,user_id,jenis,nama,nama_file,i64::try_from(ukuran)?,sekarang()],
    )?;
    cari(c, user_id, &id)?.ok_or_else(|| anyhow::anyhow!("Pekerjaan baru tidak ditemukan."))
}

pub fn tulis_potongan(
    c: &mut Connection,
    dasar: &Path,
    user_id: i64,
    id: &str,
    ofset: u64,
    isi: &[u8],
) -> Result<Result<Pekerjaan, ApiError>> {
    let tx = c.transaction()?;
    let Some(job) = cari(&tx, user_id, id)? else {
        return Ok(Err(tidak_ada()));
    };
    let Some(akhir) = ofset.checked_add(isi.len() as u64) else {
        return Ok(Err(ApiError::bad_request("Posisi potongan tidak valid.")));
    };
    if akhir <= job.diterima {
        return Ok(Ok(job));
    }
    if job.tahap != Tahap::Unggah || ofset != job.diterima || akhir > job.ukuran {
        return Ok(Err(konflik("Potongan tidak sesuai urutan unggahan.")));
    }
    std::fs::create_dir_all(job.folder(dasar))?;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(job.export(dasar))?;
    // Ulangi potongan dari posisi yang tercatat jika proses berhenti sebelum transaksi selesai.
    anyhow::ensure!(f.metadata()?.len() >= ofset, "Potongan sebelumnya hilang.");
    f.set_len(ofset)?;
    f.seek(std::io::SeekFrom::Start(ofset))?;
    f.write_all(isi)?;
    f.sync_data()?;
    tx.execute(
        "UPDATE laporan_it_pekerjaan
         SET diterima = ?1, diperbarui = ?2, tahap = CASE WHEN ?1 < ukuran THEN 'unggah'
             WHEN jenis = 'rekaman' THEN 'transkrip' WHEN jenis = 'vtt' THEN 'rangkum' ELSE 'baca' END
         WHERE id = ?3",
        params![i64::try_from(akhir)?,sekarang(),id],
    )?;
    let terbaru = cari(&tx, user_id, id)?.ok_or_else(|| anyhow::anyhow!("Pekerjaan hilang."))?;
    tx.commit()?;
    Ok(Ok(terbaru))
}

pub fn pemilik_diingat(c: &Connection, user_id: i64) -> Result<Option<String>> {
    Ok(c.query_row(
        "SELECT nama FROM laporan_it_pemilik WHERE user_id = ?",
        [user_id],
        |r| r.get(0),
    )
    .optional()?)
}

/// Daftar pengirim hasil baca. Kalau pemilik chat sudah ditentukan saat unggah dan ada di
/// daftar, langsung lanjut ke draf tanpa menunggu user memilih nama.
pub fn pengirim(c: &Connection, id: &str, nama: &[String], pemilik: Option<&str>) -> Result<()> {
    if pemilik.is_some_and(|p| nama.iter().any(|n| n == p)) {
        c.execute(
            "UPDATE laporan_it_pekerjaan SET tahap='draf', pengirim='[]', diperbarui=? WHERE id=? AND tahap='baca'",
            params![sekarang(), id],
        )?;
        return Ok(());
    }
    c.execute(
        "UPDATE laporan_it_pekerjaan SET tahap='pilih', pengirim=?, pemilik_chat=NULL, diperbarui=?
         WHERE id=? AND tahap='baca'",
        params![serde_json::to_string(nama)?, sekarang(), id],
    )?;
    Ok(())
}

pub fn pilih(
    c: &mut Connection,
    user_id: i64,
    id: &str,
    nama: &str,
) -> Result<Result<(), ApiError>> {
    let tx = c.transaction()?;
    let Some(job) = cari(&tx, user_id, id)? else {
        return Ok(Err(tidak_ada()));
    };
    if job.tahap != Tahap::Pilih {
        return Ok(Err(konflik("Pemilik chat sudah dipilih.")));
    }
    if !job.pengirim.iter().any(|n| n == nama) {
        return Ok(Err(ApiError::bad_request(
            "Pilih nama dari daftar pengirim.",
        )));
    }
    tx.execute(
        "INSERT INTO laporan_it_pemilik (user_id,nama) VALUES (?,?) ON CONFLICT(user_id) DO UPDATE SET nama=excluded.nama",
        params![user_id,nama],
    )?;
    tx.execute(
        "UPDATE laporan_it_pekerjaan SET tahap='draf', pemilik_chat=?, pengirim='[]', diperbarui=? WHERE id=?",
        params![nama,sekarang(),id],
    )?;
    tx.commit()?;
    Ok(Ok(()))
}

pub fn siap(c: &Connection, id: &str, jumlah: usize, ragu: usize) -> Result<()> {
    c.execute(
        "UPDATE laporan_it_pekerjaan SET tahap='cek', jumlah=?, ragu=?, langkah=NULL, diperbarui=?
         WHERE id=? AND tahap='draf'",
        params![i64::try_from(jumlah)?, i64::try_from(ragu)?, sekarang(), id],
    )?;
    Ok(())
}

pub fn langkah(c: &Connection, id: &str, teks: &str) -> Result<()> {
    c.execute(
        "UPDATE laporan_it_pekerjaan SET langkah=? WHERE id=? AND tahap IN ('transkrip','rangkum','draf','kirim')",
        params![teks, id],
    )?;
    Ok(())
}

/// Pekerjaan menunggu tab hub terbuka (jembatan browser): pindah ke belakang antrean.
pub fn tunggu(c: &Connection, id: &str, teks: &str) -> Result<()> {
    c.execute(
        "UPDATE laporan_it_pekerjaan SET langkah=?, diperbarui=? WHERE id=? AND tahap IN ('draf','kirim')",
        params![teks, sekarang(), id],
    )?;
    Ok(())
}

/// Kategori GLPI terakhir untuk akun GLPI tertentu milik user, supaya draf bisa disusun saat
/// GLPI tidak terjangkau. Akun GLPI lain tidak memakai simpanan ini.
/// Penanda menunggu tanpa memindahkan posisi di antrean, supaya pemindaian per halaman tidak
/// melompati pekerjaan lain.
pub fn tandai_menunggu(c: &Connection, id: &str, teks: &str) -> Result<()> {
    c.execute(
        "UPDATE laporan_it_pekerjaan SET langkah=? WHERE id=? AND tahap IN ('draf','kirim')",
        params![teks, id],
    )?;
    Ok(())
}

pub fn simpan_kategori(
    c: &Connection,
    user_id: i64,
    glpi_id: i64,
    kategori: &[String],
) -> Result<()> {
    c.execute(
        "INSERT INTO laporan_it_kategori (user_id,glpi_id,isi,diperbarui) VALUES (?,?,?,?)
         ON CONFLICT(user_id) DO UPDATE SET glpi_id=excluded.glpi_id, isi=excluded.isi,
             diperbarui=excluded.diperbarui",
        params![
            user_id,
            glpi_id,
            serde_json::to_string(kategori)?,
            sekarang()
        ],
    )?;
    Ok(())
}

pub fn kategori_tersimpan(
    c: &Connection,
    user_id: i64,
    glpi_id: i64,
) -> Result<Option<Vec<String>>> {
    let isi: Option<String> = c
        .query_row(
            "SELECT isi FROM laporan_it_kategori WHERE user_id=? AND glpi_id=?",
            params![user_id, glpi_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(isi.and_then(|isi| serde_json::from_str(&isi).ok()))
}

/// Pilihan saat unggah ekspor WhatsApp: rentang tanggal, dan nama pemilik chat kalau sudah
/// diketahui (tarikan WhatsApp Web menandai pesan user sendiri).
pub fn atur_awal(
    c: &Connection,
    id: &str,
    mulai: Option<&str>,
    sampai: Option<&str>,
    pemilik: Option<&str>,
) -> Result<()> {
    c.execute(
        "UPDATE laporan_it_pekerjaan SET mulai_tanggal=?, sampai_tanggal=?, pemilik_chat=? WHERE id=?",
        params![mulai, sampai, pemilik, id],
    )?;
    Ok(())
}

/// Nama chat WhatsApp Web yang terakhir dipilih user untuk ditarik.
pub fn pilihan_wa(c: &Connection, user_id: i64) -> Result<Vec<String>> {
    let isi: Option<String> = c
        .query_row(
            "SELECT isi FROM laporan_it_wa_pilihan WHERE user_id=?",
            [user_id],
            |r| r.get(0),
        )
        .optional()?;
    Ok(isi
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default())
}

pub fn simpan_pilihan_wa(c: &Connection, user_id: i64, nama: &[String]) -> Result<()> {
    c.execute(
        "INSERT INTO laporan_it_wa_pilihan (user_id,isi,diperbarui) VALUES (?,?,?)
         ON CONFLICT(user_id) DO UPDATE SET isi=excluded.isi, diperbarui=excluded.diperbarui",
        params![user_id, serde_json::to_string(nama)?, sekarang()],
    )?;
    Ok(())
}

/// Satu hari chat yang tiketnya sudah ada di GLPI lewat akun ini. `chat` kosong kalau nama
/// filenya umum; `sidik` kosong kalau hari itu tanpa pesan teks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HariDilaporkan {
    pub tanggal: String,
    pub chat: String,
    pub sidik: String,
    pub pekerjaan: String,
    /// Dicatat tanpa tiket karena sebanyak ini foto/media hari itu tidak ikut di ekspor; 0
    /// untuk hari biasa.
    pub media_hilang: usize,
}

pub fn hari_dilaporkan(c: &Connection, user_id: i64, glpi_id: i64) -> Result<Vec<HariDilaporkan>> {
    let mut s = c.prepare(
        "SELECT tanggal,chat,sidik,pekerjaan,media_hilang FROM laporan_it_hari_dilaporkan
         WHERE user_id=? AND glpi_id=?",
    )?;
    let hari = s
        .query_map(params![user_id, glpi_id], |r| {
            Ok(HariDilaporkan {
                tanggal: r.get(0)?,
                chat: r.get(1)?,
                sidik: r.get(2)?,
                pekerjaan: r.get(3)?,
                media_hilang: usize::try_from(r.get::<_, i64>(4)?).unwrap_or(0),
            })
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(hari)
}

/// Pencatat pertama tetap menjadi pemilik hari itu, supaya kartunya yang ditolak masih bisa
/// dicoba lagi oleh pekerjaannya sendiri. Hari yang dicatat tanpa tiket karena medianya hilang
/// berpindah ke pekerjaan yang kemudian membuat tiketnya; jumlah media hilangnya hanya turun.
pub fn catat_hari_dilaporkan(
    c: &Connection,
    user_id: i64,
    glpi_id: i64,
    chat: &str,
    pekerjaan: &str,
    hari: &[(String, String, usize)],
) -> Result<()> {
    let mut s = c.prepare(
        "INSERT INTO laporan_it_hari_dilaporkan
           (user_id,glpi_id,tanggal,chat,sidik,pekerjaan,media_hilang,dibuat)
         VALUES (?,?,?,?,?,?,?,?)
         ON CONFLICT(user_id,glpi_id,tanggal,chat,sidik) DO UPDATE SET
           pekerjaan=CASE WHEN excluded.media_hilang=0 THEN excluded.pekerjaan
                          ELSE laporan_it_hari_dilaporkan.pekerjaan END,
           media_hilang=excluded.media_hilang, dibuat=excluded.dibuat
         WHERE excluded.media_hilang < laporan_it_hari_dilaporkan.media_hilang",
    )?;
    for (tanggal, sidik, media_hilang) in hari {
        s.execute(params![
            user_id,
            glpi_id,
            tanggal,
            chat,
            sidik,
            pekerjaan,
            *media_hilang as i64,
            sekarang()
        ])?;
    }
    Ok(())
}

pub fn hapus_kategori(c: &Connection, user_id: i64) -> Result<()> {
    c.execute("DELETE FROM laporan_it_kategori WHERE user_id=?", [user_id])?;
    Ok(())
}

/// Beberapa pekerjaan terdepan di antrean utama, supaya pekerjaan yang menunggu tab hub bisa
/// dilewati tanpa menahan yang lain.
pub fn calon(c: &Connection, n: usize, ofset: usize) -> Result<Vec<Pekerjaan>> {
    let mut s = c.prepare(&format!(
        "{PILIH} WHERE tahap IN {ANTRE} ORDER BY diperbarui, rowid LIMIT ? OFFSET ?"
    ))?;
    Ok(terbaca(s.query_map(
        params![i64::try_from(n)?, i64::try_from(ofset)?],
        Pekerjaan::dari,
    )?)?)
}

pub fn hapus_langkah(c: &Connection, id: &str) -> Result<()> {
    c.execute(
        "UPDATE laporan_it_pekerjaan SET langkah=NULL WHERE id=? AND tahap IN ('draf','kirim')",
        [id],
    )?;
    Ok(())
}

pub fn transkrip_selesai(c: &Connection, id: &str) -> Result<()> {
    c.execute(
        "UPDATE laporan_it_pekerjaan SET tahap='rangkum', langkah=NULL, diperbarui=?
         WHERE id=? AND tahap='transkrip'",
        params![sekarang(), id],
    )?;
    Ok(())
}

pub fn rapat_siap(c: &Connection, id: &str, jumlah: usize, ragu: usize) -> Result<()> {
    c.execute(
        "UPDATE laporan_it_pekerjaan SET tahap='cek', jumlah=?, ragu=?, langkah=NULL, diperbarui=?
         WHERE id=? AND tahap='rangkum'",
        params![i64::try_from(jumlah)?, i64::try_from(ragu)?, sekarang(), id],
    )?;
    Ok(())
}

pub fn simpan_rapat(c: &Connection, job: &Pekerjaan, buang: &[String]) -> Result<bool> {
    Ok(c.execute(
        "UPDATE laporan_it_pekerjaan SET tahap='tersimpan', buang=?, diperbarui=?
         WHERE id=? AND user_id=? AND tahap='cek' AND jenis IN ('rekaman','vtt')",
        params![
            serde_json::to_string(buang)?,
            sekarang(),
            job.id,
            job.user_id
        ],
    )? == 1)
}

pub fn antre_kirim(
    c: &Connection,
    job: &Pekerjaan,
    buang: &[String],
    pemilik_glpi: i64,
) -> Result<bool> {
    Ok(c.execute(
        "UPDATE laporan_it_pekerjaan SET tahap='kirim', buang=?, pemilik_glpi=?, diperbarui=?
         WHERE id=? AND user_id=? AND tahap='cek' AND jenis IN ('zip','txt')",
        params![
            serde_json::to_string(buang)?,
            pemilik_glpi,
            sekarang(),
            job.id,
            job.user_id
        ],
    )? == 1)
}

pub fn hasil_kirim(c: &Connection, id: &str, hasil: &Hasil, gagal: Option<&str>) -> Result<()> {
    c.execute(
        "UPDATE laporan_it_pekerjaan SET hasil=?1, alasan=?2, langkah=NULL, diperbarui=?3,
         tahap=CASE WHEN ?2 IS NULL THEN 'bersihkan' ELSE 'gagal' END,
         ulang=CASE WHEN ?2 IS NULL THEN NULL ELSE 'kirim' END
         WHERE id=?4 AND tahap='kirim'",
        params![serde_json::to_string(hasil)?, gagal, sekarang(), id],
    )?;
    Ok(())
}

pub fn selesai(c: &Connection, id: &str) -> Result<()> {
    c.execute(
        "UPDATE laporan_it_pekerjaan SET tahap='terkirim', diperbarui=? WHERE id=? AND tahap='bersihkan'",
        params![sekarang(),id],
    )?;
    Ok(())
}

pub fn gagal(c: &Connection, id: &str, alasan: &str, ulang: Option<&str>) -> Result<()> {
    c.execute(
        &format!(
            "UPDATE laporan_it_pekerjaan SET tahap='gagal', alasan=?, ulang=?, langkah=NULL, diperbarui=?
                  WHERE id=? AND tahap IN {DIPROSES}"
        ),
        params![alasan, ulang, sekarang(), id],
    )?;
    Ok(())
}

/// Gagal hanya kalau pekerjaan masih di tahap yang sedang dikerjakan pemanggil.
pub fn gagal_dari(
    c: &Connection,
    id: &str,
    tahap: &str,
    alasan: &str,
    ulang: Option<&str>,
) -> Result<()> {
    c.execute(
        "UPDATE laporan_it_pekerjaan SET tahap='gagal', alasan=?, ulang=?, langkah=NULL, diperbarui=?
         WHERE id=? AND tahap=?",
        params![alasan, ulang, sekarang(), id, tahap],
    )?;
    Ok(())
}

pub fn ulang(c: &Connection, user_id: i64, id: &str) -> Result<bool> {
    Ok(c.execute(
        "UPDATE laporan_it_pekerjaan SET tahap=ulang, alasan=NULL, ulang=NULL, diperbarui=?
         WHERE id=? AND user_id=? AND tahap='gagal' AND ulang IS NOT NULL",
        params![sekarang(), id, user_id],
    )? == 1)
}

/// Hapus pekerjaan. `ganti`: penggantian otomatis oleh Tarik ulang, yang menolak pekerjaan
/// yang pernah masuk tahap kirim. Tiketnya bisa sudah ada di GLPI walaupun `hasil` belum tertulis
/// (kiriman berhenti di tengah), dan hanya catatan di folder ini yang mencegah tiket itu dibuat lagi.
pub fn hapus(
    c: &mut Connection,
    dasar: &Path,
    user_id: i64,
    id: &str,
    ganti: bool,
) -> Result<Result<(), ApiError>> {
    let tx = c.transaction()?;
    let Some(job) = cari(&tx, user_id, id)? else {
        return Ok(Err(tidak_ada()));
    };
    if job.tahap.mengirim() {
        return Ok(Err(konflik(SEDANG_DIKIRIM)));
    }
    if matches!(
        job.tahap,
        Tahap::Baca | Tahap::Draf | Tahap::Transkrip | Tahap::Rangkum
    ) {
        return Ok(Err(konflik("Tunggu sampai pekerjaan selesai diproses.")));
    }
    let folder = job.folder(dasar);
    let _kunci = match crate::laporan::catatan::coba_kunci(&folder) {
        Ok(Some(kunci)) => Some(kunci),
        Ok(None) => return Ok(Err(konflik(SEDANG_DIKIRIM))),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => return Ok(Err(konflik(SEDANG_DIKIRIM))),
        Err(e) => return Err(e.into()),
    };
    if !crate::laporan::catatan::baca_tertunda(&folder)?.is_empty() {
        return Ok(Err(konflik(
            "Ada tiket yang belum pasti. Hubungi IT untuk memeriksanya sebelum menghapus pekerjaan.",
        )));
    }
    if ganti
        && (job.tahap == Tahap::Terkirim
            || job.pemilik_glpi.is_some()
            || !crate::laporan::catatan::baca_terkirim(&folder)?.is_empty())
    {
        return Ok(Err(konflik(PERNAH_DIKIRIM)));
    }
    // Hapus draf sambil jalur kunci masih ada. CLI yang datang ketika folder sedang
    // dibuang tidak akan menemukan draf untuk dikirim.
    hapus_folder(&folder.join("draf"))?;
    hapus_folder(&folder)?;
    tx.execute("DELETE FROM laporan_it_pekerjaan WHERE id=?", [id])?;
    tx.commit()?;
    Ok(Ok(()))
}

fn hapus_folder(folder: &Path) -> Result<()> {
    match std::fs::remove_dir_all(folder) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    Ok(())
}

pub fn hapus_unggahan_lama(c: &mut Connection, dasar: &Path, sebelum: i64) -> Result<()> {
    let tx = c.transaction()?;
    let lama: Vec<_> = {
        let mut s = tx.prepare(&format!("{PILIH} WHERE tahap='unggah' AND diperbarui<?"))?;
        terbaca(s.query_map([sebelum], Pekerjaan::dari)?)?
    };
    let mut gagal = None;
    for job in lama {
        if let Err(e) = hapus_folder(&job.folder(dasar)) {
            gagal.get_or_insert(e);
            continue;
        }
        tx.execute("DELETE FROM laporan_it_pekerjaan WHERE id=?", [&job.id])?;
    }
    tx.commit()?;
    gagal.map_or(Ok(()), Err)
}
