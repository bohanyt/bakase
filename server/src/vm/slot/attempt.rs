use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::Result;

use super::Slot;

pub(super) struct Attempt {
    pub from: Option<Slot>,
    pub candidate: Slot,
    pub commit: String,
    pub snapshot: PathBuf,
    pub user_version: i64,
}

impl Attempt {
    pub fn log(&self, hub: &Path, succeeded: Option<bool>) -> Result<()> {
        let status = match succeeded {
            None => "mulai",
            Some(true) => "ok",
            Some(false) => "gagal",
        };
        let line = format!(
            "{status} {} -> {} commit={} user_version={} snapshot={}",
            self.from.map_or("-", Slot::label),
            self.candidate.label(),
            self.commit,
            self.user_version,
            self.snapshot.display()
        );
        let mut log = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(hub.join("backup/perpindahan.log"))?;
        writeln!(log, "{line}")?;
        log.sync_data()?;
        println!("{line}");
        Ok(())
    }

    pub fn finish(&self, hub: &Path, result: Result<()>) -> Result<()> {
        let logged = self.log(hub, Some(result.is_ok()));
        match (result, logged) {
            (Err(error), Err(log_error)) => {
                Err(error.context(format!("hasil pindah gagal dicatat ({log_error:#})")))
            }
            (result, logged) => result.and(logged),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_switch_records_the_exact_snapshot_commit_and_schema() {
        let hub = std::env::temp_dir().join(format!("app-perpindahan-{}", uuid::Uuid::new_v4()));
        let data = hub.join("data");
        fs::create_dir_all(&data).unwrap();
        let db = rusqlite::Connection::open(data.join("rag-hub.sqlite")).unwrap();
        db.pragma_update(None, "user_version", 17).unwrap();
        drop(db);
        let snapshot = hub.join("backup/uji.sqlite");
        crate::backup_db(&data, &snapshot).unwrap();
        let user_version = crate::snapshot_schema_version(&snapshot).unwrap();
        assert_eq!(user_version, 17);

        let commit = "ab".repeat(20);
        let attempt = Attempt {
            from: Some(Slot::A),
            candidate: Slot::B,
            commit: commit.clone(),
            snapshot: snapshot.clone(),
            user_version,
        };
        attempt.log(&hub, None).unwrap();
        assert!(
            attempt
                .finish(&hub, Err(anyhow::anyhow!("slot B tidak sehat")))
                .is_err()
        );
        let log = fs::read_to_string(hub.join("backup/perpindahan.log")).unwrap();
        let lines: Vec<_> = log.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("mulai A -> B"));
        assert!(lines[1].starts_with("gagal A -> B"));
        assert!(lines.iter().all(|line| {
            line.contains(&commit)
                && line.contains("user_version=17")
                && line.ends_with(&*snapshot.to_string_lossy())
        }));
        fs::remove_dir_all(hub).unwrap();
    }
}
