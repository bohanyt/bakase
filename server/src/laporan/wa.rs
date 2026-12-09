//! Membaca file "Export chat" WhatsApp (Android, bahasa Inggris): `M/D/YY, HH:MM - Nama: pesan`.
//! Pesan bisa berlanjut ke baris berikutnya; lampiran ditulis `NAMA_FILE (file attached)` dan
//! filenya ada di zip yang sama.

use regex::Regex;
use std::sync::LazyLock;

/// Waktu pesan menurut jam HP. Urutannya sama dengan urutan waktu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Waktu {
    pub tahun: i32,
    pub bulan: u8,
    pub hari: u8,
    pub jam: u8,
    pub menit: u8,
}

impl Waktu {
    /// Menit sejak titik tetap, untuk menghitung jeda antarpesan.
    pub fn menit_total(&self) -> i64 {
        let tanggal = time::Date::from_calendar_date(
            self.tahun,
            time::Month::try_from(self.bulan).unwrap_or(time::Month::January),
            self.hari,
        )
        .map(|d| d.to_julian_day() as i64)
        .unwrap_or(0);
        tanggal * 1440 + i64::from(self.jam) * 60 + i64::from(self.menit)
    }

    pub fn tanggal(&self) -> String {
        format!("{:04}-{:02}-{:02}", self.tahun, self.bulan, self.hari)
    }

    pub fn jam_menit(&self) -> String {
        format!("{:02}:{:02}", self.jam, self.menit)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pesan {
    pub waktu: Waktu,
    /// Kosong untuk pesan sistem (anggota masuk, grup dibuat, enkripsi, dan sebagainya).
    pub pengirim: Option<String>,
    pub teks: String,
    /// Nama file lampiran di zip.
    pub media: Vec<String>,
}

static BARIS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(\d{1,2})/(\d{1,2})/(\d{2}), (\d{1,2}):(\d{2}) - (.*)$").expect("regex baris")
});
static PENGIRIM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([^:]{1,80}): (.*)$").expect("regex pengirim"));
static LAMPIRAN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(\S+\.[A-Za-z0-9]{2,5}) \(file attached\)").expect("regex lampiran")
});

/// Tanda arah teks yang disisipkan WhatsApp di depan nama lampiran dan nama kontak.
fn bersihkan(s: &str) -> String {
    s.chars()
        .filter(|c| {
            !matches!(
                c,
                '\u{200e}' | '\u{200f}' | '\u{202a}' | '\u{202c}' | '\u{feff}'
            )
        })
        .collect()
}

fn kepala(baris: &str) -> Option<(Waktu, String)> {
    let m = BARIS.captures(baris)?;
    let angka = |i: usize| m[i].parse::<u32>().ok();
    let (bulan, hari, tahun, jam, menit) = (angka(1)?, angka(2)?, angka(3)?, angka(4)?, angka(5)?);
    let tanggal = crate::docdate::date(
        2000 + tahun as i32,
        u8::try_from(bulan).ok()?,
        u8::try_from(hari).ok()?,
    );
    if tanggal.is_none() || jam > 23 || menit > 59 {
        return None;
    }
    let waktu = Waktu {
        tahun: 2000 + tahun as i32,
        bulan: bulan as u8,
        hari: hari as u8,
        jam: jam as u8,
        menit: menit as u8,
    };
    Some((waktu, m[6].to_string()))
}

fn pisah_lampiran(teks: &str) -> (String, Vec<String>) {
    let media = LAMPIRAN
        .captures_iter(teks)
        .map(|c| c[1].to_string())
        .collect::<Vec<_>>();
    let sisa = LAMPIRAN.replace_all(teks, "").trim().to_string();
    (sisa, media)
}

/// Seluruh isi file chat menjadi daftar pesan berurutan.
pub fn baca(isi: &str) -> Vec<Pesan> {
    let mut out: Vec<Pesan> = Vec::new();
    for mentah in isi.lines() {
        let baris = bersihkan(mentah);
        if let Some((waktu, sisa)) = kepala(&baris) {
            let (pengirim, teks) = match PENGIRIM.captures(&sisa) {
                Some(c) => (Some(c[1].trim().to_string()), c[2].to_string()),
                None => (None, sisa),
            };
            let (teks, media) = pisah_lampiran(&teks);
            out.push(Pesan {
                waktu,
                pengirim,
                teks,
                media,
            });
        } else if let Some(akhir) = out.last_mut() {
            let (teks, media) = pisah_lampiran(&baris);
            if !teks.is_empty() {
                if !akhir.teks.is_empty() {
                    akhir.teks.push('\n');
                }
                akhir.teks.push_str(&teks);
            }
            akhir.media.extend(media);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONTOH: &str = "1/6/26, 08:05 - Messages and calls are end-to-end encrypted.\n\
1/6/26, 08:10 - Alex: PC admin tidak bisa print\n\
mohon dicek\n\
1/6/26, 08:12 - Saya Sendiri: \u{200e}IMG-20260106-WA0003.jpg (file attached)\n\
sudah dicek, restart spooler\n\
12/31/25, 23:59 - +62 812-0000-0000: halo: tes\n";

    #[test]
    fn membaca_pesan_multi_baris_lampiran_dan_pesan_sistem() {
        let p = baca(CONTOH);
        assert_eq!(p.len(), 4);
        assert_eq!(p[0].pengirim, None);
        assert_eq!(p[1].pengirim.as_deref(), Some("Alex"));
        assert_eq!(p[1].teks, "PC admin tidak bisa print\nmohon dicek");
        assert_eq!(p[2].media, ["IMG-20260106-WA0003.jpg"]);
        assert_eq!(p[2].teks, "sudah dicek, restart spooler");
        assert_eq!(p[3].pengirim.as_deref(), Some("+62 812-0000-0000"));
        assert_eq!(p[3].teks, "halo: tes");
        assert_eq!(p[3].waktu.tanggal(), "2025-12-31");
        assert_eq!(p[1].waktu.jam_menit(), "08:10");
        assert!(p[1].waktu < p[2].waktu && p[3].waktu < p[0].waktu);
        assert_eq!(p[2].waktu.menit_total() - p[1].waktu.menit_total(), 2);
    }

    #[test]
    fn tanggal_tidak_masuk_akal_dianggap_lanjutan_pesan() {
        let p = baca("1/6/26, 08:10 - Alex: awal\n13/40/26, 08:11 - bukan pesan baru\n");
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].teks, "awal\n13/40/26, 08:11 - bukan pesan baru");
        // 31 Februari dan 29 Februari di tahun bukan kabisat juga bukan tanggal.
        let p = baca(
            "2/1/26, 08:10 - Alex: awal\n2/31/26, 08:11 - Alex: x\n2/29/26, 08:12 - Alex: y\n2/29/28, 08:13 - Alex: z\n",
        );
        assert_eq!(p.len(), 2);
        assert!(p[0].teks.contains("2/31/26") && p[0].teks.contains("2/29/26"));
    }
}
