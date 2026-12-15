use rusqlite::{Connection, Row, Transaction, params, types::Type};

const SCHEMA: &str = r#"
CREATE TABLE user_departments (
    user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE CHECK (user_id <> -1),
    department TEXT NOT NULL COLLATE NOCASE,
    PRIMARY KEY (user_id, department)
);
CREATE TABLE imported_access (
    email TEXT PRIMARY KEY COLLATE NOCASE,
    departments TEXT NOT NULL
);
INSERT INTO user_departments (user_id, department)
    SELECT id, department FROM users WHERE id <> -1 AND department IS NOT NULL;
CREATE VIEW users_with_access AS
    SELECT u.*, (SELECT json_group_array(department ORDER BY department) FROM user_departments
                 WHERE user_id = u.id) AS departments
    FROM users u;
CREATE TRIGGER user_departments_legacy_insert AFTER INSERT ON users
WHEN NEW.id <> -1 AND NEW.department IS NOT NULL
BEGIN
    INSERT INTO user_departments VALUES (NEW.id, NEW.department);
END;
CREATE TRIGGER user_departments_legacy_update AFTER UPDATE OF department ON users
WHEN NEW.id <> -1 AND NEW.department IS NOT OLD.department
BEGIN
    DELETE FROM user_departments WHERE user_id = NEW.id;
    INSERT INTO user_departments SELECT NEW.id, NEW.department WHERE NEW.department IS NOT NULL;
    DELETE FROM sessions WHERE user_id = NEW.id;
END;
"#;

pub(crate) fn initialized(c: &Connection) -> rusqlite::Result<bool> {
    c.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE name = 'user_departments' AND type = 'table')",
        [],
        |row| row.get(0),
    )
}

pub(crate) fn init(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    // Slot 6f7e8db menolak kenaikan user_version. Skema tambahan ini atomik.
    if !initialized(tx)? {
        tx.execute_batch(SCHEMA)?;
    }
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS big_five_grants (email TEXT PRIMARY KEY COLLATE NOCASE);
         CREATE TABLE IF NOT EXISTS big_five_grant_owners (
            email TEXT PRIMARY KEY COLLATE NOCASE,
            archive_user_ids TEXT NOT NULL
         );
         CREATE TABLE IF NOT EXISTS imported_access_scoped (
            email TEXT PRIMARY KEY COLLATE NOCASE
                       REFERENCES imported_access(email) ON DELETE CASCADE
         );",
    )?;
    if !tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info('imported_access_scoped') WHERE name = 'scope')",
        [],
        |row| row.get::<_, bool>(0),
    )? {
        tx.execute_batch("ALTER TABLE imported_access_scoped ADD COLUMN scope TEXT;")?;
    }
    Ok(())
}

/// Label yang dulu dicentang per orang untuk membuka Counting app. Kini aplikasi itu mengikuti
/// departemen PPIC, jadi label ini bukan departemen lagi.
pub(crate) const OLD_COUNTING_LABEL: &str = "Counting app";

/// Mengganti label lama yang bukan departemen: Counting app menjadi PPIC, dan label Big Five
/// dihapus karena akses Big Five hanya datang dari grant ARCHIVE. Berjalan setiap startup karena slot
/// lama bisa menulis label itu lagi. Mengembalikan jumlah akun yang diubah.
pub(crate) fn migrate_old_labels(tx: &Transaction<'_>) -> rusqlite::Result<usize> {
    let users = tx
        .prepare(
            "SELECT id, departments FROM users_with_access WHERE id IN
             (SELECT user_id FROM user_departments WHERE department IN (?1, ?2))",
        )?
        .query_map(params![OLD_COUNTING_LABEL, crate::acl::BIG_FIVE], |row| {
            Ok((row.get::<_, i64>(0)?, from_row(row, 1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let changed = users.len();
    for (id, departments) in users {
        replace(tx, id, &current_departments(departments))?;
    }
    tx.execute(
        "UPDATE users SET requested_department = ?1 WHERE requested_department = ?2 COLLATE NOCASE",
        params![crate::counting_app::DEPARTEMEN, OLD_COUNTING_LABEL],
    )?;
    Ok(changed)
}

/// Departemen yang berlaku dari daftar tersimpan. Label lama yang bisa ditulis slot lama di
/// antara dua startup dibaca seperti hasil migrasi: Counting app menjadi PPIC, label Big Five
/// dibuang. Hasilnya urut dan unik.
pub(crate) fn current_departments(mut departments: Vec<String>) -> Vec<String> {
    departments.retain(|department| !crate::acl::is_big_five(department));
    for department in &mut departments {
        if department.trim().eq_ignore_ascii_case(OLD_COUNTING_LABEL) {
            *department = crate::counting_app::DEPARTEMEN.to_owned();
        }
    }
    sort_departments(&mut departments);
    departments
}

pub(crate) fn from_row(row: &Row<'_>, column: usize) -> rusqlite::Result<Vec<String>> {
    serde_json::from_str(row.get_ref(column)?.as_str()?)
        .map_err(|err| rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(err)))
}

pub(crate) fn sort_departments(departments: &mut Vec<String>) {
    departments.sort_by_cached_key(|d| d.to_ascii_lowercase());
    departments.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
}

/// Pemanggil membandingkan akses lama dan baru dalam transaksi tulis yang sama.
pub(crate) fn replace(
    tx: &Transaction<'_>,
    user_id: i64,
    departments: &[String],
) -> rusqlite::Result<()> {
    // Ubah kolom lama dulu agar trigger hanya berjalan sebelum daftar lengkap ditulis.
    tx.execute(
        "UPDATE users SET department = ?1 WHERE id = ?2",
        params![departments.first(), user_id],
    )?;
    tx.execute("DELETE FROM user_departments WHERE user_id = ?1", [user_id])?;
    let mut insert = tx.prepare("INSERT INTO user_departments VALUES (?1, ?2)")?;
    for department in departments {
        insert.execute(params![user_id, department])?;
    }
    tx.execute("DELETE FROM sessions WHERE user_id = ?1", [user_id])?;
    Ok(())
}
