//! Ruang darurat di disk data. Unggahan ditolak kalau sisa ruang di disk folder data
//! tinggal sedikit, supaya SQLite, log, dan cadangan harian tetap punya tempat menulis.

use std::path::Path;

use axum::http::StatusCode;

use crate::error::ApiError;

/// Sisa ruang yang tidak boleh dipakai unggahan.
pub const CADANGAN: u64 = 5 * 1024 * 1024 * 1024;

/// Apakah disk `dir` masih punya ruang untuk `tambahan` byte tanpa memakan cadangan. Kalau sisa
/// ruangnya tidak terbaca (sistem selain Windows, folder tidak ada), unggahan tetap boleh.
pub fn cukup(dir: &Path, tambahan: u64) -> bool {
    muat(sisa(dir), tambahan, CADANGAN)
}

fn muat(sisa: Option<u64>, tambahan: u64, cadangan: u64) -> bool {
    sisa.is_none_or(|sisa| sisa >= cadangan.saturating_add(tambahan))
}

/// Jawaban saat cadangan disk tersentuh. Dicatat di log supaya IT tahu disk perlu dilonggarkan.
pub fn penuh(dir: &Path) -> ApiError {
    tracing::warn!(dir = %dir.display(), sisa = ?sisa(dir), "unggahan ditolak: disk data hampir penuh");
    ApiError::new(
        StatusCode::INSUFFICIENT_STORAGE,
        "Ruang penyimpanan server hampir penuh, jadi unggahan ditolak dulu. Hubungi IT.",
    )
}

/// Sisa ruang disk tempat `dir` berada, dihitung dari folder terdekat yang sudah ada.
#[cfg(windows)]
pub fn sisa(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let ada = dir.ancestors().find(|p| p.is_dir())?;
    let nama: Vec<u16> = ada.as_os_str().encode_wide().chain([0]).collect();
    let mut bebas = 0u64;
    // SAFETY: `nama` berakhir NUL dan hidup selama panggilan; dua keluaran lain boleh null.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            nama.as_ptr(),
            &mut bebas,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(bebas)
}

#[cfg(not(windows))]
pub fn sisa(_dir: &Path) -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cadangan_tidak_boleh_dipakai_unggahan() {
        let gb = 1024 * 1024 * 1024;
        assert!(muat(Some(10 * gb), gb, 5 * gb));
        assert!(muat(Some(6 * gb), gb, 5 * gb));
        assert!(!muat(Some(6 * gb - 1), gb, 5 * gb));
        assert!(!muat(Some(0), 1, 5 * gb));
        assert!(!muat(Some(u64::MAX - 1), u64::MAX, 5 * gb));
        assert!(muat(None, u64::MAX, 5 * gb));
    }

    #[cfg(windows)]
    #[test]
    fn sisa_ruang_terbaca_juga_untuk_folder_yang_belum_dibuat() {
        let dir = std::env::temp_dir().join("rag-hub-belum-ada").join("files");
        assert!(sisa(&std::env::temp_dir()).is_some_and(|n| n > 0));
        assert!(sisa(&dir).is_some_and(|n| n > 0));
    }
}
