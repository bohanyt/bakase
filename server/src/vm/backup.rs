use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result};
use quick_xml::escape::escape;
use regex::Regex;
use serde::Deserialize;
use windows_service::service::ServiceState;
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION, LocalFree,
};
use windows_sys::Win32::Globalization::{CP_ACP, MultiByteToWideChar, lstrlenW};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, GetFinalPathNameByHandleW, VOLUME_NAME_GUID,
};
use windows_sys::Win32::UI::Shell::CommandLineToArgvW;

use super::{
    CONFIG, EXE, HUB, Mutex, Slot, local_time, publish_new_file, publish_snapshot, remove_file,
    robocopy, slot_snapshot, snapshot_name,
};

const SHARED_STORAGE: &str = r"D:\Backup\app";
const BACKUP_TASK: ToolsTask = ToolsTask {
    name: r"\Bakase Backup DB",
    label: "backup",
    mutex: r"Global\BakaseBackupTask",
    schedule: "<ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay>",
    at: "02:00:00",
    limit: "PT30M",
    principal: "Backup",
};
const TASK_NOT_FOUND: i32 = 0x8007_0002u32 as i32;
/// Binary di `tools` dipakai task terjadwal yang sedang jalan.
const TOOLS_BUSY: &str = "binary tools sedang dipakai task terjadwal (backup malam 02.00 atau docs-bc Minggu 03.30), ulangi deploy nanti";
const TOOLS_RETRY_INTERVAL: Duration = Duration::from_secs(10);
const TOOLS_RETRY_TIMEOUT: Duration = Duration::from_secs(15 * 60);
const TASK_NON_ASCII: &str = "argumen atau path task backup memuat karakter non-ASCII. Daftarkan task secara manual di Task Scheduler";
const DAY: u64 = 24 * 3600;
/// Snapshot sebelum pindah slot disimpan sekian hari. Backup harian punya retensinya sendiri.
pub(super) const SWITCH_KEEP_DAYS: u64 = 30;
static SNAPSHOT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^rag-hub-[0-9]{8}-[0-9]{6}(?:-[0-9a-f]{32})?\.sqlite$").unwrap()
});

#[derive(Debug, PartialEq, Eq)]
struct Backup {
    hub: PathBuf,
    shared_storage: PathBuf,
    keep_days: u64,
}

impl Default for Backup {
    fn default() -> Self {
        Self {
            hub: HUB.into(),
            shared_storage: SHARED_STORAGE.into(),
            keep_days: 14,
        }
    }
}

fn parse_options<'a>(mut args: impl Iterator<Item = &'a str>) -> Result<(Backup, bool)> {
    let mut backup = Backup::default();
    let mut install = false;
    while let Some(arg) = args.next() {
        match arg {
            "--pasang-task" => install = true,
            "--hub" => {
                backup.hub = args
                    .next()
                    .filter(|path| !path.is_empty() && !path.starts_with("--"))
                    .context("isi folder --hub")?
                    .into();
            }
            "--shared-storage" => {
                backup.shared_storage = args
                    .next()
                    .filter(|path| !path.is_empty() && !path.starts_with("--"))
                    .context("isi folder --shared-storage")?
                    .into();
            }
            "--simpan-hari" => {
                backup.keep_days = parse_keep_days(args.next().context("isi --simpan-hari")?)?;
            }
            _ => anyhow::bail!("opsi backup-harian tidak dikenal"),
        }
    }
    Ok((backup, install))
}

fn parse_keep_days(value: &str) -> Result<u64> {
    let days = value.parse().context("retensi backup bukan angka")?;
    anyhow::ensure!(
        (1..=365).contains(&days),
        "retensi backup harus 1 sampai 365 hari"
    );
    Ok(days)
}

pub(super) fn cli(args: &[String]) -> Result<()> {
    let (mut backup, install) = parse_options(args.iter().map(String::as_str))?;
    backup.hub = std::path::absolute(backup.hub)?;
    backup.shared_storage = std::path::absolute(backup.shared_storage)?;
    if install {
        return install_task(backup);
    }
    backup.run()
}

pub(super) fn prepare_task(hub: &Path) -> Result<()> {
    install_task(Backup {
        hub: hub.into(),
        ..Backup::default()
    })
}

fn select_slot(hub: &Path, state: impl Fn(Slot) -> Result<Option<ServiceState>>) -> Result<Slot> {
    let mut fallback = None;
    for slot in Slot::ALL {
        let dir = slot.dir(hub);
        if !dir.join(EXE).is_file() || !dir.join(CONFIG).is_file() {
            continue;
        }
        if state(slot)? == Some(ServiceState::Running) {
            return Ok(slot);
        }
        fallback.get_or_insert(slot);
    }
    fallback.context("tidak ada slot dengan rag-hub-server.exe dan config.toml")
}

impl Backup {
    fn run(&self) -> Result<()> {
        let local = self.hub.join("backup/harian");
        let log = local.join("backup.log");
        let result = (|| {
            let _lock = Mutex::lock(r"Global\BakaseBackupDB", "backup lain sedang jalan")?;
            fs::create_dir_all(&local).context("gagal menyiapkan folder backup")?;
            clean_temps(&local).context("gagal membersihkan file sementara backup")?;
            let slot = select_slot(&self.hub, Slot::state).context("gagal memilih slot backup")?;
            self.copy(
                &local,
                &log,
                slot,
                &snapshot_name(),
                SystemTime::now(),
                |partial| slot_snapshot(&slot.dir(&self.hub), partial),
            )
        })();
        if let Err(error) = &result {
            let _ = write_log(&log, &format!("GAGAL: {error:#}"));
        }
        result
    }

    fn copy(
        &self,
        local: &Path,
        log: &Path,
        slot: Slot,
        name: &str,
        now: SystemTime,
        snapshot: impl FnOnce(&Path) -> Result<()>,
    ) -> Result<()> {
        let file = local.join(name);
        publish_snapshot(&file, snapshot).context("gagal membuat snapshot SQLite")?;
        let cutoff = now - Duration::from_secs(self.keep_days * DAY);
        let local_removed = prune(local, cutoff, &file)?;
        let size_mb = fs::metadata(&file)?.len() as f64 / (1024.0 * 1024.0);
        let summary = format!("{name} ({size_mb:.1} MB, {})", slot.name());

        let local_files = self.hub.join("backup/files");
        let local_file_code =
            copy_chat_files(&self.hub.join("data/files"), &local_files, log, "lokal")?;

        let parent = self
            .shared_storage
            .parent()
            .context("folder shared storage harus punya folder induk")?;
        if !parent.is_dir() {
            write_log(
                log,
                &format!(
                    "LOKAL SAJA {summary}: folder shared storage tidak ada, {local_removed} backup lokal lama dihapus"
                ),
            )?;
            anyhow::bail!(
                "folder shared storage tidak ada. Backup tersedia di {}",
                local.display()
            );
        }
        fs::create_dir_all(&self.shared_storage)
            .context("gagal menyiapkan folder backup shared storage")?;
        if volume_guid(local)? != volume_guid(&self.shared_storage)? {
            write_log(
                log,
                &format!(
                    "LOKAL SAJA {summary}: folder shared storage di volume lain, {local_removed} backup lokal lama dihapus"
                ),
            )?;
            anyhow::bail!("folder backup dan folder shared storage harus di volume yang sama");
        }

        let copied = copy_missing(local, &self.shared_storage)
            .context("gagal menyalin snapshot ke shared storage")?;
        let removed = local_removed
            + if copied > 0 {
                prune(
                    &self.shared_storage,
                    cutoff,
                    &self.shared_storage.join(name),
                )?
            } else {
                0
            };
        anyhow::ensure!(
            local_file_code < 8,
            "Robocopy lokal gagal dengan kode {local_file_code}"
        );
        let share_code = copy_chat_files(
            &local_files,
            &self.shared_storage.join("files"),
            log,
            "shared storage",
        )?;
        anyhow::ensure!(
            share_code < 8,
            "Robocopy shared storage gagal dengan kode {share_code}"
        );

        let success = format!(
            "OK {summary}, {copied} disalin ke folder shared storage, {removed} backup lama dihapus"
        );
        write_log(log, &success)?;
        println!("{success}");
        Ok(())
    }
}

fn write_log(log: &Path, text: &str) -> Result<()> {
    let t = local_time();
    writeln!(
        OpenOptions::new().create(true).append(true).open(log)?,
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} {text}",
        t.wYear,
        t.wMonth,
        t.wDay,
        t.wHour,
        t.wMinute,
        t.wSecond
    )?;
    Ok(())
}

fn copy_chat_files(from: &Path, to: &Path, log: &Path, label: &str) -> Result<i32> {
    if !from.try_exists()? {
        write_log(
            log,
            &format!("Robocopy {label} dilewati, folder sumber belum ada"),
        )?;
        return Ok(0);
    }
    let code = robocopy(from, to, &["/E", "/XJ", "/Z", "/R:1", "/W:1"])?;
    write_log(log, &format!("Robocopy {label} kode {code}"))?;
    Ok(code)
}

fn clean_temps(local: &Path) -> Result<()> {
    for entry in fs::read_dir(local)? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let snapshot = name
            .strip_suffix(".partial")
            .or_else(|| name.strip_suffix(".copy"));
        if snapshot.is_some_and(|name| SNAPSHOT.is_match(name)) && entry.file_type()?.is_file() {
            remove_file(&entry.path())?;
        }
    }
    Ok(())
}

/// Menghapus snapshot pra-pindah yang sudah lewat retensi dari folder `backup`. Snapshot yang
/// baru dibuat (`kept`) dan isi subfolder tidak disentuh.
pub(super) fn prune_switch_snapshots(dir: &Path, kept: &Path, now: SystemTime) -> Result<usize> {
    prune(dir, now - Duration::from_secs(SWITCH_KEEP_DAYS * DAY), kept)
}

fn prune(dir: &Path, cutoff: SystemTime, published: &Path) -> Result<usize> {
    anyhow::ensure!(
        published.parent() == Some(dir) && fs::symlink_metadata(published)?.is_file(),
        "snapshot pengganti belum tersedia"
    );
    let keep = published.file_name().context("nama snapshot tidak ada")?;
    let mut removed = 0;
    for entry in fs::read_dir(dir).context("gagal membuka folder retensi backup")? {
        let entry = entry?;
        let name = entry.file_name();
        if !name.eq_ignore_ascii_case(keep)
            && SNAPSHOT.is_match(&name.to_string_lossy())
            && entry.file_type()?.is_file()
            && entry.metadata()?.modified()? < cutoff
        {
            remove_file(&entry.path()).context("gagal menghapus snapshot kedaluwarsa")?;
            removed += 1;
        }
    }
    Ok(removed)
}

fn copy_missing(local: &Path, shared_storage: &Path) -> Result<usize> {
    let mut copied = 0;
    for entry in fs::read_dir(local)? {
        let entry = entry?;
        let name = entry.file_name();
        if !SNAPSHOT.is_match(&name.to_string_lossy()) || !entry.file_type()?.is_file() {
            continue;
        }
        let dest = shared_storage.join(name);
        match fs::symlink_metadata(&dest) {
            Ok(metadata) => {
                anyhow::ensure!(
                    metadata.is_file(),
                    "tujuan snapshot {} bukan file",
                    dest.display()
                );
                continue;
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        // File sementara di luar jangkauan shared storage sampai rename di volume yang sama.
        let temp = entry.path().with_extension("sqlite.copy");
        fs::copy(entry.path(), &temp)?;
        publish_new_file(&temp, &dest)?;
        copied += 1;
    }
    Ok(copied)
}

fn volume_guid(path: &Path) -> Result<String> {
    let directory = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let mut buffer = vec![0; 32_768];
    // SAFETY: handle direktori terbuka dan buffer dapat ditulis sesuai ukurannya.
    let length = unsafe {
        GetFinalPathNameByHandleW(
            directory.as_raw_handle(),
            buffer.as_mut_ptr(),
            buffer.len() as u32,
            VOLUME_NAME_GUID,
        )
    } as usize;
    if length == 0 {
        return Err(io::Error::last_os_error()).context("gagal membaca volume folder backup");
    }
    anyhow::ensure!(length < buffer.len(), "path volume backup terlalu panjang");
    let path = String::from_utf16_lossy(&buffer[..length]);
    let guid = path
        .strip_prefix(r"\\?\")
        .and_then(|path| path.split('\\').next())
        .context("volume folder backup tidak dikenal")?;
    Ok(guid.to_ascii_lowercase())
}

/// Task terjadwal yang menjalankan binary operasional di `tools` dengan akun Administrator
/// lewat S4U, tanpa menyimpan password: backup harian dan docs-bc mingguan.
pub(crate) struct ToolsTask {
    pub(crate) name: &'static str,
    /// Nama untuk pesan, misalnya "backup".
    pub(crate) label: &'static str,
    /// Mutex global selama pemasangan.
    pub(crate) mutex: &'static str,
    /// Elemen jadwal di dalam `CalendarTrigger`.
    pub(crate) schedule: &'static str,
    /// Jam mulai lokal, `HH:MM:SS`.
    pub(crate) at: &'static str,
    /// Batas waktu satu run, format durasi XML.
    pub(crate) limit: &'static str,
    /// Id principal dan context aksi.
    pub(crate) principal: &'static str,
}

/// Satu argumen task sebagai teks berkutip yang diurai sama oleh `CommandLineToArgvW`, termasuk
/// path yang berakhir garis miring terbalik.
pub(crate) fn task_arg(path: &Path) -> String {
    let text = path.to_string_lossy();
    let trailing = text.len() - text.trim_end_matches('\\').len();
    format!("\"{text}{}\"", "\\".repeat(trailing))
}

fn task_args(backup: &Backup) -> String {
    format!(
        "backup-harian --hub {} --shared-storage {} --simpan-hari {}",
        task_arg(&backup.hub),
        task_arg(&backup.shared_storage),
        backup.keep_days
    )
}

fn task_xml(exe: &Path, account: &str, backup: &Backup, start: &str) -> Result<String> {
    anyhow::ensure!(
        [exe, &backup.hub, &backup.shared_storage]
            .iter()
            .all(|path| path.as_os_str().is_ascii()),
        "{TASK_NON_ASCII}"
    );
    Ok(tools_task_xml(
        &BACKUP_TASK,
        exe,
        account,
        &task_args(backup),
        start,
    ))
}

/// XML Task Scheduler untuk `task` yang menjalankan `exe args`.
pub(crate) fn tools_task_xml(
    task: &ToolsTask,
    exe: &Path,
    account: &str,
    args: &str,
    start: &str,
) -> String {
    let exe = escape(exe.to_string_lossy());
    let account = escape(account);
    let args = escape(args);
    let ToolsTask {
        schedule,
        limit,
        principal,
        ..
    } = task;
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.3" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers>
    <CalendarTrigger>
      <StartBoundary>{start}</StartBoundary>
      {schedule}
    </CalendarTrigger>
  </Triggers>
  <Principals>
    <Principal id="{principal}">
      <UserId>{account}</UserId>
      <LogonType>S4U</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <StartWhenAvailable>true</StartWhenAvailable>
    <ExecutionTimeLimit>{limit}</ExecutionTimeLimit>
  </Settings>
  <Actions Context="{principal}">
    <Exec>
      <Command>{exe}</Command>
      <Arguments>{args}</Arguments>
    </Exec>
  </Actions>
</Task>
"#
    )
}

/// Argumen task sebagai satu baris perintah. Kata biasa (perintah dan opsi) tidak dikutip.
pub(crate) fn task_command_line(args: &[String]) -> String {
    args.iter()
        .map(|arg| {
            if !arg.is_empty()
                && arg
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            {
                arg.clone()
            } else {
                task_arg(Path::new(arg))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn sharing_error(error: &io::Error) -> bool {
    matches!(
        error.raw_os_error().map(|code| code as u32),
        Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
    )
}

fn replace_tools_exe(temp: &Path, exe: &Path, timeout: Duration) -> Result<()> {
    let deadline = Instant::now() + timeout;
    loop {
        let Err(error) = fs::rename(temp, exe) else {
            return Ok(());
        };
        // Rename executable yang sedang berjalan bisa gagal dengan ACCESS_DENIED.
        let busy = sharing_error(&error)
            || (error.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32)
                && match OpenOptions::new().write(true).open(exe) {
                    Err(probe) => sharing_error(&probe),
                    // Backup bisa selesai di antara rename dan probe: coba rename sekali lagi.
                    Ok(file) => {
                        drop(file);
                        return fs::rename(temp, exe).map_err(Into::into);
                    }
                });
        if !busy {
            return Err(error.into());
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        anyhow::ensure!(!remaining.is_zero(), "{TOOLS_BUSY}");
        std::thread::sleep(TOOLS_RETRY_INTERVAL.min(remaining));
    }
}

fn publish_tools_exe(hub: &Path, source: &Path) -> Result<PathBuf> {
    let dir = hub.join("tools");
    fs::create_dir_all(&dir)?;
    let exe = dir.join(EXE);
    match exe.canonicalize() {
        Ok(installed) if installed == source.canonicalize()? => return Ok(exe),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let temp = dir.join(format!(".backup-tools-{}.tmp", uuid::Uuid::new_v4()));
    let result = fs::copy(source, &temp)
        .map_err(anyhow::Error::from)
        .and_then(|_| replace_tools_exe(&temp, &exe, TOOLS_RETRY_TIMEOUT));
    if result.is_err() {
        let _ = remove_file(&temp);
    }
    result.with_context(|| format!("gagal memperbarui {}", exe.display()))?;
    Ok(exe)
}

fn task_query_text(bytes: &[u8]) -> Result<String> {
    if bytes.starts_with(b"\xff\xfe") || bytes.starts_with(b"<\0") {
        let bytes = bytes.strip_prefix(b"\xff\xfe").unwrap_or(bytes);
        let (pairs, rest) = bytes.as_chunks::<2>();
        anyhow::ensure!(rest.is_empty(), "XML task backup terpotong");
        let units: Vec<_> = pairs.iter().copied().map(u16::from_le_bytes).collect();
        return Ok(String::from_utf16(&units)?);
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Ok(text.trim_start_matches('\u{feff}').to_owned());
    }
    // Schtasks bisa menulis dengan code page Windows walau deklarasi XML menyebut UTF-16.
    let len = i32::try_from(bytes.len())?;
    let mut units = vec![0u16; bytes.len()];
    // SAFETY: panjang kedua buffer sesuai parameter dan keduanya valid selama pemanggilan.
    let written =
        unsafe { MultiByteToWideChar(CP_ACP, 0, bytes.as_ptr(), len, units.as_mut_ptr(), len) };
    if written <= 0 {
        return Err(io::Error::last_os_error()).context("gagal membaca XML task backup");
    }
    Ok(String::from_utf16(&units[..written as usize])?)
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub(crate) struct TaskAction {
    pub(crate) command: String,
    #[serde(default)]
    pub(crate) arguments: String,
}

pub(crate) fn read_task_action(bytes: &[u8]) -> Result<TaskAction> {
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Task {
        actions: Actions,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Actions {
        exec: TaskAction,
    }

    let text = task_query_text(bytes)?;
    let task: Task = quick_xml::de::from_str(&text).context("gagal membaca aksi task")?;
    Ok(task.actions.exec)
}

fn query_task(task: &ToolsTask) -> Result<Option<TaskAction>> {
    let query = Command::new("schtasks.exe")
        .args(["/Query", "/TN", task.name, "/XML", "/HRESULT"])
        .output()
        .with_context(|| {
            format!(
                "gagal menjalankan schtasks /Query untuk task {}",
                task.label
            )
        })?;
    if query.status.code() == Some(TASK_NOT_FOUND) {
        return Ok(None);
    }
    anyhow::ensure!(
        query.status.success(),
        "gagal memeriksa task {} ({})",
        task.label,
        query.status
    );
    read_task_action(&query.stdout).map(Some)
}

pub(crate) fn task_arguments(args: &str) -> Result<Vec<String>> {
    anyhow::ensure!(!args.contains('\0'), "argumen task mengandung NUL");
    // CommandLineToArgvW mengurai argumen pertama sebagai nama program.
    let command: Vec<u16> = format!("task {args}").encode_utf16().chain([0]).collect();
    let mut count = 0;
    // SAFETY: string berakhir NUL dan count menunjuk ke i32 yang bisa ditulis.
    let argv = unsafe { CommandLineToArgvW(command.as_ptr(), &mut count) };
    if argv.is_null() {
        return Err(io::Error::last_os_error()).context("gagal membaca argumen task");
    }
    // SAFETY: API mengembalikan count pointer valid ke string berakhir NUL dalam alokasi argv.
    let args = unsafe {
        std::slice::from_raw_parts(argv, count as usize)
            .iter()
            .skip(1)
            .map(|&arg| {
                let len = lstrlenW(arg) as usize;
                String::from_utf16_lossy(std::slice::from_raw_parts(arg, len))
            })
            .collect()
    };
    // SAFETY: semua argumen sudah disalin, dan API meminta argv dibebaskan dengan LocalFree.
    unsafe { LocalFree(argv.cast()) };
    Ok(args)
}

fn task_command(action: &TaskAction) -> &str {
    action.command.trim().trim_matches('"')
}

/// Aksi task menjalankan `exe`.
pub(crate) fn runs_exe(action: &TaskAction, exe: &Path) -> bool {
    task_command(action)
        .replace('/', "\\")
        .eq_ignore_ascii_case(&exe.to_string_lossy().replace('/', "\\"))
}

fn verify_task_action(action: &TaskAction, exe: &Path) -> Result<Backup> {
    anyhow::ensure!(
        runs_exe(action, exe),
        "aksi task backup tidak menunjuk ke {}",
        exe.display()
    );
    let args = task_arguments(&action.arguments)?;
    let mut args = args.iter().map(String::as_str);
    anyhow::ensure!(
        args.next() == Some("backup-harian"),
        "aksi task tidak menjalankan backup-harian"
    );
    let (backup, install) = parse_options(args)?;
    anyhow::ensure!(!install, "aksi task backup memuat --pasang-task");
    Ok(backup)
}

fn registration_settings(
    action: Option<&TaskAction>,
    exe: &Path,
    mut backup: Backup,
) -> Result<Option<Backup>> {
    let Some(action) = action else {
        return Ok(Some(backup));
    };
    let command = Path::new(task_command(action))
        .file_name()
        .and_then(|name| name.to_str());
    if !command.is_some_and(|name| {
        ["powershell.exe", "powershell", "vm-backup-db.ps1"]
            .iter()
            .any(|legacy| name.eq_ignore_ascii_case(legacy))
    }) {
        verify_task_action(action, exe)?;
        return Ok(None);
    }

    // `?` tidak sah di path Windows; kemunculannya berarti schtasks kehilangan karakter Unicode
    // saat menulis dengan code page konsol, jadi path aslinya tidak bisa dipercaya.
    let text = [action.command.as_str(), action.arguments.as_str()];
    anyhow::ensure!(
        text.iter()
            .all(|text| text.is_ascii() && !text.contains('?')),
        "{TASK_NON_ASCII}"
    );
    let args = task_arguments(&action.arguments)?;
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        let (arg, inline) = arg
            .split_once(':')
            .map_or((arg, None), |(arg, value)| (arg, Some(value)));
        let key = arg.to_ascii_lowercase();
        if !matches!(key.as_str(), "-hub" | "-shared_storage" | "-keepdays") {
            continue;
        }
        let value = inline
            .or_else(|| args.next())
            .filter(|value| !value.is_empty() && !value.starts_with('-'))
            .with_context(|| format!("{} pada task backup lama belum diisi", key))?;
        match key.as_str() {
            "-hub" => backup.hub = value.into(),
            "-shared_storage" => backup.shared_storage = value.into(),
            "-keepdays" => backup.keep_days = parse_keep_days(value)?,
            _ => unreachable!(),
        }
    }
    Ok(Some(backup))
}

fn install_task(backup: Backup) -> Result<()> {
    let _lock = Mutex::lock(
        BACKUP_TASK.mutex,
        "pemasangan task backup lain sedang berjalan",
    )?;
    let exe = publish_tools_exe(Path::new(HUB), &std::env::current_exe()?)?;
    let action = query_task(&BACKUP_TASK)?;
    if let Some(settings) = registration_settings(action.as_ref(), &exe, backup)? {
        let (account, start) = registration(&BACKUP_TASK)?;
        register_task(&BACKUP_TASK, &task_xml(&exe, &account, &settings, &start)?)?;
        let action =
            query_task(&BACKUP_TASK)?.context("task backup tidak ditemukan setelah pemasangan")?;
        anyhow::ensure!(
            verify_task_action(&action, &exe)? == settings,
            "parameter task backup tidak cocok setelah pemasangan"
        );
    }
    println!("task backup terverifikasi: {} backup-harian", exe.display());
    Ok(())
}

/// Memasang `task` yang menjalankan binary di `tools` dengan `args`, lalu memastikan aksi
/// yang terpasang sama. Binary ini disalin ke `tools` dulu, seperti `backup-harian --pasang-task`.
pub(crate) fn install_tools_task(task: &ToolsTask, args: &[String]) -> Result<PathBuf> {
    anyhow::ensure!(
        args.iter().all(|arg| arg.is_ascii()),
        "argumen atau path task {} memuat karakter non-ASCII. Daftarkan task secara manual di Task Scheduler",
        task.label
    );
    let _lock = Mutex::lock(
        task.mutex,
        &format!("pemasangan task {} lain sedang berjalan", task.label),
    )?;
    let exe = publish_tools_exe(Path::new(HUB), &std::env::current_exe()?)?;
    let (account, start) = registration(task)?;
    let xml = tools_task_xml(task, &exe, &account, &task_command_line(args), &start);
    register_task(task, &xml)?;
    let action = query_task(task)?
        .with_context(|| format!("task {} tidak ditemukan setelah pemasangan", task.label))?;
    anyhow::ensure!(
        runs_exe(&action, &exe) && task_arguments(&action.arguments)? == args,
        "aksi task {} tidak cocok setelah pemasangan",
        task.label
    );
    Ok(exe)
}

/// Akun Administrator lokal dan waktu mulai pertama (hari ini, jam `task.at`).
fn registration(task: &ToolsTask) -> Result<(String, String)> {
    let computer = std::env::var("COMPUTERNAME").context("COMPUTERNAME tidak ada")?;
    let t = local_time();
    let start = format!("{:04}-{:02}-{:02}T{}", t.wYear, t.wMonth, t.wDay, task.at);
    Ok((format!(r"{computer}\Administrator"), start))
}

fn register_task(task: &ToolsTask, xml: &str) -> Result<()> {
    let file = std::env::temp_dir().join(format!("app-task-{}.xml", uuid::Uuid::new_v4()));
    let result = (|| {
        let encoded: Vec<u8> = std::iter::once(0xFEFFu16)
            .chain(xml.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect();
        fs::write(&file, encoded)?;
        let status = Command::new("schtasks.exe")
            .args(["/Create", "/TN", task.name, "/XML"])
            .arg(&file)
            .arg("/F")
            .status()?;
        anyhow::ensure!(
            status.success(),
            "gagal memasang task {} ({status}). Jalankan sebagai Administrator",
            task.label
        );
        Ok(())
    })();
    let _ = remove_file(&file);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Self {
            let path =
                std::env::temp_dir().join(format!("app-backup-uji-{}", uuid::Uuid::new_v4()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[test]
    fn backup_prefers_a_running_complete_slot_then_falls_back_to_first_complete_slot() {
        let temp = Temp::new();
        let a = Slot::A.dir(&temp.0);
        let b = Slot::B.dir(&temp.0);
        let status = |slot| Ok((slot == Slot::B).then_some(ServiceState::Running));
        assert!(select_slot(&temp.0, status).is_err());
        for dir in [&a, &b] {
            fs::create_dir(dir).unwrap();
            fs::write(dir.join(CONFIG), "").unwrap();
        }
        fs::write(a.join(EXE), "").unwrap();
        assert_eq!(select_slot(&temp.0, status).unwrap(), Slot::A);
        fs::write(b.join(EXE), "").unwrap();
        assert_eq!(select_slot(&temp.0, status).unwrap(), Slot::B);
        assert_eq!(select_slot(&temp.0, |_| Ok(None)).unwrap(), Slot::A);
    }

    #[test]
    fn switch_snapshots_older_than_retention_are_pruned_without_touching_daily_backups() {
        let temp = Temp::new();
        let now = SystemTime::now();
        let age = |days: u64| now - Duration::from_secs(days * DAY);
        let old = "rag-hub-20010401-080000.sqlite";
        let old_with_id = "rag-hub-20010402-080000-0123456789abcdef0123456789abcdef.sqlite";
        let recent = "rag-hub-20010501-080000.sqlite";
        let new = "rag-hub-20010601-080000.sqlite";
        let daily = temp.0.join("harian");
        fs::create_dir(&daily).unwrap();
        for (path, modified) in [
            (temp.0.join(old), age(SWITCH_KEEP_DAYS + 1)),
            (temp.0.join(old_with_id), age(SWITCH_KEEP_DAYS + 1)),
            (temp.0.join(recent), age(SWITCH_KEEP_DAYS - 1)),
            // Snapshot yang baru dibuat tidak dihapus walau waktu tulisnya terbaca lama.
            (temp.0.join(new), age(SWITCH_KEEP_DAYS + 1)),
            (temp.0.join("perpindahan.log"), age(SWITCH_KEEP_DAYS + 1)),
            (daily.join(old), age(SWITCH_KEEP_DAYS + 1)),
        ] {
            fs::File::create(path)
                .unwrap()
                .set_modified(modified)
                .unwrap();
        }
        assert_eq!(
            prune_switch_snapshots(&temp.0, &temp.0.join(new), now).unwrap(),
            2
        );
        assert!(!temp.0.join(old).exists() && !temp.0.join(old_with_id).exists());
        for kept in [recent, new, "perpindahan.log"] {
            assert!(temp.0.join(kept).is_file());
        }
        assert!(daily.join(old).is_file());
    }

    #[test]
    fn retention_prunes_only_aged_daily_snapshots_by_last_write_time() {
        let temp = Temp::new();
        let cutoff = SystemTime::now() - Duration::from_secs(14 * DAY);
        let old = "rag-hub-20010501-020000.sqlite";
        let anchor = "rag-hub-20010502-020000.sqlite";
        let fresh = "rag-hub-20010502-020001.sqlite";
        let manual = "manual.sqlite";
        let partial = "rag-hub-20010501-020001.sqlite.partial";
        for (name, modified) in [
            (old, cutoff - Duration::from_secs(60)),
            (anchor, cutoff - Duration::from_secs(60)),
            (fresh, cutoff + Duration::from_secs(60)),
            (manual, cutoff - Duration::from_secs(60)),
            (partial, cutoff - Duration::from_secs(60)),
        ] {
            fs::File::create(temp.0.join(name))
                .unwrap()
                .set_modified(modified)
                .unwrap();
        }
        assert_eq!(prune(&temp.0, cutoff, &temp.0.join(anchor)).unwrap(), 1);
        assert!(!temp.0.join(old).exists());
        for kept in [anchor, fresh, manual, partial] {
            assert!(temp.0.join(kept).is_file());
        }
        clean_temps(&temp.0).unwrap();
        assert!(!temp.0.join(partial).exists());
    }

    #[test]
    fn failed_publication_keeps_the_only_old_snapshot_at_each_location() {
        let temp = Temp::new();
        let backup = Backup {
            hub: temp.0.clone(),
            shared_storage: temp.0.join("sinkron/backup-app"),
            keep_days: 14,
        };
        let local = temp.0.join("backup/harian");
        let log = local.join("backup.log");
        let now = SystemTime::now();
        let old = "rag-hub-20010501-020000.sqlite";
        let new = snapshot_name();
        for dir in [&local, &backup.shared_storage] {
            fs::create_dir_all(dir).unwrap();
            fs::File::create(dir.join(old))
                .unwrap()
                .set_modified(now - Duration::from_secs(15 * DAY))
                .unwrap();
        }
        let failed_local = backup.copy(&local, &log, Slot::A, &new, now, |_| {
            anyhow::bail!("verifikasi sintetis gagal")
        });
        assert!(failed_local.is_err());
        assert!(local.join(old).is_file());
        assert!(!local.join(&new).exists());
        assert!(backup.shared_storage.join(old).is_file());

        fs::create_dir(backup.shared_storage.join(&new)).unwrap();
        let failed_shared_storage = backup.copy(&local, &log, Slot::A, &new, now, |file| {
            fs::write(file, "snapshot sintetis")?;
            Ok(())
        });
        assert!(
            failed_shared_storage
                .unwrap_err()
                .to_string()
                .contains("gagal menyalin snapshot ke shared storage")
        );
        assert!(!local.join(old).exists());
        assert!(local.join(&new).is_file());
        assert!(backup.shared_storage.join(old).is_file());
    }

    #[test]
    fn new_snapshot_names_are_unique_and_match_retention() {
        let first = snapshot_name();
        let second = snapshot_name();
        assert_ne!(first, second);
        assert!(SNAPSHOT.is_match(&first));
        assert!(SNAPSHOT.is_match(&second));
    }

    #[test]
    fn daily_backup_catches_up_and_keeps_mirrored_files_even_after_source_removal() {
        let temp = Temp::new();
        let backup = Backup {
            hub: temp.0.clone(),
            shared_storage: temp.0.join("sinkron/backup-app"),
            keep_days: 14,
        };
        let data = temp.0.join("data");
        let local = temp.0.join("backup/harian");
        let log = local.join("backup.log");
        let files = data.join("files/42");
        let copies = backup.hub.join("backup/files/42");
        for dir in [&files, &copies, &local] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::write(files.join("aktif.txt"), "versi baru").unwrap();
        fs::write(copies.join("aktif.txt"), "lama").unwrap();
        fs::write(copies.join("dihapus.txt"), "masih disimpan").unwrap();
        let db = rusqlite::Connection::open(data.join("rag-hub.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE uji(x); INSERT INTO uji VALUES (42);")
            .unwrap();
        drop(db);
        let run = |name| {
            backup.copy(&local, &log, Slot::A, name, SystemTime::now(), |partial| {
                crate::backup_db(&data, partial)
            })
        };

        let previous = "rag-hub-20010501-020000.sqlite";
        let current = "rag-hub-20010502-020000.sqlite";
        assert!(
            run(previous)
                .unwrap_err()
                .to_string()
                .contains("folder shared storage tidak ada")
        );
        assert!(local.join(previous).is_file());
        assert!(
            !local
                .join(previous)
                .with_extension("sqlite.partial")
                .exists()
        );
        assert!(fs::read_to_string(&log).unwrap().contains("LOKAL SAJA"));

        fs::create_dir(backup.shared_storage.parent().unwrap()).unwrap();
        run(current).unwrap();
        let mirrored = backup.shared_storage.join("files/42");
        assert_eq!(
            fs::read_to_string(mirrored.join("aktif.txt")).unwrap(),
            "versi baru"
        );
        assert_eq!(
            fs::read_to_string(mirrored.join("dihapus.txt")).unwrap(),
            "masih disimpan"
        );
        assert!(backup.shared_storage.join(previous).is_file());

        fs::rename(
            backup.shared_storage.join("files"),
            temp.0.join("salinan-disimpan"),
        )
        .unwrap();
        fs::write(backup.shared_storage.join("files"), "benturan sintetis").unwrap();
        let failed = "rag-hub-20010503-020000.sqlite";
        let error = run(failed).unwrap_err().to_string();
        assert!(
            error.contains("Robocopy shared storage gagal dengan kode"),
            "{error}"
        );
        for dir in [&local, &backup.shared_storage] {
            let snapshot = rusqlite::Connection::open(dir.join(failed)).unwrap();
            let value = snapshot
                .query_row("SELECT x FROM uji", [], |row| row.get::<_, i64>(0))
                .unwrap();
            assert_eq!(value, 42);
        }
    }

    #[test]
    fn task_targets_the_executable_and_keeps_the_schedule() {
        let backup = Backup {
            hub: r"C:\".into(),
            shared_storage: r"C:\Uji & Cadangan".into(),
            keep_days: 14,
        };
        let xml = task_xml(
            Path::new(r"C:\Uji Cadangan\server.exe"),
            r"PC\Administrator",
            &backup,
            "2001-05-01T02:00:00",
        )
        .unwrap();
        assert!(xml.contains(r"<Command>C:\Uji Cadangan\server.exe</Command>"));
        assert!(xml.contains(r"--hub &quot;C:\\&quot; --shared-storage &quot;C:\Uji &amp; Cadangan&quot; --simpan-hari 14"));
        assert!(xml.contains("<StartBoundary>2001-05-01T02:00:00</StartBoundary>"));
        assert!(xml.contains("<LogonType>S4U</LogonType>"));
        assert!(xml.contains("<StartWhenAvailable>true</StartWhenAvailable>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT30M</ExecutionTimeLimit>"));
        assert!(xml.contains("<ScheduleByDay><DaysInterval>1</DaysInterval></ScheduleByDay>"));
        assert!(
            xml.contains(r#"<Principal id="Backup">"#)
                && xml.contains(r#"<Actions Context="Backup">"#)
        );
    }

    #[test]
    fn tools_task_arguments_survive_quoting_including_a_trailing_backslash() {
        let task = ToolsTask {
            name: r"\Uji",
            label: "uji",
            mutex: r"Global\Uji",
            schedule: "<ScheduleByWeek><DaysOfWeek><Sunday /></DaysOfWeek><WeeksInterval>1</WeeksInterval></ScheduleByWeek>",
            at: "03:30:00",
            limit: "PT3H",
            principal: "Uji",
        };
        let args: Vec<String> = [
            "docs-bc",
            "--folder",
            r"D:\Hub Uji\docs-bc\",
            "--ingest",
            r"C:\Uji & Cadangan\config.toml",
        ]
        .map(String::from)
        .to_vec();
        let exe = PathBuf::from(r"C:\Hub Uji\tools").join(EXE);
        let line = task_command_line(&args);
        assert_eq!(
            line,
            r#"docs-bc --folder "D:\Hub Uji\docs-bc\\" --ingest "C:\Uji & Cadangan\config.toml""#
        );
        let xml = tools_task_xml(
            &task,
            &exe,
            r"PC\Administrator",
            &line,
            "2001-05-06T03:30:00",
        );
        assert!(
            xml.contains("<Sunday />")
                && xml.contains("<ExecutionTimeLimit>PT3H</ExecutionTimeLimit>")
        );
        let action = read_task_action(xml.as_bytes()).unwrap();
        assert!(runs_exe(&action, &exe));
        assert_eq!(task_arguments(&action.arguments).unwrap(), args);
    }

    #[test]
    fn refreshes_the_stable_tools_copy_and_can_register_from_it() {
        let hub = Temp::new();
        let source = hub.0.join("staging.exe");
        fs::write(&source, "binary pertama").unwrap();
        let installed = publish_tools_exe(&hub.0, &source).unwrap();
        assert_eq!(installed, hub.0.join("tools").join(EXE));
        assert_eq!(fs::read_to_string(&installed).unwrap(), "binary pertama");

        fs::write(&source, "binary berikutnya").unwrap();
        assert_eq!(publish_tools_exe(&hub.0, &source).unwrap(), installed);
        assert_eq!(fs::read_to_string(&installed).unwrap(), "binary berikutnya");
        assert_eq!(publish_tools_exe(&hub.0, &installed).unwrap(), installed);
        assert_eq!(
            fs::read_dir(installed.parent().unwrap()).unwrap().count(),
            1
        );
    }

    #[test]
    fn locked_tools_exe_keeps_the_temporary_copy_for_the_next_attempt() {
        let dir = Temp::new();
        let exe = dir.0.join(EXE);
        let temp = dir.0.join("pengganti.tmp");
        fs::write(&exe, "binary lama").unwrap();
        fs::write(&temp, "binary baru").unwrap();
        let lock = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&exe)
            .unwrap();

        let error = replace_tools_exe(&temp, &exe, Duration::ZERO).unwrap_err();
        assert_eq!(error.to_string(), TOOLS_BUSY);
        assert!(TOOLS_BUSY.contains("backup") && TOOLS_BUSY.contains("docs-bc"));
        assert_eq!(fs::read_to_string(&temp).unwrap(), "binary baru");

        drop(lock);
        replace_tools_exe(&temp, &exe, Duration::ZERO).unwrap();
        assert_eq!(fs::read_to_string(&exe).unwrap(), "binary baru");
        assert!(!temp.exists());
    }

    #[test]
    fn task_query_verifies_the_executable_and_arguments() {
        let backup = Backup {
            hub: r"C:\Uji".into(),
            shared_storage: r"C:\Uji Sinkron & Cadangan".into(),
            keep_days: 14,
        };
        let exe = PathBuf::from(r"C:\Hub Standar\tools").join(EXE);
        let xml = task_xml(&exe, r"PC\Administrator", &backup, "2001-05-01T02:00:00").unwrap();
        let action = read_task_action(xml.as_bytes()).unwrap();
        assert_eq!(verify_task_action(&action, &exe).unwrap(), backup);
        let utf16: Vec<_> = [0xfeff]
            .into_iter()
            .chain(xml.encode_utf16())
            .flat_map(u16::to_le_bytes)
            .collect();
        let action = read_task_action(&utf16).unwrap();
        assert_eq!(verify_task_action(&action, &exe).unwrap(), backup);

        let custom = xml.replace("--simpan-hari 14", "--simpan-hari 7");
        let action = read_task_action(custom.as_bytes()).unwrap();
        assert_eq!(verify_task_action(&action, &exe).unwrap().keep_days, 7);
        assert_eq!(
            registration_settings(Some(&action), &exe, Backup::default()).unwrap(),
            None
        );

        let unexpected = xml.replace(&*exe.to_string_lossy(), "cmd.exe");
        let action = read_task_action(unexpected.as_bytes()).unwrap();
        assert!(registration_settings(Some(&action), &exe, Backup::default()).is_err());
    }

    #[test]
    fn legacy_task_xml_preserves_custom_hub_shared_storage_and_retention() {
        let xml = br#"<?xml version="1.0" encoding="UTF-16"?>
<Task xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Actions><Exec>
    <Command>C:\Windows\System32\WindowsPowerShell\v1.0\PowerShell.EXE</Command>
    <Arguments>-NoProfile -ExecutionPolicy Bypass -File &quot;C:\Uji Folder\vm-backup-db.ps1&quot; -hUb &quot;E:\Hub Cadangan&quot; -Shared_Storage:&quot;E:\Salinan &amp; Sinkron&quot; -KeepDays 32</Arguments>
  </Exec></Actions>
</Task>"#;
        let action = read_task_action(xml).unwrap();
        let exe = Path::new(r"C:\Uji\tools\rag-hub-server.exe");
        let migrated = registration_settings(Some(&action), exe, Backup::default())
            .unwrap()
            .unwrap();
        assert_eq!(
            migrated,
            Backup {
                hub: r"E:\Hub Cadangan".into(),
                shared_storage: r"E:\Salinan & Sinkron".into(),
                keep_days: 32,
            }
        );

        let replacement =
            task_xml(exe, r"PC\Administrator", &migrated, "2001-05-01T02:00:00").unwrap();
        let replacement = read_task_action(replacement.as_bytes()).unwrap();
        assert_eq!(verify_task_action(&replacement, exe).unwrap(), migrated);
    }

    #[test]
    fn defaults_fill_only_missing_legacy_settings() {
        let exe = Path::new(r"C:\Uji\tools\rag-hub-server.exe");
        let mut action = TaskAction {
            command: r"C:\Uji\vm-backup-db.ps1".into(),
            arguments: "-KeepDays 5".into(),
        };
        let migrated = registration_settings(Some(&action), exe, Backup::default())
            .unwrap()
            .unwrap();
        assert_eq!(
            migrated,
            Backup {
                keep_days: 5,
                ..Backup::default()
            }
        );
        assert_eq!(
            registration_settings(None, exe, Backup::default()).unwrap(),
            Some(Backup::default())
        );

        action.arguments = "-Hub -KeepDays 5".into();
        assert!(registration_settings(Some(&action), exe, Backup::default()).is_err());
    }

    #[test]
    fn non_ascii_legacy_arguments_and_registration_paths_require_manual_setup() {
        let xml = br#"<Task><Actions><Exec>
<Command>powershell.exe</Command>
<Arguments>-Shared_Storage &quot;C:\Donn&#xE9;es&quot;</Arguments>
</Exec></Actions></Task>"#;
        let action = read_task_action(xml).unwrap();
        let exe = Path::new(r"C:\Uji\tools\rag-hub-server.exe");
        let error = registration_settings(Some(&action), exe, Backup::default()).unwrap_err();
        assert_eq!(error.to_string(), TASK_NON_ASCII);

        // Path perintah lama juga diperiksa, termasuk `?` dari Unicode yang hilang di code page.
        for command in [
            r"C:\Données\vm-backup-db.ps1",
            r"C:\Donn?es\vm-backup-db.ps1",
        ] {
            let legacy = TaskAction {
                command: command.into(),
                arguments: "-KeepDays 5".into(),
            };
            let error = registration_settings(Some(&legacy), exe, Backup::default()).unwrap_err();
            assert_eq!(error.to_string(), TASK_NON_ASCII);
        }
        let lossy = TaskAction {
            command: "powershell.exe".into(),
            arguments: r#"-Shared_Storage "C:\Donn?es""#.into(),
        };
        let error = registration_settings(Some(&lossy), exe, Backup::default()).unwrap_err();
        assert_eq!(error.to_string(), TASK_NON_ASCII);

        let custom = Backup {
            hub: r"C:\Données".into(),
            ..Backup::default()
        };
        let error = task_xml(exe, r"PC\Administrator", &custom, "2001-05-01T02:00:00").unwrap_err();
        assert_eq!(error.to_string(), TASK_NON_ASCII);

        let existing = TaskAction {
            command: exe.display().to_string(),
            arguments: task_args(&custom),
        };
        assert_eq!(verify_task_action(&existing, exe).unwrap(), custom);
        assert_eq!(
            registration_settings(Some(&existing), exe, Backup::default()).unwrap(),
            None
        );
    }
}
