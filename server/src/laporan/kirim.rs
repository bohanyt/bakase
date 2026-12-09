//! Langkah terakhir: draf tiket dikirim ke GLPI. Bagian di sini murni (isi tiket, kode GLPI,
//! pencocokan pilihan, kunci anti-dobel, pengecilan foto) supaya bisa dites tanpa GLPI.

use super::draf::Tiket;
use super::glpi::{MAKS_LAMPIRAN, Pilihan};
use sha2::{Digest, Sha256};

fn escape(teks: &str) -> String {
    teks.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn paragraf(teks: &str) -> String {
    teks.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| format!("<p>{}</p>", escape(l)))
        .collect()
}

/// `2026-02-12` menjadi `12 Feb 2026`.
pub fn tanggal_id(tanggal: &str) -> String {
    const BULAN: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des",
    ];
    let mut bagian = tanggal.split('-');
    let (Some(th), Some(bl), Some(hr)) = (bagian.next(), bagian.next(), bagian.next()) else {
        return tanggal.to_string();
    };
    match (bl.parse::<usize>(), hr.parse::<u32>()) {
        (Ok(b @ 1..=12), Ok(h)) => format!("{h} {} {th}", BULAN[b - 1]),
        _ => tanggal.to_string(),
    }
}

/// Isi tiket dalam satu blok: Masalah, Penanganan (dengan link bukti), lalu satu baris kecil
/// asal catatan supaya auditor tahu tiket ini dicatat dari chat kerja pada tanggal kejadiannya
/// dan diinput belakangan. `status_chat` diisi kalau tiket ditutup saat input padahal di chat
/// belum selesai.
pub fn isi_tiket(
    t: &Tiket,
    tanggal: &str,
    sumber_label: &str,
    diinput: &str,
    status_chat: Option<&str>,
) -> String {
    let mut s = String::from("<p><strong>Masalah</strong></p>");
    s.push_str(&paragraf(&t.deskripsi));
    if !t.peminta.is_empty() {
        s.push_str(&format!("<p>Peminta: {}</p>", escape(&t.peminta)));
    }
    let tautan: Vec<&String> = t.tautan.iter().filter(|l| link_aman(l)).collect();
    if !t.solusi.trim().is_empty() || !tautan.is_empty() {
        s.push_str("<p><strong>Penanganan</strong></p>");
        s.push_str(&paragraf(&t.solusi));
        for link in tautan {
            let aman = escape(link);
            s.push_str(&format!("<p>Bukti: <a href=\"{aman}\">{aman}</a></p>"));
        }
    }
    let status = match status_chat {
        Some("proses") => " · status di chat: masih proses",
        Some(_) => " · status di chat: belum selesai",
        None => "",
    };
    // Kalau di chat hanya ada satu jam, durasinya tidak jelas: cukup satu jam.
    let jam = if t.selesai.is_empty() || t.selesai == t.mulai {
        t.mulai.clone()
    } else {
        format!("{}–{}", t.mulai, t.selesai)
    };
    s.push_str(&format!(
        "<p><small>Sumber: {}, {} {}{status} · diinput {}</small></p>",
        escape(sumber_label),
        escape(&tanggal_id(tanggal)),
        escape(&jam),
        escape(diinput),
    ));
    s
}

/// Jam draf `HH:MM`. Draf yang diedit tangan dicek lagi sebelum dikirim.
pub fn jam_valid(jam: &str) -> bool {
    let b = jam.as_bytes();
    b.len() == 5
        && b[2] == b':'
        && jam[..2].parse::<u8>().is_ok_and(|h| h < 24)
        && jam[3..].parse::<u8>().is_ok_and(|m| m < 60)
        && b[..2].iter().chain(&b[3..]).all(u8::is_ascii_digit)
}

/// Hanya link http dan https yang dikirim sebagai bukti.
pub fn link_aman(link: &str) -> bool {
    reqwest::Url::parse(link).is_ok_and(|u| matches!(u.scheme(), "http" | "https"))
}

/// Type GLPI: 1 Incident, 2 Request.
pub fn kode_tipe(tipe: &str) -> u8 {
    if tipe == "Request" { 2 } else { 1 }
}

/// Status GLPI: selesai → 6 Closed (kebiasaan tim), proses → 2 Processing (assigned),
/// belum → 4 Pending.
pub fn kode_status(status: &str) -> u8 {
    match status {
        "selesai" => 6,
        "proses" => 2,
        _ => 4,
    }
}

/// ID pilihan GLPI yang namanya cocok, tanpa beda huruf besar kecil. Cocok dengan nama lengkap
/// ("Hardware > Printer") atau nama pendeknya ("Printer").
pub fn cocokkan(nama: &str, pilihan: &[Pilihan]) -> Option<i64> {
    let cari = nama.trim().to_lowercase();
    if cari.is_empty() {
        return None;
    }
    pilihan
        .iter()
        .find(|p| p.nama().to_lowercase() == cari)
        .or_else(|| pilihan.iter().find(|p| p.name.to_lowercase() == cari))
        .map(|p| p.id)
}

/// Kunci tiket untuk mencegah kiriman dobel saat diulang.
pub fn kunci(tanggal: &str, t: &Tiket) -> String {
    let mut h = Sha256::new();
    h.update(tanggal.as_bytes());
    h.update(t.mulai.as_bytes());
    h.update(t.judul.as_bytes());
    for n in &t.kejadian {
        h.update(n.to_le_bytes());
    }
    format!("{tanggal}-{}", hex::encode(&h.finalize()[..8]))
}

pub fn baca_gambar(isi: &[u8]) -> Option<image::DynamicImage> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(isi))
        .with_guessed_format()
        .ok()?;
    let mut batas = image::Limits::default();
    batas.max_image_width = Some(12_000);
    batas.max_image_height = Some(12_000);
    batas.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(batas);
    reader.decode().ok()
}

/// Foto di atas batas lampiran diperkecil jadi JPEG. `None` kalau tidak bisa dibaca.
pub fn perkecil(isi: Vec<u8>) -> Option<Vec<u8>> {
    if isi.len() <= MAKS_LAMPIRAN {
        return Some(isi);
    }
    let mut gambar = baca_gambar(&isi)?.to_rgb8();
    for _ in 0..6 {
        let (w, h) = gambar.dimensions();
        let skala = 1600.0 / w.max(h) as f32;
        if skala < 1.0 {
            gambar = image::imageops::resize(
                &gambar,
                (w as f32 * skala) as u32,
                (h as f32 * skala) as u32,
                image::imageops::FilterType::Triangle,
            );
        }
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 80)
            .encode_image(&gambar)
            .ok()?;
        if out.len() <= MAKS_LAMPIRAN {
            return Some(out);
        }
        let (w, h) = gambar.dimensions();
        gambar = image::imageops::resize(
            &gambar,
            w * 3 / 4,
            h * 3 / 4,
            image::imageops::FilterType::Triangle,
        );
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tiket() -> Tiket {
        Tiket {
            judul: "PRINTER <ADMIN> ERROR".into(),
            deskripsi: "Printer tidak bisa cetak\n\nAntrian tertahan".into(),
            solusi: "Restart spooler".into(),
            mulai: "09:10".into(),
            selesai: "09:40".into(),
            status: "selesai".into(),
            tipe: "Incident".into(),
            kategori: "Printer".into(),
            lokasi: "Lokasi 1".into(),
            peminta: "Alex & Sam".into(),
            kejadian: vec![1, 2],
            foto_sebelum: vec![],
            foto_sesudah: vec![],
            tautan: vec!["https://contoh.test/a?b=1&c=\"2\"".into()],
            yakin: 0.9,
            alasan_ragu: String::new(),
        }
    }

    #[test]
    fn isi_tiket_satu_blok_masalah_penanganan_dan_sumber() {
        let t = tiket();
        let isi = isi_tiket(
            &t,
            "2026-01-12",
            "chat WA \"IT Support\"",
            "30 Nov 2026",
            None,
        );
        assert!(isi.starts_with(
            "<p><strong>Masalah</strong></p><p>Printer tidak bisa cetak</p><p>Antrian tertahan</p><p>Peminta: Alex &amp; Sam</p><p><strong>Penanganan</strong></p><p>Restart spooler</p>"
        ));
        assert!(
            isi.contains("<p>Bukti: <a href=\"https://contoh.test/a?b=1&amp;c=&quot;2&quot;\">")
        );
        assert!(isi.ends_with("<p><small>Sumber: chat WA &quot;IT Support&quot;, 12 Jan 2026 09:10–09:40 · diinput 30 Nov 2026</small></p>"));
        let mut belum = tiket();
        belum.solusi.clear();
        belum.tautan.clear();
        let isi = isi_tiket(
            &belum,
            "2026-01-12",
            "chat WA \"IT Support\"",
            "30 Nov 2026",
            Some("belum"),
        );
        assert!(!isi.contains("Penanganan"));
        assert!(isi.contains("09:10–09:40 · status di chat: belum selesai · diinput"));
        belum.selesai = belum.mulai.clone();
        let isi = isi_tiket(
            &belum,
            "2026-01-12",
            "chat WA \"IT Support\"",
            "30 Nov 2026",
            None,
        );
        assert!(isi.contains("12 Jan 2026 09:10 · diinput"));
        assert_eq!(tanggal_id("2026-08-05"), "5 Agu 2026");
        assert_eq!(tanggal_id("bukan"), "bukan");
    }

    #[test]
    fn draf_suntingan_dicek_jam_dan_link_sebelum_dikirim() {
        assert!(jam_valid("09:05") && jam_valid("23:59"));
        assert!(
            !jam_valid("24:00")
                && !jam_valid("9:05")
                && !jam_valid("<b>:00")
                && !jam_valid("+1:05")
        );
        assert!(link_aman("https://contoh.test/a") && link_aman("http://contoh.test"));
        assert!(
            !link_aman("javascript:alert(1)")
                && !link_aman("file:///c:/a")
                && !link_aman("bukan link")
        );
        let mut t = tiket();
        t.mulai = "<i>".into();
        t.selesai = "x".into();
        t.tautan = vec!["javascript:alert(1)".into()];
        let isi = isi_tiket(&t, "2026-01-12", "chat", "30 Nov 2026", None);
        assert!(!isi.contains("<i>") && isi.contains("&lt;i&gt;"));
        assert!(!isi.contains("javascript"));
    }

    #[test]
    fn kode_glpi_pencocokan_pilihan_dan_kunci() {
        assert_eq!((kode_tipe("Incident"), kode_tipe("Request")), (1, 2));
        assert_eq!(
            (
                kode_status("selesai"),
                kode_status("proses"),
                kode_status("belum")
            ),
            (6, 2, 4)
        );
        let pilihan: Vec<Pilihan> = serde_json::from_value(serde_json::json!([
            {"id": 3, "name": "Printer", "completename": "Hardware > Printer"},
            {"id": 8, "name": "Lokasi 1", "completename": null},
        ]))
        .unwrap();
        assert_eq!(cocokkan("hardware > printer", &pilihan), Some(3));
        assert_eq!(cocokkan("PRINTER", &pilihan), Some(3));
        assert_eq!(cocokkan("Lokasi 1", &pilihan), Some(8));
        assert_eq!(cocokkan("CCTV", &pilihan), None);
        assert_eq!(cocokkan("", &pilihan), None);
        let t = tiket();
        let mut lain = tiket();
        lain.judul = "LAIN".into();
        assert_eq!(kunci("2026-01-12", &t), kunci("2026-01-12", &t));
        assert_ne!(kunci("2026-01-12", &t), kunci("2026-01-12", &lain));
    }

    #[test]
    fn foto_besar_diperkecil_di_bawah_dua_mb() {
        let kecil = vec![1u8; 10];
        assert_eq!(perkecil(kecil.clone()), Some(kecil));
        // Derau acak supaya PNG-nya besar dan tidak bisa dimampatkan.
        let mut piksel = image::RgbImage::new(1400, 1400);
        for (i, p) in piksel.pixels_mut().enumerate() {
            let v = (i as u32).wrapping_mul(2_654_435_761);
            *p = image::Rgb([v as u8, (v >> 8) as u8, (v >> 16) as u8]);
        }
        let mut png = Vec::new();
        piksel
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        assert!(png.len() > MAKS_LAMPIRAN);
        let hasil = perkecil(png).expect("bisa diperkecil");
        assert!(hasil.len() <= MAKS_LAMPIRAN);
        assert!(perkecil(vec![0u8; MAKS_LAMPIRAN + 1]).is_none());
    }
}
