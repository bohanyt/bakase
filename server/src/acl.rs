//! Aturan hak akses dokumen. Dipakai oleh semua jalur yang menyentuh isi
//! dokumen: pencarian, baca file, sitasi, preview, dan unduhan.

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub(crate) type SourceAreas = BTreeSet<String>;
pub(crate) const ACCESS_REVOKED: &str =
    "Jawaban ini memakai sumber data yang sudah tidak bisa kamu buka.";

pub(crate) fn can_read_areas(
    user: &AuthUser,
    sources: &[crate::config::SourceConfig],
    areas: &SourceAreas,
) -> bool {
    areas.iter().all(|area| {
        (!is_big_five(area) || has_big_five(user))
            && sources
                .iter()
                .find(|source| source.name == *area)
                .is_some_and(|source| can_read(user, Some(&source.visibility)))
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Provenance {
    Legacy,
    Known(SourceAreas),
    Unknown,
}

impl Provenance {
    pub(crate) fn readable(
        &self,
        user: &AuthUser,
        sources: &[crate::config::SourceConfig],
    ) -> bool {
        match self {
            Self::Legacy => true,
            Self::Known(areas) => can_read_areas(user, sources, areas),
            Self::Unknown => false,
        }
    }

    pub(crate) fn areas(&self) -> Option<&SourceAreas> {
        match self {
            Self::Known(areas) => Some(areas),
            Self::Legacy | Self::Unknown => None,
        }
    }
}

pub(crate) fn read_provenance(
    row: &rusqlite::Row<'_>,
    column: usize,
) -> rusqlite::Result<Provenance> {
    use rusqlite::types::ValueRef;
    match row.get_ref(column + 1)? {
        ValueRef::Null => return Ok(Provenance::Legacy),
        ValueRef::Integer(1) => {}
        _ => return Ok(Provenance::Unknown),
    }
    let Ok(value) = row.get_ref(column)?.as_str() else {
        return Ok(Provenance::Unknown);
    };
    Ok(serde_json::from_str::<SourceAreas>(value)
        .ok()
        .filter(|areas| areas.iter().all(|area| !area.trim().is_empty()))
        .map_or(Provenance::Unknown, Provenance::Known))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    User,
    Admin,
}

impl Role {
    pub fn as_str(self) -> &'static str {
        match self {
            Role::User => "user",
            Role::Admin => "admin",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "user" => Some(Role::User),
            "admin" => Some(Role::Admin),
            _ => None,
        }
    }
}

/// User yang sudah login dan berstatus aktif.
#[derive(Debug, Clone, Serialize)]
pub struct AuthUser {
    pub id: i64,
    pub email: String,
    pub name: String,
    pub departments: Vec<String>,
    /// Grant Big Five dari impor ARCHIVE yang berlaku untuk sesi Microsoft ini. Bukan departemen.
    pub big_five: bool,
    pub role: Role,
}

/// Label hak akses yang melekat di dokumen dan diwariskan ke setiap chunk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "departments", rename_all = "lowercase")]
pub enum Visibility {
    /// Semua user aktif.
    Umum,
    /// Hanya departemen yang disebut.
    Departemen(Vec<String>),
    /// Hanya admin.
    Admin,
}

pub(crate) const BIG_FIVE: &str = "Big Five";

pub(crate) fn is_big_five(label: &str) -> bool {
    label.trim().eq_ignore_ascii_case(BIG_FIVE)
}

/// Label `Big Five` di daftar departemen tidak pernah memberi akses; hanya grant di sesi.
pub(crate) fn has_big_five(user: &AuthUser) -> bool {
    user.big_five
}

/// Dokumen tanpa label dianggap tertutup; hanya admin yang bisa melihatnya,
/// supaya bisa diberi label.
pub fn can_read(user: &AuthUser, label: Option<&Visibility>) -> bool {
    if let Some(Visibility::Departemen(allowed)) = label
        && allowed.iter().any(|d| is_big_five(d))
    {
        return has_big_five(user);
    }
    if user.role == Role::Admin {
        return true;
    }
    match label {
        None | Some(Visibility::Admin) => false,
        Some(Visibility::Umum) => true,
        Some(Visibility::Departemen(allowed)) => user.departments.iter().any(|d| {
            let d = d.trim();
            !d.is_empty() && allowed.iter().any(|a| a.trim().eq_ignore_ascii_case(d))
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(departments: &[&str], role: Role) -> AuthUser {
        AuthUser {
            id: 1,
            email: "a@example.com".into(),
            name: "A".into(),
            departments: departments.iter().map(|d| d.to_string()).collect(),
            big_five: false,
            role,
        }
    }

    fn dept(names: &[&str]) -> Visibility {
        Visibility::Departemen(names.iter().map(|s| s.to_string()).collect())
    }

    #[test]
    fn rules() {
        let review = user(&["Review"], Role::User);
        let operasional = user(&["Operasional"], Role::User);
        let tanpa_dept = user(&[], Role::User);
        let admin = user(&[], Role::Admin);

        let big_five = AuthUser {
            big_five: true,
            ..user(&["Review"], Role::User)
        };
        let admin_big_five = AuthUser {
            big_five: true,
            ..user(&[], Role::Admin)
        };
        // Label lama di daftar departemen tanpa grant sesi.
        let stale_label = user(&["Big Five", "Review"], Role::User);
        let admin_stale_label = user(&["Big Five"], Role::Admin);
        let ganda = user(&["Review", "Operasional"], Role::User);
        let umum = user(&["Umum"], Role::User);

        let cases: &[(&AuthUser, Option<Visibility>, bool)] = &[
            (&review, Some(Visibility::Umum), true),
            (&tanpa_dept, Some(Visibility::Umum), true),
            (&review, Some(dept(&["Review"])), true),
            (&review, Some(dept(&[" review "])), true),
            (&operasional, Some(dept(&["Review"])), false),
            (&operasional, Some(dept(&["Review", "Operasional"])), true),
            (&tanpa_dept, Some(dept(&["Review"])), false),
            (&ganda, Some(Visibility::Umum), true),
            (&ganda, Some(dept(&["review"])), true),
            (&ganda, Some(dept(&["Operasional"])), true),
            (&ganda, Some(dept(&["Keuangan", "Operasional"])), true),
            (&ganda, Some(dept(&["Keuangan"])), false),
            (&ganda, Some(dept(&[])), false),
            (&ganda, Some(Visibility::Admin), false),
            (&ganda, None, false),
            (&tanpa_dept, Some(dept(&["Umum"])), false),
            (&tanpa_dept, Some(Visibility::Admin), false),
            (&tanpa_dept, None, false),
            (&umum, Some(dept(&["Umum"])), true),
            (&umum, Some(dept(&["Review"])), false),
            (&review, Some(dept(&[])), false),
            (&review, Some(Visibility::Admin), false),
            (&review, None, false),
            (&review, Some(dept(&["Big Five"])), false),
            (&big_five, Some(dept(&[" big five "])), true),
            (&big_five, Some(dept(&["Review"])), true),
            (&big_five, Some(dept(&["Operasional"])), false),
            (&stale_label, Some(dept(&["Big Five"])), false),
            (&admin_stale_label, Some(dept(&["Big Five"])), false),
            (&admin, Some(dept(&["Big Five"])), false),
            (&admin_big_five, Some(dept(&["Big Five"])), true),
            (&admin, None, true),
            (&admin, Some(Visibility::Umum), true),
            (&admin, Some(dept(&[])), true),
            (&admin, Some(Visibility::Admin), true),
            (&admin, Some(dept(&["Review"])), true),
        ];
        for (u, label, expected) in cases {
            assert_eq!(
                can_read(u, label.as_ref()),
                *expected,
                "user {:?}/{:?}, label {:?}",
                u.departments,
                u.role,
                label
            );
        }
    }
}
