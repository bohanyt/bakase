//! `embed-gambar --periksa`: hitungan keadaan indeks gambar per penyebab.
//! Hanya membaca. Yang dicetak hanya jumlah, tanpa nama file.

use super::{
    GROUPS, Kind, Target, Tokens, current, published, scan,
    store::{self, Audit},
    store_path, worker,
};
use crate::config::Config;
use anyhow::{Result, anyhow};
use std::{collections::BTreeMap, time::Instant};

const STATES: [(Audit, &str); 5] = [
    (Audit::Indexed, "terindeks"),
    (Audit::NoImages, "tanpa_gambar"),
    (Audit::Failed, "gagal"),
    (Audit::Interrupted, "terputus"),
    (Audit::Missing, "belum"),
];

/// Perintah CLI berjalan di dalam runtime, jadi baca ulang memakai thread dan runtime sendiri.
pub(super) fn run(cfg: Config, limit: usize) -> Result<()> {
    std::thread::spawn(move || report(&cfg, limit))
        .join()
        .map_err(|_| anyhow!("Pemeriksaan indeks gambar berhenti."))?
}

fn report(cfg: &Config, limit: usize) -> Result<()> {
    let model = cfg.gambar.as_ref().expect("gambar aktif");
    let path = store_path(&cfg.data_dir, model, Tokens::load(&model.model)?)?;
    let (targets, skipped) = scan(cfg)?;
    let conn = path
        .is_file()
        .then(|| store::open_reader(&path))
        .transpose()?;
    println!(
        "Simpanan gambar: {}",
        match &conn {
            None => "belum ada",
            Some(_) if published(&path) => "terbit",
            Some(_) => "sedang dibangun",
        }
    );

    let mut table = [[0_usize; STATES.len()]; GROUPS.len()];
    let mut reread = Vec::new();
    for target in &targets {
        let state = match &conn {
            Some(conn) => store::audit(conn, target.id, &target.stamp)?,
            None => Audit::Missing,
        };
        let column = STATES.iter().position(|(s, _)| *s == state).unwrap();
        table[target.kind.group()][column] += 1;
        if matches!(state, Audit::Failed | Audit::Missing) {
            reread.push((state, STATES[column].1, target));
        }
    }
    drop(conn);
    for (group, row) in GROUPS.into_iter().zip(table) {
        let states = STATES
            .iter()
            .zip(row)
            .map(|((_, name), count)| format!("{name}={count}"))
            .collect::<Vec<_>>()
            .join(" ");
        println!(
            "Periksa jenis={group} target={} {states}",
            row.iter().sum::<usize>()
        );
    }
    for ((reason, group), count) in skipped {
        println!("Dilewati alasan={reason} jenis={group} file={count}");
    }

    // File gagal dibaca dulu, supaya batas baca ulang tidak habis untuk file yang belum diproses.
    reread.sort_by_key(|(state, ..)| *state != Audit::Failed);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut causes = BTreeMap::<_, usize>::new();
    for (_, state, target) in reread.iter().take(limit) {
        let start = Instant::now();
        let cause = cause(&runtime, target);
        let seconds = start.elapsed().as_secs();
        let time = match seconds {
            0..10 => "<10dtk",
            10..60 => "10-60dtk",
            _ => ">60dtk",
        };
        let key = (*state, GROUPS[target.kind.group()], cause, time);
        *causes.entry(key).or_default() += 1;
    }
    for ((state, group, cause, time), count) in causes {
        println!("Baca ulang keadaan={state} jenis={group} hasil={cause} lama={time} file={count}");
    }
    if reread.len() > limit {
        println!(
            "Baca ulang dibatasi: {} file belum dibaca. Naikkan --maks-file.",
            reread.len() - limit
        );
    }
    Ok(())
}

/// Membaca ulang satu file tanpa menghitung vektor, lalu menamai hasilnya. Ini hanya menguji
/// pembaca: `pembaca_berhasil` pada file gagal berarti penyebabnya di luar pembaca (batas waktu
/// yang juga mencakup hitung vektor, model, atau run yang terputus).
pub(super) fn cause(runtime: &tokio::runtime::Runtime, target: &Target) -> &'static str {
    if !current(&target.path, target.size, target.mtime) {
        return "berubah";
    }
    match target.kind {
        Kind::Unreadable => return "jenis_tidak_terbaca",
        Kind::Unsupported => return "format_tidak_didukung",
        _ => {}
    }
    let mut images = 0_usize;
    let request = worker::Request {
        path: target.path.clone(),
        selection: worker::Selection::All(target.kind),
    };
    let result = runtime.block_on(worker::visit(request, &mut |_, _| {
        images += 1;
        Ok(false)
    }));
    match result {
        Err(error) if error.to_string() == worker::TIMEOUT => "waktu_habis",
        Err(_) => "pembaca_gagal",
        Ok(counts) if counts.pdf_parse_failed > 0 => "pdf_gagal_baca",
        Ok(_) if images > 0 => "pembaca_berhasil",
        Ok(counts) if counts.failed > 0 => "gambar_gagal_decode",
        Ok(_) => "tanpa_gambar",
    }
}
