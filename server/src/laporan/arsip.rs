use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context, Result, ensure};

const MAKS_ENTRI: u64 = 20_000;
const MAKS_DIREKTORI: u64 = 16 * 1024 * 1024;
const MAKS_ISI: u128 = 1024 * 1024 * 1024;
const AKHIR_ZIP: &[u8] = b"PK\x05\x06";
const HEADER_ENTRI: &[u8] = b"PK\x01\x02";

pub(super) type Arsip = zip::ZipArchive<Pembaca>;

#[derive(Debug)]
pub(super) struct Pembaca {
    file: File,
    posisi: u64,
    direktori: Direktori,
    membuka: Arc<AtomicBool>,
}

#[derive(Debug)]
struct Direktori {
    jumlah: usize,
    mulai: u64,
    komentar: u64,
}

impl Read for Pembaca {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if !self.membuka.load(Ordering::Relaxed) {
            return self.file.read(buf);
        }
        let mulai = self.direktori.mulai;
        // Saat membuka arsip, pustaka bisa mundur mencari penutup lain. Sembunyikan data
        // sebelum direktori yang diperiksa, kecuali bantalan untuk jendela pencarian.
        let bantalan = (mulai.saturating_sub(self.posisi)).min(buf.len() as u64) as usize;
        if bantalan > 0 {
            if bantalan == buf.len() {
                return Err(io::ErrorKind::UnexpectedEof.into());
            }
            buf[..bantalan].fill(0);
            self.seek(SeekFrom::Start(mulai))?;
        }
        let jumlah = self.file.read(&mut buf[bantalan..])?;
        // Pustaka juga menerima EOCD yang komentarnya berakhir sebelum EOF. Jauhkan
        // tanda palsu di komentar dari pencariannya setelah EOCD yang benar diperiksa.
        let sebelum_komentar = self.direktori.komentar.saturating_sub(self.posisi);
        let mulai_komentar = bantalan + sebelum_komentar.min(jumlah as u64) as usize;
        buf[mulai_komentar..bantalan + jumlah].fill(0);
        self.posisi += jumlah as u64;
        Ok(bantalan + jumlah)
    }
}

impl Seek for Pembaca {
    fn seek(&mut self, posisi: SeekFrom) -> io::Result<u64> {
        self.posisi = self.file.seek(posisi)?;
        Ok(self.posisi)
    }
}

fn angka(isi: &[u8]) -> u64 {
    isi.iter()
        .rev()
        .fold(0, |nilai, &byte| (nilai << 8) | u64::from(byte))
}

fn periksa_direktori(file: &mut File) -> Result<Direktori> {
    let akhir = file.seek(SeekFrom::End(0))?;
    let awal_ekor = akhir.saturating_sub(22 + u64::from(u16::MAX));
    file.seek(SeekFrom::Start(awal_ekor))?;
    let mut ekor = vec![0; (akhir - awal_ekor) as usize];
    file.read_exact(&mut ekor)?;
    // Semua kandidat penutup yang komentarnya tepat berakhir di EOF dicoba dari yang terakhir.
    // Tanda palsu di dalam komentar penutup asli gagal diperiksa, lalu kandidat sebelumnya
    // (penutup asli) dicoba.
    let calon: Vec<usize> = ekor
        .windows(22)
        .enumerate()
        .filter(|(i, baris)| {
            baris.starts_with(AKHIR_ZIP) && i + 22 + angka(&baris[20..22]) as usize == ekor.len()
        })
        .map(|(i, _)| i)
        .collect();
    let mut galat = anyhow::anyhow!("Penutup ZIP tidak ditemukan.");
    for &i in calon.iter().rev() {
        match periksa_penutup(file, &ekor[i..], awal_ekor + i as u64, akhir) {
            Ok(direktori) => return Ok(direktori),
            Err(e) => galat = e,
        }
    }
    Err(galat)
}

/// Memeriksa satu kandidat penutup ZIP di `posisi` beserta direktori pusatnya.
fn periksa_penutup(file: &mut File, penutup: &[u8], posisi: u64, akhir: u64) -> Result<Direktori> {
    ensure!(penutup[4..8] == [0; 4], "ZIP banyak bagian tidak didukung.");
    let jumlah = angka(&penutup[10..12]);
    let ukuran = angka(&penutup[12..16]);
    let ofset = angka(&penutup[16..20]);
    let (jumlah, ukuran, ofset, batas) = if jumlah == u64::from(u16::MAX)
        || ukuran == u64::from(u32::MAX)
        || ofset == u64::from(u32::MAX)
    {
        // Locator ZIP64 dan penutupnya langsung mengikuti direktori pusat.
        let locator = posisi
            .checked_sub(20)
            .context("Locator ZIP64 tidak valid.")?;
        let mut lokasi = [0; 20];
        file.seek(SeekFrom::Start(locator))?;
        file.read_exact(&mut lokasi)?;
        let penutup64 = angka(&lokasi[8..16]);
        let panjang = locator
            .checked_sub(penutup64)
            .filter(|&panjang| (56..=MAKS_DIREKTORI).contains(&panjang))
            .context("Locator ZIP64 tidak valid.")?;
        ensure!(
            lokasi.starts_with(b"PK\x06\x07")
                && angka(&lokasi[4..8]) == 0
                && angka(&lokasi[16..20]) == 1,
            "Locator ZIP64 tidak valid."
        );
        let mut data = [0; 56];
        file.seek(SeekFrom::Start(penutup64))?;
        file.read_exact(&mut data)?;
        let jumlah = angka(&data[32..40]);
        ensure!(
            data.starts_with(b"PK\x06\x06")
                && angka(&data[4..12]) == panjang - 12
                && data[16..24] == [0; 8]
                && angka(&data[24..32]) == jumlah,
            "Penutup ZIP64 tidak valid."
        );
        (
            jumlah,
            angka(&data[40..48]),
            angka(&data[48..56]),
            penutup64,
        )
    } else {
        ensure!(
            angka(&penutup[8..10]) == jumlah,
            "Jumlah entri ZIP tidak cocok."
        );
        (jumlah, ukuran, ofset, posisi)
    };
    ensure!(jumlah <= MAKS_ENTRI, "Terlalu banyak entri ZIP.");
    ensure!(ukuran <= MAKS_DIREKTORI, "Direktori ZIP terlalu besar.");
    ensure!(
        ofset.checked_add(ukuran) == Some(batas),
        "Ukuran direktori ZIP tidak cocok."
    );
    file.seek(SeekFrom::Start(ofset))?;
    let mut metadata = vec![0; (akhir - ofset) as usize];
    file.read_exact(&mut metadata)?;
    ensure!(
        metadata[..(posisi - ofset) as usize]
            .windows(AKHIR_ZIP.len())
            .all(|tanda| tanda != AKHIR_ZIP),
        "Ada penutup lain di direktori ZIP."
    );
    let mut sisa = &metadata[..ukuran as usize];
    for _ in 0..jumlah {
        let header = sisa.get(..46).context("Header entri ZIP terpotong.")?;
        ensure!(
            header.starts_with(HEADER_ENTRI),
            "Header entri ZIP tidak valid."
        );
        let panjang = 46 + angka(&header[28..30]) + angka(&header[30..32]) + angka(&header[32..34]);
        sisa = sisa
            .get(panjang as usize..)
            .context("Entri melewati direktori ZIP.")?;
    }
    ensure!(sisa.is_empty(), "Jumlah entri ZIP tidak cocok.");
    let komentar = if penutup[22..]
        .windows(AKHIR_ZIP.len())
        .any(|tanda| tanda == AKHIR_ZIP)
    {
        posisi + 22
    } else {
        akhir
    };
    Ok(Direktori {
        jumlah: jumlah as usize,
        mulai: ofset,
        komentar,
    })
}

pub(super) fn buka(path: &Path) -> Result<Arsip> {
    let mut file = File::open(path)?;
    let direktori = periksa_direktori(&mut file)?;
    let jumlah = direktori.jumlah;
    let membuka = Arc::new(AtomicBool::new(true));
    let pembaca = Pembaca {
        posisi: file.stream_position()?,
        file,
        direktori,
        membuka: membuka.clone(),
    };
    let mut zip = zip::ZipArchive::with_config(
        zip::read::Config {
            archive_offset: zip::read::ArchiveOffset::Known(0),
        },
        pembaca,
    )?;
    membuka.store(false, Ordering::Relaxed);
    ensure!(zip.len() == jumlah, "Nama entri ZIP ganda.");
    let ukuran = if let Some(ukuran) = zip.decompressed_size() {
        ukuran
    } else {
        // Entri dengan data descriptor tetap punya ukuran di direktori pusat.
        (0..jumlah).try_fold(0, |total, i| {
            zip.by_index_raw(i)
                .map(|entri| total + u128::from(entri.size()))
        })?
    };
    ensure!(ukuran <= MAKS_ISI, "Isi ZIP terlalu besar.");
    Ok(zip)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    #[test]
    fn tanda_penutup_di_komentar_diabaikan() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let mut komentar = b"Komentar PK\x05\x06".to_vec();
        komentar.extend([0; 18]);
        komentar.extend(b"lanjutan komentar");
        zip.set_raw_comment(komentar.into_boxed_slice()).unwrap();
        zip.start_file("_chat.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"Uji").unwrap();
        let path =
            std::env::temp_dir().join(format!("laporan-arsip-{:016x}.zip", rand::random::<u64>()));
        std::fs::write(&path, zip.finish().unwrap().into_inner()).unwrap();
        let mut zip = buka(&path).unwrap();
        let mut isi = String::new();
        zip.by_name("_chat.txt")
            .unwrap()
            .read_to_string(&mut isi)
            .unwrap();
        assert_eq!(isi, "Uji");
        drop(zip);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn penutup_palsu_yang_berakhir_di_eof_tidak_menolak_zip_valid() {
        // Penutup palsu di komentar yang panjang komentarnya juga tepat berakhir di EOF.
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let mut komentar = b"Komentar ".to_vec();
        komentar.extend(b"PK\x05\x06");
        komentar.extend([0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 0]);
        komentar.extend(b"ekor");
        zip.set_raw_comment(komentar.into_boxed_slice()).unwrap();
        zip.start_file("_chat.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"Uji").unwrap();
        let path =
            std::env::temp_dir().join(format!("laporan-arsip-{:016x}.zip", rand::random::<u64>()));
        std::fs::write(&path, zip.finish().unwrap().into_inner()).unwrap();
        let mut zip = buka(&path).unwrap();
        let mut isi = String::new();
        zip.by_name("_chat.txt")
            .unwrap()
            .read_to_string(&mut isi)
            .unwrap();
        assert_eq!(isi, "Uji");
        drop(zip);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn menerima_penutup_zip64_dengan_data_tambahan() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("_chat.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"Uji").unwrap();
        let mut isi = zip.finish().unwrap().into_inner();
        let posisi = isi.len() - 22;
        let mut penutup = isi.split_off(posisi);
        let ukuran = angka(&penutup[12..16]);
        let ofset = angka(&penutup[16..20]);
        let tambahan = b"Data tambahan";
        isi.extend(b"PK\x06\x06");
        isi.extend((44 + tambahan.len() as u64).to_le_bytes());
        isi.extend([45, 0, 45, 0]);
        isi.extend([0; 8]);
        for angka in [1_u64, 1, ukuran, ofset] {
            isi.extend(angka.to_le_bytes());
        }
        isi.extend(tambahan);
        isi.extend(b"PK\x06\x07");
        isi.extend([0; 4]);
        isi.extend((posisi as u64).to_le_bytes());
        isi.extend(1_u32.to_le_bytes());
        penutup[8..20].fill(0xff);
        isi.extend(penutup);
        let path =
            std::env::temp_dir().join(format!("laporan-arsip-{:016x}.zip", rand::random::<u64>()));
        std::fs::write(&path, &isi).unwrap();
        let zip = buka(&path).unwrap();
        assert_eq!(
            zip.raw_zip64_extensible_data_sector(),
            Some(tambahan.as_slice())
        );
        assert_eq!(zip.len(), 1);
        drop(zip);

        isi[posisi + 4..posisi + 12].fill(0xff);
        std::fs::write(&path, isi).unwrap();
        assert_eq!(
            buka(&path).unwrap_err().to_string(),
            "Penutup ZIP64 tidak valid."
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn menolak_direktori_zip_melebihi_batas_sebelum_dibuka() {
        let path =
            std::env::temp_dir().join(format!("laporan-arsip-{:016x}.zip", rand::random::<u64>()));
        for (jumlah, ukuran, pesan) in [
            (20_001_u16, 0_u32, "Terlalu banyak entri ZIP."),
            (1, 16 * 1024 * 1024 + 1, "Direktori ZIP terlalu besar."),
        ] {
            let mut penutup = [0; 22];
            penutup[..4].copy_from_slice(AKHIR_ZIP);
            penutup[8..10].copy_from_slice(&jumlah.to_le_bytes());
            penutup[10..12].copy_from_slice(&jumlah.to_le_bytes());
            penutup[12..16].copy_from_slice(&ukuran.to_le_bytes());
            std::fs::write(&path, penutup).unwrap();
            assert_eq!(buka(&path).unwrap_err().to_string(), pesan);
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn menolak_total_isi_zip_melebihi_batas() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for nama in ["satu.txt", "dua.txt"] {
            zip.start_file(nama, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"Uji").unwrap();
        }
        let mut arsip = zip.finish().unwrap().into_inner();
        let header: Vec<_> = arsip
            .windows(4)
            .enumerate()
            .filter_map(|(i, w)| (w == HEADER_ENTRI).then_some(i))
            .collect();
        assert_eq!(header.len(), 2);
        for i in header {
            arsip[i + 24..i + 28].copy_from_slice(&(600_u32 * 1024 * 1024).to_le_bytes());
        }
        let path =
            std::env::temp_dir().join(format!("laporan-arsip-{:016x}.zip", rand::random::<u64>()));
        std::fs::write(&path, arsip).unwrap();
        assert_eq!(
            buka(&path).unwrap_err().to_string(),
            "Isi ZIP terlalu besar."
        );
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn menerima_zip_yang_ditulis_secara_streaming() {
        let mut zip = zip::ZipWriter::new_stream(Vec::new());
        zip.start_file("_chat.txt", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"Uji").unwrap();
        let path =
            std::env::temp_dir().join(format!("laporan-arsip-{:016x}.zip", rand::random::<u64>()));
        std::fs::write(&path, zip.finish().unwrap().into_inner()).unwrap();
        let mut zip = buka(&path).unwrap();
        let mut isi = String::new();
        zip.by_name("_chat.txt")
            .unwrap()
            .read_to_string(&mut isi)
            .unwrap();
        assert_eq!(isi, "Uji");
        drop(zip);
        std::fs::remove_file(path).unwrap();
    }
}
