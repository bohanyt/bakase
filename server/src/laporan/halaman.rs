//! Halaman tinjau lokal: satu kartu per draf tiket (foto pertama, judul, ringkasan) supaya
//! pemilik bisa membuang yang salah dengan sekali klik. File ini dibuka langsung dari laptop,
//! tidak dipublikasikan, karena berisi foto dan catatan kerja.

pub struct Kartu {
    pub kunci: String,
    pub tanggal: String,
    pub judul: String,
    pub ringkas: String,
    pub kategori: String,
    pub status: String,
    pub yakin: f64,
    pub alasan_ragu: String,
    pub sumber: String,
    /// Path relatif thumbnail, kalau ada foto.
    pub foto: Option<String>,
    pub jumlah_foto: usize,
    pub jumlah_link: usize,
}

fn escape(teks: &str) -> String {
    teks.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn ringkas(teks: &str, maks: usize) -> String {
    let satu = teks.split_whitespace().collect::<Vec<_>>().join(" ");
    if satu.chars().count() <= maks {
        return satu;
    }
    format!("{}…", satu.chars().take(maks).collect::<String>())
}

pub fn ringkasan(deskripsi: &str, solusi: &str) -> String {
    let isi = if solusi.trim().is_empty() {
        deskripsi.to_string()
    } else {
        format!("{deskripsi} → {solusi}")
    };
    ringkas(&isi, 220)
}

const CSS: &str = r#"
:root{--bg:#f6f6f4;--card:#fff;--fg:#1b1b1b;--muted:#666;--line:#ddd;--buang:#c62828;--ragu:#b26a00}
@media (prefers-color-scheme:dark){:root{--bg:#161616;--card:#222;--fg:#eee;--muted:#aaa;--line:#3a3a3a;--buang:#ef5350;--ragu:#ffb74d}}
*{box-sizing:border-box}body{margin:0;font:14px/1.45 system-ui,Segoe UI,sans-serif;background:var(--bg);color:var(--fg)}
header{position:sticky;top:0;z-index:2;background:var(--bg);border-bottom:1px solid var(--line);padding:10px 16px;display:flex;flex-wrap:wrap;gap:8px;align-items:center}
header h1{font-size:16px;margin:0 12px 0 0}header button,header label{font:inherit;padding:5px 10px;border:1px solid var(--line);border-radius:8px;background:var(--card);color:var(--fg);cursor:pointer}
header .simpan{background:var(--fg);color:var(--bg);font-weight:600}#hitung{color:var(--muted)}
main{padding:12px 16px 60px}h2{font-size:15px;margin:22px 0 8px}
.grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(260px,1fr));gap:10px}
.kartu{background:var(--card);border:1px solid var(--line);border-radius:10px;overflow:hidden;display:flex;flex-direction:column}
.kartu img{width:100%;height:150px;object-fit:cover;display:block;background:#0001}.kosong{height:150px;display:flex;align-items:center;justify-content:center;color:var(--muted);background:#0000000a}
.isi{padding:8px 10px;display:flex;flex-direction:column;gap:4px;flex:1}.judul{font-weight:600;font-size:13px}.meta{color:var(--muted);font-size:12px}
.ragu{color:var(--ragu);font-size:12px;font-weight:600}.ring{font-size:12.5px}
.kartu label{margin-top:auto;display:flex;gap:6px;align-items:center;padding:6px 10px;border-top:1px solid var(--line);cursor:pointer;font-weight:600}
.kartu.dibuang{opacity:.45;border-color:var(--buang)}.kartu.dibuang label{color:var(--buang)}
.tersembunyi{display:none!important}
"#;

const JS: &str = r#"
const KUNCI='laporan-buang:'+document.title;
let buang=new Set();try{buang=new Set(JSON.parse(localStorage.getItem(KUNCI)||'[]'))}catch{}
const kartu=[...document.querySelectorAll('.kartu')];
function segarkan(){kartu.forEach(k=>{const b=buang.has(k.dataset.kunci);k.classList.toggle('dibuang',b);k.querySelector('input').checked=b});
document.getElementById('hitung').textContent=`${kartu.length} tiket · ${buang.size} dibuang · ${kartu.length-buang.size} dikirim`;
try{localStorage.setItem(KUNCI,JSON.stringify([...buang]))}catch{}}
kartu.forEach(k=>k.querySelector('input').addEventListener('change',e=>{e.target.checked?buang.add(k.dataset.kunci):buang.delete(k.dataset.kunci);segarkan()}));
function tampil(f){kartu.forEach(k=>k.classList.toggle('tersembunyi',!f(k)));document.querySelectorAll('section').forEach(s=>s.classList.toggle('tersembunyi',![...s.querySelectorAll('.kartu')].some(k=>!k.classList.contains('tersembunyi'))))}
document.getElementById('semua').onclick=()=>tampil(()=>true);
document.getElementById('ragu').onclick=()=>tampil(k=>k.dataset.ragu==='1');
document.getElementById('tanpafoto').onclick=()=>tampil(k=>k.dataset.foto==='0');
document.getElementById('acak').onclick=()=>{const pilih=new Set([...kartu].sort(()=>Math.random()-.5).slice(0,20));tampil(k=>pilih.has(k))};
document.getElementById('simpan').onclick=()=>{const a=document.createElement('a');a.href=URL.createObjectURL(new Blob([JSON.stringify([...buang],null,1)],{type:'application/json'}));a.download='buang-tiket.json';a.click()};
segarkan();
"#;

pub fn html(judul: &str, kartu: &[Kartu]) -> String {
    let mut badan = String::new();
    let mut bulan_lalu = String::new();
    for k in kartu {
        let bulan = k.tanggal.get(..7).unwrap_or("").to_string();
        if bulan != bulan_lalu {
            if !bulan_lalu.is_empty() {
                badan.push_str("</div></section>");
            }
            badan.push_str(&format!(
                "<section><h2>{}</h2><div class=\"grid\">",
                escape(&bulan)
            ));
            bulan_lalu = bulan;
        }
        let gambar = match &k.foto {
            Some(f) => format!("<img loading=\"lazy\" src=\"{}\" alt=\"\">", escape(f)),
            None => format!(
                "<div class=\"kosong\">{}</div>",
                if k.jumlah_link > 0 {
                    "hanya link"
                } else {
                    "tanpa foto"
                }
            ),
        };
        let ragu = if k.yakin < super::draf::YAKIN_MIN {
            format!("<div class=\"ragu\">Ragu: {}</div>", escape(&k.alasan_ragu))
        } else {
            String::new()
        };
        badan.push_str(&format!(
            "<article class=\"kartu\" data-kunci=\"{kunci}\" data-ragu=\"{r}\" data-foto=\"{fo}\">{gambar}<div class=\"isi\">\
<div class=\"judul\">{judul}</div><div class=\"meta\">{tgl} · {kat} · {st} · {jf} foto, {jl} link</div>{ragu}\
<div class=\"ring\">{ring}</div><div class=\"meta\">{src}</div></div><label><input type=\"checkbox\"> Buang</label></article>",
            kunci = escape(&k.kunci),
            r = u8::from(k.yakin < super::draf::YAKIN_MIN),
            fo = u8::from(k.foto.is_some()),
            judul = escape(&k.judul),
            tgl = escape(&k.tanggal),
            kat = escape(if k.kategori.is_empty() { "tanpa kategori" } else { &k.kategori }),
            st = escape(&k.status),
            jf = k.jumlah_foto,
            jl = k.jumlah_link,
            ring = escape(&k.ringkas),
            src = escape(&k.sumber),
        ));
    }
    if !bulan_lalu.is_empty() {
        badan.push_str("</div></section>");
    }
    format!(
        "<!doctype html><html lang=\"id\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<title>{t}</title><style>{CSS}</style></head><body><header><h1>{t}</h1><button id=\"semua\">Semua</button><button id=\"ragu\">Hanya yang ragu</button>\
<button id=\"tanpafoto\">Tanpa foto</button><button id=\"acak\">Acak 20</button><span id=\"hitung\"></span>\
<button class=\"simpan\" id=\"simpan\">Simpan pilihan</button></header><main>{badan}</main><script>{JS}</script></body></html>",
        t = escape(judul),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kartu(tanggal: &str, foto: Option<&str>, yakin: f64) -> Kartu {
        Kartu {
            kunci: format!("{tanggal}-abc"),
            tanggal: tanggal.into(),
            judul: "PRINTER <ERROR>".into(),
            ringkas: ringkasan("Printer\n\nmacet", "Restart"),
            kategori: String::new(),
            status: "selesai".into(),
            yakin,
            alasan_ragu: "cuma ikut grup".into(),
            sumber: "chat WA \"IT\"".into(),
            foto: foto.map(str::to_string),
            jumlah_foto: usize::from(foto.is_some()),
            jumlah_link: 0,
        }
    }

    #[test]
    fn halaman_dikelompokkan_per_bulan_ter_escape_dan_menandai_ragu() {
        let h = html(
            "Tinjau",
            &[
                kartu("2026-01-12", Some("tinjau-foto/a.jpg"), 0.9),
                kartu("2026-02-01", None, 0.5),
            ],
        );
        assert_eq!(h.matches("<section>").count(), 2);
        assert!(h.contains("<h2>2026-01</h2>") && h.contains("<h2>2026-02</h2>"));
        assert!(h.contains("PRINTER &lt;ERROR&gt;") && !h.contains("PRINTER <ERROR>"));
        assert!(h.contains("data-kunci=\"2026-01-12-abc\" data-ragu=\"0\" data-foto=\"1\""));
        assert!(
            h.contains("data-ragu=\"1\" data-foto=\"0\"") && h.contains("Ragu: cuma ikut grup")
        );
        assert!(h.contains("chat WA &quot;IT&quot;") && h.contains("tanpa kategori"));
        assert_eq!(
            ringkasan("Printer\n\nmacet", "Restart"),
            "Printer macet → Restart"
        );
        assert!(ringkas(&"a".repeat(300), 220).ends_with('…'));
    }
}
