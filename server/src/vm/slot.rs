mod attempt;

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result};
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use windows_service::service::{Service, ServiceAccess, ServiceState};

use self::attempt::Attempt;
use super::{
    CONFIG, EXE, Mutex, Slot, backup, publish_new_file, publish_snapshot, remove_file, robocopy,
    slot_snapshot,
};
use crate::jembatan::PENANDA_KERING as HOLD;
use crate::service::{self, SlotStartType};

const DIST: &str = "web/dist";
const DRAIN: &str = "draining";
const PREPARING: &str = "deploy-belum-siap";
const BUILD_COMMIT: &str = "build-commit.txt";
const POLL: Duration = Duration::from_millis(500);
const SERVICE_START_TIMEOUT: Duration = Duration::from_secs(300);
const HEALTH_TIMEOUT: Duration = Duration::from_secs(120);
const DRAIN_WAIT: Duration = Duration::from_secs(6);
const USAGE: &str = "slot setup|status|idle | siapkan A|B --dari <folder> | pindah A|B [--commit SHA] | aktifkan A|B [--commit SHA] | deploy --dari <folder>";

#[derive(Clone, Copy, PartialEq, Eq)]
enum SwitchKind {
    Deploy,
    Pindah,
    Aktifkan,
}

impl Slot {
    fn parse(s: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|slot| slot.label().eq_ignore_ascii_case(s))
            .context("pilih slot A atau B")
    }

    fn label(self) -> &'static str {
        match self {
            Self::A => "A",
            Self::B => "B",
        }
    }

    fn other(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }

    fn port(self) -> u16 {
        match self {
            Self::A => 8100,
            Self::B => 8101,
        }
    }

    fn require_service(self, access: ServiceAccess) -> Result<Service> {
        service::open_local(self.name(), access)?.with_context(|| self.missing_service())
    }

    fn missing_service(self) -> String {
        format!("service {} belum dipasang", self.name())
    }
}

pub(super) async fn cli(hub: &Path, args: &[String]) -> Result<()> {
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        ["status"] => return status(hub, &health_client()?).await,
        ["idle"] => {
            println!("{}", idle()?.label());
            return Ok(());
        }
        _ => {}
    }
    let _lock = Mutex::lock(r"Global\APPHubDeploy", "operasi slot lain sedang berjalan")?;
    match args.as_slice() {
        ["setup"] => setup(hub),
        ["siapkan", slot, "--dari", stage] => prepare(hub, Slot::parse(slot)?, Path::new(stage)),
        [command @ ("pindah" | "aktifkan"), slot]
        | [command @ ("pindah" | "aktifkan"), slot, "--commit", _] => {
            let kind = if *command == "aktifkan" {
                SwitchKind::Aktifkan
            } else {
                SwitchKind::Pindah
            };
            switch(
                hub,
                Slot::parse(slot)?,
                args.get(3).copied(),
                &health_client()?,
                kind,
            )
            .await
        }
        ["deploy", "--dari", stage] => {
            let slot = idle()?;
            let client = health_client()?;
            backup::prepare_task(hub).context("task backup belum siap. Slot belum diubah")?;
            prepare(hub, slot, Path::new(stage))?;
            switch(hub, slot, None, &client, SwitchKind::Deploy).await
        }
        _ => anyhow::bail!("{USAGE}"),
    }
}

fn setup(hub: &Path) -> Result<()> {
    let base = fs::read_to_string(hub.join(CONFIG)).context("gagal membaca config dasar")?;
    let base = toml::from_str(base.trim_start_matches('\u{feff}'))
        .map_err(|_| anyhow::anyhow!("config dasar bukan TOML valid"))?;
    for slot in Slot::ALL {
        let text = slot_config(&base, slot)?;
        let dir = slot.dir(hub);
        fs::create_dir_all(dir.join("web"))?;
        let temp = dir.join("config.toml.siapkan");
        fs::write(&temp, text)?;
        fs::rename(&temp, dir.join(CONFIG))?;
        println!(
            "slot {} port {}: {}",
            slot.label(),
            slot.port(),
            dir.join(CONFIG).display()
        );
    }
    Ok(())
}

fn slot_config(base: &toml::Table, slot: Slot) -> Result<String> {
    let mut config = base.clone();
    for key in ["bind", "web_dir", "data_dir"] {
        anyhow::ensure!(
            config.contains_key(key),
            "config dasar perlu {key} di tingkat atas"
        );
    }
    config.insert("bind".into(), format!("127.0.0.1:{}", slot.port()).into());
    config.insert("web_dir".into(), DIST.into());
    config.insert("data_dir".into(), "../data".into());
    config.insert("shutdown_grace_secs".into(), 120.into());
    toml::to_string_pretty(&config).map_err(|_| anyhow::anyhow!("gagal membuat config slot"))
}

fn health_client() -> Result<Client> {
    Ok(Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(5))
        .build()?)
}

async fn health(client: &Client, slot: Slot) -> Option<reqwest::Response> {
    client
        .get(format!("http://127.0.0.1:{}/api/health", slot.port()))
        .send()
        .await
        .ok()
}

async fn healthy(client: &Client, slot: Slot) -> bool {
    health(client, slot)
        .await
        .is_some_and(|response| response.status() == StatusCode::OK)
}

async fn status(hub: &Path, client: &Client) -> Result<()> {
    for slot in Slot::ALL {
        let service = service::open_local(
            slot.name(),
            ServiceAccess::QUERY_STATUS | ServiceAccess::QUERY_CONFIG,
        )?;
        let state = if let Some(service) = service {
            format!(
                "{:?}, start {}, PID {}",
                service.query_status()?.current_state,
                service::slot_start_type(&service)?.as_str(),
                service::slot_pid(&service)?.map_or_else(|| "-".into(), |pid| pid.to_string())
            )
        } else {
            "belum dipasang".into()
        };
        let health = if healthy(client, slot).await {
            "sehat"
        } else {
            "tidak sehat"
        };
        let dir = slot.dir(hub);
        let flags = [
            (DRAIN, ", sedang dikeringkan"),
            (HOLD, ", jembatan GLPI tertahan"),
            (PREPARING, ", belum selesai disiapkan"),
        ];
        let flags: String = flags
            .into_iter()
            .filter_map(|(file, flag)| dir.join(file).exists().then_some(flag))
            .collect();
        println!(
            "slot {} ({}, port {}): {state}, {health}{flags}",
            slot.label(),
            slot.name(),
            slot.port()
        );
    }
    Ok(())
}

fn idle() -> Result<Slot> {
    idle_slot(Slot::A.state()?, Slot::B.state()?)
}

fn idle_slot(a: Option<ServiceState>, b: Option<ServiceState>) -> Result<Slot> {
    use ServiceState::{Running, Stopped};
    match (a, b) {
        (None, _) => anyhow::bail!("{}", Slot::A.missing_service()),
        (_, None) => anyhow::bail!("{}", Slot::B.missing_service()),
        (Some(Running), Some(Stopped)) => Ok(Slot::B),
        (Some(Stopped), Some(Running | Stopped)) => Ok(Slot::A),
        (Some(Running), Some(Running)) => anyhow::bail!(
            "kedua slot sedang jalan. Cek slot status, lalu pilih slot dengan slot aktifkan A atau B"
        ),
        _ => anyhow::bail!("status slot belum stabil. Cek slot status sebelum deploy"),
    }
}

fn checked_staging_path(hub: &Path, stage: &Path) -> Result<PathBuf> {
    let stage = stage
        .canonicalize()
        .context("folder staging tidak ditemukan")?;
    let deploy_dir = hub.join("deploy").canonicalize()?;
    anyhow::ensure!(
        stage.parent() == Some(deploy_dir.as_path()),
        "staging harus berada langsung di bawah folder deploy"
    );
    let mut components = stage.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        anyhow::bail!("staging harus berada di drive lokal");
    };
    match prefix.kind() {
        Prefix::Disk(_) => Ok(stage),
        Prefix::VerbatimDisk(drive) => {
            // Robocopy menolak awalan verbatim dari canonicalize.
            let mut path = PathBuf::from(format!("{}:", char::from(drive)));
            path.push(components.as_path());
            Ok(path)
        }
        _ => anyhow::bail!("staging harus berada di drive lokal"),
    }
}

fn prepare(hub: &Path, slot: Slot, stage: &Path) -> Result<()> {
    let state = slot.state()?;
    anyhow::ensure!(
        state == Some(ServiceState::Stopped),
        "{} harus terpasang dan berhenti sebelum disiapkan",
        slot.name()
    );
    let stage = checked_staging_path(hub, stage)?;
    let commit = stage
        .file_name()
        .and_then(OsStr::to_str)
        .and_then(|name| name.split_once('-'))
        .map(|(commit, _)| commit)
        .context("nama folder staging harus diawali SHA commit")?;
    check_commit(commit)?;
    let stage_dist = stage.join("dist");
    let stage_exe = stage.join(EXE);
    require_files(&stage, &[EXE, "dist/index.html"])?;

    let dir = slot.dir(hub);
    require_files(&dir, &[CONFIG])?;
    let scratch = prepare_scratch(&dir)?;
    let result = (|| {
        let next_dist = scratch.join("dist");
        fs::create_dir_all(next_dist.join("assets"))?;
        import_assets(&slot.other().dir(hub).join(DIST), &next_dist.join("assets"))?;
        copy_web(&stage_dist, &next_dist)?;
        fs::copy(stage_exe, scratch.join(EXE)).context("gagal menyalin binary dari staging")?;
        promote_prepare(&dir, &scratch, commit)
    })();
    let cleanup = fs::remove_dir_all(scratch);
    result?;
    cleanup.context("gagal membersihkan folder sementara prepare")?;
    println!("slot {} siap", slot.label());
    Ok(())
}

fn prepare_scratch(dir: &Path) -> Result<PathBuf> {
    // Proses Robocopy yatim hanya bisa menulis ke folder percobaannya sendiri.
    let scratch = dir.join(format!("siapkan-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&scratch)?;
    Ok(scratch)
}

fn promote_prepare(dir: &Path, scratch: &Path, commit: &str) -> Result<()> {
    require_files(scratch, &[EXE, "dist/index.html"])?;
    // Selama pertukaran ini, slot tidak boleh dinyalakan lewat slot pindah.
    let preparing = dir.join(PREPARING);
    fs::write(&preparing, [])?;
    let dist = dir.join(DIST);
    fs::create_dir_all(dir.join("web"))?;
    if dist.try_exists()? {
        fs::remove_dir_all(&dist)?;
    }
    fs::rename(scratch.join("dist"), dist)?;
    fs::rename(scratch.join(EXE), dir.join(EXE))?;
    fs::write(dir.join(BUILD_COMMIT), commit)?;
    remove_file(&preparing)?;
    Ok(())
}

fn check_commit(commit: &str) -> Result<()> {
    anyhow::ensure!(
        matches!(commit.len(), 40 | 64) && commit.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "pakai SHA commit lengkap dari git rev-parse HEAD"
    );
    Ok(())
}

fn build_commit(dir: &Path, legacy: Option<&str>, allow_unknown: bool) -> Result<String> {
    let commit = match fs::read_to_string(dir.join(BUILD_COMMIT)) {
        Ok(commit) => {
            let commit = commit.trim();
            anyhow::ensure!(
                legacy.is_none_or(|legacy| legacy.eq_ignore_ascii_case(commit)),
                "--commit berbeda dari build-commit.txt"
            );
            commit.to_owned()
        }
        Err(error)
            if error.kind() == std::io::ErrorKind::NotFound
                && legacy.is_none()
                && allow_unknown =>
        {
            return Ok("tidak-tercatat".into());
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => legacy
            .context("commit binary belum tercatat. Isi slot pindah dengan --commit SHA")?
            .to_owned(),
        Err(error) => return Err(error).context("gagal membaca commit slot"),
    };
    check_commit(&commit)?;
    Ok(commit)
}

fn require_files(dir: &Path, files: &[&str]) -> Result<()> {
    for file in files {
        anyhow::ensure!(
            dir.join(file).is_file(),
            "{} belum lengkap: {file} tidak ada",
            dir.display()
        );
    }
    Ok(())
}

fn copy_web(from: &Path, to: &Path) -> Result<()> {
    let code = robocopy(from, to, &["/E", "/XJ", "/R:2", "/W:2"])?;
    anyhow::ensure!(
        code < 8,
        "gagal menyalin web dari {} (Robocopy {code})",
        from.display()
    );
    Ok(())
}

fn import_assets(active_dist: &Path, target: &Path) -> Result<()> {
    let assets = active_dist.join("assets");
    if !assets.try_exists()? {
        return Ok(());
    }
    copy_web(&assets, target)?;
    if let Some(keep) = build_assets(active_dist)? {
        let cutoff = SystemTime::now() - Duration::from_secs(7 * 24 * 3600);
        prune_assets(target, target, &keep, cutoff)?;
    }
    Ok(())
}

fn build_assets(dist: &Path) -> Result<Option<HashSet<String>>> {
    match fs::read_to_string(dist.join("build-assets.txt")) {
        Ok(text) => Ok(Some(
            text.trim_start_matches('\u{feff}')
                .lines()
                .filter(|line| !line.trim().is_empty())
                .map(asset_key)
                .collect(),
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).context("gagal membaca daftar asset build"),
    }
}

fn carry_rollback_assets(active_dist: &Path, target_dist: &Path) -> Result<()> {
    if !active_dist.join("assets").try_exists()? {
        return Ok(());
    }
    // Saring asset di folder sementara agar retensi tidak menyentuh build tujuan.
    let staging = target_dist.with_file_name(format!("assets.pindah-{}", uuid::Uuid::new_v4()));
    fs::create_dir(&staging)?;
    let copied = (|| {
        let protected = build_assets(target_dist)?.unwrap_or_default();
        import_assets(active_dist, &staging)?;
        merge_rollback_assets(
            &staging,
            &target_dist.join("assets"),
            &target_dist.join(".aset-pindah"),
            &protected,
            Path::new(""),
        )
    })();
    let cleanup = fs::remove_dir_all(staging);
    copied?;
    cleanup.context("gagal membersihkan salinan sementara asset rollback")
}

fn merge_rollback_assets(
    source: &Path,
    target: &Path,
    carried: &Path,
    protected: &HashSet<String>,
    dir: &Path,
) -> Result<()> {
    for entry in fs::read_dir(source.join(dir))? {
        let entry = entry?;
        let path = dir.join(entry.file_name());
        let ty = entry.file_type()?;
        if ty.is_dir() {
            merge_rollback_assets(source, target, carried, protected, &path)?;
        } else if ty.is_file() {
            let dest = target.join(&path);
            let marker = carried.join(&path);
            let replace = match fs::symlink_metadata(&dest) {
                Ok(metadata) => {
                    if protected.contains(&asset_key(&path.to_string_lossy())) || !marker.is_file()
                    {
                        continue;
                    }
                    if metadata.is_file() && metadata.len() == entry.metadata()?.len() {
                        continue;
                    }
                    anyhow::ensure!(metadata.is_file(), "{} bukan file asset", dest.display());
                    true
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
                Err(error) => return Err(error.into()),
            };
            publish_asset(&entry.path(), &dest, replace)?;
            // Hanya catat file yang sudah dipublikasikan utuh oleh perintah ini.
            fs::create_dir_all(marker.parent().context("folder penanda asset tidak ada")?)?;
            fs::write(marker, [])?;
        }
    }
    Ok(())
}

fn publish_asset(source: &Path, dest: &Path, replace: bool) -> Result<()> {
    let dir = dest.parent().context("folder tujuan asset tidak ada")?;
    fs::create_dir_all(dir)?;
    let temp = dir.join(format!(".aset-pindah-{}.tmp", uuid::Uuid::new_v4()));
    let result = (|| -> Result<()> {
        let mut input = fs::File::open(source)?;
        let metadata = input.metadata()?;
        let mut output = fs::File::options()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        let size = std::io::copy(&mut input, &mut output)?;
        anyhow::ensure!(
            size == metadata.len(),
            "salinan asset {} tidak lengkap",
            source.display()
        );
        output.set_modified(metadata.modified()?)?;
        output.sync_all()?;
        drop(output);
        if replace {
            fs::rename(&temp, dest)?;
        } else {
            publish_new_file(&temp, dest)?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = remove_file(&temp);
    }
    result
}

fn asset_key(path: &str) -> String {
    path.trim().replace('\\', "/").to_lowercase()
}

fn prune_assets(root: &Path, dir: &Path, keep: &HashSet<String>, cutoff: SystemTime) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let path = entry.path();
        if ty.is_dir() {
            prune_assets(root, &path, keep, cutoff)?;
        } else if ty.is_file() && entry.metadata()?.modified()? < cutoff {
            let relative = path.strip_prefix(root)?;
            if !keep.contains(&asset_key(&relative.to_string_lossy())) {
                remove_file(&path)?;
            }
        }
    }
    Ok(())
}

#[derive(Deserialize)]
struct BridgeHealth {
    jembatan: Option<u32>,
}

async fn bridge_count(client: &Client, slot: Slot) -> Option<u32> {
    let response = health(client, slot).await?;
    Some(
        response
            .json::<BridgeHealth>()
            .await
            .ok()?
            .jembatan
            .unwrap_or(0),
    )
}

async fn wait_for_bridge(client: &Client, slot: Slot) {
    let deadline = Instant::now() + Duration::from_secs(200);
    let mut missed = 0;
    while Instant::now() < deadline {
        match bridge_count(client, slot).await {
            Some(0) => return,
            Some(count) => {
                missed = 0;
                println!("menunggu {count} permintaan GLPI di slot {}", slot.label());
            }
            None => {
                missed += 1;
                if missed == 5 {
                    return;
                }
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    println!(
        "slot {} masih punya permintaan GLPI, kiriman yang belum selesai akan menunggu",
        slot.label()
    );
}

async fn wait_started_and_healthy(
    state: impl Fn() -> Result<ServiceState>,
    probe: impl AsyncFn() -> bool,
) -> Result<()> {
    let deadline = tokio::time::Instant::now() + SERVICE_START_TIMEOUT;
    loop {
        match state()? {
            ServiceState::Running => break,
            ServiceState::StartPending => anyhow::ensure!(
                tokio::time::Instant::now() < deadline,
                "service masih START_PENDING setelah 5 menit"
            ),
            state => anyhow::bail!("service gagal mencapai RUNNING (status {state:?})"),
        }
        tokio::time::sleep(POLL).await;
    }
    wait_healthy(probe, state).await
}

async fn wait_healthy(
    probe: impl AsyncFn() -> bool,
    state: impl Fn() -> Result<ServiceState>,
) -> Result<()> {
    let deadline = tokio::time::Instant::now() + HEALTH_TIMEOUT;
    while !probe().await {
        anyhow::ensure!(
            tokio::time::Instant::now() < deadline && state()? != ServiceState::Stopped,
            "service berhenti atau belum sehat setelah 120 detik"
        );
        tokio::time::sleep(POLL).await;
    }
    Ok(())
}

fn hold_bridge(dir: &Path) -> Result<()> {
    fs::File::create(dir.join(HOLD))?.set_modified(SystemTime::now())?;
    Ok(())
}

fn record_switch_backup(
    hub: &Path,
    from: Option<Slot>,
    candidate: Slot,
    new_dir: &Path,
    commit: String,
) -> Result<Attempt> {
    let dir = hub.join("backup");
    fs::create_dir_all(&dir)?;
    let snapshot = dir.join(super::snapshot_name());
    publish_snapshot(&snapshot, |partial| slot_snapshot(new_dir, partial))
        .context("backup sebelum pindah slot gagal")?;
    let user_version = crate::snapshot_schema_version(&snapshot)?;
    let attempt = Attempt {
        from,
        candidate,
        commit,
        snapshot,
        user_version,
    };
    attempt.log(hub, None)?;
    Ok(attempt)
}

fn require_prepared(dir: &Path, slot: Slot) -> Result<()> {
    anyhow::ensure!(
        !dir.join(PREPARING).try_exists()?,
        "slot {} belum selesai disiapkan ({PREPARING})",
        slot.label()
    );
    Ok(())
}

fn abandon_candidate(
    new_dir: &Path,
    old_dir: &Path,
    stop: impl FnOnce() -> Result<()>,
    set_manual: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let stopped = stop();
    let manual = set_manual();
    let _ = remove_file(&old_dir.join(HOLD));
    let _ = remove_file(&new_dir.join(HOLD));
    stopped.and(manual)
}

async fn switch(
    hub: &Path,
    slot: Slot,
    legacy_commit: Option<&str>,
    client: &Client,
    kind: SwitchKind,
) -> Result<()> {
    let new_dir = slot.dir(hub);
    let old_slot = slot.other();
    let old_dir = old_slot.dir(hub);
    require_prepared(&new_dir, slot)?;
    require_files(&new_dir, &[EXE, CONFIG, "web/dist/index.html"])?;

    let access = ServiceAccess::QUERY_STATUS
        | ServiceAccess::QUERY_CONFIG
        | ServiceAccess::START
        | ServiceAccess::STOP;
    let new = slot.require_service(access)?;
    let old = old_slot.require_service(ServiceAccess::QUERY_STATUS | ServiceAccess::STOP)?;
    let mut state = new.query_status()?.current_state;
    if kind == SwitchKind::Aktifkan {
        if state == ServiceState::StopPending {
            println!(
                "{} masih STOP_PENDING. Jika macet, cek PID dengan slot status dan tangani lewat RDP",
                slot.name()
            );
        }
        while state == ServiceState::StopPending {
            tokio::time::sleep(POLL).await;
            state = new.query_status()?.current_state;
        }
    } else {
        anyhow::ensure!(
            state == ServiceState::Stopped,
            "{} harus berhenti sebelum pindah",
            slot.name()
        );
    }
    let old_running = old.query_status()?.current_state == ServiceState::Running;
    let commit = build_commit(&new_dir, legacy_commit, kind == SwitchKind::Aktifkan)?;
    if kind != SwitchKind::Deploy && old_running {
        carry_rollback_assets(&old_dir.join(DIST), &new_dir.join(DIST))?;
    }
    let attempt =
        record_switch_backup(hub, old_running.then_some(old_slot), slot, &new_dir, commit)?;
    let result = cutover(&new, &old, slot, &new_dir, &old_dir, client, kind).await;
    attempt.finish(hub, result)?;
    // Hanya sesudah perpindahan berhasil, supaya percobaan yang gagal (misalnya kembali ke versi
    // lama) tidak menghapus snapshot yang masih dibutuhkan. Gagal membersihkan tidak fatal.
    match backup::prune_switch_snapshots(&hub.join("backup"), &attempt.snapshot, SystemTime::now())
    {
        Ok(0) => {}
        Ok(removed) => println!(
            "{removed} snapshot pra-pindah di atas {} hari dihapus",
            backup::SWITCH_KEEP_DAYS
        ),
        Err(error) => println!("snapshot pra-pindah lama belum dibersihkan: {error:#}"),
    }
    println!(
        "aktif: slot {} ({}, port {})",
        slot.label(),
        slot.name(),
        slot.port()
    );
    Ok(())
}

async fn cutover(
    new: &Service,
    old: &Service,
    slot: Slot,
    new_dir: &Path,
    old_dir: &Path,
    client: &Client,
    kind: SwitchKind,
) -> Result<()> {
    let old_slot = slot.other();
    let _ = remove_file(&new_dir.join(DRAIN));
    hold_bridge(new_dir)?;
    if old.query_status()?.current_state == ServiceState::Running {
        hold_bridge(old_dir)?;
        wait_for_bridge(client, old_slot).await;
    }

    let started = async {
        let state = new.query_status()?.current_state;
        if !matches!(state, ServiceState::Running | ServiceState::StartPending) {
            if kind == SwitchKind::Aktifkan
                && service::slot_start_type(new)? == SlotStartType::Disabled
            {
                service::set_slot_start_type(slot.name(), SlotStartType::Demand)?;
            }
            new.start::<&OsStr>(&[])?;
        }
        wait_started_and_healthy(
            || Ok(new.query_status()?.current_state),
            async || healthy(client, slot).await,
        )
        .await
    }
    .await;
    if let Err(error) = started {
        let cleanup = abandon_candidate(
            new_dir,
            old_dir,
            || service::stop_and_wait(new, Some(Duration::from_secs(300))),
            || service::set_slot_start_type(slot.name(), SlotStartType::Demand),
        );
        let error = error.context(format!(
            "slot {} tidak sehat. Lihat {}",
            slot.label(),
            new_dir.join("logs/rag-hub.log").display()
        ));
        return match cleanup {
            Ok(()) => Err(error),
            Err(cleanup) => Err(error.context(format!(
                "gagal menghentikan kandidat atau mengatur startup manual ({cleanup:#})"
            ))),
        };
    }

    println!("slot {} sehat di port {}", slot.label(), slot.port());
    service::set_slot_start_type(slot.name(), SlotStartType::DelayedAuto)?;
    service::set_slot_start_type(old_slot.name(), SlotStartType::Demand)?;

    let old_state = old.query_status()?.current_state;
    if old_state == ServiceState::Running
        || (kind == SwitchKind::Aktifkan && old_state != ServiceState::Stopped)
    {
        fs::write(old_dir.join(DRAIN), [])?;
        tokio::time::sleep(DRAIN_WAIT).await;
        hold_bridge(new_dir)?;
        service::stop_and_wait(old, None)?;
        println!("slot {} dimatikan", old_slot.label());
    }
    for marker in [old_dir.join(DRAIN), old_dir.join(HOLD), new_dir.join(HOLD)] {
        let _ = remove_file(&marker);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ServiceState::{Running, StartPending, Stopped};
    use std::cell::Cell;

    #[tokio::test(start_paused = true)]
    async fn slow_scm_start_gets_its_own_health_window() {
        let clock = tokio::time::Instant::now;
        let running_at = clock() + HEALTH_TIMEOUT + Duration::from_secs(30);
        let healthy_at = running_at + Duration::from_secs(100);
        let first_probe = Cell::new(None);
        wait_started_and_healthy(
            || {
                Ok(if clock() < running_at {
                    StartPending
                } else {
                    Running
                })
            },
            async || {
                if first_probe.get().is_none() {
                    first_probe.set(Some(clock()));
                }
                clock() >= healthy_at
            },
        )
        .await
        .unwrap();
        assert!((running_at..running_at + POLL * 2).contains(&first_probe.get().unwrap()));
        assert!((healthy_at..healthy_at + POLL * 2).contains(&clock()));
    }

    #[tokio::test(start_paused = true)]
    async fn startup_accepts_the_first_healthy_response_and_rejects_a_stopped_candidate() {
        let probes = Cell::new(0);
        let state_queries = Cell::new(0);
        wait_healthy(
            async || {
                probes.set(probes.get() + 1);
                probes.get() == 2
            },
            || {
                state_queries.set(state_queries.get() + 1);
                Ok(StartPending)
            },
        )
        .await
        .unwrap();
        assert_eq!(probes.get(), 2);
        assert_eq!(state_queries.get(), 1);
        assert!(wait_healthy(async || false, || Ok(Stopped)).await.is_err());
    }

    #[test]
    fn unhappy_start_clears_holds_and_restores_manual_start_only_on_the_candidate() {
        let hub = std::env::temp_dir().join(format!("app-start-gagal-{}", uuid::Uuid::new_v4()));
        let old = Slot::A.dir(&hub);
        let candidate = Slot::B.dir(&hub);
        for dir in [&old, &candidate] {
            fs::create_dir_all(dir).unwrap();
            hold_bridge(dir).unwrap();
        }
        fs::write(old.join(DRAIN), "penanda lama").unwrap();
        let stopped = Cell::new(false);
        let manual = Cell::new(false);
        let result = abandon_candidate(
            &candidate,
            &old,
            || {
                stopped.set(true);
                anyhow::bail!("service belum berhenti")
            },
            || {
                assert!(stopped.get());
                manual.set(true);
                Ok(())
            },
        );
        assert!(result.is_err());
        assert!(manual.get());
        assert!(!old.join(HOLD).exists());
        assert!(!candidate.join(HOLD).exists());
        assert_eq!(fs::read_to_string(old.join(DRAIN)).unwrap(), "penanda lama");
        fs::remove_dir_all(hub).unwrap();
    }

    #[test]
    fn unfinished_build_is_rejected_before_activation() {
        let dir = std::env::temp_dir().join(format!("app-persiapan-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join(PREPARING), []).unwrap();
        let error = require_prepared(&dir, Slot::A).unwrap_err();
        assert!(error.to_string().contains(PREPARING));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn prepare_promotes_only_the_completed_attempt() {
        let dir = std::env::temp_dir().join(format!("app-prepare-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let stale = prepare_scratch(&dir).unwrap();
        let current = prepare_scratch(&dir).unwrap();
        assert_ne!(stale, current);
        for scratch in [&stale, &current] {
            fs::create_dir(scratch.join("dist")).unwrap();
        }
        fs::write(current.join("dist/index.html"), "build baru").unwrap();
        assert!(promote_prepare(&dir, &current, "commit-baru").is_err());
        assert!(!dir.join(PREPARING).exists());

        fs::write(current.join(EXE), "binary baru").unwrap();
        promote_prepare(&dir, &current, "commit-baru").unwrap();
        fs::write(stale.join("dist/index.html"), "output Robocopy lama").unwrap();
        fs::write(stale.join(EXE), "binary lama").unwrap();
        assert_eq!(
            fs::read_to_string(dir.join(DIST).join("index.html")).unwrap(),
            "build baru"
        );
        assert_eq!(fs::read_to_string(dir.join(EXE)).unwrap(), "binary baru");
        assert_eq!(
            fs::read_to_string(dir.join(BUILD_COMMIT)).unwrap(),
            "commit-baru"
        );
        assert!(!dir.join(PREPARING).exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rollback_carries_active_assets_without_overwriting_the_target_build() {
        let hub = std::env::temp_dir().join(format!("app-asset-pindah-{}", uuid::Uuid::new_v4()));
        let active = hub.join("active/dist");
        let target = hub.join("target/dist");
        for dist in [&active, &target] {
            fs::create_dir_all(dist.join("assets/nested")).unwrap();
        }
        let now = SystemTime::now();
        let old = now - Duration::from_secs(8 * 24 * 3600);
        fs::write(active.join("build-assets.txt"), "nested/active.js\n").unwrap();
        fs::write(target.join("build-assets.txt"), "target.js\n").unwrap();
        fs::write(target.join("index.html"), "halaman target").unwrap();
        for path in ["nested/active.js", "pensiun.js"] {
            let file = active.join("assets").join(path);
            fs::write(&file, "asset aktif").unwrap();
            fs::File::options()
                .write(true)
                .open(file)
                .unwrap()
                .set_modified(old)
                .unwrap();
        }
        let target_only = target.join("assets/target.js");
        fs::write(&target_only, "asset target").unwrap();
        fs::File::options()
            .write(true)
            .open(&target_only)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let earlier = now - Duration::from_secs(60);
        for (name, source_time, target_time) in [
            ("same.js", now, now),
            ("older.js", earlier, now),
            ("newer.js", now, earlier),
        ] {
            for (dist, content, modified) in [
                (&active, "sumber seharusnya dilewati", source_time),
                (&target, "isi target", target_time),
            ] {
                let path = dist.join("assets/nested").join(name);
                fs::write(&path, content).unwrap();
                fs::File::options()
                    .write(true)
                    .open(path)
                    .unwrap()
                    .set_modified(modified)
                    .unwrap();
            }
        }
        carry_rollback_assets(&active, &target).unwrap();
        let carried = target.join("assets/nested/active.js");
        assert!(target.join(".aset-pindah/nested/active.js").is_file());
        fs::write(&carried, "terpo").unwrap();
        carry_rollback_assets(&active, &target).unwrap();
        assert_eq!(
            fs::read_to_string(target.join("assets/nested/active.js")).unwrap(),
            "asset aktif"
        );
        assert!(!target.join("assets/pensiun.js").exists());
        for name in ["same.js", "older.js", "newer.js"] {
            assert_eq!(
                fs::read_to_string(target.join("assets/nested").join(name)).unwrap(),
                "isi target"
            );
        }
        assert_eq!(fs::read_to_string(target_only).unwrap(), "asset target");
        assert_eq!(
            fs::read_to_string(target.join("build-assets.txt")).unwrap(),
            "target.js\n"
        );
        assert_eq!(
            fs::read_to_string(target.join("index.html")).unwrap(),
            "halaman target"
        );
        fs::remove_dir_all(hub).unwrap();
    }

    #[test]
    fn idle_requires_installed_stable_services() {
        assert_eq!(idle_slot(Some(Running), Some(Stopped)).unwrap(), Slot::B);
        assert_eq!(idle_slot(Some(Stopped), Some(Running)).unwrap(), Slot::A);
        assert_eq!(idle_slot(Some(Stopped), Some(Stopped)).unwrap(), Slot::A);
        assert!(idle_slot(Some(Running), Some(Running)).is_err());
        assert!(idle_slot(Some(Stopped), Some(StartPending)).is_err());
        assert!(idle_slot(Some(Stopped), None).is_err());
        assert!(idle_slot(Some(Running), Some(ServiceState::StopPending)).is_err());
    }

    #[test]
    fn staging_copier_receives_an_ordinary_drive_letter_path() {
        let hub = std::env::temp_dir().join(format!("app-stage-{}", rand::random::<u64>()));
        let stage = hub.join("deploy/build uji");
        let outside = hub.join("bukan staging");
        fs::create_dir_all(stage.join("dist")).unwrap();
        fs::create_dir(&outside).unwrap();
        fs::write(stage.join("dist/index.html"), "uji").unwrap();
        let source = checked_staging_path(&hub, &stage.canonicalize().unwrap())
            .unwrap()
            .join("dist");
        assert!(matches!(
            source.components().next(),
            Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_))
        ));
        let copied = hub.join("hasil");
        copy_web(&source, &copied).unwrap();
        assert_eq!(
            fs::read_to_string(copied.join("index.html")).unwrap(),
            "uji"
        );
        assert!(checked_staging_path(&hub, &outside).is_err());
        fs::remove_dir_all(hub).unwrap();
    }

    #[test]
    fn config_changes_only_top_level_slot_settings() {
        let input: toml::Table = toml::from_str(
            "bind = '127.0.0.1:8000'\nweb_dir = 'web'\ndata_dir = 'data'\n[extra]\nbind = 'lain'\n",
        )
        .unwrap();
        for (slot, bind) in [(Slot::A, "127.0.0.1:8100"), (Slot::B, "127.0.0.1:8101")] {
            let config: toml::Table = toml::from_str(&slot_config(&input, slot).unwrap()).unwrap();
            assert_eq!(config["bind"].as_str(), Some(bind));
            assert_eq!(config["data_dir"].as_str(), Some("../data"));
            assert_eq!(config["web_dir"].as_str(), Some(DIST));
            assert_eq!(config["shutdown_grace_secs"].as_integer(), Some(120));
            assert_eq!(config["extra"]["bind"].as_str(), Some("lain"));
        }
        assert!(slot_config(&toml::Table::new(), Slot::A).is_err());
    }

    #[test]
    fn old_nested_assets_in_manifest_are_kept_case_insensitively() {
        let dir = std::env::temp_dir().join(format!("app-assets-{}", rand::random::<u64>()));
        fs::create_dir_all(dir.join("paket")).unwrap();
        let keep = HashSet::from([asset_key("  PAKET\\aktif.JS  ")]);
        let now = SystemTime::now();
        let cutoff = now - Duration::from_secs(7 * 86400);
        for (file, mtime) in [
            ("paket/aktif.js", cutoff - Duration::from_secs(60)),
            ("paket/pensiun.js", cutoff - Duration::from_secs(60)),
            ("baru.js", now),
        ] {
            fs::File::create(dir.join(file))
                .unwrap()
                .set_modified(mtime)
                .unwrap();
        }
        prune_assets(&dir, &dir, &keep, cutoff).unwrap();
        assert!(dir.join("paket/aktif.js").is_file());
        assert!(dir.join("baru.js").is_file());
        assert!(!dir.join("paket/pensiun.js").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
