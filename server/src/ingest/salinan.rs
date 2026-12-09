//! Salinan: file di satu sumber yang isinya sama persis dengan file lain (file yang sama
//! disimpan beberapa kali, dengan nama atau kode ARCHIVE berbeda). Hanya satu file per kelompok
//! yang isinya diindeks; salinannya tetap tampil di Sumber Data dan bisa dicari namanya, tapi
//! isinya tidak muncul berulang di hasil pencarian.

use super::{NAME_ONLY_VERSION, document_years, file_stamp, file_type, status};
use crate::db::Db;
use crate::search::{DocIndex, INDEX_TABLE, NewChunk};
use anyhow::Result;
use futures::StreamExt;
use rusqlite::params;
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};
use tantivy::IndexWriter;

/// Bagian paket Office yang ditulis ulang shared storage/ARCHIVE di setiap unggahan (ID dokumen,
/// info simpan). Dua salinan file yang sama berbeda byte-nya hanya di bagian ini.
const METADATA_PARTS: [&str; 2] = ["customXml/", "docProps/"];
const OOXML: [&str; 6] = ["docx", "docm", "xlsx", "xlsm", "pptx", "pptm"];
/// File yang disidik bersamaan.
const PARALLEL: usize = 4;

/// Sidik isi file: Office (OOXML) dari daftar bagian paket beserta CRC-nya tanpa bagian
/// metadata, file lain dari SHA-256 seluruh byte. `None` kalau file tidak terbaca, masih
/// placeholder shared storage (membukanya memicu unduhan), atau sudah berbeda dari `stamp` (ukuran
/// dan waktu ubah saat isinya diindeks), karena sidik harus mewakili isi yang ada di index.
pub(super) fn sidik_isi(path: &Path, ext: &str, stamp: (i64, i64)) -> Option<String> {
    use sha2::{Digest, Sha256};
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || file_stamp(&meta) != stamp || placeholder(&meta) {
        return None;
    }
    let sidik = if OOXML.contains(&ext)
        && let Some(parts) = ooxml_parts(path)
    {
        let mut hash = Sha256::new();
        for (name, crc, size) in parts {
            hash.update(format!("{name}\0{crc:08x}\0{size}\n").as_bytes());
        }
        format!("z{}", hex::encode(hash.finalize()))
    } else {
        let mut file = std::fs::File::open(path).ok()?;
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = file.read(&mut buf).ok()?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
        }
        format!("b{}", hex::encode(hash.finalize()))
    };
    // File diganti selagi dibaca: sidiknya milik isi lain.
    let after = std::fs::symlink_metadata(path).ok()?;
    (file_stamp(&after) == stamp).then_some(sidik)
}

/// File ada di disk, bukan placeholder shared storage.
fn local(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_file() && !placeholder(&meta))
}

#[cfg(windows)]
fn placeholder(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    };
    meta.file_attributes()
        & (FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_OPEN
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
        != 0
}

#[cfg(not(windows))]
fn placeholder(_: &std::fs::Metadata) -> bool {
    false
}

/// Nama, CRC, dan ukuran setiap bagian paket kecuali metadata, urut nama. Hanya direktori
/// zip yang dibaca; isi bagian tidak dibuka.
fn ooxml_parts(path: &Path) -> Option<Vec<(String, u32, u64)>> {
    let file = std::fs::File::open(path).ok()?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file)).ok()?;
    let mut parts = Vec::with_capacity(zip.len());
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i).ok()?;
        let name = entry.name().to_owned();
        if METADATA_PARTS.iter().any(|prefix| name.starts_with(prefix)) {
            continue;
        }
        parts.push((name, entry.crc32(), entry.size()));
    }
    parts.sort();
    Some(parts)
}

/// Urutan pilihan file asli: hasil baca model (berbayar, dan ingest biasa tidak bisa
/// mengembalikannya), lalu teks ARCHIVE PDF formulir (lebih lengkap dari teks aslinya, lihat
/// `templat`), lalu isi yang dibaca sendiri (tabel per sheet, halaman), lalu teks ARCHIVE.
/// `None` untuk status tanpa isi.
fn rank(state: &str, templat: bool) -> Option<u8> {
    match state {
        status::VISION => Some(0),
        status::ARCHIVE if templat => Some(1),
        status::OK => Some(2),
        status::ARCHIVE => Some(3),
        _ => None,
    }
}

struct Baris {
    id: i64,
    rel_path: String,
    title: String,
    kind: String,
    status: String,
    visibility: String,
    root: String,
    size: i64,
    mtime: i64,
    indexed_at: i64,
    chunks: i64,
    /// Tahun di index (path, tanggal dokumen, atau waktu ubah), sama dengan saat dibaca.
    years: Vec<i64>,
    sidik: Option<String>,
    sidik_indexed_at: Option<i64>,
    salinan_dari: Option<i64>,
    templat: bool,
}

/// Hasil satu kali penandaan.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Hasil {
    /// File yang baru ditandai sebagai salinan.
    pub baru: usize,
    /// Semua salinan di sumber ini setelah penandaan.
    pub total: usize,
    /// Salinan yang kehilangan file aslinya atau isinya berubah (`rel_path`); ingest
    /// membacanya ulang.
    pub ulang: Vec<String>,
    /// Salinan yang sudah dibaca ulang di putaran sebelumnya pada ingest yang sama.
    pub dibaca_ulang_tadi: usize,
    /// Status dan jumlah potongan sebelumnya dari file yang baru ditandai.
    pub jadi: Vec<(String, i64)>,
}

/// Tahun dokumen di index, dihitung seperti saat file dibaca.
fn years(rel_path: &str, doc_date: Option<&str>, mtime: i64) -> Vec<i64> {
    let doc_year = doc_date
        .and_then(|d| d.get(..4))
        .and_then(|y| y.parse().ok());
    let modified = u64::try_from(mtime)
        .ok()
        .filter(|&ms| ms > 0)
        .map(|ms| UNIX_EPOCH + Duration::from_millis(ms));
    document_years(Path::new(rel_path), doc_year, modified)
}

enum Ubah {
    /// Isi diganti entri nama; menunjuk ke file asli ini.
    Jadi(i64),
    /// Sudah salinan, file aslinya berganti.
    Pindah(i64),
    /// Salinan yang sekarang berdiri sendiri: dibaca ulang.
    BacaUlang,
}

/// Menandai salinan di `source` setelah file-filenya dibaca. `seen` berisi file yang ada di
/// sumber pada ingest ini; file lain akan dihapus barisnya, jadi tidak menjadi file asli.
/// Sidik dihitung ulang kalau belum ada atau ditulis sebelum baris terakhir dibaca (misalnya
/// oleh binary lama). Dalam satu kelompok (label, folder sumber, tahun, dan sidik sama), file
/// asli adalah file berisi dengan `rank` terbaik lalu path terkecil. Tahun ikut menjadi kunci
/// supaya filter tahun tetap menemukan isinya.
pub(super) async fn tandai(
    db: &Db,
    index: &DocIndex,
    writer: &mut IndexWriter,
    source: &str,
    acl: &[String],
    seen: &HashSet<(String, String)>,
) -> Result<Hasil> {
    let name = source.to_owned();
    let mut rows: Vec<Baris> = db
        .call(move |c| {
            let mut stmt = c.prepare(&format!(
                "SELECT id, rel_path, title, kind, status, visibility, root, size, mtime,
                        indexed_at, chunks, doc_date, sidik_isi, sidik_indexed_at, salinan_dari, templat
                 FROM {INDEX_TABLE} WHERE source = ?1"
            ))?;
            let rows = stmt
                .query_map([name], |r| {
                    let rel_path: String = r.get(1)?;
                    let mtime: i64 = r.get(8)?;
                    let doc_date: Option<String> = r.get(11)?;
                    Ok(Baris {
                        id: r.get(0)?,
                        years: years(&rel_path, doc_date.as_deref(), mtime),
                        rel_path,
                        title: r.get(2)?,
                        kind: r.get(3)?,
                        status: r.get(4)?,
                        visibility: r.get(5)?,
                        root: r.get(6)?,
                        size: r.get(7)?,
                        mtime,
                        indexed_at: r.get(9)?,
                        chunks: r.get(10)?,
                        sidik: r.get(12)?,
                        sidik_indexed_at: r.get(13)?,
                        salinan_dari: r.get(14)?,
                        templat: r.get::<_, i64>(15)? != 0,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
        .await?;

    let present = |r: &Baris| seen.contains(&(source.to_owned(), r.rel_path.clone()));
    let calon = |r: &Baris| rank(&r.status, r.templat).is_some() || r.status == status::SALINAN;
    for r in &mut rows {
        if r.sidik_indexed_at != Some(r.indexed_at) {
            r.sidik = None;
        }
    }
    let need: Vec<(usize, std::path::PathBuf, String, (i64, i64))> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r.sidik.is_none() && calon(r) && present(r))
        .map(|(i, r)| {
            let path = Path::new(&r.root).join(&r.rel_path);
            (i, path, r.kind.clone(), (r.size, r.mtime))
        })
        .collect();
    let computed: Vec<(usize, Option<String>)> =
        futures::stream::iter(need.into_iter().map(|(i, path, kind, stamp)| async move {
            let sidik = tokio::task::spawn_blocking(move || sidik_isi(&path, &kind, stamp))
                .await
                .ok()
                .flatten();
            (i, sidik)
        }))
        .buffer_unordered(PARALLEL)
        .collect()
        .await;
    let mut sidik_baru = Vec::new();
    for (i, sidik) in computed {
        if let Some(sidik) = sidik {
            sidik_baru.push((rows[i].id, sidik.clone(), rows[i].indexed_at));
            rows[i].sidik = Some(sidik);
        }
    }
    if !sidik_baru.is_empty() {
        db.call(move |c| {
            let tx = c.transaction()?;
            {
                let mut stmt = tx.prepare(&format!(
                    "UPDATE {INDEX_TABLE} SET sidik_isi = ?2, sidik_indexed_at = ?3
                     WHERE id = ?1 AND indexed_at = ?3"
                ))?;
                for (id, sidik, indexed_at) in &sidik_baru {
                    stmt.execute(params![id, sidik, indexed_at])?;
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
    }
    // Baris berisi yang sidiknya tidak diketahui kali ini (file dikunci, placeholder, atau
    // berubah): tidak ikut dikelompokkan, dan salinan yang menunjuk ke sana tetap menunjuk.
    let unknown: HashSet<i64> = rows
        .iter()
        .filter(|r| r.sidik.is_none() && calon(r) && present(r))
        .map(|r| r.id)
        .collect();

    let mut groups: HashMap<(&str, &str, &[i64], &str), Vec<usize>> = HashMap::new();
    for (i, r) in rows.iter().enumerate() {
        if let Some(sidik) = &r.sidik
            && calon(r)
            && present(r)
        {
            groups
                .entry((&r.visibility, &r.root, &r.years, sidik))
                .or_default()
                .push(i);
        }
    }
    let mut plan: Vec<(usize, Ubah)> = Vec::new();
    let mut linked = HashSet::new();
    for members in groups.values().filter(|m| m.len() > 1) {
        if members
            .iter()
            .all(|&i| rank(&rows[i].status, rows[i].templat).is_none())
        {
            // Semua anggota sudah salinan (file aslinya hilang atau berubah): satu dibaca
            // ulang dan menjadi file asli baru, sisanya pindah ke file itu di putaran
            // berikutnya. File yang sudah ada di disk didahulukan supaya tidak memicu unduhan.
            let first = *members
                .iter()
                .min_by_key(|&&i| {
                    let r = &rows[i];
                    (!local(&Path::new(&r.root).join(&r.rel_path)), &r.rel_path)
                })
                .expect("kelompok tidak kosong");
            linked.extend(members.iter().copied().filter(|&i| i != first));
            continue;
        }
        let original = *members
            .iter()
            .min_by_key(|&&i| {
                let r = &rows[i];
                (rank(&r.status, r.templat).unwrap_or(u8::MAX), &r.rel_path)
            })
            .expect("kelompok tidak kosong");
        let original_id = rows[original].id;
        for &i in members {
            if i == original {
                continue;
            }
            linked.insert(i);
            // Hasil model lain tidak diganti entri nama: teksnya hilang kalau suatu saat
            // dibaca ulang tanpa --vision.
            if rows[i].status == status::VISION {
                continue;
            }
            if rows[i].status != status::SALINAN {
                plan.push((i, Ubah::Jadi(original_id)));
            } else if rows[i].salinan_dari != Some(original_id) {
                plan.push((i, Ubah::Pindah(original_id)));
            }
        }
    }
    let present_ids: HashSet<i64> = rows.iter().filter(|r| present(r)).map(|r| r.id).collect();
    for (i, r) in rows.iter().enumerate() {
        if r.status != status::SALINAN || !present(r) || linked.contains(&i) || r.mtime == -1 {
            continue;
        }
        // File asli hilang: dibaca ulang. Isinya berbeda dari file asli: dibaca ulang hanya
        // kalau sidik keduanya diketahui (file terkunci atau placeholder tidak memutus kaitan).
        let original = r.salinan_dari.filter(|id| present_ids.contains(id));
        let orphan = original.is_none();
        let differs = r.sidik.is_some() && original.is_some_and(|id| !unknown.contains(&id));
        if orphan || differs {
            plan.push((i, Ubah::BacaUlang));
        }
    }

    let jadi: Vec<i64> = plan
        .iter()
        .filter(|(_, u)| matches!(u, Ubah::Jadi(_)))
        .map(|(i, _)| rows[*i].id)
        .collect();
    if !jadi.is_empty() {
        // Dibaca ulang kalau proses berhenti sebelum barisnya selesai ditulis, supaya baris
        // tidak tertinggal mengaku berisi padahal isinya sudah dihapus dari index.
        db.call(move |c| {
            let tx = c.transaction()?;
            {
                let mut stmt = tx.prepare(&format!(
                    "UPDATE {INDEX_TABLE} SET mtime = -1 WHERE id = ?1"
                ))?;
                for id in &jadi {
                    stmt.execute([id])?;
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
        for (i, ubah) in &plan {
            if !matches!(ubah, Ubah::Jadi(_)) {
                continue;
            }
            let r = &rows[*i];
            index.delete_document(writer, r.id);
            // Teks kosong menandai entri nama, sama seperti file yang tidak terbaca.
            index.add_chunk(
                writer,
                NewChunk {
                    doc_id: r.id,
                    n: 0,
                    title: &r.title,
                    rel_path: &r.rel_path,
                    source,
                    page: None,
                    text: "",
                    acl,
                    file_type: file_type(&r.kind),
                    years: &r.years,
                },
            )?;
        }
        writer.commit()?;
    }

    let mut hasil = Hasil::default();
    let mut updates = Vec::with_capacity(plan.len());
    for (i, ubah) in &plan {
        let r = &rows[*i];
        match ubah {
            Ubah::Jadi(original) => {
                hasil.baru += 1;
                hasil.jadi.push((r.status.clone(), r.chunks));
                updates.push((r.id, r.mtime, Some(*original), 0));
            }
            Ubah::Pindah(original) => updates.push((r.id, r.mtime, Some(*original), 1)),
            Ubah::BacaUlang => {
                hasil.ulang.push(r.rel_path.clone());
                updates.push((r.id, r.mtime, None, 2));
            }
        }
    }
    let name = source.to_owned();
    hasil.total = db
        .call(move |c| {
            let tx = c.transaction()?;
            for (id, mtime, original, kind) in &updates {
                match kind {
                    0 => tx.execute(
                        &format!(
                            "UPDATE {INDEX_TABLE} SET status = ?2, chunks = 0, version = ?3,
                             salinan_dari = ?4, mtime = ?5 WHERE id = ?1"
                        ),
                        params![id, status::SALINAN, NAME_ONLY_VERSION, original, mtime],
                    )?,
                    1 => tx.execute(
                        &format!("UPDATE {INDEX_TABLE} SET salinan_dari = ?2 WHERE id = ?1"),
                        params![id, original],
                    )?,
                    // mtime -1: dibaca ulang; sampai saat itu tetap tampil sebagai entri nama.
                    _ => tx.execute(
                        &format!(
                            "UPDATE {INDEX_TABLE} SET salinan_dari = NULL, mtime = -1 WHERE id = ?1"
                        ),
                        [id],
                    )?,
                };
            }
            let total: i64 = tx.query_row(
                &format!("SELECT COUNT(*) FROM {INDEX_TABLE} WHERE source = ?1 AND status = ?2"),
                params![name, status::SALINAN],
                |r| r.get(0),
            )?;
            tx.commit()?;
            Ok(usize::try_from(total).unwrap_or(0))
        })
        .await?;
    Ok(hasil)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn package(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, body) in parts {
            zip.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(body.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn sidik(path: &Path, ext: &str) -> Option<String> {
        let stamp = file_stamp(&std::fs::metadata(path).ok()?);
        sidik_isi(path, ext, stamp)
    }

    #[test]
    fn office_copies_differing_only_in_shared_storage_metadata_share_a_fingerprint() {
        let dir = std::env::temp_dir().join(format!("rag-hub-sidik-{}", rand::random::<u64>()));
        std::fs::create_dir_all(&dir).unwrap();
        let sheet = ("xl/worksheets/sheet1.xml", "<sheetData>1</sheetData>");
        let write = |name: &str, parts: &[(&str, &str)]| {
            let path = dir.join(name);
            std::fs::write(&path, package(parts)).unwrap();
            path
        };
        let a = write(
            "a.xlsx",
            &[
                sheet,
                ("customXml/item1.xml", "id-1"),
                ("docProps/core.xml", "senin"),
            ],
        );
        let b = write(
            "b.xlsx",
            &[
                sheet,
                ("customXml/item1.xml", "id-2"),
                ("docProps/core.xml", "selasa"),
            ],
        );
        let c = write(
            "c.xlsx",
            &[("xl/worksheets/sheet1.xml", "<sheetData>2</sheetData>")],
        );
        assert_ne!(std::fs::read(&a).unwrap(), std::fs::read(&b).unwrap());
        assert_eq!(sidik(&a, "xlsx"), sidik(&b, "xlsx"));
        assert!(sidik(&a, "xlsx").is_some());
        assert_ne!(sidik(&a, "xlsx"), sidik(&c, "xlsx"));
        // File lain: seluruh byte, termasuk zip yang bukan paket Office.
        assert_ne!(sidik(&a, "zip"), sidik(&b, "zip"));
        let txt = dir.join("t.txt");
        std::fs::write(&txt, "sama").unwrap();
        let txt2 = dir.join("t2.txt");
        std::fs::write(&txt2, "sama").unwrap();
        assert_eq!(sidik(&txt, "txt"), sidik(&txt2, "txt"));
        // Isi di index berasal dari file versi lain: sidiknya tidak dipakai.
        let stamp = file_stamp(&std::fs::metadata(&txt).unwrap());
        assert_eq!(sidik_isi(&txt, "txt", (stamp.0 + 1, stamp.1)), None);
        assert_eq!(sidik_isi(&dir.join("tidak-ada.txt"), "txt", stamp), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
