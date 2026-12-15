//! Operasi VM yang dijalankan langsung dari cmd.exe atau Task Scheduler.

pub(crate) mod backup;
mod slot;

use std::ffi::OsStr;
use std::fs;
use std::marker::PhantomData;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result};
use windows_service::service::{ServiceAccess, ServiceState};
use windows_sys::Win32::{
    Foundation::{SYSTEMTIME, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT},
    Storage::FileSystem::MoveFileExW,
    System::{
        SystemInformation::GetLocalTime,
        Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject},
    },
};

const HUB: &str = r"D:\App";
const EXE: &str = "rag-hub-server.exe";
const CONFIG: &str = "config.toml";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Slot {
    A,
    B,
}

impl Slot {
    const ALL: [Self; 2] = [Self::A, Self::B];

    fn name(self) -> &'static str {
        match self {
            Self::A => "Bakase-A",
            Self::B => "Bakase-B",
        }
    }

    fn dir(self, hub: &Path) -> PathBuf {
        hub.join(match self {
            Self::A => "slot-a",
            Self::B => "slot-b",
        })
    }

    fn state(self) -> Result<Option<ServiceState>> {
        crate::service::open_local(self.name(), ServiceAccess::QUERY_STATUS)?
            .map(|service| {
                service
                    .query_status()
                    .map(|status| status.current_state)
                    .with_context(|| format!("gagal membaca status {}", self.name()))
            })
            .transpose()
    }
}

pub async fn cli(command: &str, args: &[String]) -> Result<()> {
    match command {
        "slot" => slot::cli(Path::new(HUB), args).await,
        "backup-harian" => backup::cli(args),
        _ => unreachable!(),
    }
}

struct Mutex(OwnedHandle, PhantomData<*mut ()>);

impl Mutex {
    fn lock(name: &str, busy: &str) -> Result<Self> {
        let name: Vec<u16> = OsStr::new(name).encode_wide().chain([0]).collect();
        // SAFETY: nama berakhir NUL, dengan atribut keamanan bawaan.
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            return Err(std::io::Error::last_os_error()).context("gagal membuka kunci VM");
        }
        // SAFETY: handle baru dimiliki pemanggil dan ditutup oleh OwnedHandle.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
        // SAFETY: handle mutex valid; timeout 0 berarti tidak menunggu.
        match unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(handle, PhantomData)),
            WAIT_TIMEOUT => anyhow::bail!("{busy}"),
            _ => Err(std::io::Error::last_os_error()).context("gagal mengambil kunci VM"),
        }
    }
}

impl Drop for Mutex {
    fn drop(&mut self) {
        // SAFETY: mutex sudah diambil dan guard tidak bisa pindah thread.
        unsafe { ReleaseMutex(self.0.as_raw_handle()) };
    }
}

fn local_time() -> SYSTEMTIME {
    let mut clock = SYSTEMTIME::default();
    // SAFETY: buffer SYSTEMTIME dapat ditulis.
    unsafe { GetLocalTime(&mut clock) };
    clock
}

fn snapshot_name() -> String {
    let t = local_time();
    format!(
        "rag-hub-{:04}{:02}{:02}-{:02}{:02}{:02}-{}.sqlite",
        t.wYear,
        t.wMonth,
        t.wDay,
        t.wHour,
        t.wMinute,
        t.wSecond,
        uuid::Uuid::new_v4().simple()
    )
}

fn slot_snapshot(slot: &Path, dest: &Path) -> Result<()> {
    let status = Command::new(slot.join(EXE))
        .arg("backup-db")
        .arg(dest)
        .arg(slot.join(CONFIG))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("gagal menjalankan backup-db dari slot")?;
    anyhow::ensure!(status.success(), "backup-db gagal ({status})");
    Ok(())
}

fn publish_snapshot(dest: &Path, write: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    anyhow::ensure!(!dest.try_exists()?, "snapshot {} sudah ada", dest.display());
    let partial = dest.with_extension("sqlite.partial");
    remove_file(&partial)?;
    let result =
        write(&partial).and_then(|()| publish_new_file(&partial, dest).map_err(Into::into));
    if result.is_err() {
        let _ = remove_file(&partial);
    }
    result
}

fn publish_new_file(from: &Path, to: &Path) -> std::io::Result<()> {
    let from: Vec<u16> = from.as_os_str().encode_wide().chain([0]).collect();
    let to: Vec<u16> = to.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: kedua path berakhir NUL. Tanpa flag, rename hanya dalam satu volume
    // dan gagal bila tujuan sudah ada (misalnya dibuat oleh sinkronisasi shared storage).
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[allow(
    clippy::permissions_set_readonly_false,
    reason = "Windows only: clears the file's read-only attribute"
)]
fn remove_file(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            let mut permissions = fs::symlink_metadata(path)?.permissions();
            if !permissions.readonly() {
                return Err(error);
            }
            permissions.set_readonly(false);
            fs::set_permissions(path, permissions)?;
            fs::remove_file(path)
        }
        result => result,
    }
}

fn robocopy(from: &Path, to: &Path, options: &[&str]) -> Result<i32> {
    let status = Command::new("robocopy.exe")
        .arg(from)
        .arg(to)
        .args(options)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("gagal menjalankan Robocopy")?;
    status.code().context("Robocopy tidak memberi kode hasil")
}
