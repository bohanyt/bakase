//! Laporan IT dari chat WhatsApp: export chat dibaca dan dipilah di mesin kantor, lalu
//! disusun jadi tiket GLPI. Isi chat hanya ditulis ke folder keluaran di mesin ini; yang tampil
//! di layar hanya hitungan.

pub(crate) mod aplikasi;
mod arsip;
mod catatan;
mod draf;
pub(crate) mod glpi;
mod halaman;
mod kejadian;
mod kirim;
mod rapat;
mod wa;

use anyhow::{Context, bail};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::{fs::File, future::Future, io::Read};

const USAGE: &str = "Pakai:\n  rag-hub-server laporan-wa siapkan <folder export WA> <folder keluaran> \
[--dari YYYY-MM-DD] [--sampai YYYY-MM-DD] [--pemilik NAMA]\n  rag-hub-server laporan-wa draf <folder keluaran> \
[--hari YYYY-MM-DD] [--sampai YYYY-MM-DD] [--kategori FILE] [--lokasi NAMA] [--jenis proyek] [--ulang] [--coba] [--config config.toml]
  rag-hub-server laporan-wa tinjau <folder keluaran>
  rag-hub-server laporan-wa halaman <folder keluaran> [--judul TEKS]
  rag-hub-server laporan-wa pilihan-glpi <folder keluaran> --glpi URL --app-token-file FILE --user-token-file FILE
  rag-hub-server laporan-wa kirim <folder keluaran> --glpi URL --app-token-file FILE --user-token-file FILE \n[--hari YYYY-MM-DD] [--sampai YYYY-MM-DD] [--sumber NAMA] [--tutup-lama-hari N] [--termasuk-ragu] [--ulang-lampiran] [--buang FILE] [--coba]
  rag-hub-server laporan-wa rapat <folder keluaran> --transkrip LABEL=FILE [--transkrip LABEL=FILE ...] \
[--audio FILE] [--judul TEKS] [--keterangan TEKS] [--coba] [--config config.toml]
  rag-hub-server laporan-wa tertunda <folder keluaran> [--ada KUNCI=NOMOR_TIKET | --tidak-ada KUNCI]";

struct Chat {
    nama: String,
    sumber: PathBuf,
    pesan: Vec<wa::Pesan>,
    /// Nama file lain di zip (lampiran yang benar-benar ada).
    lampiran: HashSet<String>,
}

/// Nama chat dari nama file export, misalnya `WhatsApp Chat with IT Support.zip`.
fn nama_chat(path: &Path) -> String {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("chat");
    stem.trim_start_matches("WhatsApp Chat with ")
        .trim_end_matches(" (tanpa media)")
        .trim()
        .to_string()
}

fn baca_export(path: &Path) -> anyhow::Result<Option<Chat>> {
    baca_export_batas(path, None)
}

fn baca_export_batas(path: &Path, batas: Option<u64>) -> anyhow::Result<Option<Chat>> {
    fn teks(mut file: impl Read, batas: Option<u64>) -> anyhow::Result<String> {
        let mut isi = String::new();
        if let Some(batas) = batas {
            file.take(batas + 1).read_to_string(&mut isi)?;
            anyhow::ensure!(isi.len() as u64 <= batas, "Teks ekspor terlalu besar.");
        } else {
            file.read_to_string(&mut isi)?;
        }
        Ok(isi)
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_lowercase);
    let (isi, lampiran) = match ext.as_deref() {
        Some("txt") => (teks(std::fs::File::open(path)?, batas)?, HashSet::new()),
        Some("zip") => {
            let mut zip = arsip::buka(path)?;
            let mut lampiran = HashSet::new();
            let mut teks_pertama = None;
            let mut teks_exp = None;
            for i in 0..zip.len() {
                let entri = zip.by_index_raw(i)?;
                if !entri.is_file() {
                    continue;
                }
                let nama = entri.name().rsplit('/').next().unwrap_or_default();
                let kecil = nama.to_ascii_lowercase();
                // Dokumen .txt tarikan WhatsApp Web (`DOC-…-WA0001.txt`) adalah lampiran,
                // bukan teks chat.
                if kecil.ends_with(".txt") && !kejadian::dokumen(nama) {
                    teks_pertama.get_or_insert(i);
                    if kecil == "_chat.txt" || kecil.starts_with("whatsapp chat") {
                        teks_exp.get_or_insert(i);
                    }
                } else if !nama.is_empty() {
                    lampiran.insert(nama.to_string());
                }
            }
            let index = if batas.is_some() {
                teks_exp.or(teks_pertama)
            } else {
                teks_pertama
            };
            let Some(index) = index else { return Ok(None) };
            let entri = zip.by_index(index)?;
            let ukuran = entri.size();
            (
                teks(entri, Some(batas.unwrap_or(ukuran).min(ukuran)))?,
                lampiran,
            )
        }
        _ => return Ok(None),
    };
    Ok(Some(Chat {
        nama: nama_chat(path),
        sumber: path.to_path_buf(),
        pesan: wa::baca(&isi),
        lampiran,
    }))
}

fn export_di(folder: &Path, out: &mut Vec<PathBuf>) -> anyhow::Result<()> {
    for entri in std::fs::read_dir(folder)
        .with_context(|| format!("Folder tidak bisa dibaca: {}", folder.display()))?
    {
        let path = entri?.path();
        if path.is_dir() {
            export_di(&path, out)?;
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("zip") || e.eq_ignore_ascii_case("txt"))
        {
            out.push(path);
        }
    }
    Ok(())
}

fn opsi<'a>(args: &'a [String], nama: &str) -> Option<&'a str> {
    args.windows(2)
        .find(|w| w[0] == nama)
        .map(|w| w[1].as_str())
}

fn persentil(urut: &[usize], p: f64) -> usize {
    if urut.is_empty() {
        return 0;
    }
    urut[((urut.len() - 1) as f64 * p).round() as usize]
}

pub async fn cli(args: &[String]) -> anyhow::Result<()> {
    match args.first().map(String::as_str) {
        Some("siapkan") => siapkan(&args[1..]),
        Some("draf") => draf(&args[1..]).await,
        Some("tinjau") => tinjau(&args[1..]),
        Some("halaman") => halaman_tinjau(&args[1..]),
        Some("kirim") => kirim(&args[1..]).await,
        Some("pilihan-glpi") => pilihan_glpi(&args[1..]).await,
        Some("rapat") => rapat_kartu(&args[1..]).await,
        Some("tertunda") => tertunda(&args[1..]),
        _ => bail!("{USAGE}"),
    }
}

fn siapkan(args: &[String]) -> anyhow::Result<()> {
    let (Some(masuk), Some(keluar)) = (args.first(), args.get(1)) else {
        bail!("{USAGE}")
    };
    let dari = opsi(args, "--dari").unwrap_or("2026-01-01").to_string();
    let sampai = opsi(args, "--sampai").unwrap_or("9999-12-31").to_string();
    let mut files = Vec::new();
    export_di(Path::new(masuk), &mut files)?;
    files.sort();
    let mut chats = Vec::new();
    let mut gagal = 0;
    for path in &files {
        match baca_export(path) {
            Ok(Some(chat)) => chats.push(chat),
            Ok(None) => {}
            Err(_) => gagal += 1,
        }
    }
    if chats.is_empty() {
        bail!("Tidak ada export chat WhatsApp di folder itu.");
    }
    let (pemilik, muncul) = match opsi(args, "--pemilik") {
        Some(nama) => (
            nama.to_string(),
            chats
                .iter()
                .filter(|c| c.pesan.iter().any(|p| p.pengirim.as_deref() == Some(nama)))
                .count(),
        ),
        None => kejadian::pemilik(chats.iter().map(|c| c.pesan.as_slice())).context(
            "Pemilik HP tidak bisa ditebak; isi --pemilik dengan nama pengirim pemilik HP.",
        )?,
    };

    let folder = Path::new(keluar).join("kejadian");
    std::fs::create_dir_all(&folder)?;
    for lama in std::fs::read_dir(&folder)? {
        let lama = lama?.path();
        if lama.extension().and_then(|e| e.to_str()) == Some("jsonl") {
            std::fs::remove_file(lama)?;
        }
    }
    let mut per_hari: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut total = kejadian::Hitungan::default();
    let (mut foto, mut foto_hilang) = (0usize, 0usize);
    for chat in &chats {
        let sumber = chat.sumber.to_string_lossy();
        let (daftar, h) = kejadian::kelompokkan(&chat.nama, &sumber, &chat.pesan, &pemilik, |t| {
            t >= dari.as_str() && t <= sampai.as_str()
        });
        total.pesan += h.pesan;
        total.noise += h.noise;
        total.kejadian += h.kejadian;
        total.dipakai += h.dipakai;
        total.pesan_dipakai += h.pesan_dipakai;
        for k in daftar {
            foto += k.foto.len();
            foto_hilang += k
                .foto
                .iter()
                .filter(|f| !chat.lampiran.contains(*f))
                .count();
            per_hari
                .entry(k.tanggal.clone())
                .or_default()
                .push(serde_json::to_string(&k)?);
        }
    }
    let mut ukuran: Vec<usize> = Vec::new();
    for (tanggal, baris) in &per_hari {
        let isi = baris.join("\n") + "\n";
        ukuran.push(isi.len());
        std::fs::write(folder.join(format!("{tanggal}.jsonl")), isi)?;
    }
    let ringkasan = serde_json::json!({
        "dari": dari, "sampai": sampai, "export": files.len(), "chat": chats.len(), "gagal_dibaca": gagal,
        "pemilik_muncul_di_chat": muncul, "hitungan": total, "hari": per_hari.len(),
        "foto": foto, "foto_tidak_ada_di_export": foto_hilang,
    });
    std::fs::write(
        Path::new(keluar).join("ringkasan.json"),
        serde_json::to_string_pretty(&ringkasan)?,
    )?;

    ukuran.sort_unstable();
    println!(
        "Export dibaca: {} file, {} chat ({} gagal dibaca).",
        files.len(),
        chats.len(),
        gagal
    );
    println!("Pemilik HP: muncul di {muncul} dari {} chat.", chats.len());
    println!(
        "Pesan: {} total, {} dibuang (sistem, stiker, balasan pendek), {} kejadian, {} melibatkan pemilik ({} pesan).",
        total.pesan, total.noise, total.kejadian, total.dipakai, total.pesan_dipakai
    );
    println!(
        "Hari dengan kejadian ({dari} s.d. {sampai}): {}. Ukuran per hari: median {} KB, p90 {} KB, maks {} KB.",
        per_hari.len(),
        persentil(&ukuran, 0.5) / 1024,
        persentil(&ukuran, 0.9) / 1024,
        ukuran.last().copied().unwrap_or(0) / 1024
    );
    println!("Foto disebut di kejadian: {foto} ({foto_hilang} tidak ada di export).");
    println!("Hasil: {}", folder.display());
    Ok(())
}

fn hari_dipilih(
    folder: &Path,
    hari: Option<&str>,
    sampai: Option<&str>,
) -> anyhow::Result<Vec<(String, PathBuf)>> {
    let mut out = Vec::new();
    for entri in std::fs::read_dir(folder)
        .context("Folder kejadian belum ada; jalankan laporan-wa siapkan dulu.")?
    {
        let path = entri?.path();
        let Some(tanggal) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .map(str::to_string)
        else {
            continue;
        };
        if path.extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        let ok = match (hari, sampai) {
            (Some(h), Some(s)) => tanggal.as_str() >= h && tanggal.as_str() <= s,
            (Some(h), None) => tanggal == h,
            (None, Some(s)) => tanggal.as_str() <= s,
            (None, None) => true,
        };
        if ok {
            out.push((tanggal, path));
        }
    }
    out.sort();
    Ok(out)
}

/// Kejadian satu hari beserta sidik file-nya. Pesan error tidak memuat isi chat.
fn baca_kejadian_bersidik(path: &Path) -> anyhow::Result<(Vec<kejadian::Kejadian>, String)> {
    let isi = std::fs::read_to_string(path)
        .with_context(|| format!("{} tidak bisa dibaca.", path.display()))?;
    let daftar = isi
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(n, l)| {
            serde_json::from_str(l)
                .map_err(|_| anyhow::anyhow!("Baris {} di {} rusak.", n + 1, path.display()))
        })
        .collect::<anyhow::Result<_>>()?;
    Ok((daftar, catatan::sidik(isi.as_bytes())))
}

/// Draf satu hari bersama kejadiannya. `None` kalau file kejadian berubah sejak draf disusun
/// (misalnya `siapkan` dijalankan ulang dengan export tambahan): nomor kejadian di draf bisa
/// menunjuk chat lain, jadi hari itu harus disusun ulang.
type DrafHari = (Vec<draf::Tiket>, Vec<kejadian::Kejadian>);
fn draf_hari(keluar: &Path, tanggal: &str, isi_draf: &str) -> anyhow::Result<Option<DrafHari>> {
    let (tiket, sidik) = baca_draf(isi_draf, tanggal)?;
    let path = keluar.join("kejadian").join(format!("{tanggal}.jsonl"));
    let (kejadian, sekarang) = match baca_kejadian_bersidik(&path) {
        Ok(x) => x,
        // File kejadian hari itu sudah tidak ada (misalnya siapkan --dari untuk rentang lain):
        // draf lama tanpa sidik tetap terbaca tanpa sumber, draf bersidik harus disusun ulang.
        Err(_) if !path.exists() && sidik.is_none() => (Vec::new(), String::new()),
        Err(_) if !path.exists() => return Ok(None),
        Err(e) => return Err(e),
    };
    if sidik.is_some_and(|s| s != sekarang) {
        return Ok(None);
    }
    Ok(Some((tiket, kejadian)))
}

/// Draf satu hari dan sidik kejadian yang dipakai saat draf disusun (kosong untuk draf lama).
/// Pesan error tidak memuat isi draf.
fn baca_draf(isi: &str, tanggal: &str) -> anyhow::Result<(Vec<draf::Tiket>, Option<String>)> {
    let v: serde_json::Value = serde_json::from_str(isi)
        .map_err(|_| anyhow::anyhow!("Draf {tanggal} rusak; susun ulang dengan draf --ulang."))?;
    let tiket = serde_json::from_value(v["tiket"].clone())
        .map_err(|_| anyhow::anyhow!("Draf {tanggal} rusak; susun ulang dengan draf --ulang."))?;
    Ok((tiket, v["kejadian_sha"].as_str().map(str::to_string)))
}

fn instruksi_draf(kategori: &[String], lokasi: &str, proyek: bool) -> serde_json::Value {
    serde_json::json!({
        "instructions": if proyek { draf::instruksi_proyek(kategori, lokasi) } else { draf::instruksi(kategori, lokasi) },
        "max_output_tokens": 16_000,
        "reasoning": {"effort": "medium"},
        "text": {"format": {"type": "json_schema", "name": "draf_tiket", "strict": true, "schema": draf::skema(kategori)}},
    })
}

/// Satu bagian teks satu hari ke model; dicoba ulang sekali kalau gagal.
async fn minta_draf(
    llm: &crate::llm::Llm,
    teks: &str,
    extra: &serde_json::Value,
    used: &mut crate::usage::Usage,
) -> Option<Vec<draf::Tiket>> {
    #[derive(serde::Deserialize)]
    struct Hasil {
        tiket: Vec<draf::Tiket>,
    }
    minta::<Hasil>(llm, teks, extra, used)
        .await
        .map(|h| h.tiket)
}

/// Satu teks ke model dengan keluaran JSON terstruktur; dicoba ulang sekali kalau gagal.
async fn minta<T: serde::de::DeserializeOwned>(
    llm: &crate::llm::Llm,
    teks: &str,
    extra: &serde_json::Value,
    used: &mut crate::usage::Usage,
) -> Option<T> {
    for _ in 0..2 {
        let input = serde_json::json!([{ "role": "user", "content": [{ "type": "input_text", "text": teks }] }]);
        used.start_request();
        let jawab = tokio::time::timeout(
            std::time::Duration::from_secs(300),
            llm.respond(input, extra.clone()),
        )
        .await
        .ok()
        .and_then(Result::ok);
        let Some(jawab) = jawab else { continue };
        used.add_response(&jawab);
        if jawab["status"] != "completed" {
            continue;
        }
        if let Ok(h) = serde_json::from_str::<T>(&crate::agent::output_text(&jawab)) {
            return Some(h);
        }
    }
    None
}

/// Kartu ilmu dari rekaman rapat. Beberapa transkrip otomatis (`--transkrip A/mic=FILE`, boleh
/// berulang) digabung per menit, lalu model mengambil intinya dan menandai bagian yang tidak jelas.
/// Hasil ditulis ke `kartu-rapat.json` dan `kartu-rapat.html` di folder keluaran; layar hanya
/// menampilkan hitungan.
async fn rapat_kartu(args: &[String]) -> anyhow::Result<()> {
    let Some(keluar) = args.first().filter(|a| !a.starts_with("--")) else {
        bail!("{USAGE}")
    };
    let keluar = Path::new(keluar);
    let mut sumber = Vec::new();
    for w in args.windows(2).filter(|w| w[0] == "--transkrip") {
        let (label, file) = w[1]
            .split_once('=')
            .context("--transkrip harus berbentuk LABEL=FILE")?;
        let isi = std::fs::read_to_string(file)
            .with_context(|| format!("Transkrip tidak bisa dibaca: {file}"))?;
        sumber.push((label.to_string(), rapat::baca_transkrip(&isi)?));
    }
    if sumber.is_empty() {
        bail!("{USAGE}")
    }
    let blok = rapat::gabung(&sumber);
    let bagian = rapat::bagi(&blok, draf::BATAS_TEKS);
    let huruf: usize = bagian.iter().map(String::len).sum();
    if args.iter().any(|a| a == "--coba") {
        println!(
            "{} sumber, {} menit berisi teks, {} permintaan, sekitar {} ribu token masuk (tanpa instruksi).",
            sumber.len(),
            blok.len(),
            bagian.len(),
            huruf / 3 / 1000
        );
        return Ok(());
    }
    let config = opsi(args, "--config").map(str::to_string);
    let mut cfg = crate::config::Config::load(&crate::config_path(config.as_ref()))
        .map_err(|_| anyhow::anyhow!("Konfigurasi gagal dibuka."))?;
    crate::resolve_api_key(&mut cfg)
        .map_err(|_| anyhow::anyhow!("Kunci model belum tersedia. Jalankan set-azure-key."))?;
    let llm = crate::llm::Llm::new(&cfg.azure);
    let extra = serde_json::json!({
        "instructions": rapat::instruksi(opsi(args, "--keterangan").unwrap_or("")),
        "max_output_tokens": 16_000,
        "reasoning": {"effort": "medium"},
        "text": {"format": {"type": "json_schema", "name": "kartu_rapat", "strict": true, "schema": rapat::skema()}},
    });
    let mut used = crate::usage::Usage::default();
    let mut hasil = rapat::Hasil::default();
    let mut gagal = 0;
    for teks in &bagian {
        match minta::<rapat::Hasil>(&llm, teks, &extra, &mut used).await {
            Some(h) => {
                hasil.ringkasan.extend(h.ringkasan);
                hasil.kartu.extend(h.kartu);
                hasil.tidak_jelas.extend(h.tidak_jelas);
            }
            None => gagal += 1,
        }
    }
    crate::usage::record_command(&cfg.data_dir, crate::usage::TERMINAL, used);
    if gagal == bagian.len() {
        bail!("Semua permintaan ke model gagal; hasil sebelumnya tidak ditimpa. Coba lagi nanti.");
    }
    let hasil = rapat::rapikan(hasil);
    std::fs::create_dir_all(keluar)?;
    std::fs::write(
        keluar.join("kartu-rapat.json"),
        serde_json::to_string_pretty(&hasil)?,
    )?;
    let judul = opsi(args, "--judul").unwrap_or("Kartu rapat");
    std::fs::write(
        keluar.join("kartu-rapat.html"),
        rapat::html(judul, opsi(args, "--audio"), &hasil),
    )?;
    let mut per_jenis: BTreeMap<&str, usize> = BTreeMap::new();
    for k in &hasil.kartu {
        *per_jenis.entry(k.jenis.as_str()).or_default() += 1;
    }
    println!(
        "Rapat: {} bagian ({} gagal). {} poin inti, {} kartu ({} ragu, {} sensitif), {} rentang tidak jelas.",
        bagian.len(),
        gagal,
        hasil.ringkasan.len(),
        hasil.kartu.len(),
        hasil
            .kartu
            .iter()
            .filter(|k| k.yakin < rapat::YAKIN_MIN)
            .count(),
        hasil.kartu.iter().filter(|k| k.sensitif).count(),
        hasil.tidak_jelas.len()
    );
    println!("Per jenis: {per_jenis:?}");
    println!(
        "Token: {} masuk ({} dari cache), {} keluar, {} panggilan.",
        used.input, used.cached, used.output, used.requests
    );
    Ok(())
}

async fn draf(args: &[String]) -> anyhow::Result<()> {
    use futures::StreamExt;
    let Some(keluar) = args.first().filter(|a| !a.starts_with("--")) else {
        bail!("{USAGE}")
    };
    let coba = args.iter().any(|a| a == "--coba");
    let ulang = args.iter().any(|a| a == "--ulang");
    // Aktivitas proyek (commit dan berkas) memakai instruksi sendiri, dan buktinya riwayat itu.
    let proyek = opsi(args, "--jenis") == Some("proyek");
    let lokasi = opsi(args, "--lokasi").unwrap_or("Lokasi 1");
    if !draf::LOKASI.contains(&lokasi) {
        bail!(
            "--lokasi harus salah satu dari: {}",
            draf::LOKASI.join(", ")
        );
    }
    let mut kategori: Vec<String> = match opsi(args, "--kategori") {
        Some(file) => std::fs::read_to_string(file)
            .context("File kategori tidak bisa dibaca.")?
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect(),
        None => Vec::new(),
    };
    // GLPI bisa punya dua kategori dengan nama sama; pilihan untuk model harus unik.
    let mut sudah = HashSet::new();
    kategori.retain(|k| sudah.insert(k.clone()));
    let keluar = Path::new(keluar);
    let hari = hari_dipilih(
        &keluar.join("kejadian"),
        opsi(args, "--hari"),
        opsi(args, "--sampai"),
    )?;
    let folder_draf = keluar.join("draf");
    let mut kerja = Vec::new();
    let mut huruf = 0usize;
    for (tanggal, path) in &hari {
        let tujuan = folder_draf.join(format!("{tanggal}.json"));
        if tujuan.exists() && !ulang {
            continue;
        }
        let (kejadian, sidik_kejadian) = baca_kejadian_bersidik(path)?;
        let bagian = draf::bagi(&kejadian, draf::BATAS_TEKS);
        huruf += bagian.iter().map(String::len).sum::<usize>();
        kerja.push((tanggal.clone(), tujuan, kejadian, bagian, sidik_kejadian));
    }
    let permintaan: usize = kerja.iter().map(|k| k.3.len()).sum();
    if coba {
        println!(
            "Perlu disusun: {} hari, {} permintaan, sekitar {} ribu token masuk (tanpa instruksi).",
            kerja.len(),
            permintaan,
            huruf / 3 / 1000
        );
        return Ok(());
    }
    let config = opsi(args, "--config").map(str::to_string);
    let mut cfg = crate::config::Config::load(&crate::config_path(config.as_ref()))
        .map_err(|_| anyhow::anyhow!("Konfigurasi gagal dibuka."))?;
    crate::resolve_api_key(&mut cfg)
        .map_err(|_| anyhow::anyhow!("Kunci model belum tersedia. Jalankan set-azure-key."))?;
    let llm = crate::llm::Llm::new(&cfg.azure);
    let extra = instruksi_draf(&kategori, lokasi, proyek);
    std::fs::create_dir_all(&folder_draf)?;
    let hasil: Vec<_> = futures::stream::iter(kerja.into_iter().map(
        |(tanggal, tujuan, kejadian, bagian, sidik_kejadian)| {
            let (llm, extra, data_dir) = (&llm, &extra, &cfg.data_dir);
            async move {
                let mut used = crate::usage::Usage::default();
                let mut tiket = Vec::new();
                let mut gagal = false;
                for teks in &bagian {
                    match minta_draf(llm, teks, extra, &mut used).await {
                        Some(t) => tiket.extend(t),
                        None => gagal = true,
                    }
                }
                // Dicatat per hari supaya pemakaian tetap tercatat kalau proses dihentikan.
                crate::usage::record_command(data_dir, crate::usage::TERMINAL, used);
                let tiket = draf::rapikan(tiket, &kejadian, !proyek);
                if !gagal {
                    // Sidik kejadian mengikat nomor kejadian di draf ke file kejadian yang
                    // dipakai, supaya `siapkan` ulang tidak diam-diam menggeser sumbernya.
                    let isi = serde_json::json!({ "tanggal": tanggal, "kejadian_sha": sidik_kejadian, "tiket": tiket });
                    let teks = serde_json::to_string_pretty(&isi).unwrap_or_default();
                    gagal = catatan::tulis_atomik(&tujuan, teks.as_bytes()).is_err();
                }
                (gagal, tiket, used)
            }
        },
    ))
    .buffer_unordered(4)
    .collect()
    .await;
    let mut used = crate::usage::Usage::default();
    let (mut hari_ok, mut hari_gagal, mut jumlah, mut ragu) = (0, 0, 0, 0);
    for (gagal, tiket, u) in hasil {
        used.add(u);
        if gagal {
            hari_gagal += 1;
            continue;
        }
        hari_ok += 1;
        jumlah += tiket.len();
        ragu += tiket.iter().filter(|t| t.yakin < draf::YAKIN_MIN).count();
    }
    println!(
        "Draf: {hari_ok} hari selesai, {hari_gagal} gagal (bisa diulang). {jumlah} tiket, {ragu} perlu dicek (yakin < {}).",
        draf::YAKIN_MIN
    );
    println!(
        "Token: {} masuk ({} dari cache), {} keluar, {} panggilan.",
        used.input, used.cached, used.output, used.requests
    );
    Ok(())
}

/// Semua draf ke satu file Excel untuk dicek orang: satu baris per tiket, urut tanggal, dengan
/// filter. Yang perlu dilihat cukup yang kolom Yakin-nya rendah.
fn tinjau(args: &[String]) -> anyhow::Result<()> {
    use rust_xlsxwriter::{Format, Workbook};
    let Some(keluar) = args.first().filter(|a| !a.starts_with("--")) else {
        bail!("{USAGE}")
    };
    let keluar = Path::new(keluar);
    let mut files: Vec<PathBuf> = std::fs::read_dir(keluar.join("draf"))
        .context("Belum ada draf; jalankan laporan-wa draf dulu.")?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    files.sort();
    let mut book = Workbook::new();
    let sheet = book.add_worksheet().set_name("Draf tiket")?;
    let tebal = Format::new().set_bold();
    let bungkus = Format::new()
        .set_text_wrap()
        .set_align(rust_xlsxwriter::FormatAlign::Top);
    let kolom = [
        ("Tanggal", 11.0),
        ("Mulai", 7.0),
        ("Selesai", 7.0),
        ("Judul", 34.0),
        ("Deskripsi", 50.0),
        ("Solusi", 45.0),
        ("Status", 9.0),
        ("Tipe", 9.0),
        ("Kategori", 18.0),
        ("Lokasi", 11.0),
        ("Peminta", 16.0),
        ("Yakin", 7.0),
        ("Alasan ragu", 30.0),
        ("Foto sebelum", 22.0),
        ("Foto sesudah", 22.0),
        ("Tautan", 30.0),
        ("Sumber chat", 30.0),
    ];
    for (i, (nama, lebar)) in kolom.iter().enumerate() {
        sheet.write_string_with_format(0, i as u16, *nama, &tebal)?;
        sheet.set_column_width(i as u16, *lebar)?;
    }
    let mut baris = 1u32;
    let mut berubah = 0;
    for file in &files {
        let tanggal = file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
        let Some((tiket, kejadian)) = draf_hari(keluar, &tanggal, &std::fs::read_to_string(file)?)?
        else {
            berubah += 1;
            continue;
        };
        for t in tiket {
            let sumber = asal_kejadian(&t, &kejadian)
                .iter()
                .map(|k| format!("{} {}–{}", k.chat, k.mulai, k.selesai))
                .collect::<Vec<_>>()
                .join("; ");
            let nilai = [
                tanggal.clone(),
                t.mulai,
                t.selesai,
                t.judul,
                t.deskripsi,
                t.solusi,
                t.status,
                t.tipe,
                t.kategori,
                t.lokasi,
                t.peminta,
            ];
            for (i, v) in nilai.iter().enumerate() {
                sheet.write_string_with_format(baris, i as u16, v, &bungkus)?;
            }
            sheet.write_number_with_format(
                baris,
                11,
                (t.yakin * 100.0).round() / 100.0,
                &bungkus,
            )?;
            sheet.write_string_with_format(baris, 12, &t.alasan_ragu, &bungkus)?;
            sheet.write_string_with_format(baris, 13, t.foto_sebelum.join("\n"), &bungkus)?;
            sheet.write_string_with_format(baris, 14, t.foto_sesudah.join("\n"), &bungkus)?;
            sheet.write_string_with_format(baris, 15, t.tautan.join("\n"), &bungkus)?;
            sheet.write_string_with_format(baris, 16, &sumber, &bungkus)?;
            baris += 1;
        }
    }
    sheet.autofilter(
        0,
        0,
        baris.saturating_sub(1).max(1),
        (kolom.len() - 1) as u16,
    )?;
    sheet.set_freeze_panes(1, 0)?;
    let tujuan = keluar.join("tinjau.xlsx");
    book.save(&tujuan)
        .context("tinjau.xlsx tidak bisa ditulis (mungkin sedang dibuka di Excel).")?;
    println!(
        "Ditulis {} tiket dari {} hari ke {}. Kejadian berubah sejak draf (susun ulang): {berubah} hari.",
        baris - 1,
        files.len() - berubah,
        tujuan.display()
    );
    Ok(())
}

const MAKS_FOTO: u64 = 25 * 1024 * 1024;
const MAKS_FOTO_TIKET: usize = 8;
/// Kandidat foto yang dicoba per tiket. Lebih banyak dari `MAKS_FOTO_TIKET`, supaya foto rusak
/// di depan tidak menutup foto bagus di belakangnya.
const MAKS_KANDIDAT_FOTO: usize = 32;
const MAKS_BYTE_FOTO_TIKET: usize = 48 * 1024 * 1024;

/// Foto dari export WA (file di zip) atau, untuk aktivitas proyek (`sumber` kosong), berkas di
/// path `nama` itu sendiri.
fn baca_foto(sumber: &str, nama: &str) -> Option<Vec<u8>> {
    if sumber.is_empty() {
        let file = File::open(nama).ok()?;
        return baca_foto_batas(&file, file.metadata().ok()?.len(), MAKS_FOTO);
    }
    let mut zip = arsip::buka(Path::new(sumber)).ok()?;
    baca_foto_zip(&mut zip, nama, MAKS_FOTO)
}

fn baca_foto_zip(zip: &mut arsip::Arsip, nama: &str, batas: u64) -> Option<Vec<u8>> {
    let index = indeks_foto_zip(zip, nama)?;
    let entri = zip.by_index(index).ok()?;
    let ukuran = entri.size();
    baca_foto_batas(entri, ukuran, batas)
}

fn indeks_foto_zip(zip: &arsip::Arsip, nama: &str) -> Option<usize> {
    let jalur = zip
        .file_names()
        .filter(|p| p.rsplit('/').next() == Some(nama))
        .min()?;
    zip.index_for_name(jalur)
}

fn baca_foto_batas(file: impl Read, ukuran: u64, batas: u64) -> Option<Vec<u8>> {
    if ukuran > batas {
        return None;
    }
    let mut isi = Vec::new();
    file.take(ukuran + 1).read_to_end(&mut isi).ok()?;
    (isi.len() as u64 <= ukuran).then_some(isi)
}

fn baca_token(path: Option<&str>, apa: &str) -> anyhow::Result<String> {
    let path = path
        .with_context(|| format!("Isi --{apa}-token-file dengan file berisi token {apa} GLPI."))?;
    let isi = std::fs::read_to_string(path)
        .with_context(|| format!("File token {apa} tidak bisa dibaca."))?;
    let token = isi.trim().to_string();
    if token.is_empty() {
        bail!("File token {apa} kosong.");
    }
    Ok(token)
}

async fn kirim(args: &[String]) -> anyhow::Result<()> {
    let Some(keluar) = args.first().filter(|a| !a.starts_with("--")) else {
        bail!("{USAGE}")
    };
    let keluar = Path::new(keluar);
    let coba = args.iter().any(|a| a == "--coba");
    let termasuk_ragu = args.iter().any(|a| a == "--termasuk-ragu");
    // Tiket yang dibuang pemilik lewat halaman tinjau (buang-tiket.json).
    let buang: std::collections::HashSet<String> = match opsi(args, "--buang") {
        Some(f) => serde_json::from_str(
            &std::fs::read_to_string(f).context("File --buang tidak bisa dibaca.")?,
        )
        .map_err(|_| {
            anyhow::anyhow!("File --buang bukan daftar kunci tiket (buang-tiket.json).")
        })?,
        None => Default::default(),
    };
    // --ulang-link tetap diterima (nama lama).
    let ulang_lampiran = args
        .iter()
        .any(|a| a == "--ulang-lampiran" || a == "--ulang-link");
    let dasar = opsi(args, "--glpi")
        .context("Isi --glpi dengan alamat GLPI, misalnya https://glpi.example.com")?;
    let app = baca_token(opsi(args, "--app-token-file"), "app")?;
    let user = baca_token(opsi(args, "--user-token-file"), "user")?;
    let sumber_nama = opsi(args, "--sumber").unwrap_or("Helpdesk");
    let hari = hari_dipilih(
        &keluar.join("kejadian"),
        opsi(args, "--hari"),
        opsi(args, "--sampai"),
    )?;
    let pengaturan = PengaturanKirim {
        coba,
        termasuk_ragu,
        ulang_lampiran,
        ulang_saat_kirim: false,
        sumber_nama,
        tutup_hari: opsi(args, "--tutup-lama-hari")
            .and_then(|n| n.parse().ok())
            .unwrap_or(7),
        buang: &buang,
        pemilik_glpi: None,
        sidik_tinjauan: None,
    };
    let g = glpi::Glpi::masuk(dasar, &app, &user).await?;
    let hasil = kirim_tiket(&g, keluar, &hari, pengaturan, |_| async { None }).await;
    g.keluar().await;
    let HasilKirim {
        dikirim,
        sudah,
        ragu,
        gagal,
        foto,
        link,
        tidak_pasti,
        tidak_valid,
        bukti_hilang,
        hari_dilewati,
        hari_tertunda,
        berubah,
        tanpa_kategori,
        tanpa_lokasi,
        ditutup_lama,
        dibuang,
        sumber_ada,
        alasan_gagal,
        ..
    } = hasil?;
    let kata = if coba { "Akan dikirim" } else { "Terkirim" };
    println!(
        "{kata}: {dikirim} tiket, {foto} lampiran, {link} link. Sudah terkirim sebelumnya: {sudah}. Ditahan (ragu): {ragu}. Ditolak GLPI: {gagal}. Status tidak pasti: {tidak_pasti} (hari itu ditahan; cek di GLPI lalu jalankan laporan-wa tertunda). Lama yang ditutup: {ditutup_lama}."
    );
    println!(
        "Dilewati: {hari_dilewati} hari yang drafnya berubah setelah terkirim, {hari_tertunda} hari dengan tiket berstatus tidak pasti, {berubah} hari yang kejadiannya berubah sejak draf, {tidak_valid} tiket dengan jam tidak valid, {bukti_hilang} tiket tanpa bukti yang terbaca, {dibuang} dibuang lewat halaman tinjau."
    );
    println!(
        "Kategori tidak cocok dengan GLPI: {tanpa_kategori}. Lokasi tidak cocok: {tanpa_lokasi}. Sumber permintaan \"{sumber_nama}\": {}.",
        if sumber_ada {
            "ada"
        } else {
            "tidak ada di GLPI"
        }
    );
    for (alasan, n) in alasan_gagal {
        println!("  {n}× {alasan}");
    }
    if coba && ulang_lampiran {
        println!(
            "(--coba tidak mencoba lampiran ulang; jumlah lampiran di atas tidak termasuk itu.)"
        );
    }

    Ok(())
}

struct PengaturanKirim<'a> {
    coba: bool,
    termasuk_ragu: bool,
    ulang_lampiran: bool,
    ulang_saat_kirim: bool,
    sumber_nama: &'a str,
    tutup_hari: i64,
    buang: &'a HashSet<String>,
    pemilik_glpi: Option<i64>,
    sidik_tinjauan: Option<&'a BTreeMap<String, String>>,
}

struct HasilKirim {
    dikirim: usize,
    sudah: usize,
    ragu: usize,
    gagal: usize,
    foto: usize,
    link: usize,
    tidak_pasti: usize,
    tidak_valid: usize,
    bukti_hilang: usize,
    hari_dilewati: usize,
    hari_tertunda: usize,
    berubah: usize,
    tanpa_kategori: usize,
    tanpa_lokasi: usize,
    ditutup_lama: usize,
    dibuang: usize,
    lampiran_gagal: usize,
    sumber_ada: bool,
    alasan_gagal: BTreeMap<String, usize>,
    nomor: BTreeMap<String, i64>,
    lampiran_total: (usize, usize),
    tertunda_total: usize,
    berhenti: Option<&'static str>,
}

/// Alasan berhenti saat GLPI dihubungi lewat browser dan tidak ada tab hub yang terbuka.
pub(crate) const BROWSER_TERPUTUS: &str =
    "Hub tidak terbuka di browser saat mengirim. Buka hub lagi, lalu Coba lagi.";

/// CLI dan aplikasi memakai catatan kiriman serta aturan bukti yang sama.
async fn kirim_tiket<F: Future<Output = Option<&'static str>> + Send>(
    g: &glpi::Glpi,
    keluar: &Path,
    hari: &[(String, PathBuf)],
    pengaturan: PengaturanKirim<'_>,
    periksa: impl Fn(bool) -> F,
) -> anyhow::Result<HasilKirim> {
    let PengaturanKirim {
        coba,
        termasuk_ragu,
        ulang_lampiran,
        ulang_saat_kirim,
        sumber_nama,
        tutup_hari,
        buang,
        pemilik_glpi,
        sidik_tinjauan,
    } = pengaturan;
    let mut catatan = catatan::Catatan::buka(keluar, g.alamat(), !coba)?;
    let saya = g.saya().await?;
    anyhow::ensure!(
        pemilik_glpi.is_none_or(|id| id == saya),
        "Akun GLPI berganti."
    );
    let kategori = g.pilihan("ITILCategory").await?;
    let lokasi = g.pilihan("Location").await?;
    let sumber_list = g.pilihan("RequestType").await?;
    let sumber_id = kirim::cocokkan(sumber_nama, &sumber_list);

    let now = time::OffsetDateTime::now_utc().to_offset(time::UtcOffset::from_hms(7, 0, 0)?);
    let diinput = kirim::tanggal_id(&format!(
        "{:04}-{:02}-{:02}",
        now.year(),
        u8::from(now.month()),
        now.day()
    ));
    // Kejadian yang sudah lewat lebih dari sekian hari dan belum selesai di chat ditutup saat
    // input, supaya GLPI tidak penuh tiket lama yang terbuka.
    // Tanggal solve dan close sengaja memakai jam chat terakhir, bukan tanggal input, supaya
    // tiket tetap tercatat di hari kejadiannya; isi tiket menyebut status di chat dan tanggal
    // input.
    let batas_lama = {
        let d = (now - time::Duration::days(tutup_hari)).date();
        format!("{:04}-{:02}-{:02}", d.year(), u8::from(d.month()), d.day())
    };
    let mut ditutup_lama = 0;
    let (mut dikirim, mut sudah, mut ragu, mut gagal, mut foto, mut link) = (0, 0, 0, 0, 0, 0);
    let (mut tidak_pasti, mut tidak_valid, mut bukti_hilang) = (0, 0, 0);
    let (mut hari_dilewati, mut hari_tertunda, mut berubah) = (0, 0, 0);
    let (mut tanpa_kategori, mut tanpa_lokasi) = (0, 0);
    let mut lampiran_gagal = 0;
    let mut dibuang = 0;
    let mut berhenti = None;
    let mut alasan_gagal: BTreeMap<String, usize> = BTreeMap::new();
    'hari: for (tanggal, _) in hari {
        let Ok(isi) = std::fs::read_to_string(keluar.join("draf").join(format!("{tanggal}.json")))
        else {
            hari_dilewati += usize::from(sidik_tinjauan.is_some());
            continue;
        };
        let sidik_draf = catatan::sidik(isi.as_bytes());
        if sidik_tinjauan.is_some_and(|sidik| sidik.get(tanggal) != Some(&sidik_draf)) {
            hari_dilewati += 1;
            continue;
        }
        // Hari yang pernah terkirim hanya dilanjutkan kalau drafnya masih sama dengan saat
        // pertama dikirim. Draf yang disusun ulang bisa punya kunci tiket lain dan membuat dobel.
        if ulang_lampiran {
            // Lampiran ulang hanya dari draf yang sama dengan saat tiketnya dibuat. Hari lama
            // tanpa sidik hanya mengulang link (fotonya tidak dicatat satu per satu).
            if catatan.hari.get(tanggal).is_some_and(|h| h != &sidik_draf) {
                hari_dilewati += 1;
                continue;
            }
        } else if catatan.tertunda_hari(tanggal) {
            hari_tertunda += 1;
            continue;
        } else if catatan.sudah_hari(tanggal) && catatan.hari.get(tanggal) != Some(&sidik_draf) {
            hari_dilewati += 1;
            continue;
        }
        let Some((daftar, kejadian)) = draf_hari(keluar, tanggal, &isi)? else {
            berubah += 1;
            continue;
        };
        for t in daftar {
            let k = kirim::kunci(tanggal, &t);
            if buang.contains(&k) {
                dibuang += 1;
                continue;
            }
            let asal = asal_kejadian(&t, &kejadian);
            // Aktivitas proyek tidak berasal dari export chat (sumbernya kosong).
            let proyek = !asal.is_empty() && asal.iter().all(|k| k.sumber.is_empty());
            let tautan: Vec<&String> = t.tautan.iter().filter(|l| kirim::link_aman(l)).collect();
            if let Some(&id) = catatan.terkirim.get(&k) {
                sudah += 1;
                if (ulang_lampiran || ulang_saat_kirim) && !coba {
                    let bukti = Bukti {
                        tanggal,
                        draf_sama: catatan.hari.get(tanggal.as_str()) == Some(&sidik_draf),
                        asal: &asal,
                        proyek,
                        foto: FotoTiket::baru(&t, &asal),
                        tautan: &tautan,
                    };
                    let (f, l, gagal_lampiran, stop) =
                        lampirkan_bukti(g, &mut catatan, id, bukti, &mut alasan_gagal, &periksa)
                            .await?;
                    foto += f;
                    link += l;
                    lampiran_gagal += gagal_lampiran;
                    if stop.is_some() {
                        berhenti = stop;
                        break 'hari;
                    }
                }
                continue;
            }
            // Mode ulang hanya melengkapi lampiran tiket yang sudah ada, tidak membuat tiket.
            if ulang_lampiran {
                continue;
            }
            if catatan.tertunda.contains(&k) {
                tidak_pasti += 1;
                continue;
            }
            if t.yakin < draf::YAKIN_MIN && !termasuk_ragu {
                ragu += 1;
                continue;
            }
            if !kirim::jam_valid(&t.mulai)
                || !(t.selesai.is_empty() || kirim::jam_valid(&t.selesai))
            {
                tidak_valid += 1;
                continue;
            }
            let mut foto_tiket = FotoTiket::baru(&t, &asal);
            // Kalau foto satu-satunya bukti, pastikan ada yang terbaca sebelum membuat tiket.
            if !proyek && tautan.is_empty() {
                foto_tiket.pertama = foto_tiket.ambil_siap();
                if foto_tiket.pertama.is_none() {
                    catat_foto_gagal(&mut alasan_gagal, foto_tiket.hilang.len());
                    bukti_hilang += 1;
                    continue;
                }
            }
            let kat = kirim::cocokkan(&t.kategori, &kategori);
            let lok = kirim::cocokkan(&t.lokasi, &lokasi);
            tanpa_kategori += usize::from(kat.is_none());
            tanpa_lokasi += usize::from(lok.is_none());
            let chat = asal
                .iter()
                .map(|k| k.chat.as_str())
                .collect::<Vec<_>>()
                .join(", ");
            let label = if proyek {
                format!("aktivitas proyek ({chat})")
            } else {
                format!("chat WA \"{chat}\"")
            };
            let ditutup = t.status != "selesai" && tanggal.as_str() < batas_lama.as_str();
            if coba {
                dikirim += 1;
                ditutup_lama += usize::from(ditutup);
                foto += usize::from(foto_tiket.pertama.take().is_some());
                while foto_tiket.ambil_siap().is_some() {
                    foto += 1;
                }
                catat_foto_gagal(&mut alasan_gagal, foto_tiket.hilang.len());
                link += tautan.len();
                continue;
            }
            let selesai = if t.selesai.is_empty() {
                &t.mulai
            } else {
                &t.selesai
            };
            let baru = glpi::TiketBaru {
                judul: t.judul.clone(),
                isi_html: kirim::isi_tiket(
                    &t,
                    tanggal,
                    &label,
                    &diinput,
                    ditutup.then_some(t.status.as_str()),
                ),
                dibuka: format!("{tanggal} {}:00", t.mulai),
                selesai: (t.status == "selesai" || ditutup)
                    .then(|| format!("{tanggal} {selesai}:00")),
                tipe: kirim::kode_tipe(&t.tipe),
                status: if ditutup {
                    6
                } else {
                    kirim::kode_status(&t.status)
                },
                kategori: kat,
                lokasi: lok,
                sumber: sumber_id,
                urgensi: 3,
                peminta: saya,
                teknisi: saya,
            };
            if let Some(alasan) = periksa(true).await {
                berhenti = Some(alasan);
                break 'hari;
            }
            catatan.tunda(&k)?;
            let id = match g.buat_tiket(&baru).await {
                Ok(id) => id,
                Err(glpi::GagalTiket::Ditolak(s)) => {
                    catatan.lepas(&k)?;
                    gagal += 1;
                    *alasan_gagal.entry(s).or_default() += 1;
                    continue;
                }
                Err(glpi::GagalTiket::BelumTerkirim(_)) => {
                    // Lewat jembatan browser dan tidak ada tab yang menjalankannya: tiket pasti
                    // belum dibuat, jadi tidak ditahan sebagai tertunda.
                    catatan.lepas(&k)?;
                    berhenti = Some(BROWSER_TERPUTUS);
                    break 'hari;
                }
                Err(glpi::GagalTiket::TidakPasti(s)) => {
                    // Tetap tertunda dan sisa hari ini ditahan mulai sekarang: dicek manual di
                    // GLPI lewat `laporan-wa tertunda` sebelum dikirim lagi.
                    tidak_pasti += 1;
                    *alasan_gagal.entry(s).or_default() += 1;
                    break;
                }
            };
            // Mencatat nomor tiket sekaligus penanda bahwa lampirannya dicatat satu per satu, jadi
            // foto yang gagal boleh diulang. Tiket lama tanpa penanda hanya diulang link-nya.
            catatan.terkirim(&k, id, tanggal, &sidik_draf)?;
            dikirim += 1;
            ditutup_lama += usize::from(ditutup);
            let bukti = Bukti {
                tanggal,
                draf_sama: catatan.hari.get(tanggal.as_str()) == Some(&sidik_draf),
                asal: &asal,
                proyek,
                foto: foto_tiket,
                tautan: &tautan,
            };
            let (f, l, gagal_lampiran, stop) =
                lampirkan_bukti(g, &mut catatan, id, bukti, &mut alasan_gagal, &periksa).await?;
            foto += f;
            link += l;
            lampiran_gagal += gagal_lampiran;
            if stop.is_some() {
                berhenti = stop;
                break 'hari;
            }
        }
    }
    let mut lampiran_total = (0, 0);
    for tanda in &catatan.lampiran {
        if let Some((_, bukti)) = tanda.split_once(' ') {
            if bukti.starts_with("foto:") || bukti == "aktivitas" {
                lampiran_total.0 += 1;
            } else if kirim::link_aman(bukti) {
                lampiran_total.1 += 1;
            }
        }
    }
    Ok(HasilKirim {
        dikirim,
        sudah,
        ragu,
        gagal,
        foto,
        link,
        tidak_pasti,
        tidak_valid,
        bukti_hilang,
        hari_dilewati,
        hari_tertunda,
        berubah,
        tanpa_kategori,
        tanpa_lokasi,
        ditutup_lama,
        dibuang,
        lampiran_gagal,
        sumber_ada: sumber_id.is_some(),
        alasan_gagal,
        nomor: catatan.terkirim.clone(),
        lampiran_total,
        tertunda_total: catatan.tertunda.len(),
        berhenti,
    })
}

struct RujukanFoto<'a> {
    nama: &'a str,
    sumber: &'a str,
    index: Option<usize>,
    ukuran: u64,
}

impl<'a> RujukanFoto<'a> {
    fn cari(nama: &'a str, sumber: &'a str, zip: Option<&mut arsip::Arsip>) -> Option<Self> {
        let (index, ukuran) = if sumber.is_empty() {
            let metadata = std::fs::metadata(nama).ok()?;
            if !metadata.is_file() {
                return None;
            }
            (None, metadata.len())
        } else {
            let zip = zip?;
            let index = indeks_foto_zip(zip, nama)?;
            let entri = zip.by_index_raw(index).ok()?;
            if !entri.is_file() || entri.encrypted() {
                return None;
            }
            (Some(index), entri.size())
        };
        (1..=MAKS_FOTO).contains(&ukuran).then_some(Self {
            nama,
            sumber,
            index,
            ukuran,
        })
    }
}

/// Lampiran yang siap dikirim ke GLPI: nama file dan isinya ditentukan bersama saat dibaca.
#[derive(Debug)]
struct Lampiran {
    nama: String,
    isi: Vec<u8>,
}

#[derive(Default)]
struct FotoTiket<'a> {
    arsip: BTreeMap<&'a str, Option<arsip::Arsip>>,
    rujukan: VecDeque<RujukanFoto<'a>>,
    hilang: Vec<&'a str>,
    pertama: Option<(&'a str, Lampiran)>,
    /// Foto yang sudah siap dikirim dan sisa anggaran byte tiket ini.
    siap: usize,
    sisa_byte: usize,
}

impl<'a> FotoTiket<'a> {
    fn baru(t: &'a draf::Tiket, asal: &[&'a kejadian::Kejadian]) -> Self {
        let mut hasil = Self {
            sisa_byte: MAKS_BYTE_FOTO_TIKET,
            ..Self::default()
        };
        let mut sudah = HashSet::new();
        for f in t.foto_sesudah.iter().chain(&t.foto_sebelum) {
            if hasil.rujukan.len() == MAKS_KANDIDAT_FOTO {
                break;
            }
            if !sudah.insert(f) {
                continue;
            }
            let Some(k) = asal.iter().find(|k| k.foto.contains(f)) else {
                hasil.hilang.push(f);
                continue;
            };
            let sumber = k.sumber.as_str();
            let zip = if sumber.is_empty() {
                None
            } else {
                hasil
                    .arsip
                    .entry(sumber)
                    .or_insert_with(|| arsip::buka(Path::new(sumber)).ok())
                    .as_mut()
            };
            let Some(rujukan) = RujukanFoto::cari(f, sumber, zip) else {
                hasil.hilang.push(f);
                continue;
            };
            hasil.rujukan.push_back(rujukan);
        }
        hasil
    }

    fn baca(&mut self, rujukan: &RujukanFoto<'_>) -> Option<Lampiran> {
        // Dokumen dikirim apa adanya (HTML dibungkus .zip): batasnya batas lampiran GLPI dan isinya
        // harus cocok dengan jenisnya. Dicek di sini juga supaya jalur CLI (tanpa pemeriksaan
        // pekerja) ikut aman.
        let dokumen = kejadian::dokumen(rujukan.nama);
        let batas = if dokumen {
            glpi::MAKS_LAMPIRAN as u64
        } else {
            MAKS_FOTO
        };
        let isi = match rujukan.index {
            Some(i) => {
                let zip = self.arsip.get_mut(rujukan.sumber)?.as_mut()?;
                baca_foto_batas(zip.by_index(i).ok()?, rujukan.ukuran, batas)?
            }
            None => baca_foto_batas(File::open(rujukan.nama).ok()?, rujukan.ukuran, batas)?,
        };
        if isi.is_empty() {
            return None;
        }
        let nama = nama_file(rujukan.nama);
        if !dokumen {
            let isi = kirim::perkecil(isi)?;
            return Some(Lampiran {
                nama: nama_foto(nama, &isi),
                isi,
            });
        }
        if !kejadian::isi_dokumen_wajar(rujukan.nama, &isi) {
            return None;
        }
        if !kejadian::perlu_zip(rujukan.nama, &isi) {
            return Some(Lampiran {
                nama: nama.to_string(),
                isi,
            });
        }
        let isi = bungkus_zip(nama, &isi)?;
        // Zip dari isi yang sudah padat bisa sedikit lebih besar dari aslinya.
        (isi.len() <= glpi::MAKS_LAMPIRAN).then(|| Lampiran {
            nama: format!("{}.zip", tanpa_akhiran(nama)),
            isi,
        })
    }

    /// Foto berikutnya yang benar-benar terbaca. Batas jumlah dan byte per tiket dihitung dari
    /// foto yang terbaca, jadi foto rusak tidak memakan jatah.
    fn ambil_siap(&mut self) -> Option<(&'a str, Lampiran)> {
        if self.siap >= MAKS_FOTO_TIKET {
            return None;
        }
        while let Some(rujukan) = self.rujukan.pop_front() {
            if let Some(lampiran) = self.baca(&rujukan) {
                if lampiran.isi.len() > self.sisa_byte {
                    return None;
                }
                self.sisa_byte -= lampiran.isi.len();
                self.siap += 1;
                return Some((rujukan.nama, lampiran));
            }
            self.hilang.push(rujukan.nama);
        }
        None
    }
}

fn catat_foto_gagal(alasan: &mut BTreeMap<String, usize>, jumlah: usize) {
    if jumlah > 0 {
        *alasan
            .entry("foto atau dokumen tidak bisa dibaca".into())
            .or_default() += jumlah;
    }
}

/// Satu file di dalam .zip, dengan nama aslinya. GLPI mengirim .zip sebagai unduhan, jadi HTML
/// di dalamnya tidak pernah tampil (dan menjalankan skrip) di halaman GLPI.
fn bungkus_zip(nama: &str, isi: &[u8]) -> Option<Vec<u8>> {
    use std::io::Write;
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    let mut zip = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let opsi = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    zip.start_file(nama, opsi).ok()?;
    zip.write_all(isi).ok()?;
    Some(zip.finish().ok()?.into_inner())
}

fn nama_file(path: &str) -> &str {
    Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("lampiran")
}

fn tanpa_akhiran(nama: &str) -> &str {
    nama.rsplit_once('.').map_or(nama, |(a, _)| a)
}

/// Nama file foto. Gambar yang diperkecil jadi JPEG diberi ekstensi .jpg supaya GLPI
/// menerimanya.
fn nama_foto(nama: &str, isi: &[u8]) -> String {
    let kecil = nama.to_lowercase();
    if isi.starts_with(&[0xFF, 0xD8]) && !kecil.ends_with(".jpg") && !kecil.ends_with(".jpeg") {
        return format!("{}.jpg", tanpa_akhiran(nama));
    }
    nama.to_string()
}

struct Bukti<'a> {
    tanggal: &'a str,
    /// Draf sekarang sama dengan draf saat tiket dibuat (sidik hari tercatat dan cocok).
    draf_sama: bool,
    asal: &'a [&'a kejadian::Kejadian],
    proyek: bool,
    foto: FotoTiket<'a>,
    tautan: &'a [&'a String],
}

/// Lampiran tiket milik sendiri: riwayat aktivitas proyek, foto, dan link. Yang sudah tercatat
/// tidak dikirim lagi. Foto dan riwayat hanya diulang untuk tiket yang lampirannya dicatat satu
/// per satu (penanda `TANDA_LAMPIRAN`), supaya tiket lama tidak mendapat foto dobel.
async fn lampirkan_bukti<F: Future<Output = Option<&'static str>> + Send>(
    g: &glpi::Glpi,
    catatan: &mut catatan::Catatan,
    id: i64,
    mut b: Bukti<'_>,
    alasan: &mut BTreeMap<String, usize>,
    periksa: &impl Fn(bool) -> F,
) -> anyhow::Result<(usize, usize, usize, Option<&'static str>)> {
    let (mut foto, mut link, mut gagal) = (0, 0, 0);
    let tercatat = b.draf_sama
        && catatan
            .lampiran
            .contains(&format!("{id} {}", catatan::TANDA_LAMPIRAN));
    if tercatat && b.proyek {
        let tanda = format!("{id} aktivitas");
        if !catatan.lampiran.contains(&tanda) {
            // Bukti aktivitas proyek: riwayat commit dan berkas hari itu.
            let riwayat: String = b
                .asal
                .iter()
                .flat_map(|k| {
                    k.pesan
                        .iter()
                        .map(move |p| format!("[{}] {} {}\r\n", k.chat, p.jam, p.teks))
                })
                .collect();
            if let Some(stop) = periksa(false).await {
                return Ok((foto, link, gagal, Some(stop)));
            }
            match g
                .lampirkan(
                    id,
                    &format!("aktivitas-{}.txt", b.tanggal),
                    riwayat.into_bytes(),
                )
                .await
            {
                Ok(()) => {
                    foto += 1;
                    catatan.lampiran_terkirim(tanda)?;
                }
                Err(e) => {
                    gagal += 1;
                    *alasan.entry(e.to_string()).or_default() += 1;
                }
            }
        }
    }
    if tercatat {
        let awalan = format!("{id} foto:");
        let sudah = catatan
            .lampiran
            .range(awalan.clone()..)
            .take_while(|tanda| tanda.starts_with(&awalan))
            .count();
        let mut sisa = MAKS_FOTO_TIKET.saturating_sub(sudah);
        for (path, siap, rujukan) in b
            .foto
            .pertama
            .take()
            .into_iter()
            .map(|(path, lampiran)| (path, Some(lampiran), None))
            .chain(
                std::mem::take(&mut b.foto.rujukan)
                    .into_iter()
                    .map(|r| (r.nama, None, Some(r))),
            )
        {
            if sisa == 0 {
                break;
            }
            let tanda = format!("{awalan}{path}");
            if catatan.lampiran.contains(&tanda) {
                continue;
            }
            if let Some(stop) = periksa(false).await {
                return Ok((foto, link, gagal, Some(stop)));
            }
            let Some(lampiran) = siap.or_else(|| b.foto.baca(&rujukan?)) else {
                gagal += 1;
                catat_foto_gagal(alasan, 1);
                continue;
            };
            match g.lampirkan(id, &lampiran.nama, lampiran.isi).await {
                Ok(()) => {
                    sisa -= 1;
                    foto += 1;
                    catatan.lampiran_terkirim(tanda)?;
                }
                Err(e) => {
                    gagal += 1;
                    *alasan.entry(e.to_string()).or_default() += 1;
                }
            }
        }
        if sisa > 0 {
            let hilang = b
                .foto
                .hilang
                .iter()
                .filter(|nama| !catatan.lampiran.contains(&format!("{awalan}{nama}")))
                .count();
            catat_foto_gagal(alasan, hilang);
            gagal += hilang;
        }
    }
    for url in b.tautan {
        let tanda = format!("{id} {url}");
        if catatan.lampiran.contains(&tanda) {
            continue;
        }
        if let Some(stop) = periksa(false).await {
            return Ok((foto, link, gagal, Some(stop)));
        }
        match g.lampirkan_link(id, url).await {
            Ok(()) => {
                link += 1;
                catatan.lampiran_terkirim(tanda)?;
            }
            Err(e) => {
                gagal += 1;
                *alasan.entry(e.to_string()).or_default() += 1;
            }
        }
    }
    Ok((foto, link, gagal, None))
}

/// Tiket berstatus tidak pasti diselesaikan setelah dicek di GLPI: `--ada KUNCI=NOMOR` kalau
/// tiketnya ada, `--tidak-ada KUNCI` kalau tidak ada (akan dikirim lagi). Tanpa opsi, kunci yang
/// tertunda ditampilkan (tanggal dan sidik, tanpa isi).
fn tertunda(args: &[String]) -> anyhow::Result<()> {
    let Some(keluar) = args.first().filter(|a| !a.starts_with("--")) else {
        bail!("{USAGE}")
    };
    let keluar = Path::new(keluar);
    let mut c = catatan::Catatan::buka(keluar, glpi::GLPI_KANTOR, false)?;
    if let Some(v) = opsi(args, "--ada") {
        let (k, id) = v
            .split_once('=')
            .context("--ada harus berbentuk KUNCI=NOMOR_TIKET")?;
        let id: i64 = id.trim().parse().context("Nomor tiket tidak valid.")?;
        anyhow::ensure!(id > 0, "Nomor tiket tidak valid.");
        if !c.tertunda.contains(k) {
            bail!("Kunci itu tidak ada di daftar tertunda.");
        }
        let tanggal = k.get(..10).context("Kunci tidak valid.")?;
        // Sidik draf hanya dicatat kalau tiket ini masih ada di draf sekarang. Kalau drafnya
        // sudah disusun ulang, sidik kosong membuat hari itu dilewati, supaya tiket yang sama
        // tidak terkirim lagi dengan kunci lain.
        let isi = std::fs::read_to_string(keluar.join("draf").join(format!("{tanggal}.json")))
            .unwrap_or_default();
        let masih = baca_draf(&isi, tanggal)
            .map(|(t, _)| t.iter().any(|t| kirim::kunci(tanggal, t) == k))
            .unwrap_or(false);
        let sidik = if masih {
            catatan::sidik(isi.as_bytes())
        } else {
            String::new()
        };
        c.terkirim(k, id, tanggal, &sidik)?;
        println!(
            "Dicatat terkirim sebagai tiket {id}.{}",
            if masih {
                ""
            } else {
                " Draf hari itu sudah berubah, jadi hari itu tidak dikirim lagi."
            }
        );
    } else if let Some(k) = opsi(args, "--tidak-ada") {
        if !c.tertunda.contains(k) {
            bail!("Kunci itu tidak ada di daftar tertunda.");
        }
        c.lepas(k)?;
        println!("Dilepas; tiket ini dikirim lagi pada kirim berikutnya.");
    } else {
        println!("{} tiket berstatus tidak pasti:", c.tertunda.len());
        for k in &c.tertunda {
            println!("  {k}");
        }
    }
    Ok(())
}

/// Nama pilihan GLPI (tanpa isi tiket) untuk dicocokkan dengan draf.
async fn pilihan_glpi(args: &[String]) -> anyhow::Result<()> {
    let Some(keluar) = args.first().filter(|a| !a.starts_with("--")) else {
        bail!("{USAGE}")
    };
    let dasar = opsi(args, "--glpi").context("Isi --glpi dengan alamat GLPI.")?;
    let g = glpi::Glpi::masuk(
        dasar,
        &baca_token(opsi(args, "--app-token-file"), "app")?,
        &baca_token(opsi(args, "--user-token-file"), "user")?,
    )
    .await?;
    let mut out = serde_json::Map::new();
    for jenis in ["ITILCategory", "Location", "RequestType"] {
        let nama: Vec<String> = g
            .pilihan(jenis)
            .await?
            .iter()
            .map(|p| p.nama().to_string())
            .collect();
        println!("{jenis}: {} pilihan", nama.len());
        out.insert(jenis.to_string(), serde_json::json!(nama));
    }
    g.keluar().await;
    let tujuan = Path::new(keluar).join("pilihan-glpi.json");
    std::fs::write(&tujuan, serde_json::to_string_pretty(&out)?)?;
    let kategori: Vec<String> = out["ITILCategory"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_string))
        .collect();
    std::fs::write(
        Path::new(keluar).join("kategori-glpi.txt"),
        kategori.join("\n") + "\n",
    )?;
    println!("Ditulis ke {}", tujuan.display());
    Ok(())
}

fn thumbnail(isi: &[u8]) -> Option<Vec<u8>> {
    let gambar = kirim::baca_gambar(isi)?.thumbnail(480, 480).to_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 72)
        .encode_image(&gambar)
        .ok()?;
    Some(out)
}

/// Halaman tinjau lokal (`tinjau.html`) untuk draf yang belum terkirim: satu kartu per tiket
/// dengan foto pertama, supaya yang salah bisa dibuang sekali klik. Pilihan disimpan sebagai
/// `buang-tiket.json` dan dibaca `kirim --buang`.
fn halaman_tinjau(args: &[String]) -> anyhow::Result<()> {
    let Some(keluar) = args.first().filter(|a| !a.starts_with("--")) else {
        bail!("{USAGE}")
    };
    let keluar = Path::new(keluar);
    let judul = opsi(args, "--judul").unwrap_or("Tinjau draf tiket GLPI");
    let terkirim: BTreeMap<String, i64> = std::fs::read_to_string(keluar.join("terkirim.json"))
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    let folder_foto = keluar.join("tinjau-foto");
    let _ = std::fs::remove_dir_all(&folder_foto);
    std::fs::create_dir_all(&folder_foto)?;
    let mut files: Vec<PathBuf> = std::fs::read_dir(keluar.join("draf"))
        .context("Belum ada draf; jalankan laporan-wa draf dulu.")?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("json"))
        .collect();
    files.sort();
    let mut kartu = Vec::new();
    let mut berubah = 0;
    for file in &files {
        let tanggal = file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_string();
        let isi_draf = std::fs::read_to_string(file)?;
        let (semua, _) = baca_draf(&isi_draf, &tanggal)?;
        if semua
            .iter()
            .all(|t| terkirim.contains_key(&kirim::kunci(&tanggal, t)))
        {
            continue;
        }
        let Some((tiket, kejadian)) = draf_hari(keluar, &tanggal, &isi_draf)? else {
            berubah += 1;
            continue;
        };
        for (i, t) in tiket.iter().enumerate() {
            // Yang sudah terkirim tidak perlu dicek lagi; sisa hari yang sebagian terkirim tetap
            // tampil.
            if terkirim.contains_key(&kirim::kunci(&tanggal, t)) {
                continue;
            }
            let asal = asal_kejadian(t, &kejadian);
            let semua_foto: Vec<&String> = t.foto_sebelum.iter().chain(&t.foto_sesudah).collect();
            let mut foto = None;
            for f in &semua_foto {
                let Some(k) = asal.iter().find(|k| k.foto.contains(f)) else {
                    continue;
                };
                if let Some(kecil) = baca_foto(&k.sumber, f).and_then(|b| thumbnail(&b)) {
                    let nama = format!("{tanggal}-{i}.jpg");
                    std::fs::write(folder_foto.join(&nama), kecil)?;
                    foto = Some(format!("tinjau-foto/{nama}"));
                    break;
                }
            }
            kartu.push(halaman::Kartu {
                kunci: kirim::kunci(&tanggal, t),
                tanggal: tanggal.clone(),
                judul: t.judul.clone(),
                ringkas: halaman::ringkasan(&t.deskripsi, &t.solusi),
                kategori: t.kategori.clone(),
                status: t.status.clone(),
                yakin: t.yakin,
                alasan_ragu: t.alasan_ragu.clone(),
                sumber: asal
                    .iter()
                    .map(|k| format!("{} {}–{}", k.chat, k.mulai, k.selesai))
                    .collect::<Vec<_>>()
                    .join("; "),
                foto,
                jumlah_foto: semua_foto.len(),
                jumlah_link: t.tautan.len(),
            });
        }
    }
    let tujuan = keluar.join("tinjau.html");
    std::fs::write(&tujuan, halaman::html(judul, &kartu))?;
    println!(
        "Halaman tinjau: {} tiket ({} dengan foto) di {}. Kejadian berubah sejak draf (susun ulang): {berubah} hari.",
        kartu.len(),
        kartu.iter().filter(|k| k.foto.is_some()).count(),
        tujuan.display()
    );
    Ok(())
}

/// Kejadian yang dirujuk tiket (nomor mulai dari 1); nomor di luar daftar diabaikan.
fn asal_kejadian<'a>(
    t: &draf::Tiket,
    kejadian: &'a [kejadian::Kejadian],
) -> Vec<&'a kejadian::Kejadian> {
    t.kejadian
        .iter()
        .filter_map(|n| (*n as usize).checked_sub(1).and_then(|i| kejadian.get(i)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ukuran_foto_dibatasi_baik_dari_header_maupun_isi() {
        assert!(baca_foto_batas(&b""[..], 4, 3).is_none());
        assert!(baca_foto_batas(&b"uji!"[..], 3, 3).is_none());
        assert_eq!(baca_foto_batas(&b"uji"[..], 3, 3).unwrap(), b"uji");
    }

    #[test]
    fn foto_tiket_mendahulukan_foto_sesudah_dan_dibatasi_delapan() {
        use std::io::Write;

        let path =
            std::env::temp_dir().join(format!("laporan-foto-{:016x}.zip", rand::random::<u64>()));
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        let nama: Vec<_> = (0..10).map(|i| format!("IMG-{i}.jpg")).collect();
        for f in &nama {
            zip.start_file(format!("sub/{f}"), zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"Uji").unwrap();
        }
        drop(zip.finish().unwrap());
        let t: draf::Tiket = serde_json::from_value(serde_json::json!({
            "judul": "", "deskripsi": "", "solusi": "", "mulai": "", "selesai": "",
            "status": "", "tipe": "", "kategori": "", "lokasi": "", "peminta": "",
            "kejadian": [1], "foto_sesudah": nama[4..], "foto_sebelum": nama[..4],
            "yakin": 1.0, "alasan_ragu": ""
        }))
        .unwrap();
        let asal = kejadian::Kejadian {
            chat: String::new(),
            sumber: path.to_str().unwrap().into(),
            grup: false,
            tanggal: String::new(),
            mulai: String::new(),
            selesai: String::new(),
            pesan: vec![],
            foto: nama.clone(),
        };
        let mut foto = FotoTiket::baru(&t, &[&asal]);
        assert_eq!(foto.arsip.len(), 1);
        let mut hasil = Vec::new();
        while let Some((nama, lampiran)) = foto.ambil_siap() {
            assert_eq!(lampiran.isi, b"Uji");
            hasil.push(nama);
        }
        assert_eq!(hasil, [&nama[4..], &nama[..2]].concat());
        drop(foto);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn foto_rusak_di_depan_tidak_memakan_jatah_delapan() {
        use std::io::Write;

        let path =
            std::env::temp_dir().join(format!("laporan-rusak-{:016x}.zip", rand::random::<u64>()));
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        let nama: Vec<_> = (0..9).map(|i| format!("IMG-{i}.jpg")).collect();
        // Delapan foto pertama lebih dari 2 MB dan bukan gambar: tidak bisa diperkecil, jadi
        // tidak terbaca. Foto kesembilan kecil dan terbaca.
        for f in &nama[..8] {
            zip.start_file(f.as_str(), zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(&vec![0u8; glpi::MAKS_LAMPIRAN + 1]).unwrap();
        }
        zip.start_file(nama[8].as_str(), zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"Uji").unwrap();
        drop(zip.finish().unwrap());
        let t: draf::Tiket = serde_json::from_value(serde_json::json!({
            "judul": "", "deskripsi": "", "solusi": "", "mulai": "", "selesai": "",
            "status": "", "tipe": "", "kategori": "", "lokasi": "", "peminta": "",
            "kejadian": [1], "foto_sesudah": nama, "foto_sebelum": [],
            "yakin": 1.0, "alasan_ragu": ""
        }))
        .unwrap();
        let asal = kejadian::Kejadian {
            chat: String::new(),
            sumber: path.to_str().unwrap().into(),
            grup: false,
            tanggal: String::new(),
            mulai: String::new(),
            selesai: String::new(),
            pesan: vec![],
            foto: nama.clone(),
        };
        let mut foto = FotoTiket::baru(&t, &[&asal]);
        let (siap, lampiran) = foto.ambil_siap().expect("foto kesembilan terbaca");
        assert_eq!(
            (siap, lampiran.isi.as_slice()),
            (nama[8].as_str(), &b"Uji"[..])
        );
        assert!(foto.ambil_siap().is_none());
        assert_eq!(foto.hilang.len(), 8);
        drop(foto);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn dokumen_dilampirkan_apa_adanya_dengan_nama_aslinya() {
        use std::io::Write;

        let path =
            std::env::temp_dir().join(format!("laporan-dok-{:016x}.zip", rand::random::<u64>()));
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        let nama = "DOC-20261119-WA0001.pdf".to_string();
        // Dokumen palsu dan dokumen di atas batas lampiran tidak dikirim, juga dari jalur CLI.
        let palsu = "DOC-20261119-WA0002.docx";
        let besar = "DOC-20261119-WA0003.pdf";
        let mut isi_besar = b"%PDF-1.7".to_vec();
        isi_besar.resize(glpi::MAKS_LAMPIRAN + 1, b' ');
        for (n, isi) in [
            (palsu, b"bukan dokumen".to_vec()),
            (besar, isi_besar),
            (nama.as_str(), b"%PDF-1.7 uji".to_vec()),
        ] {
            zip.start_file(n, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(&isi).unwrap();
        }
        drop(zip.finish().unwrap());
        let t: draf::Tiket = serde_json::from_value(serde_json::json!({
            "judul": "", "deskripsi": "", "solusi": "", "mulai": "", "selesai": "",
            "status": "", "tipe": "", "kategori": "", "lokasi": "", "peminta": "",
            "kejadian": [1], "foto_sesudah": [palsu, besar, nama], "foto_sebelum": [],
            "yakin": 1.0, "alasan_ragu": ""
        }))
        .unwrap();
        let asal = kejadian::Kejadian {
            chat: String::new(),
            sumber: path.to_str().unwrap().into(),
            grup: false,
            tanggal: String::new(),
            mulai: String::new(),
            selesai: String::new(),
            pesan: vec![],
            foto: vec![palsu.into(), besar.into(), nama.clone()],
        };
        let mut foto = FotoTiket::baru(&t, &[&asal]);
        let (siap, lampiran) = foto.ambil_siap().expect("dokumen terbaca");
        assert_eq!(siap, nama);
        assert_eq!(lampiran.nama, nama);
        assert_eq!(lampiran.isi, b"%PDF-1.7 uji");
        assert_eq!(foto.hilang, [palsu, besar]);
        drop(foto);
        std::fs::remove_file(path).unwrap();
    }

    /// Ekspor uji berisi file dengan nama dan isi tertentu, dengan kejadian dan tiket yang
    /// memakai semuanya sebagai bukti (urutan sama).
    fn ekspor_bukti_uji(
        awalan: &str,
        file: &[(&str, &[u8])],
    ) -> (PathBuf, draf::Tiket, kejadian::Kejadian) {
        use std::io::Write;

        let path =
            std::env::temp_dir().join(format!("{awalan}-{:016x}.zip", rand::random::<u64>()));
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        for (nama, isi) in file {
            zip.start_file(*nama, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(isi).unwrap();
        }
        drop(zip.finish().unwrap());
        let nama: Vec<String> = file.iter().map(|(n, _)| n.to_string()).collect();
        let t: draf::Tiket = serde_json::from_value(serde_json::json!({
            "judul": "", "deskripsi": "", "solusi": "", "mulai": "", "selesai": "",
            "status": "", "tipe": "", "kategori": "", "lokasi": "", "peminta": "",
            "kejadian": [1], "foto_sesudah": nama, "foto_sebelum": [],
            "yakin": 1.0, "alasan_ragu": ""
        }))
        .unwrap();
        let asal = kejadian::Kejadian {
            chat: String::new(),
            sumber: path.to_str().unwrap().into(),
            grup: false,
            tanggal: String::new(),
            mulai: String::new(),
            selesai: String::new(),
            pesan: vec![],
            foto: nama,
        };
        (path, t, asal)
    }

    fn isi_zip_tunggal(zip: &[u8]) -> (String, Vec<u8>) {
        let mut dalam = zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap();
        assert_eq!(dalam.len(), 1);
        let mut berkas = dalam.by_index(0).unwrap();
        let mut isi = Vec::new();
        berkas.read_to_end(&mut isi).unwrap();
        (berkas.name().to_string(), isi)
    }

    #[test]
    fn html_dan_isi_bertag_dibungkus_zip_dalam_batas_lampiran() {
        let html = b"<!doctype html><script>alert(1)</script><p>uji</p>".to_vec();
        // .xls versi HTML: namanya bukan HTML, tapi isinya bertag.
        let xls = b"<html><table><tr><td>uji</td></tr></table>".to_vec();
        // HTML yang tidak bisa dipadatkan: aslinya pas di batas, tapi zip-nya melewati batas.
        let mut acak = b"<p>".to_vec();
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        while acak.len() < glpi::MAKS_LAMPIRAN {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            acak.extend_from_slice(&x.to_le_bytes());
        }
        acak.truncate(glpi::MAKS_LAMPIRAN);
        // HTML sebesar batas yang mudah dipadatkan tetap terkirim.
        let mut padat = b"<p>".to_vec();
        padat.resize(glpi::MAKS_LAMPIRAN, b'a');
        let (path, t, asal) = ekspor_bukti_uji(
            "laporan-html",
            &[
                ("DOC-20261119-WA0002.html", &acak),
                ("DOC-20261119-WA0001.html", &html),
                ("DOC-20261119-WA0003.xls", &xls),
                ("DOC-20261119-WA0004.htm", &padat),
            ],
        );
        let mut foto = FotoTiket::baru(&t, &[&asal]);
        let mut hasil = Vec::new();
        while let Some((siap, lampiran)) = foto.ambil_siap() {
            assert!(lampiran.isi.len() <= glpi::MAKS_LAMPIRAN);
            // Satu file dengan nama dan isi aslinya.
            let (dalam, isi) = isi_zip_tunggal(&lampiran.isi);
            assert_eq!(dalam, siap);
            hasil.push((lampiran.nama, isi));
        }
        assert_eq!(
            hasil,
            [
                ("DOC-20261119-WA0001.zip".to_string(), html),
                ("DOC-20261119-WA0003.zip".to_string(), xls),
                ("DOC-20261119-WA0004.zip".to_string(), padat),
            ]
        );
        assert_eq!(foto.hilang, ["DOC-20261119-WA0002.html"]);
        drop(foto);
        std::fs::remove_file(path).unwrap();
    }

    /// Nama dan isi file dari body multipart yang diterima GLPI.
    fn file_multipart(headers: &axum::http::HeaderMap, body: &[u8]) -> (String, Vec<u8>) {
        let tipe = headers["content-type"].to_str().unwrap();
        let batas = tipe.split_once("boundary=").unwrap().1;
        let body = body
            .strip_suffix(format!("\r\n--{batas}--\r\n").as_bytes())
            .unwrap();
        let tanda = b"filename=\"";
        let awal = body.windows(tanda.len()).position(|w| w == tanda).unwrap() + tanda.len();
        let akhir = awal + body[awal..].iter().position(|&c| c == b'"').unwrap();
        let isi = akhir
            + body[akhir..]
                .windows(4)
                .position(|w| w == b"\r\n\r\n")
                .unwrap()
            + 4;
        (
            String::from_utf8(body[awal..akhir].to_vec()).unwrap(),
            body[isi..].to_vec(),
        )
    }

    #[tokio::test]
    async fn lampiran_pertama_dan_berikutnya_sampai_ke_glpi_dengan_nama_dan_isi_yang_disiapkan() {
        let xls = b"<html><script>alert(1)</script><table></table>".to_vec();
        let pdf = b"%PDF-1.7 uji".to_vec();
        let (path, t, asal) = ekspor_bukti_uji(
            "laporan-kirim",
            &[
                ("DOC-20261119-WA0001.xls", &xls),
                ("DOC-20261119-WA0002.pdf", &pdf),
            ],
        );
        let folder =
            std::env::temp_dir().join(format!("laporan-kirim-{:016x}", rand::random::<u64>()));
        std::fs::create_dir_all(&folder).unwrap();
        let (alamat, log) = glpi::tests::server().await;
        let g = glpi::Glpi::masuk(&alamat, "app-1", "user-1").await.unwrap();
        let mut catatan = catatan::Catatan::buka(&folder, &alamat, false).unwrap();
        catatan
            .lampiran_terkirim(format!("101 {}", catatan::TANDA_LAMPIRAN))
            .unwrap();
        let mut foto = FotoTiket::baru(&t, &[&asal]);
        // Seperti saat kirim: lampiran pertama sudah dibaca sebelum tiket dibuat.
        foto.pertama = foto.ambil_siap();
        let asal_tiket = [&asal];
        let b = Bukti {
            tanggal: "2026-11-19",
            draf_sama: true,
            asal: &asal_tiket,
            proyek: false,
            foto,
            tautan: &[],
        };
        let mut alasan = BTreeMap::new();
        let hasil = lampirkan_bukti(&g, &mut catatan, 101, b, &mut alasan, &|_| async { None })
            .await
            .unwrap();
        assert_eq!(hasil, (2, 0, 0, None));
        let kiriman: Vec<_> = log
            .lock()
            .unwrap()
            .iter()
            .filter(|(jalur, ..)| jalur == "Document")
            .map(|(_, headers, body)| file_multipart(headers, body))
            .collect();
        assert_eq!(kiriman.len(), 2);
        assert_eq!(kiriman[0].0, "DOC-20261119-WA0001.zip");
        assert_eq!(
            isi_zip_tunggal(&kiriman[0].1),
            ("DOC-20261119-WA0001.xls".to_string(), xls)
        );
        assert_eq!(kiriman[1], ("DOC-20261119-WA0002.pdf".to_string(), pdf));
        drop(catatan);
        std::fs::remove_dir_all(folder).unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn draf_tanpa_file_kejadian_tidak_menghentikan_proses() {
        let d = std::env::temp_dir().join(format!("app-draf-hari-{}", rand::random::<u32>()));
        std::fs::create_dir_all(d.join("kejadian")).unwrap();
        // Draf lama tanpa sidik tetap terbaca tanpa sumber.
        let lama = draf_hari(&d, "2026-01-12", r#"{"tiket": []}"#).unwrap();
        assert!(lama.is_some_and(|(t, k)| t.is_empty() && k.is_empty()));
        // Draf bersidik yang file kejadiannya hilang harus disusun ulang.
        let baru = draf_hari(&d, "2026-01-12", r#"{"kejadian_sha": "abc", "tiket": []}"#).unwrap();
        assert!(baru.is_none());
        // File kejadian yang berubah juga.
        std::fs::write(d.join("kejadian").join("2026-01-12.jsonl"), "").unwrap();
        let berubah =
            draf_hari(&d, "2026-01-12", r#"{"kejadian_sha": "abc", "tiket": []}"#).unwrap();
        assert!(berubah.is_none());
        let sama = format!(
            r#"{{"kejadian_sha": "{}", "tiket": []}}"#,
            catatan::sidik(b"")
        );
        assert!(draf_hari(&d, "2026-01-12", &sama).unwrap().is_some());
        // Draf rusak tidak menampilkan isinya.
        let e = baca_draf("{\"tiket\": \"isi rahasia\"}", "2026-01-12")
            .err()
            .unwrap();
        assert!(!e.to_string().contains("rahasia"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
