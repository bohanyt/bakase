//! PDF formulir yang lapisan teksnya hanya templat (judul dan nama kolom), sedangkan isiannya
//! ada di gambar. Dikenali dari teks asli yang sama persis di beberapa file PDF yang isinya
//! berbeda dalam satu sumber. Isinya dibaca dari teks ARCHIVE kalau teks itu jelas lebih lengkap,
//! dan dengan `ingest --vision` dari gambar halamannya dengan teks ARCHIVE sebagai petunjuk.

use super::{MAX_CHUNKS_PER_DOC, status};
use crate::db::Db;
use crate::search::{DocIndex, INDEX_TABLE};
use anyhow::Result;
use rusqlite::params;
use std::collections::{HashMap, HashSet};

/// Paling sedikit sekian file berbeda dengan teks asli yang sama. Dua file saja lebih sering
/// laporan yang sama diekspor dua kali daripada formulir.
const MIN_FILES: usize = 3;

/// Sidik teks asli PDF: SHA-256 kata-katanya, tanpa beda spasi dan pemotongan.
pub(super) fn sidik_teks<'a>(texts: impl IntoIterator<Item = &'a str>) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    for text in texts {
        for word in text.split_whitespace() {
            hash.update(word.as_bytes());
            hash.update(b" ");
        }
    }
    hex::encode(hash.finalize())
}

/// Jumlah huruf dan angka.
fn letters(chunks: &[(Option<u32>, String)]) -> usize {
    chunks
        .iter()
        .flat_map(|(_, text)| text.chars())
        .filter(|c| c.is_alphanumeric())
        .count()
}

/// Teks ARCHIVE dipakai kalau huruf dan angkanya paling sedikit 10% lebih banyak dari teks asli
/// (isian yang tidak ada di lapisan teks), bukan sekadar sisa OCR logo atau cap.
pub(super) fn archive_is_fuller(
    archive: &[(Option<u32>, String)],
    native: &[(Option<u32>, String)],
) -> bool {
    letters(archive) * 10 > letters(native) * 11
}

/// Hasil satu kali penandaan.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(super) struct Hasil {
    /// Semua PDF formulir di sumber ini.
    pub total: usize,
    /// PDF yang baru ditandai atau perlu dicoba lagi (`rel_path`); ingest membacanya ulang.
    pub baru: Vec<String>,
    /// PDF yang ditandai di putaran sebelumnya pada ingest yang sama.
    pub baru_tadi: usize,
}

struct Baris {
    id: i64,
    rel_path: String,
    status: String,
    visibility: String,
    root: String,
    chunks: i64,
    indexed_at: i64,
    sidik_isi: Option<String>,
    sidik_teks: Option<String>,
    templat: bool,
}

/// Menandai PDF formulir di `source`: PDF yang sidik teks aslinya sama dengan paling sedikit
/// dua PDF lain yang isinya berbeda (salinan tidak dihitung). Tanda tidak dicabut, karena
/// formulir tetap formulir walau kembarannya dihapus. Baris berisi teks asli yang baru ditandai
/// dibaca ulang sekali untuk mencoba teks ARCHIVE (`sidecar` dikosongkan).
///
/// Sidik teks yang belum ada atau ditulis sebelum baris terakhir dibaca (baris dari sebelum
/// fitur ini, atau ditulis ulang binary lama) dihitung dari potongan di index untuk baris
/// berisi teks asli; potongan itu sama dengan hasil baca filenya.
pub(super) async fn tandai(
    db: &Db,
    index: &DocIndex,
    source: &str,
    seen: &HashSet<(String, String)>,
) -> Result<Hasil> {
    let name = source.to_owned();
    let mut rows: Vec<Baris> = db
        .call(move |c| {
            let mut stmt = c.prepare(&format!(
                "SELECT id, rel_path, status, visibility, root, chunks, indexed_at, sidik_isi,
                        CASE WHEN sidik_teks_at = indexed_at THEN sidik_teks END, templat
                 FROM {INDEX_TABLE}
                 WHERE source = ?1 AND kind = 'pdf' AND status != ?2"
            ))?;
            let rows = stmt
                .query_map(params![name, status::SALINAN], |r| {
                    Ok(Baris {
                        id: r.get(0)?,
                        rel_path: r.get(1)?,
                        status: r.get(2)?,
                        visibility: r.get(3)?,
                        root: r.get(4)?,
                        chunks: r.get(5)?,
                        indexed_at: r.get(6)?,
                        sidik_isi: r.get(7)?,
                        sidik_teks: r.get(8)?,
                        templat: r.get::<_, i64>(9)? != 0,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(rows)
        })
        .await?;
    rows.retain(|r| seen.contains(&(source.to_owned(), r.rel_path.clone())));

    let admin = crate::acl::AuthUser {
        id: 0,
        email: String::new(),
        name: String::new(),
        departments: vec![],
        big_five: false,
        role: crate::acl::Role::Admin,
    };
    let mut filled = Vec::new();
    // Formulir yang teks ARCHIVE-nya ditimpa binary lama: dicoba lagi.
    let mut retry = Vec::new();
    for r in &mut rows {
        if r.sidik_teks.is_some() || r.status != status::OK || r.chunks <= 0 {
            continue;
        }
        let Some((total, hits)) = index.document_chunks(r.id, &admin, 0, MAX_CHUNKS_PER_DOC)?
        else {
            continue;
        };
        if hits.len() != total || Some(total) != usize::try_from(r.chunks).ok() {
            continue;
        }
        let sidik = sidik_teks(hits.iter().map(|(_, hit)| hit.text.as_str()));
        filled.push((r.id, sidik.clone(), r.indexed_at));
        r.sidik_teks = Some(sidik);
        if r.templat {
            retry.push(r.id);
        }
    }
    if !filled.is_empty() {
        db.call(move |c| {
            let tx = c.transaction()?;
            {
                let mut stmt = tx.prepare(&format!(
                    "UPDATE {INDEX_TABLE} SET sidik_teks = ?2, sidik_teks_at = ?3
                     WHERE id = ?1 AND indexed_at = ?3"
                ))?;
                for (id, sidik, indexed_at) in &filled {
                    stmt.execute(params![id, sidik, indexed_at])?;
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
    }

    let mut groups: HashMap<(&str, &str, &str), Vec<&Baris>> = HashMap::new();
    for r in &rows {
        if let Some(sidik) = &r.sidik_teks {
            groups
                .entry((&r.visibility, &r.root, sidik))
                .or_default()
                .push(r);
        }
    }
    let mut flag = Vec::new();
    for members in groups.values() {
        // Sidik isi yang tidak diketahui dihitung sebagai file tersendiri.
        let files: HashSet<String> = members
            .iter()
            .map(|r| r.sidik_isi.clone().unwrap_or_else(|| format!("#{}", r.id)))
            .collect();
        if files.len() >= MIN_FILES {
            flag.extend(members.iter().filter(|r| !r.templat).map(|r| r.id));
        }
    }
    let total = rows.iter().filter(|r| r.templat).count() + flag.len();
    let again: HashSet<i64> = flag.iter().chain(&retry).copied().collect();
    if !again.is_empty() {
        let ids: Vec<i64> = again.iter().copied().collect();
        db.call(move |c| {
            let tx = c.transaction()?;
            {
                let mut stmt = tx.prepare(&format!(
                    "UPDATE {INDEX_TABLE} SET templat = 1,
                     sidecar = CASE WHEN status = ?2 THEN 0 ELSE sidecar END WHERE id = ?1"
                ))?;
                for id in &ids {
                    stmt.execute(params![id, status::OK])?;
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
    }
    Ok(Hasil {
        total,
        baru: rows
            .iter()
            .filter(|r| again.contains(&r.id))
            .map(|r| r.rel_path.clone())
            .collect(),
        baru_tadi: 0,
    })
}
