//! Langkah sebelum AI: buang pesan yang tidak membawa informasi kerja, lalu kelompokkan pesan
//! satu chat menjadi "kejadian" (percakapan yang nyambung di hari yang sama). Yang dipakai hanya
//! kejadian yang ikut melibatkan pemilik HP, karena laporan berisi pekerjaan dia sendiri.

use super::wa::Pesan;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Jeda tanpa pesan yang memisahkan dua kejadian dalam satu chat.
pub const JEDA_MENIT: i64 = 90;

/// Balasan pendek yang hanya mengiyakan. "sudah", "beres", "done" sengaja tidak masuk karena
/// menandai pekerjaan selesai.
const SETUJU: &[&str] = &[
    "ok", "oke", "okee", "okey", "okeh", "okay", "siap", "sip", "sipp", "iya", "ya", "yaa", "y",
    "baik", "thx", "thanks", "makasih", "terima", "kasih", "tq", "ty", "mantap", "noted", "wkwk",
    "wkwkwk", "haha", "hehe", "pak", "bu", "mas", "mbak", "bang", "kak",
];

fn hanya_emoji_atau_tanda(teks: &str) -> bool {
    !teks.chars().any(char::is_alphanumeric)
}

/// Pesan yang dibuang sebelum dikelompokkan.
pub fn noise(p: &Pesan) -> bool {
    if p.pengirim.is_none() {
        return true;
    }
    let teks = p.teks.trim();
    let gambar = p.media.iter().any(|m| !m.starts_with("STK-"));
    if teks.is_empty() {
        return !gambar;
    }
    if matches!(
        teks,
        "<Media omitted>" | "This message was deleted" | "You deleted this message" | "null"
    ) {
        return !gambar;
    }
    if gambar {
        return false;
    }
    if hanya_emoji_atau_tanda(teks) {
        return true;
    }
    let kecil = teks.to_lowercase();
    let kata: Vec<&str> = kecil
        .split(|c: char| !c.is_alphanumeric())
        .filter(|k| !k.is_empty())
        .collect();
    kata.len() <= 3 && kata.iter().all(|k| SETUJU.contains(k))
}

/// Pemilik HP muncul di hampir semua chat (semua japri dan grup yang dia ikuti). Diambil
/// pengirim yang muncul di chat terbanyak, asal jelas lebih banyak dari pengirim berikutnya.
pub fn pemilik<'a>(chats: impl IntoIterator<Item = &'a [Pesan]>) -> Option<(String, usize)> {
    let mut hitung: HashMap<&str, usize> = HashMap::new();
    for pesan in chats {
        let unik: HashSet<&str> = pesan.iter().filter_map(|p| p.pengirim.as_deref()).collect();
        for nama in unik {
            *hitung.entry(nama).or_default() += 1;
        }
    }
    let mut urut: Vec<(&str, usize)> = hitung.into_iter().collect();
    urut.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    match urut.as_slice() {
        [(nama, n), (_, m), ..] if n > m => Some((nama.to_string(), *n)),
        [(nama, n)] => Some((nama.to_string(), *n)),
        _ => None,
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Baris {
    pub jam: String,
    /// "Saya" untuk pemilik HP.
    pub dari: String,
    pub teks: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub media: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Kejadian {
    pub chat: String,
    /// File export asal, untuk mengambil foto nanti.
    pub sumber: String,
    pub grup: bool,
    pub tanggal: String,
    pub mulai: String,
    pub selesai: String,
    pub pesan: Vec<Baris>,
    /// Bukti yang disebut di kejadian ini (nama file di export): foto, dan dokumen tarikan
    /// WhatsApp Web (`DOC-…`). Keduanya dilampirkan ke tiket GLPI dengan cara yang sama.
    pub foto: Vec<String>,
}

#[derive(Debug, Default, Clone, Copy, Serialize)]
pub struct Hitungan {
    pub pesan: usize,
    pub noise: usize,
    pub kejadian: usize,
    /// Kejadian yang melibatkan pemilik HP.
    pub dipakai: usize,
    pub pesan_dipakai: usize,
}

/// Akhiran dokumen yang dilampirkan sebagai bukti. Sama dengan `jenisDokumen` di
/// `aplikasi/waweb.json`. HTML dilampirkan di dalam .zip (lihat [`perlu_zip`]).
const AKHIRAN_DOKUMEN: &[&str] = &[
    ".pdf", ".doc", ".docx", ".xls", ".xlsx", ".ppt", ".pptx", ".txt", ".csv", ".zip", ".htm",
    ".html",
];

const OLE: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];

/// Dokumen yang dilampirkan di dalam .zip, bukan apa adanya. Kalau GLPI menampilkan HTML di
/// browser, skrip di dalamnya jalan dengan sesi teknisi; .zip selalu diunduh. Yang dibungkus:
/// - nama .htm/.html;
/// - isi yang memuat tag, apa pun namanya. Contohnya .xls/.doc versi HTML, atau .txt/.csv.
///
/// Format biner bertanda (Office, ZIP, PDF) tidak dibaca sebagai teks, kecuali awalan PDF
/// sebelum `%PDF-`.
pub fn perlu_zip(nama: &str, isi: &[u8]) -> bool {
    let akhiran = nama
        .rsplit_once('.')
        .map(|(_, a)| a.to_ascii_lowercase())
        .unwrap_or_default();
    let teks = match akhiran.as_str() {
        "htm" | "html" => return true,
        "docx" | "xlsx" | "pptx" | "ppt" | "zip" => return false,
        "doc" | "xls" if isi.starts_with(OLE) => return false,
        "pdf" => {
            let awal = &isi[..isi.len().min(1024)];
            &isi[..awal.windows(5).position(|w| w == b"%PDF-").unwrap_or(0)]
        }
        _ => isi,
    };
    ada_tag(teks)
}

/// Ada `<` yang diikuti huruf, `!`, `?`, atau `/`, yaitu awal tag HTML/XML. Byte nol dilewati
/// supaya teks UTF-16 juga terbaca.
fn ada_tag(isi: &[u8]) -> bool {
    let mut b = isi.iter().copied().filter(|&c| c != 0).peekable();
    while let Some(c) = b.next() {
        if c == b'<'
            && b.peek()
                .is_some_and(|n| n.is_ascii_alphabetic() || b"!?/".contains(n))
        {
            return true;
        }
    }
    false
}

fn foto(nama: &str) -> bool {
    let kecil = nama.to_lowercase();
    !nama.starts_with("STK-")
        && [".jpg", ".jpeg", ".png", ".webp", ".heic"]
            .iter()
            .any(|e| kecil.ends_with(e))
}

/// Dokumen bernama seperti tarikan WhatsApp Web (`DOC-20261202-WA0001.pdf`). Dokumen ekspor HP
/// bernama asli (bisa berspasi, jadi namanya terpotong di teks ekspor) tidak dipakai sebagai bukti.
pub fn dokumen(nama: &str) -> bool {
    let b = nama.as_bytes();
    b.len() > 20
        && b.starts_with(b"DOC-")
        && b[4..12].iter().all(u8::is_ascii_digit)
        && &b[12..15] == b"-WA"
        && b[15..19].iter().all(u8::is_ascii_digit)
        // 19 byte pertama ASCII, jadi byte ke-19 batas karakter.
        && AKHIRAN_DOKUMEN.contains(&nama[19..].to_ascii_lowercase().as_str())
}

/// Isi dokumen tarikan cocok dengan jenisnya. Format yang punya tanda pasti (PDF, Office baru,
/// ZIP, Office lama) dicek tandanya. txt/csv, dan file .xls/.doc versi HTML atau RTF dari
/// aplikasi lain, cukup tidak kosong dan bukan program.
pub fn isi_dokumen_wajar(nama: &str, isi: &[u8]) -> bool {
    const ZIP: &[u8] = b"PK\x03\x04";
    if isi.is_empty() || program(isi) {
        return false;
    }
    let akhiran = nama
        .rsplit_once('.')
        .map(|(_, a)| a.to_ascii_lowercase())
        .unwrap_or_default();
    match akhiran.as_str() {
        // Spesifikasi PDF membolehkan sampah sebelum kepala, asal di 1024 byte pertama.
        "pdf" => isi[..isi.len().min(1024)].windows(5).any(|w| w == b"%PDF-"),
        "docx" | "xlsx" | "pptx" => isi.starts_with(ZIP),
        "zip" => isi.starts_with(ZIP) || isi.starts_with(b"PK\x05\x06"),
        "ppt" => isi.starts_with(OLE),
        _ => true,
    }
}

/// Program Windows (kepala MZ yang menunjuk ke kepala PE) atau Linux (ELF). Teks biasa yang
/// kebetulan diawali "MZ" (misalnya CSV) bukan program.
fn program(isi: &[u8]) -> bool {
    if isi.starts_with(b"\x7fELF") {
        return true;
    }
    if !isi.starts_with(b"MZ") {
        return false;
    }
    let Some(pe) = isi
        .get(0x3C..0x40)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    else {
        return false;
    };
    isi.get(pe..pe.saturating_add(4)) == Some(b"PE\0\0")
}

fn bukti(nama: &str) -> bool {
    foto(nama) || dokumen(nama)
}

/// Kejadian satu chat. `tanggal_ok` menyaring rentang tanggal laporan.
pub fn kelompokkan(
    chat: &str,
    sumber: &str,
    pesan: &[Pesan],
    pemilik: &str,
    tanggal_ok: impl Fn(&str) -> bool,
) -> (Vec<Kejadian>, Hitungan) {
    let mut hitung = Hitungan {
        pesan: pesan.len(),
        ..Hitungan::default()
    };
    let grup = pesan
        .iter()
        .filter_map(|p| p.pengirim.as_deref())
        .collect::<HashSet<_>>()
        .len()
        > 2;
    let mut potongan: Vec<Vec<&Pesan>> = Vec::new();
    for p in pesan {
        if noise(p) {
            hitung.noise += 1;
            continue;
        }
        let baru = match potongan.last().and_then(|k| k.last()) {
            None => true,
            Some(akhir) => {
                akhir.waktu.tanggal() != p.waktu.tanggal()
                    || p.waktu.menit_total() - akhir.waktu.menit_total() > JEDA_MENIT
            }
        };
        if baru {
            potongan.push(Vec::new());
        }
        potongan.last_mut().expect("potongan baru").push(p);
    }
    hitung.kejadian = potongan.len();
    let mut out = Vec::new();
    for bagian in potongan {
        let tanggal = bagian[0].waktu.tanggal();
        if !tanggal_ok(&tanggal)
            || !bagian
                .iter()
                .any(|p| p.pengirim.as_deref() == Some(pemilik))
        {
            continue;
        }
        hitung.dipakai += 1;
        hitung.pesan_dipakai += bagian.len();
        let foto_kejadian = bagian
            .iter()
            .flat_map(|p| p.media.iter())
            .filter(|m| bukti(m))
            .cloned()
            .collect();
        out.push(Kejadian {
            chat: chat.to_string(),
            sumber: sumber.to_string(),
            grup,
            mulai: bagian[0].waktu.jam_menit(),
            selesai: bagian[bagian.len() - 1].waktu.jam_menit(),
            tanggal,
            pesan: bagian
                .iter()
                .map(|p| Baris {
                    jam: p.waktu.jam_menit(),
                    dari: match p.pengirim.as_deref() {
                        Some(n) if n == pemilik => "Saya".to_string(),
                        Some(n) => n.to_string(),
                        None => String::new(),
                    },
                    teks: p
                        .teks
                        .replace("<This message was edited>", "")
                        .trim()
                        .to_string(),
                    media: p.media.clone(),
                })
                .collect(),
            foto: foto_kejadian,
        });
    }
    (out, hitung)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::laporan::wa::baca;

    #[test]
    fn balasan_iya_dan_stiker_dibuang_tapi_tanda_selesai_dan_foto_tidak() {
        let p = baca(
            "1/6/26, 08:00 - Alex: ok siap pak\n1/6/26, 08:01 - Alex: 👍🙏\n\
1/6/26, 08:02 - Alex: STK-20260106-WA0001.webp (file attached)\n1/6/26, 08:03 - Saya: sudah\n\
1/6/26, 08:04 - Saya: IMG-20260106-WA0002.jpg (file attached)\n1/6/26, 08:05 - Alex: <Media omitted>\n\
1/6/26, 08:06 - Alex: printer masih error\n",
        );
        let dibuang: Vec<bool> = p.iter().map(noise).collect();
        assert_eq!(dibuang, [true, true, true, false, false, true, false]);
    }

    #[test]
    fn pemilik_adalah_pengirim_di_chat_terbanyak() {
        let a = baca("1/6/26, 08:00 - Saya: halo\n1/6/26, 08:01 - Alex: ya\n");
        let b = baca("1/6/26, 09:00 - Saya: cek\n1/6/26, 09:01 - Sam: oke\n");
        let c = baca("1/6/26, 10:00 - Sam: tes\n1/6/26, 10:01 - Saya: ok\n");
        assert_eq!(
            pemilik([a.as_slice(), b.as_slice(), c.as_slice()]),
            Some(("Saya".into(), 3))
        );
        // Seri: tidak bisa ditebak.
        assert_eq!(pemilik([a.as_slice()]), None);
    }

    #[test]
    fn kejadian_dipisah_oleh_jeda_dan_hari_dan_hanya_yang_melibatkan_pemilik() {
        let p = baca(
            "1/6/26, 08:00 - Alex: PC admin mati\n1/6/26, 08:10 - Saya: saya ke sana\n\
1/6/26, 08:40 - Saya: IMG-20260106-WA0002.jpg (file attached)\nsudah nyala\n\
1/6/26, 11:00 - Alex: rapat jam 1\n1/6/26, 11:05 - Sam: baik\n\
1/7/26, 08:00 - Alex: printer error\n1/7/26, 08:30 - Saya: sudah\n",
        );
        let (k, h) = kelompokkan("IT Support", "a.zip", &p, "Saya", |t| t >= "2026-01-01");
        assert_eq!(
            (h.pesan, h.noise, h.kejadian, h.dipakai, h.pesan_dipakai),
            (7, 1, 3, 2, 5)
        );
        assert_eq!(k.len(), 2);
        assert_eq!(
            (
                k[0].tanggal.as_str(),
                k[0].mulai.as_str(),
                k[0].selesai.as_str()
            ),
            ("2026-01-06", "08:00", "08:40")
        );
        assert_eq!(k[0].foto, ["IMG-20260106-WA0002.jpg"]);
        assert_eq!(k[0].pesan[1].dari, "Saya");
        assert!(k[0].grup);
        assert_eq!(k[1].tanggal, "2026-01-07");
        let (k, _) = kelompokkan("IT Support", "a.zip", &p, "Saya", |t| t >= "2026-01-07");
        assert_eq!(k.len(), 1);
    }

    #[test]
    fn dokumen_tarikan_whatsapp_web_jadi_bukti_seperti_foto() {
        assert!(dokumen("DOC-20261202-WA0001.pdf"));
        assert!(dokumen("DOC-20261202-WA0012.XLSX"));
        assert!(dokumen("DOC-20261202-WA0002.html"));
        assert!(dokumen("DOC-20261202-WA0003.HTM"));
        assert!(!dokumen("DOC-20261202-WA0003.xhtml"));
        // Nama asli dokumen ekspor HP, jenis lain, dan nama yang menyerupai tidak dipakai.
        for nama in [
            "Laporan.pdf",
            "DOC-20261202-WA0001.exe",
            "DOC-20261202-WA0001.pdf.exe",
            "DOC-2026120-WA0001.pdf",
            "DOC-20261202-WA001.pdf",
            "DOC-2026120é-WA0001.pdf",
            "DOC-20261202-WA0001",
        ] {
            assert!(!dokumen(nama), "{nama}");
        }
        let p = baca(
            "1/6/26, 08:00 - Alex: minta laporan\n\
1/6/26, 08:10 - Saya: DOC-20260106-WA0001.pdf (file attached)\nLaporan uji.pdf\n\
1/6/26, 08:11 - Saya: Laporan.docx (file attached)\n",
        );
        assert!(!noise(&p[1]));
        let (k, _) = kelompokkan("IT Support", "a.zip", &p, "Saya", |_| true);
        assert_eq!(k[0].foto, ["DOC-20260106-WA0001.pdf"]);
    }

    #[test]
    fn isi_dokumen_dicek_sesuai_jenisnya() {
        let ole = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, 0];
        for (nama, isi) in [
            ("DOC-20261202-WA0001.pdf", &b"%PDF-1.7\n"[..]),
            ("DOC-20261202-WA0001.pdf", &b"\xEF\xBB\xBF%PDF-1.4"[..]),
            ("DOC-20261202-WA0001.XLSX", &b"PK\x03\x04uji"[..]),
            ("DOC-20261202-WA0001.zip", &b"PK\x05\x06"[..]),
            ("DOC-20261202-WA0001.ppt", &ole[..]),
            ("DOC-20261202-WA0001.doc", &b"{\\rtf1 uji"[..]),
            ("DOC-20261202-WA0001.xls", &b"<html><table>"[..]),
            ("DOC-20261202-WA0001.csv", &b"a,b\n1,2\n"[..]),
            // Teks yang kebetulan diawali "MZ" bukan program.
            ("DOC-20261202-WA0001.csv", &b"MZ,001\nMZ,002\n"[..]),
            (
                "DOC-20261202-WA0001.html",
                &b"<!doctype html><p>uji</p>"[..],
            ),
        ] {
            assert!(isi_dokumen_wajar(nama, isi), "{nama}");
        }
        // Kepala program Windows minimal: "MZ", penunjuk di 0x3C ke "PE\0\0".
        let mut pe = [0u8; 0x44];
        pe[..2].copy_from_slice(b"MZ");
        pe[0x3C] = 0x40;
        pe[0x40..].copy_from_slice(b"PE\0\0");
        for (nama, isi) in [
            ("DOC-20261202-WA0001.pdf", &b""[..]),
            ("DOC-20261202-WA0001.pdf", &b"bukan pdf"[..]),
            ("DOC-20261202-WA0001.docx", &b"%PDF-1.7"[..]),
            ("DOC-20261202-WA0001.ppt", &b"PK\x03\x04"[..]),
            ("DOC-20261202-WA0001.txt", &pe[..]),
            ("DOC-20261202-WA0001.csv", &b"\x7fELF"[..]),
            ("DOC-20261202-WA0001.html", &pe[..]),
        ] {
            assert!(!isi_dokumen_wajar(nama, isi), "{nama}");
        }
    }

    #[test]
    fn html_dan_isi_bertag_dibungkus_zip() {
        let ole = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, b'<', b'a'];
        let utf16: Vec<u8> = "\u{feff}<html>"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        for (nama, isi) in [
            ("DOC-20261202-WA0001.html", &b"uji"[..]),
            ("DOC-20261202-WA0001.HTM", &b"uji"[..]),
            ("DOC-20261202-WA0001.xls", &b"<html><table>"[..]),
            (
                "DOC-20261202-WA0001.doc",
                &b"\xEF\xBB\xBF  <!DOCTYPE html>"[..],
            ),
            (
                "DOC-20261202-WA0001.txt",
                &b"catatan\n<script>x</script>"[..],
            ),
            ("DOC-20261202-WA0001.csv", &b"a,b\n1,</td>"[..]),
            ("DOC-20261202-WA0001.txt", &utf16[..]),
            ("DOC-20261202-WA0001.txt", &b"<?xml version=\"1.0\"?>"[..]),
            // Spesifikasi PDF membolehkan sampah sebelum kepala; sampah bertag ikut dibungkus.
            ("DOC-20261202-WA0001.pdf", &b"<html>%PDF-1.7"[..]),
        ] {
            assert!(perlu_zip(nama, isi), "{nama} {isi:?}");
        }
        for (nama, isi) in [
            (
                "DOC-20261202-WA0001.pdf",
                &b"%PDF-1.7 <FEFF> <</Type /Page>>"[..],
            ),
            ("DOC-20261202-WA0001.docx", &b"PK\x03\x04<html>"[..]),
            ("DOC-20261202-WA0001.zip", &b"PK\x03\x04<html>"[..]),
            ("DOC-20261202-WA0001.ppt", &ole[..]),
            ("DOC-20261202-WA0001.xls", &ole[..]),
            ("DOC-20261202-WA0001.doc", &b"{\\rtf1 uji}"[..]),
            ("DOC-20261202-WA0001.csv", &b"a,b\n1<2,3 <= 4\n"[..]),
            ("DOC-20261202-WA0001.txt", &b"aku <3 kamu"[..]),
        ] {
            assert!(!perlu_zip(nama, isi), "{nama} {isi:?}");
        }
    }
}
