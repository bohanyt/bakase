//! Rekaman rapat menjadi kartu ilmu. Beberapa transkrip otomatis dari audio yang sama
//! (model lain, track lain) digabung per menit supaya model bisa saling mencocokkan bagian yang
//! berderau, lalu mengambil intinya sendiri. Bagian yang tidak jelas ditandai, bukan ditebak.
//! Isi transkrip dan kartu hanya ditulis ke folder keluaran di mesin kantor.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

#[derive(Debug)]
pub struct Segmen {
    /// Detik dari awal rekaman.
    pub mulai: f64,
    pub selesai: f64,
    pub teks: String,
}

/// Transkrip JSON gaya whisper.cpp dan CrispASR: `transcription[].offsets.from` dan `to`
/// (milidetik) serta `text`. Pesan error tidak memuat isi transkrip.
pub fn baca_transkrip(isi: &str) -> anyhow::Result<Vec<Segmen>> {
    let j: Value = serde_json::from_str(isi)
        .map_err(|_| anyhow::anyhow!("transkrip bukan JSON yang valid"))?;
    let daftar = j["transcription"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("transkrip tidak punya daftar transcription"))?;
    Ok(daftar
        .iter()
        .filter_map(|s| {
            let teks = s["text"].as_str()?.trim();
            let mulai = s["offsets"]["from"].as_f64()?.max(0.0) / 1000.0;
            let selesai = s["offsets"]["to"]
                .as_f64()
                .map_or(mulai, |t| (t / 1000.0).max(mulai));
            (!teks.is_empty()).then(|| Segmen {
                mulai,
                selesai,
                teks: teks.to_string(),
            })
        })
        .collect())
}

/// Satu blok teks per menit: tiap sumber satu baris, urut sesuai urutan sumber. Segmen yang
/// melewati batas menit masuk ke setiap menit yang dilewatinya (paling banyak tiga), supaya
/// kalimat yang sama dari dua mesin tetap bertemu di blok yang sama.
pub fn gabung(sumber: &[(String, Vec<Segmen>)]) -> Vec<(u32, String)> {
    let mut menit: BTreeMap<u32, Vec<(usize, &str)>> = BTreeMap::new();
    for (i, (_, segmen)) in sumber.iter().enumerate() {
        for s in segmen {
            let awal = (s.mulai / 60.0) as u32;
            let akhir = ((s.selesai - 0.001).max(s.mulai) / 60.0) as u32;
            for m in awal..=akhir.min(awal + 2) {
                menit.entry(m).or_default().push((i, &s.teks));
            }
        }
    }
    menit
        .into_iter()
        .map(|(m, isi)| {
            let mut blok = format!("== menit {m} ==\n");
            for (i, (label, _)) in sumber.iter().enumerate() {
                let baris: Vec<&str> = isi
                    .iter()
                    .filter(|(j, _)| *j == i)
                    .map(|(_, t)| *t)
                    .collect();
                if !baris.is_empty() {
                    blok.push_str(&format!("{label}: {}\n", baris.join(" ")));
                }
            }
            (m, blok)
        })
        .collect()
}

/// Blok menit dibagi ke beberapa permintaan kalau terlalu panjang. Satu menit hanya dipotong
/// kalau menit itu sendiri melewati batas (misalnya transkrip Teams yang waktunya rusak).
pub fn bagi(blok: &[(u32, String)], batas: usize) -> Vec<String> {
    let mut potongan = Vec::new();
    for (_, b) in blok {
        if b.len() <= batas {
            potongan.push(b.clone());
        } else {
            potongan.extend(potong_menit(b, batas));
        }
    }
    let mut hasil = vec![String::new()];
    for b in &potongan {
        let akhir = hasil.last_mut().expect("selalu ada satu bagian");
        if !akhir.is_empty() && akhir.len() + b.len() > batas {
            hasil.push(String::new());
        }
        hasil
            .last_mut()
            .expect("selalu ada satu bagian")
            .push_str(b);
    }
    hasil.retain(|b| !b.is_empty());
    hasil
}

/// Satu menit yang melewati batas dipotong per baris, dan baris yang terlalu panjang per
/// karakter. Setiap potongan tetap diawali penanda menit dan lanjutan baris diawali label
/// sumbernya, supaya model tetap tahu menit dan sumber teks itu.
fn potong_menit(blok: &str, batas: usize) -> Vec<String> {
    let mut baris = blok.split_inclusive('\n');
    let kepala = baris.next().unwrap_or_default();
    let mut hasil = Vec::new();
    let mut kini = kepala.to_string();
    let tutup = |kini: &mut String, hasil: &mut Vec<String>| {
        if kini.len() > kepala.len() {
            hasil.push(std::mem::replace(kini, kepala.to_string()));
        }
    };
    for b in baris {
        if kini.len() + b.len() <= batas {
            kini.push_str(b);
            continue;
        }
        tutup(&mut kini, &mut hasil);
        if kepala.len() + b.len() <= batas {
            kini.push_str(b);
            continue;
        }
        let label = b
            .find(": ")
            .filter(|i| *i < 120)
            .map_or("", |i| &b[..i + 2]);
        let ruang = batas.saturating_sub(kepala.len() + label.len() + 1).max(1);
        let mut sisa = b[label.len()..].trim_end_matches('\n');
        while !sisa.is_empty() {
            let mut i = ruang.min(sisa.len());
            while !sisa.is_char_boundary(i) {
                i -= 1;
            }
            if i == 0 {
                i = sisa.chars().next().map_or(sisa.len(), char::len_utf8);
            }
            hasil.push(format!("{kepala}{label}{}\n", &sisa[..i]));
            sisa = &sisa[i..];
        }
    }
    tutup(&mut kini, &mut hasil);
    hasil
}

pub const JENIS: [&str; 6] = [
    "keputusan",
    "cara_kerja",
    "masalah_solusi",
    "istilah",
    "tugas",
    "info",
];

pub fn instruksi(keterangan: &str) -> String {
    let keterangan = if keterangan.trim().is_empty() {
        String::new()
    } else {
        format!("Keterangan dari pemilik rekaman: {}\n\n", keterangan.trim())
    };
    format!(
        "Kamu mengambil inti rekaman rapat kerja PT Example Corp untuk basis pengetahuan kantor. Masukan berisi \
beberapa transkrip OTOMATIS dari audio yang sama, dikelompokkan per menit. Label baris berbentuk \
SUMBER/TRACK: huruf sumber (A, B, ...) adalah mesin transkrip yang berbeda untuk audio yang sama. TRACK \
adalah jalur audio, misalnya mic orang yang merekam (staf IT) atau audio aplikasi rapat (peserta lain), \
jadi track berbeda biasanya orang berbeda. Sumber Teams adalah transkrip Teams dengan nama pembicara. \
Audionya bisa berderau, jadi tiap transkrip bisa salah dengar; bandingkan sumber dan pakai konteks untuk \
menangkap maksudnya.\n\n\
{keterangan}Aturan:\n\
- ringkasan: 3 sampai 7 poin inti rapat bagian ini, kalimat pendek.\n\
- kartu: hal yang layak jadi pengetahuan kantor atau tindak lanjut. jenis: keputusan (apa yang \
diputuskan), cara_kerja (langkah atau prosedur), masalah_solusi, istilah (penjelasan istilah atau \
sistem), tugas (tindak lanjut, siapa kalau jelas), info (fakta penting lain).\n\
- judul singkat; isi 1 sampai 4 kalimat yang berdiri sendiri, bisa dipahami tanpa mendengar rekaman.\n\
- menit_mulai dan menit_selesai dari penanda menit.\n\
- yakin 0 sampai 1. Tinggi hanya kalau beberapa sumber atau konteks jelas mendukung. Kalau hanya satu \
sumber, kata-katanya kacau, atau kamu menyimpulkan, beri di bawah 0.7 dan tulis alasan_ragu singkat.\n\
- Jangan mengarang nama, angka, tanggal, atau nama sistem yang tidak jelas terdengar.\n\
- Abaikan basa-basi, candaan, obrolan pribadi, dan urusan pribadi karyawan.\n\
- Jangan pernah menulis password, PIN, token, atau kredensial lain. Kalau dibahas, buat kartu dengan \
sensitif true dan isi hanya \"membahas kredensial\".\n\
- tidak_jelas: rentang menit yang transkripnya terlalu kacau untuk diambil maknanya.\n\
- Tulis dalam bahasa Indonesia."
    )
}

pub fn skema() -> Value {
    let teks = json!({"type":"string"});
    let menit = json!({"type":"integer"});
    let kartu = json!({
        "type":"object",
        "properties":{
            "jenis":{"type":"string","enum":JENIS},
            "judul":teks,"isi":teks,
            "menit_mulai":menit,"menit_selesai":menit,
            "yakin":{"type":"number"},"alasan_ragu":teks,
            "sensitif":{"type":"boolean"},
        },
        "required":["jenis","judul","isi","menit_mulai","menit_selesai","yakin","alasan_ragu","sensitif"],
        "additionalProperties":false,
    });
    let rentang = json!({
        "type":"object",
        "properties":{"menit_mulai":menit,"menit_selesai":menit},
        "required":["menit_mulai","menit_selesai"],
        "additionalProperties":false,
    });
    json!({
        "type":"object",
        "properties":{
            "ringkasan":{"type":"array","items":teks},
            "kartu":{"type":"array","items":kartu},
            "tidak_jelas":{"type":"array","items":rentang},
        },
        "required":["ringkasan","kartu","tidak_jelas"],
        "additionalProperties":false,
    })
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Kartu {
    pub jenis: String,
    pub judul: String,
    pub isi: String,
    pub menit_mulai: u32,
    pub menit_selesai: u32,
    pub yakin: f64,
    pub alasan_ragu: String,
    pub sensitif: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Rentang {
    pub menit_mulai: u32,
    pub menit_selesai: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Hasil {
    pub ringkasan: Vec<String>,
    pub kartu: Vec<Kartu>,
    pub tidak_jelas: Vec<Rentang>,
}

pub const YAKIN_MIN: f64 = 0.7;

const KATA_RAHASIA: [&str; 8] = [
    "password",
    "passwd",
    "pwd",
    "sandi",
    "pin",
    "token",
    "kredensial",
    "credential",
];

fn mirip_rahasia(kata: &str) -> bool {
    let inti = kata.trim_matches(|c: char| matches!(c, '.' | ',' | ';' | ')' | '(' | '"' | '\''));
    inti.chars().count() >= 4
        && inti
            .chars()
            .any(|c| c.is_ascii_digit() || "!@#$%^&*_-+=/\\~".contains(c))
}

/// Kata yang diawali kata kunci kredensial: "password", "PIN:", "sandinya", tetapi bukan
/// "pinjam".
fn kata_kunci(kata: &str) -> bool {
    let w = kata.to_lowercase();
    let w = w.trim_start_matches(|c: char| !c.is_alphanumeric());
    KATA_RAHASIA.iter().any(|k| {
        w.strip_prefix(k).is_some_and(|sisa| {
            sisa.is_empty() || sisa.starts_with("nya") || !sisa.starts_with(char::is_alphabetic)
        })
    })
}

/// Penyamar kredensial. Nilai yang disamarkan diingat, supaya nilai yang sama di teks lain
/// (misalnya ringkasan yang mengulang password tanpa kata kunci) ikut disamarkan.
#[derive(Default)]
struct Penyamar {
    nilai: std::collections::BTreeSet<String>,
    /// Untuk teks kartu sensitif: semua nilai yang disamarkan diingat, termasuk yang hanya
    /// huruf ("Password: anggrek"), supaya ikut disamarkan di ringkasan dan kartu lain.
    ingat_semua: bool,
}

const SAMAR: &str = "•••";

fn inti_kata(kata: &str) -> &str {
    kata.trim_matches(|c: char| matches!(c, '.' | ',' | ';' | ')' | '(' | '"' | '\''))
}

impl Penyamar {
    /// Nilai setelah kata kunci (password, PIN, token, ...) disamarkan: nilai di kata yang sama
    /// (`password:Abc123`), kata setelah label yang diakhiri `:` atau `=` (`password GLPI:
    /// rahasia`), atau kata yang tampak seperti kredensial dalam tiga kata berikutnya. Kalimat
    /// biasa seperti "cara reset password user" tidak berubah. Spasi asli (termasuk tab)
    /// dipertahankan.
    fn samarkan(&mut self, teks: &str) -> String {
        let kata: Vec<(usize, usize)> = teks
            .split(char::is_whitespace)
            .scan(0usize, |pos, w| {
                let awal = *pos;
                // Pemisah selalu satu karakter whitespace; panjang byte-nya dihitung dari teks.
                let sesudah = awal + w.len();
                let lebar = teks[sesudah..].chars().next().map_or(0, char::len_utf8);
                *pos = sesudah + lebar;
                Some((awal, sesudah))
            })
            .filter(|(a, b)| b > a)
            .collect();
        let teks_kata = |i: usize| &teks[kata[i].0..kata[i].1];
        // Rentang byte yang diganti, dengan nilai aslinya.
        let mut ganti: Vec<(usize, usize)> = Vec::new();
        let mut i = 0;
        while i < kata.len() {
            if !kata_kunci(teks_kata(i)) {
                i += 1;
                continue;
            }
            let w = teks_kata(i);
            if let Some(p) = w.find([':', '=']).filter(|p| p + 1 < w.len()) {
                // Nilai menempel: "password:Abc123".
                ganti.push((kata[i].0 + p + 1, kata[i].1));
                i += 1;
                continue;
            }
            // Setelah label ("password:", "password GLPI:") nilainya kata pertama yang tampak
            // seperti kredensial dalam tiga kata, atau kata tepat setelah label kalau tidak ada.
            let mut ketemu = None;
            let mut setelah_label = w.ends_with([':', '=']).then_some(i + 1);
            if setelah_label.is_none() {
                for j in i + 1..kata.len().min(i + 4) {
                    let wj = teks_kata(j);
                    if wj.ends_with([':', '=']) {
                        setelah_label = Some(j + 1);
                        break;
                    }
                    if mirip_rahasia(wj) {
                        ketemu = Some(j);
                        break;
                    }
                }
            }
            if let Some(m) = setelah_label.filter(|m| *m < kata.len()) {
                ketemu = (m..kata.len().min(m + 3))
                    .find(|j| mirip_rahasia(teks_kata(*j)))
                    .or(Some(m));
            }
            if let Some(j) = ketemu.filter(|j| *j < kata.len()) {
                ganti.push(kata[j]);
                i = j + 1;
            } else {
                i += 1;
            }
        }
        let mut hasil = String::with_capacity(teks.len());
        let mut pos = 0;
        for (a, b) in ganti {
            let nilai = inti_kata(&teks[a..b]);
            if mirip_rahasia(nilai) || (self.ingat_semua && nilai.chars().count() >= 3) {
                self.nilai.insert(nilai.to_string());
            }
            hasil.push_str(&teks[pos..a]);
            hasil.push_str(SAMAR);
            pos = b;
        }
        hasil.push_str(&teks[pos..]);
        hasil
    }

    /// Nilai yang pernah disamarkan di mana pun ikut disamarkan di teks ini.
    fn terapkan(&self, teks: &str) -> String {
        let mut hasil = teks.to_string();
        for n in &self.nilai {
            hasil = hasil.replace(n.as_str(), SAMAR);
        }
        hasil
    }
}

/// Penyamaran satu teks saja.
#[cfg(test)]
pub fn samarkan(teks: &str) -> String {
    Penyamar::default().samarkan(teks)
}

/// Batas angka dirapikan, kredensial disamarkan di semua teks, dan kartu sensitif tidak
/// menyimpan judul maupun isinya, walau model menulisnya. Nilai yang terdeteksi di kartu
/// sensitif juga disamarkan kalau muncul di ringkasan atau kartu lain.
pub fn rapikan(mut h: Hasil) -> Hasil {
    let mut p = Penyamar {
        ingat_semua: true,
        ..Default::default()
    };
    for k in h.kartu.iter().filter(|k| k.sensitif) {
        for teks in [&k.judul, &k.isi, &k.alasan_ragu] {
            p.samarkan(teks);
            for w in teks.split_whitespace() {
                if mirip_rahasia(w) {
                    p.nilai.insert(inti_kata(w).to_string());
                }
            }
        }
    }
    p.ingat_semua = false;
    for r in &mut h.ringkasan {
        *r = p.samarkan(r);
    }
    for k in &mut h.kartu {
        k.yakin = if k.yakin.is_finite() {
            k.yakin.clamp(0.0, 1.0)
        } else {
            0.0
        };
        k.menit_selesai = k.menit_selesai.max(k.menit_mulai);
        if k.sensitif {
            k.judul = "Kredensial (disembunyikan)".into();
            k.isi = "Membahas kredensial atau data sensitif (isi tidak disimpan).".into();
            k.alasan_ragu.clear();
        } else {
            k.judul = p.samarkan(&k.judul);
            k.isi = p.samarkan(&k.isi);
            k.alasan_ragu = p.samarkan(&k.alasan_ragu);
        }
        if !JENIS.contains(&k.jenis.as_str()) {
            k.jenis = "info".into();
        }
    }
    // Putaran kedua: nilai yang ditemukan belakangan ikut disamarkan di teks sebelumnya.
    for r in &mut h.ringkasan {
        *r = p.terapkan(r);
    }
    for k in h.kartu.iter_mut().filter(|k| !k.sensitif) {
        k.judul = p.terapkan(&k.judul);
        k.isi = p.terapkan(&k.isi);
        k.alasan_ragu = p.terapkan(&k.alasan_ragu);
    }
    for r in &mut h.tidak_jelas {
        r.menit_selesai = r.menit_selesai.max(r.menit_mulai);
    }
    h.kartu.sort_by_key(|k| k.menit_mulai);
    h
}

fn escape(teks: &str) -> String {
    teks.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn label_jenis(jenis: &str) -> &'static str {
    match jenis {
        "keputusan" => "Keputusan",
        "cara_kerja" => "Cara kerja",
        "masalah_solusi" => "Masalah & solusi",
        "istilah" => "Penjelasan istilah",
        "tugas" => "Tindak lanjut",
        _ => "Info",
    }
}

fn putar(audio: Option<&str>, mulai: u32, selesai: u32) -> String {
    let rentang = if selesai > mulai {
        format!("{mulai}:00–{selesai}:59")
    } else {
        format!("menit {mulai}")
    };
    match audio {
        Some(a) => format!(
            "<div class=\"menit\">{rentang}</div><audio controls preload=\"none\" src=\"{}#t={},{}\"></audio>",
            escape(a),
            mulai * 60,
            selesai * 60 + 60
        ),
        None => format!("<div class=\"menit\">{rentang}</div>"),
    }
}

const CSS: &str = r#"
:root{--bg:#f6f6f4;--card:#fff;--fg:#1b1b1b;--muted:#666;--line:#ddd;--ragu:#b26a00}
@media (prefers-color-scheme:dark){:root{--bg:#161616;--card:#222;--fg:#eee;--muted:#aaa;--line:#3a3a3a;--ragu:#ffb74d}}
*{box-sizing:border-box}body{margin:0;font:14px/1.5 system-ui,Segoe UI,sans-serif;background:var(--bg);color:var(--fg)}
main{max-width:980px;margin:0 auto;padding:16px 16px 60px}h1{font-size:18px;margin:0 0 4px}h2{font-size:15px;margin:22px 0 8px}
.ket{color:var(--muted);margin:0 0 12px}ul{margin:0;padding-left:20px}
.kartu{background:var(--card);border:1px solid var(--line);border-radius:10px;padding:10px 12px;margin-bottom:8px}
.jenis{font-size:12px;color:var(--muted)}.judul{font-weight:600}.menit{font-size:12px;color:var(--muted);margin-top:6px}
.ragu{font-size:12px;color:var(--ragu);font-weight:600}audio{width:100%;height:32px;margin-top:4px}
.redup{opacity:.6}
"#;

pub fn html(judul: &str, audio: Option<&str>, h: &Hasil) -> String {
    let mut s = format!(
        "<!doctype html><html lang=\"id\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<title>{t}</title><style>{CSS}</style></head><body><main><h1>{t}</h1>\
<p class=\"ket\">Disusun otomatis dari transkrip. Yang perlu dicek cukup kartu bertanda Ragu. Halaman lokal, jangan dibagikan.</p>\
<h2>Inti rapat</h2><ul>",
        t = escape(judul)
    );
    for r in &h.ringkasan {
        s.push_str(&format!("<li>{}</li>", escape(r)));
    }
    s.push_str(&format!(
        "</ul><h2>Kartu ({}, {} perlu dicek)</h2>",
        h.kartu.len(),
        h.kartu.iter().filter(|k| k.yakin < YAKIN_MIN).count()
    ));
    for k in &h.kartu {
        let ragu = if k.yakin < YAKIN_MIN {
            format!("<div class=\"ragu\">Ragu: {}</div>", escape(&k.alasan_ragu))
        } else {
            String::new()
        };
        s.push_str(&format!(
            "<div class=\"kartu{redup}\"><div class=\"jenis\">{jenis}</div><div class=\"judul\">{judul}</div><div>{isi}</div>{ragu}{putar}</div>",
            redup = if k.sensitif { " redup" } else { "" },
            jenis = label_jenis(&k.jenis),
            judul = escape(&k.judul),
            isi = escape(&k.isi),
            putar = putar(audio, k.menit_mulai, k.menit_selesai),
        ));
    }
    if !h.tidak_jelas.is_empty() {
        s.push_str("<h2>Bagian yang tidak jelas</h2>");
        for r in &h.tidak_jelas {
            s.push_str(&format!(
                "<div class=\"kartu redup\">{}</div>",
                putar(audio, r.menit_mulai, r.menit_selesai)
            ));
        }
    }
    s.push_str("</main></body></html>");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transkrip_dibaca_digabung_per_menit_dan_dibagi() {
        let a = baca_transkrip(
            r#"{"transcription":[{"offsets":{"from":5000,"to":9000},"text":" halo "},
            {"offsets":{"from":61000,"to":65000},"text":"lanjut"},{"offsets":{"from":62000},"text":"  "}]}"#,
        )
        .unwrap();
        assert_eq!(a.len(), 2);
        assert_eq!((a[0].mulai, a[0].teks.as_str()), (5.0, "halo"));
        let b = vec![Segmen {
            mulai: 10.0,
            selesai: 12.0,
            teks: "hallo".into(),
        }];
        let blok = gabung(&[("A/mic".into(), a), ("B/mic".into(), b)]);
        assert_eq!(blok.len(), 2);
        assert_eq!(
            blok[0],
            (0, "== menit 0 ==\nA/mic: halo\nB/mic: hallo\n".to_string())
        );
        assert_eq!(blok[1].1, "== menit 1 ==\nA/mic: lanjut\n");
        assert_eq!(bagi(&blok, 10_000).len(), 1);
        // Menit utuh selama muat; menit 0 (40 byte) baru dipotong kalau batasnya lebih kecil.
        assert_eq!(bagi(&blok, 45), [blok[0].1.clone(), blok[1].1.clone()]);
        assert_eq!(bagi(&blok, 30).len(), 3);
        // Satu menit yang terlalu panjang dipotong per baris, lalu per karakter. Tiap potongan
        // tetap membawa penanda menit, dan lanjutan baris membawa label sumbernya.
        let besar = vec![(
            7,
            format!("== menit 7 ==\nTeams: {}\nB: halo\n", "é".repeat(40)),
        )];
        let bagian = bagi(&besar, 32);
        assert!(bagian.iter().all(|b| b.len() <= 32), "{bagian:?}");
        assert!(bagian.iter().all(|b| b.starts_with("== menit 7 ==\n")));
        assert!(
            bagian
                .iter()
                .filter(|b| b.contains('é'))
                .all(|b| b.starts_with("== menit 7 ==\nTeams: "))
        );
        assert_eq!(bagian.concat().matches('é').count(), 40);
        assert!(bagian.last().unwrap().ends_with("B: halo\n"));
        assert!(baca_transkrip("{}").is_err());
        assert!(
            !baca_transkrip("{\"rahasia\"")
                .unwrap_err()
                .to_string()
                .contains("rahasia")
        );
    }

    #[test]
    fn segmen_di_batas_menit_masuk_ke_kedua_menit() {
        let seg = |mulai: f64, selesai: f64, teks: &str| Segmen {
            mulai,
            selesai,
            teks: teks.into(),
        };
        let blok = gabung(&[
            ("A/mic".into(), vec![seg(59.0, 62.0, "kalimat a")]),
            (
                "B/mic".into(),
                vec![seg(61.0, 63.0, "kalimat b"), seg(120.0, 120.0, "c")],
            ),
            ("C/mic".into(), vec![seg(0.0, 600.0, "panjang")]),
        ]);
        assert_eq!(
            blok[0].1,
            "== menit 0 ==\nA/mic: kalimat a\nC/mic: panjang\n"
        );
        assert_eq!(
            blok[1].1,
            "== menit 1 ==\nA/mic: kalimat a\nB/mic: kalimat b\nC/mic: panjang\n"
        );
        // Segmen panjang dibatasi tiga menit; segmen tepat di detik 120 hanya di menit 2.
        assert_eq!(blok[2].1, "== menit 2 ==\nB/mic: c\nC/mic: panjang\n");
        assert_eq!(blok.len(), 3);
    }

    #[test]
    fn kredensial_disamarkan_tanpa_mengubah_kalimat_biasa() {
        assert_eq!(
            samarkan("password GLPI: Contoh@0000 ya"),
            "password GLPI: ••• ya"
        );
        assert_eq!(samarkan("PIN 4821."), "PIN •••");
        assert_eq!(samarkan("token=abc123xyz dipakai"), "token=••• dipakai");
        assert_eq!(
            samarkan("Kata sandinya admin#1 dulu"),
            "Kata sandinya ••• dulu"
        );
        let biasa = "Cara reset password user di AD lewat menu pengguna";
        assert_eq!(samarkan(biasa), biasa);
        assert_eq!(
            samarkan("Rapat 25 Nov tentang GLPI"),
            "Rapat 25 Nov tentang GLPI"
        );
        assert_eq!(
            samarkan("pinjam laptop A123 dulu"),
            "pinjam laptop A123 dulu"
        );
        assert_eq!(
            samarkan("Password GLPI-Prod: Example42!"),
            "Password GLPI-Prod: •••"
        );
        assert_eq!(samarkan("password\tAbc123! lalu"), "password\t••• lalu");
        assert_eq!(samarkan("PIN: rahasia ya"), "PIN: ••• ya");
        assert_eq!(
            samarkan("Sandi WiFi: Contoh#0000 baru"),
            "Sandi WiFi: ••• baru"
        );
        assert_eq!(samarkan("password  ganda  spasi"), "password  ganda  spasi");
        assert_eq!(samarkan("kata sandi: é1234 ü"), "kata sandi: ••• ü");

        // Nilai dari kartu sensitif ikut disamarkan di ringkasan dan kartu lain.
        let kartu = |sensitif: bool, isi: &str, menit: u32| Kartu {
            jenis: "info".into(),
            judul: "Login".into(),
            isi: isi.into(),
            menit_mulai: menit,
            menit_selesai: menit,
            yakin: 0.9,
            alasan_ragu: String::new(),
            sensitif,
        };
        let h = rapikan(Hasil {
            ringkasan: vec!["Login pakai Example42! ya".into()],
            kartu: vec![
                kartu(false, "Ketik Example42! di layar", 1),
                kartu(true, "password: Example42!", 2),
            ],
            tidak_jelas: vec![],
        });
        assert_eq!(h.ringkasan[0], "Login pakai ••• ya");
        assert_eq!(
            samarkan("Password: pakai Contoh42! ya"),
            "Password: pakai ••• ya"
        );
        let h2 = rapikan(Hasil {
            ringkasan: vec!["Gunakan anggrek untuk login".into()],
            kartu: vec![kartu(true, "Password: anggrek", 1)],
            tidak_jelas: vec![],
        });
        assert_eq!(h2.ringkasan[0], "Gunakan ••• untuk login");
        assert_eq!(h.kartu[0].isi, "Ketik ••• di layar");
    }

    #[test]
    fn kartu_dirapikan_sensitif_dibuang_dan_html_ter_escape() {
        let h = rapikan(Hasil {
            ringkasan: vec!["Poin <satu>".into()],
            kartu: vec![
                Kartu {
                    jenis: "aneh".into(),
                    judul: "B".into(),
                    isi: "rahasia123".into(),
                    menit_mulai: 9,
                    menit_selesai: 3,
                    yakin: 4.0,
                    alasan_ragu: String::new(),
                    sensitif: true,
                },
                Kartu {
                    jenis: "keputusan".into(),
                    judul: "A & B".into(),
                    isi: "Isi".into(),
                    menit_mulai: 2,
                    menit_selesai: 4,
                    yakin: 0.5,
                    alasan_ragu: "satu sumber".into(),
                    sensitif: false,
                },
            ],
            tidak_jelas: vec![Rentang {
                menit_mulai: 7,
                menit_selesai: 1,
            }],
        });
        assert_eq!(h.kartu[0].judul, "A & B");
        let s = &h.kartu[1];
        assert!(
            !s.isi.contains("rahasia")
                && s.jenis == "info"
                && s.yakin == 1.0
                && s.menit_selesai == 9
        );
        assert_eq!(h.tidak_jelas[0].menit_selesai, 7);
        let page = html("Rapat <uji>", Some("a b.opus"), &h);
        assert!(
            page.contains("Rapat &lt;uji&gt;")
                && page.contains("Poin &lt;satu&gt;")
                && page.contains("A &amp; B")
        );
        assert!(page.contains("Ragu: satu sumber") && page.contains("src=\"a b.opus#t=120,300\""));
        assert!(!page.contains("rahasia"));
        assert_eq!(h.kartu[1].judul, "Kredensial (disembunyikan)");
        assert!(page.contains("Kartu (2, 1 perlu dicek)"));
    }
}
