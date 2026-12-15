//! Langkah AI: kejadian satu hari disusun model menjadi draf tiket GLPI. model yang memilah mana
//! pekerjaan IT milik pemilik HP; yang ragu diberi nilai yakin rendah supaya hanya itu yang
//! perlu dicek orang.

use super::kejadian::Kejadian;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub const LOKASI: &[&str] = &["Lokasi 1", "Lokasi 2", "Lokasi 3", "Lokasi 4"];
/// Di bawah ini draf ditandai perlu dicek.
pub const YAKIN_MIN: f64 = 0.7;
/// Batas teks satu permintaan; hari yang lebih ramai dipecah per kejadian.
pub const BATAS_TEKS: usize = 90_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Tiket {
    pub judul: String,
    pub deskripsi: String,
    pub solusi: String,
    pub mulai: String,
    pub selesai: String,
    /// selesai, proses, atau belum.
    pub status: String,
    /// Incident atau Request.
    pub tipe: String,
    pub kategori: String,
    pub lokasi: String,
    pub peminta: String,
    /// Nomor kejadian (mulai 1) yang menjadi sumber tiket ini.
    pub kejadian: Vec<u32>,
    pub foto_sebelum: Vec<String>,
    pub foto_sesudah: Vec<String>,
    /// Link di chat yang menjadi bukti pekerjaan.
    #[serde(default)]
    pub tautan: Vec<String>,
    pub yakin: f64,
    pub alasan_ragu: String,
}

pub fn instruksi(kategori: &[String], lokasi_utama: &str) -> String {
    let daftar = if kategori.is_empty() {
        "Kategori: tulis nama kategori pendek yang paling cocok (misalnya Printer, Email, Wifi Error, CCTV, Edit Data), karena daftar kategori GLPI belum tersedia.".to_string()
    } else {
        format!(
            "Kategori: pilih tepat satu dari daftar kategori GLPI ini, atau kosong kalau tidak ada yang cocok: {}.",
            kategori.join(" | ")
        )
    };
    format!(
        "Kamu menyusun Daily Activity staf IT PT Example Corp menjadi tiket GLPI. \"Saya\" di chat adalah staf IT itu.\n\
Masukan berisi kejadian dari chat WhatsApp kerja satu hari, masing-masing bernomor.\n\n\
Aturan:\n\
- Buat tiket hanya untuk pekerjaan IT yang Saya sendiri kerjakan atau tangani langsung: Saya membalas dengan \
tindakan, mengirim foto hasil, atau diminta langsung lalu menanggapi. Contoh pekerjaan: perbaikan, pemasangan, \
pengecekan, permintaan user, monitoring perangkat atau sistem. Jangan buat tiket kalau Saya hanya ikut ada di \
grup, membaca, bertanya sambil lalu, atau pekerjaannya dikerjakan orang lain. Abaikan obrolan pribadi, \
basa-basi, info umum, topik di luar IT, dan penjualan.\n\
- Tiket harus punya bukti di kejadian sumbernya: foto, dokumen, atau link. Kalau tidak ada ketiganya, jangan buat tiket.\n\
- Utamakan kejadian yang punya foto atau screenshot sebagai sumber dan bukti. Kalau pekerjaan yang sama muncul di \
beberapa kejadian, masukkan kejadian yang ada fotonya. Link dipakai sebagai bukti kalau tidak ada foto, dan tetap \
dicantumkan kalau ada.\n\
- Satu tiket untuk satu pekerjaan. Gabungkan kejadian dari chat berbeda kalau pekerjaannya sama; \
pisahkan kalau satu kejadian berisi beberapa pekerjaan.\n\
- judul: ringkas, HURUF BESAR, menyebut masalah atau permintaan (misalnya PRINTER ADMIN GUDANG TIDAK BISA CETAK).\n\
- deskripsi: masalah atau permintaannya, siapa yang meminta, di mana. solusi: penanganan yang dilakukan dan \
hasilnya; kosong kalau belum ada tindakan.\n\
- Tulis judul, deskripsi, dan solusi seperti tiket helpdesk, bukan seperti chat: ringkas, tanpa kata \"Saya\" atau \
\"aku\" (pakai kalimat pasif atau sebut \"IT\"), tanpa salam dan basa-basi.\n\
- mulai dan selesai: jam HH:MM dari pesan terkait. status: selesai (sudah beres), proses (masih dikerjakan), \
belum (belum ditangani atau gagal).\n\
- tipe: Incident untuk gangguan, error, atau kerusakan; Request untuk permintaan, pemasangan, pembuatan, \
perubahan data, atau pekerjaan rutin.\n\
- {daftar}\n\
- lokasi: salah satu dari {lokasi}; kalau tidak disebut, isi {lokasi_utama}.\n\
- peminta: nama user yang meminta atau melapor, kosong kalau Saya sendiri atau tidak jelas.\n\
- kejadian: nomor kejadian sumbernya. foto_sebelum dan foto_sesudah: nama file foto atau dokumen dari kejadian itu \
(foto masalah sebelum ditangani, foto atau dokumen hasil sesudahnya). tautan: link dari chat kejadian itu yang menjadi bukti.\n\
- yakin: 0 sampai 1, seberapa yakin ini pekerjaan IT milik Saya yang layak jadi tiket. Kalau di bawah 0.7, \
tulis alasan_ragu singkat; selain itu kosong.\n\
- Jangan mengarang. Isi yang tidak ada di chat dibiarkan kosong. Tulis dalam bahasa Indonesia.",
        lokasi = LOKASI.join(", "),
    )
}

/// Instruksi untuk aktivitas proyek (commit dan berkas yang berubah) satu hari: satu tiket per
/// hari kerja yang merangkum riset dan pengembangan hari itu.
pub fn instruksi_proyek(kategori: &[String], lokasi_utama: &str) -> String {
    let daftar = if kategori.is_empty() {
        "Kategori: tulis nama kategori pendek yang paling cocok.".to_string()
    } else {
        format!(
            "Kategori: pilih tepat satu dari daftar kategori GLPI ini yang paling cocok dengan pekerjaan hari itu (misalnya pengembangan program, fitur, uji coba), atau kosong kalau tidak ada: {}.",
            kategori.join(" | ")
        )
    };
    format!(
        "Kamu menyusun catatan riset dan pengembangan aplikasi staf IT PT Example Corp menjadi tiket GLPI. \
Masukan berisi aktivitas satu hari kerja dari beberapa proyek: commit git (jam dan pesan) dan berkas yang \
diubah (nama folder dan contoh nama file). Isi berkas tidak tersedia.\n\n\
Aturan:\n\
- Buat TEPAT SATU tiket untuk seluruh hari itu, merangkum semua proyek yang dikerjakan. kejadian: semua nomor \
kejadian yang relevan.\n\
- judul: HURUF BESAR, diawali PENGEMBANGAN: atau RISET: lalu nama proyek utama dan intinya \
(misalnya PENGEMBANGAN: app – PRATINJAU EXCEL DAN FILTER).\n\
- deskripsi: tujuan dan apa yang dikerjakan hari itu per proyek, disimpulkan dari pesan commit dan nama berkas. \
solusi: hasilnya (fitur, perbaikan, dokumen, uji coba). Jangan mengarang detail yang tidak tersirat dari \
pesan commit atau nama berkas.\n\
- Tulis seperti tiket helpdesk: ringkas, tanpa kata \"Saya\" atau \"aku\".\n\
- mulai dan selesai: jam aktivitas pertama dan terakhir (HH:MM). status: selesai. tipe: Request.\n\
- {daftar}\n\
- lokasi: {lokasi_utama}. peminta: kosong.\n\
- foto_sebelum kosong; foto_sesudah: berkas gambar atau dokumen dari kejadian yang paling menunjukkan hasil \
(maksimal 4). tautan: link yang ada di pesan, kalau ada.\n\
- yakin: 0 sampai 1, seberapa yakin aktivitas ini benar pekerjaan riset atau pengembangan. Kalau di bawah 0.7, \
tulis alasan_ragu singkat (misalnya hanya salinan berkas tanpa perubahan berarti).\n\
- Tulis dalam bahasa Indonesia.",
    )
}

pub fn skema(kategori: &[String]) -> Value {
    let teks = json!({"type":"string"});
    let kategori_skema = if kategori.is_empty() {
        teks.clone()
    } else {
        let mut pilihan: Vec<&str> = kategori.iter().map(String::as_str).collect();
        pilihan.push("");
        json!({"type":"string","enum":pilihan})
    };
    let tiket = json!({
        "type":"object",
        "properties":{
            "judul":teks,"deskripsi":teks,"solusi":teks,"mulai":teks,"selesai":teks,
            "status":{"type":"string","enum":["selesai","proses","belum"]},
            "tipe":{"type":"string","enum":["Incident","Request"]},
            "kategori":kategori_skema,
            "lokasi":{"type":"string","enum":LOKASI},
            "peminta":teks,
            "kejadian":{"type":"array","items":{"type":"integer"}},
            "foto_sebelum":{"type":"array","items":teks},
            "foto_sesudah":{"type":"array","items":teks},
            "tautan":{"type":"array","items":teks},
            "yakin":{"type":"number"},
            "alasan_ragu":teks,
        },
        "required":["judul","deskripsi","solusi","mulai","selesai","status","tipe","kategori","lokasi","peminta","kejadian","foto_sebelum","foto_sesudah","tautan","yakin","alasan_ragu"],
        "additionalProperties":false,
    });
    json!({"type":"object","properties":{"tiket":{"type":"array","items":tiket}},"required":["tiket"],"additionalProperties":false})
}

/// Teks satu kejadian untuk model, bernomor `n`.
pub fn tulis_kejadian(n: usize, k: &Kejadian) -> String {
    let mut s = format!(
        "### Kejadian {n} · chat \"{}\" ({}) · {}–{}\n",
        k.chat,
        if k.grup { "grup" } else { "japri" },
        k.mulai,
        k.selesai
    );
    for b in &k.pesan {
        let foto: Vec<String> = b
            .media
            .iter()
            .map(|m| {
                let jenis = if super::kejadian::dokumen(m) {
                    "dokumen"
                } else {
                    "foto"
                };
                format!("[{jenis} {m}]")
            })
            .collect();
        let isi = [foto.join(" "), b.teks.clone()]
            .into_iter()
            .filter(|x| !x.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        s.push_str(&format!("{} {}: {}\n", b.jam, b.dari, isi));
    }
    s
}

/// Kejadian satu hari dibagi ke beberapa permintaan supaya tiap teks di bawah `batas`.
/// Nomor kejadian tetap berlaku untuk seluruh hari.
pub fn bagi(kejadian: &[Kejadian], batas: usize) -> Vec<String> {
    let mut out = vec![String::new()];
    for (i, k) in kejadian.iter().enumerate() {
        let teks = tulis_kejadian(i + 1, k);
        let akhir = out.last_mut().expect("bagian pertama");
        if !akhir.is_empty() && akhir.len() + teks.len() > batas {
            out.push(teks);
        } else {
            akhir.push_str(&teks);
            akhir.push('\n');
        }
    }
    out
}

fn tautan_di(teks: &str) -> Vec<String> {
    teks.split_whitespace()
        .filter(|k| k.starts_with("http://") || k.starts_with("https://"))
        .map(|k| {
            k.trim_end_matches(['.', ',', ')', ']', '>', '"', '\''])
                .to_string()
        })
        .collect()
}

fn jam_valid(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 5
        && b[2] == b':'
        && s[..2].parse::<u8>().is_ok_and(|h| h < 24)
        && s[3..].parse::<u8>().is_ok_and(|m| m < 60)
}

/// Draf dari model dirapikan: nomor kejadian harus ada, foto dan link harus dari kejadian
/// sumbernya, jam yang tidak valid diganti jam kejadian, dan nilai yakin dibatasi 0..1. Tiket
/// tanpa kejadian yang sah, atau tanpa bukti (foto atau link) di kejadian sumbernya, dibuang.
/// Kalau model tidak memilih foto padahal kejadiannya punya foto, semua foto itu dipakai sebagai
/// foto sesudah supaya buktinya tetap terlampir. Untuk aktivitas proyek (`wajib_bukti` false)
/// buktinya adalah riwayat aktivitas itu sendiri, yang dilampirkan saat kirim.
pub fn rapikan(tiket: Vec<Tiket>, kejadian: &[Kejadian], wajib_bukti: bool) -> Vec<Tiket> {
    tiket
        .into_iter()
        .filter_map(|mut t| {
            t.kejadian
                .retain(|n| (1..=kejadian.len() as u32).contains(n));
            t.kejadian.sort_unstable();
            t.kejadian.dedup();
            let sumber: Vec<&Kejadian> = t
                .kejadian
                .iter()
                .map(|n| &kejadian[*n as usize - 1])
                .collect();
            let first = *sumber.first()?;
            let foto: Vec<&String> = sumber.iter().flat_map(|k| k.foto.iter()).collect();
            t.foto_sebelum.retain(|f| foto.contains(&f));
            t.foto_sesudah
                .retain(|f| foto.contains(&f) && !t.foto_sebelum.contains(f));
            let link: Vec<String> = sumber
                .iter()
                .flat_map(|k| k.pesan.iter())
                .flat_map(|b| tautan_di(&b.teks))
                .collect();
            t.tautan.retain(|u| link.contains(u));
            t.tautan.dedup();
            if t.foto_sebelum.is_empty() && t.foto_sesudah.is_empty() {
                t.foto_sesudah = foto.iter().map(|f| f.to_string()).collect();
                t.foto_sesudah.dedup();
            }
            if wajib_bukti
                && t.tautan.is_empty()
                && t.foto_sebelum.is_empty()
                && t.foto_sesudah.is_empty()
            {
                if link.is_empty() {
                    return None;
                }
                t.tautan = link;
                t.tautan.dedup();
            }
            if !jam_valid(&t.mulai) {
                t.mulai = first.mulai.clone();
            }
            if !jam_valid(&t.selesai) || t.selesai < t.mulai {
                t.selesai = sumber
                    .iter()
                    .map(|k| k.selesai.clone())
                    .max()
                    .unwrap_or_default()
                    .max(t.mulai.clone());
            }
            t.yakin = t.yakin.clamp(0.0, 1.0);
            t.judul = t.judul.trim().to_uppercase();
            Some(t)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::laporan::kejadian::kelompokkan;
    use crate::laporan::wa::baca;

    fn contoh() -> Vec<Kejadian> {
        let p = baca(
            "1/6/26, 08:00 - Alex: PC admin mati\n1/6/26, 08:10 - Saya: IMG-20260106-WA0001.jpg (file attached)\n\
1/6/26, 08:40 - Saya: IMG-20260106-WA0002.jpg (file attached)\nsudah nyala\n\
1/6/26, 13:00 - Sam: printer error\n1/6/26, 13:30 - Saya: sudah ganti toner\n",
        );
        kelompokkan("IT Support", "a.zip", &p, "Saya", |_| true).0
    }

    fn tiket(kejadian: Vec<u32>, mulai: &str) -> Tiket {
        Tiket {
            judul: "pc admin mati".into(),
            deskripsi: "PC admin mati".into(),
            solusi: "Dinyalakan".into(),
            mulai: mulai.into(),
            selesai: "07:00".into(),
            status: "selesai".into(),
            tipe: "Incident".into(),
            kategori: "Hardware".into(),
            lokasi: "Lokasi 1".into(),
            peminta: "Alex".into(),
            kejadian,
            foto_sebelum: vec!["IMG-20260106-WA0001.jpg".into(), "KARANGAN.jpg".into()],
            foto_sesudah: vec![
                "IMG-20260106-WA0002.jpg".into(),
                "IMG-20260106-WA0001.jpg".into(),
            ],
            tautan: vec!["https://karangan.test/x".into()],
            yakin: 1.4,
            alasan_ragu: String::new(),
        }
    }

    #[test]
    fn teks_kejadian_bernomor_dengan_foto() {
        let k = contoh();
        let teks = tulis_kejadian(1, &k[0]);
        assert!(teks.starts_with("### Kejadian 1 · chat \"IT Support\" (grup) · 08:00–08:40\n"));
        assert!(teks.contains("08:40 Saya: [foto IMG-20260106-WA0002.jpg] sudah nyala\n"));
        let bagian = bagi(&k, 10);
        assert_eq!(bagian.len(), 2);
        assert!(bagian[1].starts_with("### Kejadian 2"));
        assert_eq!(bagi(&k, BATAS_TEKS).len(), 1);
    }

    #[test]
    fn dokumen_ditandai_dokumen_bukan_foto_dan_bisa_jadi_bukti() {
        let p = baca(
            "1/6/26, 08:00 - Alex: minta laporan stok\n\
1/6/26, 08:30 - Saya: DOC-20260106-WA0001.xlsx (file attached)\nLaporan stok uji.xlsx\n",
        );
        let k = kelompokkan("IT Support", "a.zip", &p, "Saya", |_| true).0;
        let teks = tulis_kejadian(1, &k[0]);
        assert!(
            teks.contains("08:30 Saya: [dokumen DOC-20260106-WA0001.xlsx] Laporan stok uji.xlsx\n")
        );
        let mut t = tiket(vec![1], "08:00");
        t.foto_sebelum.clear();
        t.foto_sesudah = vec!["DOC-20260106-WA0001.xlsx".into()];
        t.tautan.clear();
        let hasil = rapikan(vec![t], &k, true);
        assert_eq!(hasil[0].foto_sesudah, ["DOC-20260106-WA0001.xlsx"]);
    }

    #[test]
    fn draf_dirapikan_foto_karangan_jam_salah_dan_kejadian_tidak_ada() {
        let k = contoh();
        let hasil = rapikan(
            vec![tiket(vec![1, 9, 1], "8 pagi"), tiket(vec![7], "08:00")],
            &k,
            true,
        );
        assert_eq!(hasil.len(), 1);
        let t = &hasil[0];
        assert_eq!(t.kejadian, [1]);
        assert_eq!(t.foto_sebelum, ["IMG-20260106-WA0001.jpg"]);
        assert_eq!(t.foto_sesudah, ["IMG-20260106-WA0002.jpg"]);
        assert!(t.tautan.is_empty(), "link karangan dibuang");
        assert_eq!((t.mulai.as_str(), t.selesai.as_str()), ("08:00", "08:40"));
        assert_eq!(t.yakin, 1.0);
        assert_eq!(t.judul, "PC ADMIN MATI");
    }

    #[test]
    fn tiket_tanpa_bukti_dibuang_dan_foto_kejadian_dipakai_kalau_vision_tidak_memilih() {
        let k = contoh();
        // Kejadian 2 (printer) tidak punya foto maupun link.
        let mut t2 = tiket(vec![2], "13:00");
        t2.foto_sebelum.clear();
        t2.foto_sesudah.clear();
        t2.tautan.clear();
        assert!(rapikan(vec![t2.clone()], &k, true).is_empty());
        // Aktivitas proyek: tanpa foto/link tetap dipakai.
        assert_eq!(rapikan(vec![t2.clone()], &k, false).len(), 1);
        // Kejadian 1 punya foto: VisionFn lupa memilih, foto kejadian dipakai.
        let mut t1 = t2.clone();
        t1.kejadian = vec![1];
        let hasil = rapikan(vec![t1], &k, true);
        assert_eq!(
            hasil[0].foto_sesudah,
            ["IMG-20260106-WA0001.jpg", "IMG-20260106-WA0002.jpg"]
        );
        // Link yang ada di chat jadi bukti.
        let p = baca("1/6/26, 09:00 - Saya: form sudah dibuat https://contoh.test/form?id=1.\n");
        let kl = kelompokkan("IT Support", "a.zip", &p, "Saya", |_| true).0;
        let mut t3 = t2.clone();
        t3.kejadian = vec![1];
        let hasil = rapikan(vec![t3], &kl, true);
        assert_eq!(hasil[0].tautan, ["https://contoh.test/form?id=1"]);
    }

    #[test]
    fn skema_kategori_mengikuti_daftar_glpi() {
        let bebas = skema(&[]);
        assert_eq!(
            bebas["properties"]["tiket"]["items"]["properties"]["kategori"],
            json!({"type":"string"})
        );
        let daftar = skema(&["Printer".into(), "Email".into()]);
        assert_eq!(
            daftar["properties"]["tiket"]["items"]["properties"]["kategori"]["enum"],
            json!(["Printer", "Email", ""])
        );
        assert!(instruksi(&["Printer".into()], "Lokasi 1").contains("Printer"));
    }
}
