//! Halaman Aplikasi: pekerjaan yang punya langkah sendiri, misalnya Laporan IT
//! dan olah Excel counting app. Daftar dan izinnya ada di server; halaman web hanya
//! menampilkan aplikasi yang dikembalikan di sini.

use crate::acl::{AuthUser, Role};
use axum::Json;
use serde::Serialize;

/// Satu kartu di halaman Aplikasi.
#[derive(Debug, Serialize)]
pub struct AppCard {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// Siap dipakai sesuai aturan akses. Aplikasi dalam uji coba hanya terlihat oleh admin.
    pub ready: bool,
}

/// Aplikasi yang dikenal hub. Aplikasi yang belum siap hanya tampil untuk admin. Saat sebuah
/// aplikasi siap, aturan siapa yang boleh memakainya ditambahkan di `allowed`.
const APPS: &[AppCard] = &[
    AppCard {
        id: "laporan-it",
        name: "Laporan IT",
        description: "Susun tiket GLPI dari ekspor WhatsApp, periksa, lalu kirim.",
        ready: true,
    },
    AppCard {
        id: "counting-app",
        name: "Counting app",
        description: "Ubah Excel hasil counting jadi file yang siap di-upload ke app.",
        ready: true,
    },
];

fn allowed(app: &AppCard, user: &AuthUser) -> bool {
    match app.id {
        "laporan-it" => crate::laporan::aplikasi::boleh(user.role, &user.departments),
        "counting-app" => crate::counting_app::boleh(user.role, &user.departments),
        _ => user.role == Role::Admin || app.ready,
    }
}

/// Aplikasi yang boleh dilihat `user`, urut seperti `APPS`.
pub fn visible(user: &AuthUser) -> Vec<&'static AppCard> {
    APPS.iter().filter(|app| allowed(app, user)).collect()
}

/// `id` ada di daftar aplikasi.
pub fn dikenal(id: &str) -> bool {
    APPS.iter().any(|app| app.id == id)
}

/// `user` boleh memakai aplikasi `id`, dengan aturan yang sama dengan halaman Aplikasi.
pub fn boleh_dipakai(id: &str, user: &AuthUser) -> bool {
    APPS.iter().any(|app| app.id == id && allowed(app, user))
}

/// `GET /api/apps`
pub async fn list(user: AuthUser) -> Json<Vec<&'static AppCard>> {
    Json(visible(&user))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(role: Role) -> AuthUser {
        AuthUser {
            id: 1,
            email: "alex@example.com".into(),
            name: "Alex".into(),
            departments: vec!["IT".into()],
            big_five: false,
            role,
        }
    }

    #[test]
    fn each_app_follows_its_access_department_and_admins_see_all() {
        let mut it = user(Role::User);
        it.departments = vec!["Review".into(), "iT".into()];
        let apps = visible(&it);
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].id, "laporan-it");
        assert!(apps[0].ready);

        it.departments = vec!["IT Support".into()];
        assert!(visible(&it).is_empty());
        it.departments = vec![" ppic ".into()];
        let ids: Vec<_> = visible(&it).iter().map(|a| a.id).collect();
        assert_eq!(ids, ["counting-app"]);
        // Label lama per orang tidak lagi membuka Counting app.
        it.departments = vec!["Counting app".into()];
        assert!(visible(&it).is_empty());
        it.role = Role::Admin;
        it.departments.clear();
        let ids: Vec<_> = visible(&it).iter().map(|a| a.id).collect();
        assert_eq!(ids, ["laporan-it", "counting-app"]);
    }
}
