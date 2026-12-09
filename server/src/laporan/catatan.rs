//! Catatan kiriman GLPI di folder keluaran. Satu proses `kirim` memegang kunci folder, semua
//! file ditulis atomik, file yang rusak membuat proses berhenti (bukan dianggap kosong), dan
//! catatan terikat ke satu alamat GLPI supaya nomor tiket tidak dipakai di server lain.

use anyhow::{Context, bail};
use serde::{Serialize, de::DeserializeOwned};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

const KUNCI: &str = "kirim.kunci";
const PENANDA_LAMA: &str = "kirim.lock";
const TERKIRIM: &str = "terkirim.json";
const LAMPIRAN: &str = "link-terkirim.json";
const TERTUNDA: &str = "tiket-tertunda.json";
const HARI: &str = "hari-terkirim.json";
const GLPI: &str = "glpi.json";
/// Penanda di daftar lampiran: lampiran tiket ini dicatat satu per satu.
pub const TANDA_LAMPIRAN: &str = "lampiran-dicatat";

pub fn sidik(isi: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(isi))
}

fn baca<T: DeserializeOwned + Default>(path: &Path) -> anyhow::Result<T> {
    match std::fs::read_to_string(path) {
        Ok(s) => serde_json::from_str(&s).map_err(|_| {
            anyhow::anyhow!(
                "{} rusak; perbaiki atau pulihkan dulu sebelum mengirim lagi.",
                path.display()
            )
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(_) => bail!("{} tidak bisa dibaca.", path.display()),
    }
}

/// Tulis ke file sementara lalu ganti nama, supaya file lama tetap utuh kalau proses mati.
pub fn tulis_atomik(path: &Path, isi: &[u8]) -> anyhow::Result<()> {
    // Nama sementara unik, supaya dua proses yang menulis file yang sama tidak saling menimpa
    // file sementaranya.
    let sementara = path.with_extension(format!("{:08x}.tmp", rand::random::<u32>()));
    std::fs::write(&sementara, isi)
        .with_context(|| format!("{} tidak bisa ditulis.", sementara.display()))?;
    std::fs::rename(&sementara, path).map_err(|_| {
        let _ = std::fs::remove_file(&sementara);
        anyhow::anyhow!("{} tidak bisa ditulis.", path.display())
    })
}

fn tulis<T: Serialize>(path: &Path, nilai: &T) -> anyhow::Result<()> {
    tulis_atomik(path, serde_json::to_string_pretty(nilai)?.as_bytes())
}

pub struct KunciKirim {
    _file: File,
    penanda: PathBuf,
}

impl Drop for KunciKirim {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.penanda);
    }
}

pub fn coba_kunci(dir: &Path) -> io::Result<Option<KunciKirim>> {
    let file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join(KUNCI))?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(None),
        Err(TryLockError::Error(e)) => return Err(e),
    }
    // CLI lama hanya memakai penanda create_new. Hapus penanda sebelum kunci OS dilepas.
    let penanda = dir.join(PENANDA_LAMA);
    buat_penanda(&penanda)?;
    Ok(Some(KunciKirim {
        _file: file,
        penanda,
    }))
}

/// Isi penanda buatan pengirim versi ini. Penanda CLI lama selalu kosong.
const ISI_PENANDA: &[u8] = b"kunci-os
";

/// Membuat penanda lama untuk menahan CLI lama. Penanda berisi `ISI_PENANDA` yang tertinggal
/// berasal dari pengirim versi ini yang mati mendadak: karena kunci OS sudah kita pegang,
/// pemiliknya pasti sudah tidak jalan, jadi penanda itu basi dan ditimpa. Penanda kosong milik
/// CLI lama yang mungkin masih mengirim, jadi ditolak.
fn buat_penanda(penanda: &Path) -> io::Result<()> {
    use std::io::Write;
    for _ in 0..2 {
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(penanda)
        {
            Ok(mut f) => return f.write_all(ISI_PENANDA),
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                if std::fs::read(penanda).is_ok_and(|isi| isi == ISI_PENANDA) {
                    std::fs::remove_file(penanda)?;
                    continue;
                }
                return Err(io::Error::new(
                    e.kind(),
                    format!(
                        "Ada proses kirim lain di folder ini ({} ada). Hapus file itu kalau yakin tidak ada.",
                        penanda.display()
                    ),
                ));
            }
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        ErrorKind::AlreadyExists,
        format!("Penanda {} tidak bisa dibuat.", penanda.display()),
    ))
}

pub fn baca_tertunda(dir: &Path) -> anyhow::Result<BTreeSet<String>> {
    baca(&dir.join(TERTUNDA))
}

/// Kunci tiket yang sudah dibuat di GLPI.
pub fn baca_terkirim(dir: &Path) -> anyhow::Result<BTreeSet<String>> {
    Ok(baca::<BTreeMap<String, i64>>(&dir.join(TERKIRIM))?
        .into_keys()
        .collect())
}

pub struct Catatan {
    dir: PathBuf,
    /// Kunci tiket → nomor tiket GLPI.
    pub terkirim: BTreeMap<String, i64>,
    /// Lampiran yang sudah terkirim: `"<id> <url>"`, `"<id> foto:<nama>"`, `"<id> aktivitas"`.
    pub lampiran: BTreeSet<String>,
    /// Tiket yang sedang atau pernah dikirim tanpa jawaban pasti dari GLPI.
    pub tertunda: BTreeSet<String>,
    /// Sidik draf hari itu saat pertama dikirim.
    pub hari: BTreeMap<String, String>,
    _kunci: KunciKirim,
}

impl Catatan {
    /// Buka catatan untuk alamat GLPI ini. `ikat` false untuk percobaan (`--coba`): alamat
    /// dicocokkan tetapi tidak dicatat.
    pub fn buka(dir: &Path, glpi: &str, ikat: bool) -> anyhow::Result<Self> {
        let kunci = coba_kunci(dir)?.context("Ada proses kirim lain di folder ini.")?;
        let mut c = Self {
            dir: dir.to_path_buf(),
            terkirim: BTreeMap::new(),
            lampiran: BTreeSet::new(),
            tertunda: BTreeSet::new(),
            hari: BTreeMap::new(),
            _kunci: kunci,
        };
        let ikatan: BTreeMap<String, String> = baca(&dir.join(GLPI))?;
        match ikatan.get("glpi") {
            Some(lama) if lama != glpi => bail!(
                "Folder ini pernah dikirim ke GLPI lain ({lama}). Pakai folder keluaran terpisah per server GLPI."
            ),
            Some(_) => {}
            None if ikat => tulis(&dir.join(GLPI), &BTreeMap::from([("glpi", glpi)]))?,
            None => {}
        }
        c.terkirim = baca(&dir.join(TERKIRIM))?;
        c.lampiran = baca(&dir.join(LAMPIRAN))?;
        c.tertunda = baca_tertunda(dir)?;
        c.hari = baca(&dir.join(HARI))?;
        Ok(c)
    }

    pub fn sudah_hari(&self, tanggal: &str) -> bool {
        let awalan = format!("{tanggal}-");
        self.terkirim.keys().any(|k| k.starts_with(&awalan))
    }

    /// Ada tiket hari ini yang statusnya belum pasti. Seluruh hari ditahan, karena draf yang
    /// disusun ulang bisa memberi tiket yang sama kunci lain.
    pub fn tertunda_hari(&self, tanggal: &str) -> bool {
        let awalan = format!("{tanggal}-");
        self.tertunda.iter().any(|k| k.starts_with(&awalan))
    }

    /// Dicatat sebelum tiket dikirim: kalau proses mati sebelum jawaban GLPI tersimpan, tiket
    /// ini tidak dikirim ulang otomatis.
    pub fn tunda(&mut self, kunci: &str) -> anyhow::Result<()> {
        self.tertunda.insert(kunci.to_string());
        tulis(&self.dir.join(TERTUNDA), &self.tertunda)
    }

    /// GLPI menolak tiket sebelum menyimpannya, jadi boleh dicoba lagi nanti.
    pub fn lepas(&mut self, kunci: &str) -> anyhow::Result<()> {
        self.tertunda.remove(kunci);
        tulis(&self.dir.join(TERTUNDA), &self.tertunda)
    }

    pub fn terkirim(
        &mut self,
        kunci: &str,
        id: i64,
        tanggal: &str,
        sidik_draf: &str,
    ) -> anyhow::Result<()> {
        // Urutan tulis: sidik draf hari itu, penanda lampiran, lalu nomor tiket. Kalau proses
        // mati di tengah, tiket tetap tertunda (hari ditahan), dan tiket yang tercatat selalu
        // punya sidik draf dan penanda, jadi lampiran ulang hanya memakai draf yang sama.
        if !self.hari.contains_key(tanggal) {
            self.hari
                .insert(tanggal.to_string(), sidik_draf.to_string());
            tulis(&self.dir.join(HARI), &self.hari)?;
        }
        self.lampiran.insert(format!("{id} {TANDA_LAMPIRAN}"));
        tulis(&self.dir.join(LAMPIRAN), &self.lampiran)?;
        self.terkirim.insert(kunci.to_string(), id);
        tulis(&self.dir.join(TERKIRIM), &self.terkirim)?;
        self.lepas(kunci)
    }

    pub fn lampiran_terkirim(&mut self, tanda: String) -> anyhow::Result<()> {
        self.lampiran.insert(tanda);
        tulis(&self.dir.join(LAMPIRAN), &self.lampiran)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(nama: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("app-catatan-{nama}-{}", rand::random::<u32>()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn kunci_folder_ikatan_glpi_dan_file_rusak() {
        let d = folder("kunci");
        {
            let mut c = Catatan::buka(&d, "https://glpi.contoh.test", true).unwrap();
            assert!(
                Catatan::buka(&d, "https://glpi.contoh.test", true).is_err(),
                "kunci ganda"
            );
            c.tunda("2026-01-12-aa").unwrap();
            c.terkirim("2026-01-12-aa", 101, "2026-01-12", "sidik")
                .unwrap();
            c.lampiran_terkirim("101 foto:IMG-1.jpg".into()).unwrap();
        }
        // Kunci dilepas setelah selesai, catatan terbaca lagi.
        let c = Catatan::buka(&d, "https://glpi.contoh.test", true).unwrap();
        assert_eq!(c.terkirim["2026-01-12-aa"], 101);
        assert!(c.tertunda.is_empty() && c.sudah_hari("2026-01-12") && !c.sudah_hari("2026-01-1"));
        assert_eq!(c.hari["2026-01-12"], "sidik");
        assert!(c.lampiran.contains("101 foto:IMG-1.jpg"));
        assert!(c.lampiran.contains(&format!("101 {TANDA_LAMPIRAN}")));
        assert!(!c.tertunda_hari("2026-01-12"));
        drop(c);
        let mut c = Catatan::buka(&d, "https://glpi.contoh.test", true).unwrap();
        c.tunda("2026-01-13-bb").unwrap();
        assert!(c.tertunda_hari("2026-01-13") && !c.tertunda_hari("2026-01-12"));
        // Tidak ada file sementara yang tertinggal.
        assert!(
            std::fs::read_dir(&d).unwrap().all(|e| !e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .ends_with(".tmp"))
        );
        drop(c);
        // Server GLPI lain ditolak.
        assert!(Catatan::buka(&d, "https://glpi-lain.contoh.test", true).is_err());
        // Catatan rusak tidak dianggap kosong.
        std::fs::write(d.join(TERKIRIM), "{ rusak").unwrap();
        let e = Catatan::buka(&d, "https://glpi.contoh.test", true)
            .err()
            .unwrap();
        assert!(e.to_string().contains("rusak"));
        assert!(
            coba_kunci(&d).unwrap().is_some(),
            "kunci dilepas walau gagal"
        );
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn percobaan_tidak_mengikat_alamat() {
        let d = folder("coba");
        drop(Catatan::buka(&d, "https://staging.contoh.test", false).unwrap());
        drop(Catatan::buka(&d, "https://glpi.contoh.test", true).unwrap());
        assert!(Catatan::buka(&d, "https://staging.contoh.test", true).is_err());
        assert_eq!(sidik(b"a"), sidik(b"a"));
        assert_ne!(sidik(b"a"), sidik(b"b"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn file_kunci_yang_tertinggal_bisa_dipakai_lagi() {
        let d = folder("tertinggal");
        std::fs::write(d.join(KUNCI), []).unwrap();
        drop(Catatan::buka(&d, "https://glpi.contoh.test", true).unwrap());
        assert!(d.join(KUNCI).exists());
        drop(Catatan::buka(&d, "https://glpi.contoh.test", true).unwrap());
        // Pengirim versi ini yang mati mendadak meninggalkan penanda berisi ISI_PENANDA:
        // penanda itu basi dan tidak menahan pekerjaan.
        std::fs::write(d.join(PENANDA_LAMA), ISI_PENANDA).unwrap();
        drop(Catatan::buka(&d, "https://glpi.contoh.test", true).unwrap());
        assert!(!d.join(PENANDA_LAMA).exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn pengirim_lama_dan_baru_saling_menunggu() {
        let d = folder("cli-lama");
        let penanda = d.join(PENANDA_LAMA);
        let kunci_lama = || {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&penanda)
        };
        drop(kunci_lama().unwrap());
        let galat = Catatan::buka(&d, "https://glpi.contoh.test", true)
            .err()
            .unwrap();
        assert!(
            galat
                .to_string()
                .contains("Hapus file itu kalau yakin tidak ada.")
        );
        assert!(penanda.exists());
        std::fs::remove_file(&penanda).unwrap();

        let catatan = Catatan::buka(&d, "https://glpi.contoh.test", true).unwrap();
        assert_eq!(kunci_lama().unwrap_err().kind(), ErrorKind::AlreadyExists);
        drop(catatan);
        drop(kunci_lama().unwrap());
        std::fs::remove_dir_all(d).unwrap();
    }
}
