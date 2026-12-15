//! Info Update lewat router: hak akses, tanda sudah dilihat, dan File Saya yang tidak
//! pernah diumumkan.

use super::*;

fn source(name: &str, visibility: acl::Visibility) -> config::SourceConfig {
    config::SourceConfig {
        name: name.into(),
        path: std::env::temp_dir().join(format!("app-info-update-{name}")),
        visibility,
        rujukan: false,
    }
}

/// Entri sumber seperti dari ingest, `menit` menit dari sekarang.
async fn catat(state: &Arc<AppState>, src: &config::SourceConfig, judul: &[&str], menit: i64) {
    let mut perubahan = crate::info_update::Perubahan::default();
    for j in judul {
        perubahan.tambah_baru(j);
    }
    let visibility = serde_json::to_string(&src.visibility).unwrap();
    let pada = db::now_millis() + menit * 60_000;
    crate::info_update::catat_sumber_dengan(
        &state.db,
        &src.name,
        &visibility,
        crate::info_update::hari_ini(),
        perubahan,
        move || pada,
    )
    .await
    .unwrap();
}

async fn lihat(app: &Router, cookie: &str) -> Value {
    let r = send(app, "GET", "/api/info-update", None, Some(cookie)).await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    r.body
}

fn judul_sumber(body: &Value) -> Vec<&str> {
    body["entri"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["grup"] == "sumber")
        .map(|e| e["judul"].as_str().unwrap())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

#[tokio::test]
async fn info_update_mengikuti_akses_dan_tanda_dilihat_per_user() {
    let review = source("Review", acl::Visibility::Departemen(vec!["Review".into()]));
    let operasional = source(
        "Operasional",
        acl::Visibility::Departemen(vec!["Operasional".into()]),
    );
    let umum = source("Umum", acl::Visibility::Umum);
    let state = state_with(
        db::Db::open_in_memory().unwrap(),
        None,
        vec![review.clone(), operasional.clone(), umum.clone()],
    );
    let app = router(state.clone());
    catat(&state, &review, &["SOP-Review-001 Uji contoh"], 0).await;
    catat(&state, &operasional, &["IK-PRD-007 Rahasia operasional"], 0).await;
    catat(&state, &umum, &["Pengumuman libur"], 0).await;

    // Tamu tidak melihat apa pun.
    assert_eq!(
        send(&app, "GET", "/api/info-update", None, None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        send(
            &app,
            "POST",
            "/api/info-update/dilihat",
            Some(json!({})),
            None
        )
        .await
        .status,
        StatusCode::UNAUTHORIZED
    );

    let admin = admin_cookie(&app).await;
    let (_, alex) = active_user(&app, &admin, "alex@example.com").await;
    let body = lihat(&app, &alex).await;
    assert_eq!(judul_sumber(&body), ["Review", "Umum"]);
    let text = body.to_string();
    assert!(text.contains("SOP-Review-001 Uji contoh"));
    assert!(!text.contains("Operasional") && !text.contains("Rahasia operasional"));
    // Catatan Counting app hanya untuk yang boleh memakai aplikasinya.
    assert!(!text.contains("counting-app"));
    // Belum pernah dibuka: semua entri 30 hari terakhir baru.
    let total = body["entri"].as_array().unwrap().len();
    assert_eq!(body["baru"], total);
    assert_eq!(body["entri"][0]["tanggal"].as_str().unwrap().len(), 10);

    let admin_body = lihat(&app, &admin).await;
    assert_eq!(judul_sumber(&admin_body), ["Operasional", "Review", "Umum"]);
    assert!(
        admin_body
            .to_string()
            .contains("catatan:counting-app-tiga-langkah")
    );

    // Membuka popup: jawabannya masih menyebut yang baru, sesudahnya tidak ada lagi.
    let r = send(
        &app,
        "POST",
        "/api/info-update/dilihat",
        Some(json!({})),
        Some(&alex),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{}", r.body);
    assert_eq!(r.body["baru"], total);
    let after = lihat(&app, &alex).await;
    assert_eq!(after["baru"], 0);
    assert!(
        after["entri"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["baru"] == false)
    );
    assert_eq!(after["entri"].as_array().unwrap().len(), total);
    // Tanda dilihat milik alex saja.
    assert_eq!(
        lihat(&app, &admin).await["baru"],
        admin_body["entri"].as_array().unwrap().len()
    );

    // Ingest berikutnya untuk sumber yang boleh dibaca memunculkan baris lagi.
    catat(&state, &umum, &["Pengumuman baru"], 1).await;
    assert_eq!(lihat(&app, &alex).await["baru"], 1);
    // Sumber yang tidak boleh dibaca tidak menambah hitungan.
    catat(&state, &operasional, &["IK-PRD-008"], 2).await;
    let body = lihat(&app, &alex).await;
    assert_eq!(body["baru"], 1);
    assert!(!body.to_string().contains("IK-PRD-008"));

    // POST tanpa JSON ditolak, seperti perubahan data lain.
    let req = Request::builder()
        .method("POST")
        .uri("/api/info-update/dilihat")
        .header(header::COOKIE, &alex)
        .body(Body::empty())
        .unwrap();
    assert_ne!(respond(&app, req).await.status, StatusCode::OK);
}

#[tokio::test]
async fn file_saya_tidak_pernah_muncul_di_info_update() {
    let umum = source("Umum", acl::Visibility::Umum);
    let state = state_with(db::Db::open_in_memory().unwrap(), None, vec![umum]);
    let app = router(state.clone());
    let admin = admin_cookie(&app).await;
    let (_, alex) = active_user(&app, &admin, "alex@example.com").await;
    let id = uploaded(
        &app,
        &alex,
        "Catatan pribadi.txt",
        b"Catatan pribadi sintetis".to_vec(),
    )
    .await;
    let r = send(
        &app,
        "POST",
        "/api/files/perpustakaan",
        Some(json!({ "ids": [id] })),
        Some(&alex),
    )
    .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    for cookie in [&alex, &admin] {
        let body = lihat(&app, cookie).await;
        assert!(judul_sumber(&body).is_empty());
        assert!(!body.to_string().contains("Catatan pribadi"));
    }
    let rows: i64 = state
        .db
        .call(|c| Ok(c.query_row("SELECT count(*) FROM info_update_sumber", [], |r| r.get(0))?))
        .await
        .unwrap();
    assert_eq!(rows, 0);
}
