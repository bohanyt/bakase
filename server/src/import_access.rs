use crate::{access, acl, archive, auth, config::Config, db::Db, microsoft};
use anyhow::{Result, anyhow, bail, ensure};
use rusqlite::{OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[derive(Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Export {
    expected_users: usize,
    users: Vec<ExportUser>,
}

#[derive(Clone, Deserialize)]
struct ExportUser {
    id: String,
    email: String,
    apps: Vec<String>,
    banned: bool,
}

#[derive(Default)]
struct Entry {
    spellings: BTreeSet<String>,
    apps: BTreeSet<String>,
    banned: bool,
    big_five: bool,
    archive_user_ids: BTreeSet<String>,
}

#[derive(Default, Clone, Copy)]
struct Options {
    apply: bool,
    revoke_absent: bool,
    confirm: bool,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
struct Counts {
    matched: usize,
    unmatched: usize,
    changed: usize,
    case_duplicates: usize,
    ignored_emails: usize,
    unknown_apps: usize,
    big_five: usize,
    big_five_unmatched: usize,
    big_five_owner_changes: usize,
    banned: usize,
    linked: usize,
    absent: usize,
    absent_with_access: usize,
    losing_access: usize,
    stale: usize,
    areas: BTreeMap<String, AreaChanges>,
}

#[derive(Debug, Default, PartialEq, Eq, Serialize)]
struct AreaChanges {
    linked_gain: usize,
    linked_loss: usize,
    unlinked_gain: usize,
    unlinked_loss: usize,
}

impl Counts {
    fn needs_confirmation(&self) -> bool {
        self.matched + self.unmatched == 0 || self.losing_access > self.linked / 2
    }

    fn record(&mut self, old: &[String], new: &[String], linked: bool) {
        for (department, gain) in old
            .iter()
            .map(|d| (d, false))
            .chain(new.iter().map(|d| (d, true)))
        {
            let other = if gain { old } else { new };
            if !other.iter().any(|d| d.eq_ignore_ascii_case(department)) {
                let area = self.areas.entry(department.clone()).or_default();
                match (linked, gain) {
                    (true, true) => area.linked_gain += 1,
                    (true, false) => area.linked_loss += 1,
                    (false, true) => area.unlinked_gain += 1,
                    (false, false) => area.unlinked_loss += 1,
                }
            }
        }
    }
}

const BIG_FIVE_APP: &str = "REPORTS_APP";

const HELP: &str = "Pakai impor-akses <file.json> --peta APLIKASI=DEPARTEMEN [--peta ...] [--terapkan --hasil-simulasi KODE] [--cabut-yang-absen] [--konfirmasi-impor] [--config <file>].";

pub(crate) async fn cli(args: &[String]) -> Result<Option<String>> {
    let Some((file, flags)) = args.split_first() else {
        bail!("{HELP}");
    };
    if matches!(file.as_str(), "--help" | "-h") {
        println!("{HELP}");
        return Ok(None);
    }
    ensure!(!file.starts_with('-'), "{HELP}");
    let mut args = flags.iter();
    let mut config = None;
    let mut pairs = Vec::new();
    let mut options = Options::default();
    let mut receipt = None;
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--terapkan" => options.apply = true,
            "--cabut-yang-absen" => options.revoke_absent = true,
            "--konfirmasi-impor" => options.confirm = true,
            "--hasil-simulasi" if receipt.is_none() => {
                receipt = Some(args.next().ok_or_else(|| anyhow!("{HELP}"))?.clone());
            }
            "--config" if config.is_none() => {
                config = Some(PathBuf::from(args.next().ok_or_else(|| anyhow!("{HELP}"))?));
            }
            "--peta" => pairs.push(args.next().ok_or_else(|| anyhow!("{HELP}"))?),
            _ => bail!("{HELP}"),
        }
    }
    ensure!(
        !pairs.is_empty() && options.apply == receipt.is_some(),
        "{HELP}"
    );
    let config = config.unwrap_or_else(|| "config.toml".into());
    let cfg = Config::load(&config)
        .map_err(|_| anyhow!("Config impor gagal dibaca atau tidak valid."))?;
    let mut mapping = BTreeMap::new();
    for pair in pairs {
        let (app, department) = pair.split_once('=').ok_or_else(|| anyhow!("{HELP}"))?;
        let app = app.trim();
        ensure!(!app.is_empty(), "{HELP}");
        let department = if app == BIG_FIVE_APP || acl::is_big_five(department) {
            ensure!(
                app == BIG_FIVE_APP && acl::is_big_five(department),
                "REPORTS_APP harus dipetakan ke Big Five."
            );
            acl::BIG_FIVE.to_string()
        } else {
            auth::canonical_department(department, &cfg.auth.departments)
                .map_err(|_| anyhow!("Departemen pada peta harus tercantum di config."))?
        };
        if let Some(previous) = mapping.insert(app.to_string(), department.clone()) {
            ensure!(
                previous == department,
                "Satu aplikasi dipetakan ke dua departemen."
            );
        }
    }
    let bytes = std::fs::read(file).map_err(|_| anyhow!("File impor tidak bisa dibaca."))?;
    let export: Export =
        serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
            .map_err(|_| anyhow!("Format JSON akses tidak valid."))?;
    // Validasi konflik sebelum membuka database atau membuat cadangan.
    normalized_entries(&export, &cfg.auth.email_domain, &mut Counts::default())?;
    ensure!(
        cfg.data_dir.join("rag-hub.sqlite").is_file(),
        "Database impor belum ada."
    );
    let db = if options.apply {
        Db::open_existing(&cfg.data_dir)
    } else {
        Db::open_read_only(&cfg.data_dir)
    }
    .map_err(|_| anyhow!("Database impor gagal dibuka."))?;
    let (counts, code) = db
        .call(move |c| {
            let tx = c.transaction()?;
            let plan = plan(&tx, export, &cfg.auth.email_domain, &mapping, options)?;
            let code = receipt_code(
                &bytes,
                &std::fs::canonicalize(&cfg.data_dir)?,
                &cfg.auth.email_domain,
                &mapping,
                options.revoke_absent,
                &plan,
            )?;
            if options.apply && receipt.as_deref() != Some(&code) {
                return Ok((plan.counts, None));
            }
            if options.apply && (options.confirm || !plan.counts.needs_confirmation()) {
                let dest = cfg.data_dir.join("backup").join(format!(
                    "impor-akses-{}-{}.sqlite",
                    crate::db::now_millis(),
                    hex::encode(rand::random::<[u8; 8]>()),
                ));
                crate::backup_db(&cfg.data_dir, &dest).map_err(|_| {
                    anyhow!("Cadangan SQLite gagal dibuat atau tidak lolos pemeriksaan.")
                })?;
                plan.apply(&tx)?;
                tx.commit()?;
            }
            Ok((plan.counts, Some(code)))
        })
        .await?;

    println!(
        "cocok={} tidak_cocok={} berubah={} email_dobel_beda_huruf={} email_diabaikan={} aplikasi_tidak_dipetakan={} big_five={} big_five_tanpa_email_utama={} big_five_perubahan_pemilik={} banned={} tertaut={} absen={} absen_berakses={} kehilangan_akses={} impor_usang={}",
        counts.matched,
        counts.unmatched,
        counts.changed,
        counts.case_duplicates,
        counts.ignored_emails,
        counts.unknown_apps,
        counts.big_five,
        counts.big_five_unmatched,
        counts.big_five_owner_changes,
        counts.banned,
        counts.linked,
        counts.absent,
        counts.absent_with_access,
        counts.losing_access,
        counts.stale,
    );
    for (name, changes) in &counts.areas {
        println!(
            "{name}: tertaut_tambah={} tertaut_cabut={} belum_tertaut_tambah={} belum_tertaut_cabut={}",
            changes.linked_gain, changes.linked_loss, changes.unlinked_gain, changes.unlinked_loss,
        );
    }
    let code =
        code.ok_or_else(|| anyhow!("Hasil simulasi tidak cocok. Jalankan simulasi baru."))?;
    if !options.apply {
        println!("hasil_simulasi={code}");
    }
    ensure!(
        !options.apply || options.confirm || !counts.needs_confirmation(),
        "Impor ditolak. Periksa ringkasan sebelum memakai --konfirmasi-impor."
    );
    Ok((!options.apply).then_some(code))
}

#[derive(Default)]
struct Desired {
    priority: u8,
    departments: Vec<String>,
    banned: bool,
    email: String,
}

#[derive(Serialize)]
struct AccountChange {
    id: i64,
    email: String,
    identity: Option<(String, String)>,
    matched_email: Option<String>,
    banned: bool,
    before: Vec<String>,
    after: Vec<String>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize)]
struct StagedAccess {
    departments: Vec<String>,
    scope: Option<BTreeSet<String>>,
}

#[derive(Serialize)]
struct GrantOwnership {
    before: Option<BTreeSet<String>>,
    after: BTreeSet<String>,
}

impl GrantOwnership {
    fn changed(&self) -> bool {
        self.before.as_ref().is_some_and(|ids| ids != &self.after)
    }
}

#[derive(Serialize)]
struct ImportPlan {
    counts: Counts,
    accounts: Vec<AccountChange>,
    staged_before: BTreeMap<String, StagedAccess>,
    staged_after: BTreeMap<String, StagedAccess>,
    bans_before: BTreeSet<String>,
    bans_after: BTreeSet<String>,
    big_five_before: BTreeSet<String>,
    big_five_after: BTreeSet<String>,
    big_five_accounts: BTreeMap<String, (i64, String, String)>,
    big_five_owners: BTreeMap<String, GrantOwnership>,
}

fn receipt_code(
    export: &[u8],
    database: &std::path::Path,
    domain: &str,
    mapping: &BTreeMap<String, String>,
    revoke_absent: bool,
    plan: &ImportPlan,
) -> Result<String> {
    let mut digest = Sha256::new();
    digest.update(Sha256::digest(export));
    digest.update(serde_json::to_vec(&(
        database,
        domain,
        mapping,
        revoke_absent,
        plan,
    ))?);
    Ok(hex::encode(digest.finalize()))
}

fn normalized_entries(
    export: &Export,
    domain: &str,
    counts: &mut Counts,
) -> Result<BTreeMap<String, Entry>> {
    let mut ids = BTreeSet::new();
    for row in &export.users {
        ensure!(
            !row.id.trim().is_empty() && ids.insert(row.id.trim()),
            "ID pengguna ARCHIVE kosong atau berulang."
        );
    }
    ensure!(
        ids.len() == export.expected_users,
        "Jumlah ID pengguna ARCHIVE tidak cocok."
    );
    let mut entries = BTreeMap::<String, Entry>::new();
    for row in &export.users {
        let Ok(email) = auth::normalize_email(&row.email, domain) else {
            counts.ignored_emails += 1;
            continue;
        };
        if email == archive::SYSTEM_EMAIL {
            counts.ignored_emails += 1;
            continue;
        }
        let entry = entries.entry(email).or_insert(Entry {
            big_five: true,
            ..Entry::default()
        });
        entry.banned |= row.banned;
        entry.big_five &= !row.banned && row.apps.iter().any(|app| app.trim() == BIG_FIVE_APP);
        entry.archive_user_ids.insert(row.id.trim().to_owned());
        entry
            .apps
            .extend(row.apps.iter().map(|app| app.trim().to_string()));
        if entry.spellings.insert(row.email.trim().to_string()) && entry.spellings.len() > 1 {
            counts.case_duplicates += 1;
        }
    }
    Ok(entries)
}

fn plan(
    tx: &Transaction<'_>,
    export: Export,
    domain: &str,
    mapping: &BTreeMap<String, String>,
    options: Options,
) -> Result<ImportPlan> {
    let mut counts = Counts::default();
    let entries = normalized_entries(&export, domain, &mut counts)?;
    let scope = mapping
        .values()
        .filter(|d| !acl::is_big_five(d))
        .cloned()
        .collect::<BTreeSet<_>>();
    let refresh_big_five = mapping.contains_key(BIG_FIVE_APP);
    let refresh_departments = !scope.is_empty();
    let scoped = |department: &str| scope.iter().any(|d| d.eq_ignore_ascii_case(department));
    for department in &scope {
        counts.areas.entry(department.clone()).or_default();
    }
    let initialized = access::initialized(tx)?;
    let aliases = Db::table_exists(tx, "microsoft_addresses")?;
    let mut primary = tx.prepare("SELECT id FROM users WHERE email = ?1")?;
    let mut alias = aliases
        .then(|| tx.prepare("SELECT user_id, is_mail FROM microsoft_addresses WHERE email = ?1"))
        .transpose()?;
    let mut big_five_accounts = BTreeMap::<String, (i64, String, String)>::new();
    if Db::table_exists(tx, "microsoft_primary_emails")? {
        let mut stmt = tx.prepare(
            "SELECT p.email, p.user_id, i.tenant_id, i.object_id
             FROM microsoft_primary_emails p JOIN microsoft_identities i ON i.user_id = p.user_id",
        )?;
        for row in stmt.query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?))))? {
            let (email, identity) = row?;
            big_five_accounts.insert(email, identity);
        }
    }
    let mut desired = BTreeMap::<i64, Desired>::new();
    let mut pending = BTreeMap::new();
    let mut bans = BTreeSet::new();
    let mut valid = BTreeSet::new();
    let mut big_five_emails = BTreeSet::new();
    let mut big_five_owners = BTreeMap::new();
    let mut previous_owners = Db::table_exists(tx, "big_five_grant_owners")?
        .then(|| tx.prepare("SELECT archive_user_ids FROM big_five_grant_owners WHERE email = ?1"))
        .transpose()?;
    for (email, entry) in entries {
        let grant_big_five = refresh_big_five && entry.big_five;
        if grant_big_five {
            big_five_emails.insert(email.clone());
        }
        let before: Option<String> = match &mut previous_owners {
            Some(stmt) => stmt.query_row([&email], |row| row.get(0)).optional()?,
            None => None,
        };
        if grant_big_five || before.is_some() {
            let ownership = GrantOwnership {
                before: before.as_deref().map(serde_json::from_str).transpose()?,
                after: entry.archive_user_ids,
            };
            counts.big_five_owner_changes += usize::from(ownership.changed());
            big_five_owners.insert(email.clone(), ownership);
        }
        if entry.banned {
            counts.banned += 1;
            bans.insert(email.clone());
        }
        if !refresh_departments && !entry.banned {
            let matched = big_five_accounts.contains_key(&email);
            counts.matched += usize::from(matched);
            counts.unmatched += usize::from(!matched);
            continue;
        }
        let by_primary: Option<i64> = primary.query_row([&email], |r| r.get(0)).optional()?;
        if by_primary == Some(archive::SYSTEM_ID) {
            counts.ignored_emails += 1;
            continue;
        }
        let by_alias: Option<(i64, bool)> = match &mut alias {
            Some(alias) => alias
                .query_row([&email], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?,
            None => None,
        };
        valid.insert(email.clone());
        let mut departments: Vec<_> = entry
            .apps
            .iter()
            .filter_map(|app| {
                let department = mapping.get(app);
                counts.unknown_apps += usize::from(department.is_none());
                department.filter(|d| !acl::is_big_five(d)).cloned()
            })
            .collect();
        if entry.banned {
            departments.clear();
        }
        access::sort_departments(&mut departments);
        let id = by_primary.or(by_alias.map(|(id, _)| id));
        if let Some(id) = id {
            counts.matched += 1;
            let priority = if by_alias == Some((id, true)) {
                3
            } else if by_primary.is_some() {
                2
            } else {
                1
            };
            let account = desired.entry(id).or_default();
            account.banned |= entry.banned;
            if priority > account.priority {
                account.priority = priority;
                account.departments = departments;
                account.email = email;
            }
        } else {
            counts.unmatched += 1;
            if refresh_departments {
                pending.insert(
                    email,
                    StagedAccess {
                        departments,
                        scope: Some(scope.clone()),
                    },
                );
            }
        }
    }

    let linked = if Db::table_exists(tx, "microsoft_identities")? {
        let mut rows =
            tx.prepare("SELECT user_id, tenant_id, object_id FROM microsoft_identities")?;
        rows.query_map([], |r| Ok((r.get::<_, i64>(0)?, (r.get(1)?, r.get(2)?))))?
            .collect::<rusqlite::Result<BTreeMap<i64, (String, String)>>>()?
    } else {
        BTreeMap::new()
    };
    counts.linked = linked.len();
    let select = if initialized {
        "SELECT departments, email FROM users_with_access WHERE id = ?1"
    } else {
        "SELECT CASE WHEN department IS NULL THEN '[]' ELSE json_array(department) END, email
         FROM users WHERE id = ?1"
    };
    let mut current = tx.prepare(select)?;
    let mut accounts = BTreeSet::new();
    if refresh_departments {
        accounts.extend(linked.keys().copied());
    }
    accounts.extend(desired.keys().copied());
    let mut losing = BTreeSet::new();
    let mut changes = Vec::new();
    for id in accounts {
        let (mut old, email) =
            current.query_row([id], |r| Ok((access::from_row(r, 0)?, r.get(1)?)))?;
        access::sort_departments(&mut old);
        let entry = desired.get(&id);
        let mut new: Vec<String> = match entry {
            Some(entry) if entry.banned => Vec::new(),
            Some(_) => old.iter().filter(|d| !scoped(d)).cloned().collect(),
            None => {
                if linked.contains_key(&id) {
                    counts.absent += 1;
                    counts.absent_with_access += usize::from(!old.is_empty());
                }
                if options.revoke_absent && linked.contains_key(&id) {
                    old.iter().filter(|d| !scoped(d)).cloned().collect()
                } else {
                    old.clone()
                }
            }
        };
        if let Some(entry) = entry.filter(|entry| !entry.banned) {
            new.extend(entry.departments.iter().cloned());
        }
        access::sort_departments(&mut new);
        counts.record(&old, &new, linked.contains_key(&id));
        if old != new {
            counts.changed += 1;
            if linked.contains_key(&id)
                && old
                    .iter()
                    .any(|department| !new.iter().any(|d| d.eq_ignore_ascii_case(department)))
            {
                losing.insert(id);
            }
        }
        changes.push(AccountChange {
            id,
            email,
            identity: linked.get(&id).cloned(),
            matched_email: entry.map(|entry| entry.email.clone()),
            banned: entry.is_some_and(|entry| entry.banned),
            before: old,
            after: new,
        });
    }

    let mut staged_before = BTreeMap::new();
    if initialized && refresh_departments {
        let has_scope: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('imported_access_scoped') WHERE name = 'scope')",
            [], |r| r.get(0),
        )?;
        let mut rows = tx.prepare(if has_scope {
            "SELECT p.email, p.departments, s.scope FROM imported_access p
             LEFT JOIN imported_access_scoped s ON p.email = s.email"
        } else {
            "SELECT email, departments, NULL FROM imported_access"
        })?;
        let mut rows = rows.query([])?;
        while let Some(r) = rows.next()? {
            let email = r.get::<_, String>(0)?.to_ascii_lowercase();
            let mut departments = access::from_row(r, 1)?;
            access::sort_departments(&mut departments);
            let scope = r
                .get::<_, Option<String>>(2)?
                .map(|json| serde_json::from_str(&json))
                .transpose()?;
            staged_before.insert(email, StagedAccess { departments, scope });
        }
    }
    for (email, old) in &staged_before {
        let fresh = pending.remove(email);
        let mut new = fresh.clone().unwrap_or_default();
        new.departments
            .extend(old.departments.iter().filter(|d| !scoped(d)).cloned());
        access::sort_departments(&mut new.departments);
        let old_scope = old
            .scope
            .clone()
            .unwrap_or_else(|| old.departments.iter().cloned().collect());
        let outside = old_scope
            .into_iter()
            .filter(|d| !scoped(d))
            .collect::<BTreeSet<_>>();
        let has_staged_access =
            fresh.is_some() || !new.departments.is_empty() || !outside.is_empty();
        if has_staged_access {
            new.scope.get_or_insert_with(BTreeSet::new).extend(outside);
            pending.insert(email.clone(), new);
        } else {
            counts.stale += usize::from(!valid.contains(email));
        }
    }
    let staged_keys = staged_before
        .keys()
        .chain(pending.keys())
        .collect::<BTreeSet<_>>();
    for email in staged_keys {
        let old = staged_before.get(email);
        let new = pending.get(email);
        counts.record(
            old.map_or(&[], |row| row.departments.as_slice()),
            new.map_or(&[], |row| row.departments.as_slice()),
            false,
        );
        counts.changed += usize::from(old.map(|p| &p.departments) != new.map(|p| &p.departments));
    }

    let bans_before = emails_in(tx, "imported_access_bans")?;
    let big_five_before = emails_in(tx, "big_five_grants")?;
    if refresh_big_five {
        counts.big_five = big_five_emails.len();
        counts.big_five_unmatched = big_five_emails
            .iter()
            .filter(|email| !big_five_accounts.contains_key(*email))
            .count();
        let changes = counts.areas.entry(acl::BIG_FIVE.into()).or_default();
        changes.linked_gain = big_five_emails
            .difference(&big_five_before)
            .filter(|email| big_five_accounts.contains_key(*email))
            .count();
        for email in big_five_before.difference(&big_five_emails) {
            if let Some((user, _, _)) = big_five_accounts.get(email) {
                changes.linked_loss += 1;
                losing.insert(*user);
            }
        }
    } else {
        big_five_emails = big_five_before.clone();
    }
    big_five_accounts.retain(|email, _| {
        (refresh_big_five && (big_five_before.contains(email) || big_five_emails.contains(email)))
            || big_five_owners
                .get(email)
                .is_some_and(GrantOwnership::changed)
    });
    counts.losing_access = losing.len();
    Ok(ImportPlan {
        counts,
        accounts: changes,
        staged_before,
        staged_after: pending,
        bans_before,
        bans_after: bans,
        big_five_before,
        big_five_after: big_five_emails,
        big_five_accounts,
        big_five_owners,
    })
}

fn emails_in(tx: &Transaction<'_>, table: &str) -> rusqlite::Result<BTreeSet<String>> {
    if !Db::table_exists(tx, table)? {
        return Ok(BTreeSet::new());
    }
    tx.prepare(&format!("SELECT email FROM {table}"))?
        .query_map([], |row| row.get(0))?
        .collect()
}

impl ImportPlan {
    fn apply(&self, tx: &Transaction<'_>) -> Result<()> {
        access::init(tx)?;
        tx.execute_batch(microsoft::SCHEMA)?;
        tx.execute_batch(microsoft::ADDRESS_SCHEMA)?;
        if self.big_five_before != self.big_five_after {
            tx.execute("DELETE FROM big_five_grants", [])?;
            for email in &self.big_five_after {
                tx.execute("INSERT INTO big_five_grants VALUES (?1)", [email])?;
            }
        }
        for (email, ownership) in &self.big_five_owners {
            if ownership.changed() {
                tx.execute(
                    "DELETE FROM sessions WHERE microsoft_email = ?1 OR user_id IN
                     (SELECT user_id FROM microsoft_primary_emails WHERE email = ?1)",
                    [email],
                )?;
                tx.execute(
                    "DELETE FROM microsoft_primary_emails WHERE email = ?1",
                    [email],
                )?;
            }
            if ownership.before.as_ref() != Some(&ownership.after) {
                tx.execute(
                    "INSERT INTO big_five_grant_owners (email, archive_user_ids) VALUES (?1, ?2)
                     ON CONFLICT(email) DO UPDATE SET archive_user_ids = excluded.archive_user_ids",
                    params![email, serde_json::to_string(&ownership.after)?],
                )?;
            }
        }
        for change in &self.accounts {
            if change.banned || change.before != change.after {
                access::replace(tx, change.id, &change.after)?;
            }
        }
        for email in self.staged_before.keys() {
            if !self.staged_after.contains_key(email) {
                tx.execute("DELETE FROM imported_access WHERE email = ?1", [email])?;
            }
        }
        for (email, staged) in &self.staged_after {
            if self.staged_before.get(email) == Some(staged) {
                continue;
            }
            tx.execute(
                "INSERT INTO imported_access (email, departments) VALUES (?1, ?2)
                 ON CONFLICT(email) DO UPDATE SET departments = excluded.departments",
                params![email, serde_json::to_string(&staged.departments)?],
            )?;
            if let Some(scope) = &staged.scope {
                tx.execute(
                    "INSERT INTO imported_access_scoped (email, scope) VALUES (?1, ?2)
                     ON CONFLICT(email) DO UPDATE SET scope = excluded.scope",
                    params![email, serde_json::to_string(scope)?],
                )?;
            }
        }
        if self.bans_before != self.bans_after {
            tx.execute("DELETE FROM imported_access_bans", [])?;
            for email in &self.bans_after {
                tx.execute("INSERT INTO imported_access_bans VALUES (?1)", [email])?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
fn import(
    tx: &Transaction<'_>,
    export: Export,
    domain: &str,
    mapping: &BTreeMap<String, String>,
    options: Options,
) -> Result<Counts> {
    let plan = plan(tx, export, domain, mapping, options)?;
    if options.apply && (options.confirm || !plan.counts.needs_confirmation()) {
        plan.apply(tx)?;
    }
    Ok(plan.counts)
}
#[cfg(test)]
pub(crate) fn fixture_ids(mut value: serde_json::Value) -> serde_json::Value {
    let users = value["users"].as_array_mut().unwrap();
    for (index, user) in users.iter_mut().enumerate() {
        user["id"] = serde_json::json!(index.to_string());
    }
    value["expectedUsers"] = serde_json::json!(users.len());
    value
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from_fixture(json: &str) -> serde_json::Result<Export> {
        serde_json::from_value(fixture_ids(serde_json::from_str(json)?))
    }

    #[tokio::test]
    async fn receipt_changes_when_the_same_totals_hide_a_different_plan() {
        let db = Db::open_in_memory().unwrap();
        db.call(|c| {
            c.execute_batch(
                "INSERT INTO users (id,email,name,password_hash,status,department,created_at)
                 VALUES (1,'satu@example.test','A','','active','Review',0),
                        (2,'dua@example.test','B','','active',NULL,0);",
            )?;
            let bytes = r#"{"users":[
                {"email":"satu@example.test","apps":["Q"],"banned":false},
                {"email":"dua@example.test","apps":["Q"],"banned":false}
            ]}"#;
            let scope = BTreeMap::from([("Q".into(), "Review".into())]);
            let tx = c.transaction()?;
            let before = plan(
                &tx,
                from_fixture(bytes)?,
                "example.test",
                &scope,
                Options::default(),
            )?;
            access::replace(&tx, 1, &[])?;
            access::replace(&tx, 2, &["Review".into()])?;
            let after = plan(
                &tx,
                from_fixture(bytes)?,
                "example.test",
                &scope,
                Options::default(),
            )?;
            assert_eq!(before.counts, after.counts);
            let receipt = |plan| {
                receipt_code(
                    bytes.as_bytes(),
                    std::path::Path::new("db"),
                    "example.test",
                    &scope,
                    false,
                    plan,
                )
            };
            assert_ne!(receipt(&before)?, receipt(&after)?);
            Ok(())
        })
        .await
        .unwrap();
    }

    #[test]
    fn import_validates_count_and_rejects_repeated_stable_ids() {
        let row =
            serde_json::json!({"id":"uji", "email":"uji@example.test", "apps":[], "banned":false});
        for fixture in [
            serde_json::json!({"expectedUsers":2,"users":[row]}),
            serde_json::json!({"expectedUsers":2,"users":[row,row]}),
        ] {
            let export = serde_json::from_value(fixture).unwrap();
            assert!(normalized_entries(&export, "example.test", &mut Counts::default()).is_err());
        }
    }

    #[tokio::test]
    async fn an_import_ban_clears_all_departments_and_sessions_in_any_scope() {
        for (app, department) in [("Q", "Review"), (BIG_FIVE_APP, acl::BIG_FIVE)] {
            let db = Db::open_in_memory().unwrap();
            db.call(move |c| {
                let tx = c.transaction()?;
                tx.execute_batch(
                    "INSERT INTO users (id,email,name,password_hash,status,department,created_at)
                     VALUES (1,'uji@example.test','A','','active','Contoh',0);
                     INSERT INTO sessions (token_hash,user_id,created_at,expires_at)
                     VALUES ('uji',1,0,100);",
                )?;
                let export = from_fixture(
                    r#"{"users":[{"email":"uji@example.test","apps":[],"banned":true}]}"#,
                )?;
                let mapping = BTreeMap::from([(app.into(), department.into())]);
                import(
                    &tx,
                    export,
                    "example.test",
                    &mapping,
                    Options {
                        apply: true,
                        confirm: true,
                        ..Options::default()
                    },
                )?;
                assert!(
                    tx.query_row(
                        "SELECT departments FROM users_with_access WHERE id=1",
                        [],
                        |r| access::from_row(r, 0)
                    )?
                    .is_empty()
                );
                assert_eq!(
                    tx.query_row("SELECT count(*) FROM sessions", [], |r| r.get::<_, i64>(0))?,
                    0
                );
                Ok(())
            })
            .await
            .unwrap();
        }
    }

    #[tokio::test]
    async fn a_big_five_only_snapshot_preserves_manual_and_staged_grants_outside_its_scope() {
        let db = Db::open_in_memory().unwrap();
        db.call(|c| {
            c.execute_batch(
                "INSERT INTO users (id,email,name,password_hash,status,department,created_at)
                    VALUES (1,'tetap@example.test','A','','active','Review',0),
                           (2,'absen@example.test','B','','active','Contoh',0);
                 INSERT INTO user_departments VALUES (1,'Operasional');
                 INSERT INTO microsoft_identities VALUES ('t','a',1);
                 INSERT INTO microsoft_primary_emails VALUES (1,'tetap@example.test');
                 INSERT INTO imported_access VALUES ('lama@example.test','[\"Review\"]'),
                    ('tampungan-lama@example.test','rusak');",
            )?;
            let tx = c.transaction()?;
            let export: Export = from_fixture(
                r#"{"users":[
                {"email":"tetap@example.test","apps":["REPORTS_APP"],"banned":false},
                {"email":"baru@example.test","apps":["REPORTS_APP"],"banned":false}
            ]}"#,
            )?;
            let scope = BTreeMap::from([(BIG_FIVE_APP.into(), acl::BIG_FIVE.into())]);
            let dry = import(
                &tx,
                export.clone(),
                "example.test",
                &scope,
                Options::default(),
            )?;
            assert_eq!(dry.big_five, 2);
            assert_eq!(dry.big_five_unmatched, 1);
            assert_eq!(dry.big_five_owner_changes, 0);
            assert_eq!(
                dry.areas,
                BTreeMap::from([(
                    acl::BIG_FIVE.into(),
                    AreaChanges {
                        linked_gain: 1,
                        ..AreaChanges::default()
                    }
                )])
            );
            assert_eq!(
                import(
                    &tx,
                    export.clone(),
                    "example.test",
                    &scope,
                    Options {
                        apply: true,
                        ..Options::default()
                    }
                )?,
                dry
            );
            let mut changed_owner = export;
            changed_owner.users[0].id = "pemilik-baru".into();
            let dry = import(
                &tx,
                changed_owner,
                "example.test",
                &scope,
                Options::default(),
            )?;
            assert_eq!(dry.big_five_owner_changes, 1);
            assert_eq!(
                tx.query_row(
                    "SELECT departments FROM users_with_access WHERE id=1",
                    [],
                    |r| access::from_row(r, 0)
                )?,
                ["Operasional", "Review"],
            );
            assert_eq!(
                tx.query_row(
                    "SELECT departments FROM users_with_access WHERE id=2",
                    [],
                    |r| access::from_row(r, 0)
                )?,
                ["Contoh"],
            );
            assert_eq!(
                tx.query_row(
                    "SELECT departments FROM imported_access WHERE email='lama@example.test'",
                    [],
                    |r| access::from_row(r, 0)
                )?,
                ["Review"],
            );
            Ok(())
        })
        .await
        .unwrap();
    }

    /// PPIC dan IT ditetapkan admin, bukan dari ARCHIVE. Impor ulang dengan peta lengkap hanya mengganti
    /// departemen di peta, termasuk untuk akun tertaut yang absen dari ekspor.
    #[tokio::test]
    async fn a_reimport_keeps_manual_ppic_and_it_outside_the_map() {
        let db = Db::open_in_memory().unwrap();
        db.call(|c| {
            c.execute_batch(
                "INSERT INTO users (id,email,name,password_hash,status,department,created_at) VALUES
                    (1,'ppic@example.test','A','','active','IT',0),
                    (2,'absen@example.test','B','','active','PPIC',0);
                 INSERT INTO user_departments VALUES (1,'PPIC'), (1,'Review'), (2,'Contoh');
                 INSERT INTO microsoft_identities VALUES ('t','a',1), ('t','b',2);",
            )?;
            let mapping = BTreeMap::from([
                ("REVIEW_APP".to_string(), "Review".to_string()),
                ("PRODUCTION_APP".to_string(), "Operasional".to_string()),
                ("EXAMPLE_AI".to_string(), "Contoh".to_string()),
                (BIG_FIVE_APP.to_string(), acl::BIG_FIVE.to_string()),
            ]);
            let tx = c.transaction()?;
            import(
                &tx,
                from_fixture(
                    r#"{"users":[{"email":"ppic@example.test","apps":["PRODUCTION_APP","REPORTS_APP"],"banned":false}]}"#,
                )?,
                "example.test",
                &mapping,
                Options {
                    apply: true,
                    revoke_absent: true,
                    confirm: true,
                },
            )?;
            let read = |id: i64| {
                tx.query_row(
                    "SELECT departments FROM users_with_access WHERE id = ?1",
                    [id],
                    |r| access::from_row(r, 0),
                )
            };
            assert_eq!(read(1)?, ["IT", "Operasional", "PPIC"]);
            assert_eq!(read(2)?, ["PPIC"]);
            Ok(())
        })
        .await
        .unwrap();
    }

    #[test]
    fn normalized_duplicate_records_deny_big_five_if_any_row_denies_or_bans() -> Result<()> {
        for (apps, banned) in [(vec![], false), (vec![BIG_FIVE_APP], true)] {
            let export: Export = serde_json::from_value(fixture_ids(serde_json::json!({"users":[
                {"email":"uji@example.test","apps":[BIG_FIVE_APP],"banned":false},
                {"email":" UJI@EXAMPLE.TEST ","apps":apps,"banned":banned}
            ]})))?;
            let entries = normalized_entries(&export, "example.test", &mut Counts::default())?;
            assert!(!entries["uji@example.test"].big_five);
        }
        Ok(())
    }

    #[tokio::test]
    async fn aliases_snapshot_revocation_and_guard() {
        let db = Db::open_in_memory().unwrap();
        db.call(|c| {
            c.execute_batch(
                "INSERT INTO users (id,email,name,password_hash,status,department,created_at) VALUES
                    (1,'masuk@example.test','A','','active','Review',0),
                    (2,'lama@example.test','B','','active','Review',0),
                    (3,'lokal@example.test','C','','active','Review',0);
                 INSERT INTO microsoft_identities VALUES ('t','a',1), ('t','b',2);
                 INSERT INTO microsoft_addresses VALUES
                    ('masuk@example.test',1,0), ('surat@example.test',1,1);
                 INSERT INTO imported_access VALUES ('usang@example.test','[\"Review\"]');",
            )?;
            let run = |c: &mut rusqlite::Connection, json, options| -> Result<Counts> {
                let tx = c.transaction()?;
                let counts = import(
                    &tx,
                    from_fixture(json)?,
                    "example.test",
                    &BTreeMap::from([
                        ("Q".into(), "Review".into()),
                        ("P".into(), "Operasional".into()),
                    ]),
                    options,
                )?;
                // Deliberately commit even the dry and blocked cases so stray writes cannot hide.
                tx.commit()?;
                Ok(counts)
            };
            let current = |c: &rusqlite::Connection, id| {
                c.query_row(
                    "SELECT departments FROM users_with_access WHERE id=?1",
                    [id],
                    |r| access::from_row(r, 0),
                )
            };
            let apply = Options {
                apply: true,
                ..Options::default()
            };
            let two = r#"{"users":[
                {"email":"masuk@example.test","apps":["Q"],"banned":false},
                {"email":"surat@example.test","apps":["P","Q"],"banned":false}
            ]}"#;
            let dry = run(c, two, Options::default())?;
            assert_eq!(
                (
                    dry.matched,
                    dry.changed,
                    dry.linked,
                    dry.absent,
                    dry.absent_with_access,
                    dry.stale
                ),
                (2, 2, 2, 1, 1, 1)
            );
            assert_eq!(current(c, 1)?, ["Review"]);
            assert_eq!(run(c, two, apply)?, dry);
            assert_eq!(current(c, 1)?, ["Operasional", "Review"]);
            assert_eq!(current(c, 2)?, ["Review"]);
            let blocked = r#"{"users":[
                {"email":"masuk@example.test","apps":[],"banned":true},
                {"email":"surat@example.test","apps":["P","Q"],"banned":false}
            ]}"#;
            let revoke = Options {
                revoke_absent: true,
                ..apply
            };
            let rejected = run(c, blocked, revoke)?;
            assert!(rejected.needs_confirmation());
            assert_eq!(rejected.losing_access, 2);
            assert_eq!(current(c, 1)?, ["Operasional", "Review"]);
            assert_eq!(current(c, 2)?, ["Review"]);
            let confirmed = Options {
                confirm: true,
                ..revoke
            };
            assert_eq!(run(c, blocked, confirmed)?, rejected);
            assert!(current(c, 1)?.is_empty());
            assert!(current(c, 2)?.is_empty());
            assert_eq!(current(c, 3)?, ["Review"]);
            assert_eq!(
                c.query_row("SELECT count(*) FROM imported_access", [], |r| r
                    .get::<_, i64>(0))?,
                0
            );

            let empty = r#"{"users":[{"email":"invalid","apps":["Q"],"banned":false}]}"#;
            assert!(run(c, empty, apply)?.needs_confirmation());
            assert_eq!(
                c.query_row("SELECT count(*) FROM imported_access_bans", [], |r| r
                    .get::<_, i64>(0))?,
                1
            );
            run(c, empty, confirmed)?;
            assert_eq!(
                c.query_row("SELECT count(*) FROM imported_access_bans", [], |r| r
                    .get::<_, i64>(0))?,
                0
            );
            Ok(())
        })
        .await
        .unwrap();
    }

    #[test]
    fn dry_run_without_access_or_identity_tables() -> Result<()> {
        let mut c = rusqlite::Connection::open_in_memory()?;
        c.execute_batch(
            "CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT COLLATE NOCASE, department TEXT);
             INSERT INTO users VALUES (1,'uji@example.test','Review');",
        )?;
        c.pragma_update(None, "query_only", true)?;
        let tx = c.transaction()?;
        let export = from_fixture(
            r#"{"users":[
            {"email":"uji@example.test","apps":[],"banned":false},
            {"email":"baru@example.test","apps":[],"banned":false}
        ]}"#,
        )?;
        let counts = import(
            &tx,
            export,
            "example.test",
            &BTreeMap::from([("Q".into(), "Review".into())]),
            Options::default(),
        )?;
        assert_eq!(
            (counts.matched, counts.unmatched, counts.changed),
            (1, 1, 2)
        );
        assert_eq!(
            tx.query_row("SELECT count(*) FROM sqlite_schema", [], |r| r
                .get::<_, i64>(0))?,
            1
        );
        Ok(())
    }

    #[tokio::test]
    async fn dry_run_and_apply_share_counts_without_touching_roles_or_status() {
        let db = Db::open_in_memory().unwrap();
        db.call(|c| {
            c.execute_batch(
                "INSERT INTO users (id,email,name,password_hash,status,role,department,created_at) VALUES
                 (1,'multi@example.test','Multi','x','active','user','Review',0),
                 (2,'pending@example.test','Pending','x','pending','user',NULL,0),
                 (3,'disabled@example.test','Disabled','x','disabled','user','Operasional',0),
                 (4,'banned@example.test','Banned','x','active','admin','Review',0),
                 (-1,'arsip@example.test','Arsip','','disabled','user',NULL,0);
                 INSERT INTO sessions (token_hash,user_id,created_at,expires_at) VALUES ('multi',1,0,100), ('banned',4,0,100);
                 INSERT INTO imported_access VALUES ('staged-banned@example.test','[\"Review\"]');",
            )?;
            let mapping = BTreeMap::from([
                ("REVIEW_APP".to_string(), "Review".to_string()),
                ("PRODUCTION_APP".to_string(), "Operasional".to_string()),
                ("EXAMPLE_AI".to_string(), "Contoh".to_string()),
                (BIG_FIVE_APP.to_string(), acl::BIG_FIVE.to_string()),
            ]);
            let export = || from_fixture(r#"{"users":[
                {"email":"multi@example.test","apps":["REVIEW_APP","REPORTS_APP","PRODUCTION_APP","EXAMPLE_AI"],"banned":false},
                {"email":"Multi@EXAMPLE.TEST","apps":["PRODUCTION_APP","EXAMPLE_AI","REVIEW_APP","REPORTS_APP"],"banned":false},
                {"email":"pending@example.test","apps":["EXAMPLE_AI"],"banned":false},
                {"email":"disabled@example.test","apps":["PRODUCTION_APP"],"banned":false},
                {"email":"banned@example.test","apps":["REVIEW_APP"],"banned":true},
                {"email":"BANNED@example.test","apps":["REVIEW_APP"],"banned":true},
                {"email":"new@example.test","apps":["EXAMPLE_AI"],"banned":false},
                {"email":"staged-banned@example.test","apps":["REVIEW_APP"],"banned":true},
                {"email":"arsip@example.test","apps":[],"banned":false},
                {"email":"archive@app.invalid","apps":["REVIEW_APP"],"banned":false},
                {"email":"lain@example.test.evil","apps":["REVIEW_APP"],"banned":false}
            ]}"#).unwrap();
            let expected = Counts {
                matched: 4,
                unmatched: 2,
                changed: 5,
                case_duplicates: 2,
                ignored_emails: 3,
                big_five: 1,
                big_five_unmatched: 1,
                banned: 2,
                areas: BTreeMap::from([
                    (acl::BIG_FIVE.into(), AreaChanges::default()),
                    ("Operasional".into(), AreaChanges { unlinked_gain: 1, ..AreaChanges::default() }),
                    ("Review".into(), AreaChanges { unlinked_loss: 2, ..AreaChanges::default() }),
                    ("Contoh".into(), AreaChanges { unlinked_gain: 3, ..AreaChanges::default() }),
                ]),
                ..Counts::default()
            };
            let read = |c: &rusqlite::Connection, id| {
                c.query_row("SELECT status, role, departments FROM users_with_access WHERE id = ?1", [id], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, access::from_row(r, 2)?))
                }).unwrap()
            };
            let staged = |c: &rusqlite::Connection, email| {
                c.query_row("SELECT departments FROM imported_access WHERE email = ?1", [email], |r| {
                    access::from_row(r, 0)
                }).optional().unwrap()
            };
            {
                let dry = c.transaction()?;
                assert_eq!(import(&dry, export(), "example.test", &mapping, Options::default())?, expected);
                // Commit the fixture transaction so this also catches accidental dry-run writes.
                dry.commit()?;
            }
            assert_eq!(read(c, 1).2, ["Review"]);
            assert!(staged(c, "new@example.test").is_none());
            assert_eq!(staged(c, "staged-banned@example.test").unwrap(), ["Review"]);
            assert_eq!(c.query_row("SELECT count(*) FROM sessions", [], |r| r.get::<_, i64>(0))?, 2);
            let tx = c.transaction()?;
            let apply = Options { apply: true, ..Options::default() };
            assert_eq!(import(&tx, export(), "example.test", &mapping, apply)?, expected);
            tx.commit()?;
            // Urutannya mengikuti nama, yang diganti di ekspor publik.
            let departments = read(c, 1).2;
            assert_eq!(departments.len(), 3);
            for name in ["Operasional", "Review", "Contoh"] {
                assert!(departments.iter().any(|department| department == name), "{name}");
            }
            assert_eq!(read(c, 2), ("pending".into(), "user".into(), vec!["Contoh".into()]));
            assert_eq!(read(c, 3), ("disabled".into(), "user".into(), vec!["Operasional".into()]));
            assert_eq!(read(c, 4), ("active".into(), "admin".into(), vec![]));
            assert_eq!(read(c, -1), ("disabled".into(), "user".into(), vec![]));
            assert_eq!(staged(c, "new@example.test").unwrap(), ["Contoh"]);
            assert!(staged(c, "staged-banned@example.test").unwrap().is_empty());
            assert!(staged(c, "lain@example.test.evil").is_none());
            assert_eq!(c.query_row("SELECT count(*) FROM users", [], |r| r.get::<_, i64>(0))?, 5);
            assert_eq!(c.query_row("SELECT count(*) FROM sessions", [], |r| r.get::<_, i64>(0))?, 0);
            let same = c.transaction()?;
            assert_eq!(import(&same, export(), "example.test", &mapping, apply)?.changed, 0);
            same.commit()?;
            let removed = c.transaction()?;
            let snapshot = r#"{"users":[{"email":"new@example.test","apps":["EXAMPLE_AI"],"banned":false}]}"#;
            assert_eq!(import(&removed, from_fixture(snapshot)?, "example.test", &mapping, apply)?.big_five, 0);
            removed.commit()?;
            assert!(!read(c, 1).2.iter().any(|d| acl::is_big_five(d)));
            assert!(read(c, 1).2.iter().any(|d| d == "Review"));
            Ok(())
        })
        .await
        .unwrap();
    }
}
