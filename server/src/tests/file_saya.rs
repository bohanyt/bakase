//! File Saya sebagai perpustakaan pribadi (File Saya): upload langsung, pencarian per pemilik,
//! hapus ke arsip IT, dan keamanan rollback ke binary lama.

use super::{
    chat_trace::{Mock, answer, completed},
    *,
};
use rusqlite::params;

async fn simpan(app: &Router, cookie: &str, ids: &[&str]) -> Resp {
    send(
        app,
        "POST",
        "/api/files/perpustakaan",
        Some(json!({ "ids": ids })),
        Some(cookie),
    )
    .await
}

async fn upload_langsung(app: &Router, cookie: &str, name: &str, bytes: &[u8]) -> String {
    let id = uploaded(app, cookie, name, bytes.to_vec()).await;
    let r = simpan(app, cookie, &[&id]).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT, "{}", r.body);
    id
}

async fn cari(app: &Router, cookie: &str, q: &str) -> Vec<Value> {
    let r = send(
        app,
        "POST",
        "/api/files/search",
        Some(json!({ "q": q })),
        Some(cookie),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK, "{q}: {}", r.body);
    r.body.as_array().unwrap().clone()
}

fn ids(hits: &[Value]) -> Vec<&str> {
    hits.iter().map(|h| h["id"].as_str().unwrap()).collect()
}

async fn file_saya(app: &Router, cookie: &str) -> Vec<Value> {
    let r = send(app, "GET", "/api/files", None, Some(cookie)).await;
    assert_eq!(r.status, StatusCode::OK);
    r.body.as_array().unwrap().clone()
}

async fn umur_hari(state: &Arc<AppState>, id: &str, hari: i64) {
    let id = id.to_owned();
    state
        .db
        .call(move |c| {
            c.execute(
                "UPDATE files SET created_at = ?2 WHERE id = ?1",
                params![id, db::now() - hari * 86_400],
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

fn review(id: i64, email: &str) -> acl::AuthUser {
    acl::AuthUser {
        id,
        email: email.into(),
        name: "Uji".into(),
        departments: vec!["Review".into()],
        big_five: false,
        role: acl::Role::User,
    }
}

fn store(state: &Arc<AppState>, user_id: i64, conversation: &str) -> files::FileStore {
    files::FileStore::User {
        access: None,
        db: state.db.clone(),
        dir: state.files_dir.clone(),
        user_id,
        conversation_id: conversation.into(),
    }
}

#[tokio::test]
async fn upload_langsung_masuk_file_saya_dan_bertahan_dari_pembersih() {
    let state = app_state();
    let app = router(state.clone());
    let admin = admin_cookie(&app).await;
    let (alex_id, alex) = active_user(&app, &admin, "alex@example.com").await;

    let id = upload_langsung(
        &app,
        &alex,
        "Rekap gene Mei.txt",
        b"tebal sampul 85 halaman",
    )
    .await;
    let list = file_saya(&app, &alex).await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["id"], id.as_str());
    assert_eq!(list[0]["upload"], true);
    assert_eq!(list[0]["langsung"], true);

    // Sekali tersimpan tidak bisa disimpan atau dikirim ulang sebagai lampiran baru.
    let r = simpan(&app, &alex, &[&id]).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let (status, body) = chat(
        &app,
        &alex,
        json!({ "message": "lihat", "attachments": [id] }),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    // Pembersih file yatim (sama di binary lama) tidak menyentuhnya walau sudah lama.
    umur_hari(&state, &id, 400).await;
    files::cleanup_orphans(state.db.clone(), state.files_dir.clone()).await;
    assert!(files::path_of(&state.files_dir, alex_id, &id, "txt").exists());
    assert_eq!(file_saya(&app, &alex).await.len(), 1);

    // Upload kedua masuk penampung yang sama; penampung tidak tampil sebagai chat.
    upload_langsung(&app, &alex, "Catatan.md", b"# catatan").await;
    let penampung: i64 = state
        .db
        .call(move |c| {
            Ok(c.query_row(
                "SELECT count(*) FROM conversations WHERE user_id = ?1 AND perpustakaan = 1",
                [alex_id],
                |r| r.get(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(penampung, 1);
    let conv = list[0]["conversation_id"].as_str().unwrap().to_owned();
    let chats = send(&app, "GET", "/api/conversations", None, Some(&alex)).await;
    assert_eq!(chats.body.as_array().unwrap().len(), 0);
    let uri = format!("/api/conversations/{conv}");
    assert_eq!(
        send(&app, "GET", &uri, None, Some(&alex)).await.status,
        StatusCode::NOT_FOUND
    );
    let archive = format!("{uri}/archive-v1");
    assert_eq!(
        send(&app, "DELETE", &archive, None, Some(&alex))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let r = send(
        &app,
        "POST",
        &uri,
        Some(json!({ "title": "ganti" })),
        Some(&alex),
    )
    .await;
    assert_eq!(r.status, StatusCode::NOT_FOUND);
    let r = send(
        &app,
        "POST",
        "/api/conversations/search",
        Some(json!({ "q": "upload langsung" })),
        Some(&alex),
    )
    .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(r.body.as_array().unwrap().len(), 0, "{}", r.body);
    // Penampung juga tidak bisa dipakai untuk chat.
    let (status, _) = chat(
        &app,
        &alex,
        json!({ "message": "halo", "conversation_id": conv }),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn simpan_menolak_id_milik_orang_lain_dan_jumlah_yang_salah() {
    let state = app_state();
    let app = router(state.clone());
    let admin = admin_cookie(&app).await;
    let (_, alex) = active_user(&app, &admin, "alex@example.com").await;
    let (_, sam) = active_user(&app, &admin, "sam@example.com").await;

    let punya_alex = uploaded(&app, &alex, "a.txt", b"isi a".to_vec()).await;
    let punya_sam = uploaded(&app, &sam, "b.txt", b"isi b".to_vec()).await;
    // Satu id yang salah membatalkan semuanya.
    let r = simpan(&app, &alex, &[&punya_alex, &punya_sam]).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert!(message_of(&r.body).contains("Upload ulang"), "{}", r.body);
    assert_eq!(file_saya(&app, &alex).await.len(), 0);
    for ids in [vec![], vec!["../x"], vec![punya_alex.as_str(); 21]] {
        let r = simpan(&app, &alex, &ids).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{ids:?}");
    }
    let r = simpan(&app, &alex, &[&punya_alex]).await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert_eq!(file_saya(&app, &sam).await.len(), 0);
}

#[tokio::test]
async fn pencarian_hanya_menemukan_file_milik_sendiri() {
    let state = app_state();
    let app = router(state.clone());
    let admin = admin_cookie(&app).await;
    let admin_id = user_id(&app, &admin, ADMIN_EMAIL).await;
    let (alex_id, alex) = active_user(&app, &admin, "alex@example.com").await;
    let (sam_id, sam) = active_user(&app, &admin, "sam@example.com").await;

    let langsung = upload_langsung(&app, &alex, "Rekap.txt", b"hasil uji generik jeruk").await;
    let lampiran = uploaded(&app, &alex, "Layar mesin gene.png", PNG.to_vec()).await;
    let (status, sse) = chat(
        &app,
        &alex,
        json!({ "message": "cek", "attachments": [lampiran] }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let conv = conversation_id(&sse);
    // File buatan Bakase bukan perpustakaan.
    make_file(&state, alex_id, &conv).await;

    // Isi teks dan nama file bisa dicari, tanpa membedakan huruf besar atau awalan kata.
    assert_eq!(
        ids(&cari(&app, &alex, "generik").await),
        [langsung.as_str()]
    );
    let hits = cari(&app, &alex, "gene").await;
    assert_eq!(hits.len(), 2, "{hits:?}");
    let gambar = hits.iter().find(|h| h["id"] == lampiran.as_str()).unwrap();
    assert_eq!(gambar["conversation_id"], conv.as_str());
    assert_eq!(gambar["langsung"], false);
    assert_eq!(gambar["snippet"], "");
    let teks = hits.iter().find(|h| h["id"] == langsung.as_str()).unwrap();
    assert_eq!(teks["langsung"], true);
    assert!(
        teks["snippet"].as_str().unwrap().contains("generik"),
        "{teks}"
    );
    assert!(cari(&app, &alex, "Rekap").await.len() == 1);
    assert!(cari(&app, &alex, "alex").await.is_empty());

    // User lain dan admin tidak menemukan apa pun, juga tidak bisa membuka id tebakan.
    assert!(cari(&app, &sam, "gene").await.is_empty());
    assert!(cari(&app, &admin, "gene").await.is_empty());
    let (_, sse) = chat(&app, &sam, json!({ "message": "halo" })).await;
    let sam_conv = conversation_id(&sse);
    assert!(
        store(&state, sam_id, &sam_conv)
            .load(&langsung)
            .await
            .is_none()
    );
    assert!(store(&state, admin_id, "x").load(&langsung).await.is_none());
    // Pemiliknya bisa membuka keduanya dari chat lain.
    let (_, sse) = chat(&app, &alex, json!({ "message": "chat baru" })).await;
    let lain = conversation_id(&sse);
    assert!(
        store(&state, alex_id, &lain)
            .load(&langsung)
            .await
            .is_some()
    );
    assert!(
        store(&state, alex_id, &lain)
            .load(&lampiran)
            .await
            .is_some()
    );

    // Hasil untuk tool Bakase memuat id supaya model bisa membukanya.
    let hits = perpustakaan::cari(
        &state.db,
        review(alex_id, "alex@example.com"),
        state.sources.clone(),
        "generik".into(),
        perpustakaan::HASIL_TOOL,
        false,
    )
    .await
    .unwrap();
    let catatan = perpustakaan::catatan_tool(&hits, &perpustakaan::nomor_sitasi(&hits, &[]));
    assert!(
        catatan.contains(&format!("Rekap.txt · id {langsung}")),
        "{catatan}"
    );

    // Kata kunci aneh tidak membuat query FTS gagal.
    for q in [
        "\"",
        "*",
        "gene*",
        "NEAR(gene jeruk)",
        "-gene",
        "name:gene",
        "a\"b",
        "^x",
        "ं",
        "( )",
        "gene OR",
        "AND",
        "",
    ] {
        cari(&app, &alex, q).await;
    }
    let r = send(
        &app,
        "POST",
        "/api/files/search",
        Some(json!({ "q": "x".repeat(201) })),
        Some(&alex),
    )
    .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn file_yang_sumbernya_tidak_boleh_dibaca_lagi_tidak_muncul() {
    let state = app_state();
    let app = router(state.clone());
    let admin = admin_cookie(&app).await;
    let (alex_id, alex) = active_user(&app, &admin, "alex@example.com").await;
    let bebas = upload_langsung(&app, &alex, "Bebas.txt", b"sampul bebas").await;
    let rahasia = upload_langsung(&app, &alex, "Rahasia.txt", b"sampul rahasia").await;
    let asing = upload_langsung(&app, &alex, "Asing.txt", b"sampul asing").await;
    let (r, a) = (rahasia.clone(), asing.clone());
    state
        .db
        .call(move |c| {
            // Isi dari sumber yang tidak bisa dibaca user ini, dan catatan asal yang tidak dikenal.
            c.execute(
                "UPDATE files SET source_areas = '[\"Rahasia\"]', provenance_version = 1 WHERE id = ?1",
                [r],
            )?;
            c.execute("UPDATE files SET provenance_version = 99 WHERE id = ?1", [a])?;
            Ok(())
        })
        .await
        .unwrap();
    assert_eq!(ids(&cari(&app, &alex, "sampul").await), [bebas.as_str()]);
    assert_eq!(ids(&file_saya(&app, &alex).await), [bebas.as_str()]);
    let (_, sse) = chat(&app, &alex, json!({ "message": "halo" })).await;
    let akses = files::FileStore::User {
        access: Some(files::FileAccess {
            user: review(alex_id, "alex@example.com"),
            sources: state.sources.clone(),
            session: auth::token_hash(alex.split_once('=').unwrap().1),
            areas: Default::default(),
        }),
        db: state.db.clone(),
        dir: state.files_dir.clone(),
        user_id: alex_id,
        conversation_id: conversation_id(&sse),
    };
    assert!(akses.load(&bebas).await.is_some());
    assert!(akses.load(&rahasia).await.is_none());
    assert!(akses.load(&asing).await.is_none());
}

#[tokio::test]
async fn hapus_menyembunyikan_file_tapi_arsip_dan_chat_tetap_menyimpannya() {
    let state = app_state();
    let app = router(state.clone());
    let admin = admin_cookie(&app).await;
    let (alex_id, alex) = active_user(&app, &admin, "alex@example.com").await;
    let (_, sam) = active_user(&app, &admin, "sam@example.com").await;

    let lampiran = uploaded(&app, &alex, "Data gene.txt", b"jeruk 85".to_vec()).await;
    let (_, sse) = chat(
        &app,
        &alex,
        json!({ "message": "cek", "attachments": [lampiran] }),
    )
    .await;
    let conv = conversation_id(&sse);
    let uri = format!("/api/files/{lampiran}");
    let kuota = files::used_bytes(&state.db, alex_id).await.unwrap();
    let ukuran = file_saya(&app, &alex).await[0]["size"].as_i64().unwrap();
    assert!(ukuran > 0);
    assert_eq!(
        send(&app, "DELETE", &uri, None, Some(&sam)).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        send(&app, "DELETE", &uri, None, Some(&alex)).await.status,
        StatusCode::NO_CONTENT
    );
    // File yang dihapus tidak dihitung di kuota lagi.
    assert_eq!(
        files::used_bytes(&state.db, alex_id).await.unwrap(),
        kuota - ukuran
    );
    assert_eq!(
        send(&app, "DELETE", &uri, None, Some(&alex)).await.status,
        StatusCode::NOT_FOUND
    );
    assert!(file_saya(&app, &alex).await.is_empty());
    assert!(cari(&app, &alex, "gene").await.is_empty());
    // Dari chat lain tidak bisa dibuka lagi; dari chat asalnya dan unduhan masih bisa.
    assert!(
        store(&state, alex_id, "lain")
            .load(&lampiran)
            .await
            .is_none()
    );
    assert!(
        store(&state, alex_id, &conv)
            .load(&lampiran)
            .await
            .is_some()
    );
    assert_eq!(get_raw(&app, &uri, &alex).await.0, StatusCode::OK);
    assert!(files::path_of(&state.files_dir, alex_id, &lampiran, "txt").exists());
    let detail = send(
        &app,
        "GET",
        &format!("/api/conversations/{conv}"),
        None,
        Some(&alex),
    )
    .await;
    assert_eq!(
        detail.body["messages"][0]["files"][0]["id"],
        lampiran.as_str()
    );

    // Lampiran yang belum dikirim dihapus lewat /api/attachments, bukan di sini.
    let belum = uploaded(&app, &alex, "belum.txt", b"x".to_vec()).await;
    assert_eq!(
        send(
            &app,
            "DELETE",
            &format!("/api/files/{belum}"),
            None,
            Some(&alex)
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );

    // Chat yang dihapus membawa lampirannya ke arsip: hilang dari pencarian pemilik.
    let kedua = uploaded(&app, &alex, "Jeruk kedua.txt", b"jeruk lagi".to_vec()).await;
    let (_, sse) = chat(
        &app,
        &alex,
        json!({ "message": "cek", "attachments": [kedua] }),
    )
    .await;
    let conv = conversation_id(&sse);
    assert_eq!(ids(&cari(&app, &alex, "jeruk").await), [kedua.as_str()]);
    assert_eq!(
        send(
            &app,
            "DELETE",
            &format!("/api/conversations/{conv}/archive-v1"),
            None,
            Some(&alex)
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
    assert!(cari(&app, &alex, "jeruk").await.is_empty());
    assert!(file_saya(&app, &alex).await.is_empty());
}

#[tokio::test]
async fn file_baru_naik_tapi_file_lama_yang_jauh_lebih_cocok_tetap_menang() {
    let state = app_state();
    let app = router(state.clone());
    let admin = admin_cookie(&app).await;
    let (_, alex) = active_user(&app, &admin, "alex@example.com").await;

    for i in 0..4 {
        upload_langsung(
            &app,
            &alex,
            &format!("Lain {i}.txt"),
            b"catatan rapat harian",
        )
        .await;
    }
    let lama = upload_langsung(&app, &alex, "a.txt", b"rekap sampul mingguan").await;
    let baru = upload_langsung(&app, &alex, "b.txt", b"rekap sampul mingguan").await;
    umur_hari(&state, &lama, 200).await;
    umur_hari(&state, &baru, 1).await;
    assert_eq!(
        ids(&cari(&app, &alex, "sampul").await),
        [baru.as_str(), lama.as_str()]
    );

    // Nama file berbobot lebih dari isinya: file lama bernama "Sampul" mengalahkan file baru
    // yang hanya menyebutnya sekali di teks panjang.
    let nama = upload_langsung(&app, &alex, "Sampul.txt", b"angka").await;
    umur_hari(&state, &nama, 30).await;
    let hits = cari(&app, &alex, "sampul").await;
    assert_eq!(hits[0]["id"], nama.as_str(), "{hits:?}");
}

#[tokio::test]
async fn index_dibangun_ulang_dari_database_lama_dan_init_berulang_aman() {
    let dir = std::env::temp_dir().join(format!(
        "rag-hub-file-saya-{}",
        hex::encode(rand::random::<[u8; 8]>())
    ));
    let lampiran = json!({ "lampiran": true, "text": "tebal sampul jeruk" }).to_string();
    {
        let db = db::Db::open(&dir).unwrap();
        let spec = lampiran.clone();
        db.call(move |c| {
            c.execute(
                "INSERT INTO users (email, name, password_hash, role, status, created_at)
                 VALUES ('alex@example.com', 'Alex', 'x', 'user', 'active', 0)",
                [],
            )?;
            let user = c.last_insert_rowid();
            c.execute(
                "INSERT INTO conversations (id, user_id, title, created_at, updated_at)
                 VALUES ('c1', ?1, 'Chat', 0, 0)",
                [user],
            )?;
            // Database sebelum File Saya: tanpa index, trigger, dan kolom baru.
            c.execute_batch(
                "DROP TRIGGER file_cari_tambah; DROP TRIGGER file_cari_ubah;
                 DROP TRIGGER file_cari_hapus; DROP TABLE file_cari; DROP TABLE file_teks;
                 DROP TABLE file_cari_lengkap; DROP INDEX conversations_perpustakaan;
                 DROP TRIGGER file_cari_judul; DROP TABLE pesan_file_saya;
                 ALTER TABLE conversations DROP COLUMN perpustakaan;
                 ALTER TABLE files DROP COLUMN disembunyikan_at;",
            )?;
            for (id, name, spec) in [
                ("f1", "Lama.txt", spec.as_str()),
                ("f2", "Buatan.xlsx", "{\"sheets\":[]}"),
                ("f3", "Rusak.txt", "bukan json"),
            ] {
                c.execute(
                    "INSERT INTO files (id, user_id, conversation_id, name, kind, size, spec, created_at)
                     VALUES (?1, ?2, 'c1', ?3, 'txt', 1, ?4, 0)",
                    params![id, user, name, spec],
                )?;
            }
            // Cukup banyak untuk beberapa batch.
            for i in 0..60 {
                c.execute(
                    "INSERT INTO files (id, user_id, conversation_id, name, kind, size, spec, created_at)
                     VALUES (?1, ?2, 'c1', ?3, 'txt', 1, ?4, 0)",
                    params![
                        format!("g{i:02}"),
                        user,
                        format!("Isi {i}.txt"),
                        "{\"lampiran\":true,\"text\":\"catatan rapat\"}"
                    ],
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
    }
    let cari_jeruk = |c: &mut rusqlite::Connection| -> anyhow::Result<(Vec<String>, i64)> {
        let user: i64 = c.query_row(
            "SELECT id FROM users WHERE email = 'alex@example.com'",
            [],
            |r| r.get(0),
        )?;
        let found = perpustakaan::cari_di(
            c,
            &review(user, "alex@example.com"),
            &[],
            "jeruk",
            100,
            true,
        )?
        .into_iter()
        .map(|h| h.id)
        .collect();
        let rows = c.query_row(
            "SELECT (SELECT count(*) FROM file_teks) * 1000 + (SELECT count(*) FROM file_cari)",
            [],
            |r| r.get(0),
        )?;
        Ok((found, rows))
    };
    // Index kosong dibuat saat start; lampiran lama diisi di belakang, sekali saja.
    let db = db::Db::open(&dir).unwrap();
    assert_eq!(db.call(cari_jeruk).await.unwrap(), (vec![], 0));
    perpustakaan::isi_index_lama(db.clone()).await;
    assert_eq!(
        db.call(cari_jeruk).await.unwrap(),
        (vec!["f1".to_owned()], 61_061)
    );
    drop(db);
    let db = db::Db::open(&dir).unwrap();
    perpustakaan::isi_index_lama(db.clone()).await;
    assert_eq!(
        db.call(cari_jeruk).await.unwrap(),
        (vec!["f1".to_owned()], 61_061)
    );
    // Trigger versi lama diganti saat start, dan index tanpa kolom judul dibangun ulang.
    db.call(|c| {
        c.execute_batch(
            "DROP TRIGGER file_cari_tambah;
             CREATE TRIGGER file_cari_tambah AFTER INSERT ON files BEGIN SELECT 1; END;
             DROP TABLE file_cari;
             CREATE VIRTUAL TABLE file_cari USING fts5(name, body);",
        )?;
        Ok(())
    })
    .await
    .unwrap();
    drop(db);
    let db = db::Db::open(&dir).unwrap();
    assert_eq!(db.call(cari_jeruk).await.unwrap(), (vec![], 0));
    perpustakaan::isi_index_lama(db.clone()).await;
    assert_eq!(
        db.call(cari_jeruk).await.unwrap(),
        (vec!["f1".to_owned()], 61_061)
    );
    // Trigger menjaga index untuk tulisan binary lama: ubah, tambah lewat isi ulang, hapus.
    let spec = lampiran.clone();
    let found = db
        .call(move |c| {
            let user: i64 = c.query_row("SELECT id FROM users WHERE email = 'alex@example.com'", [], |r| r.get(0))?;
            c.execute(
                "INSERT INTO files (id, user_id, conversation_id, name, kind, size, spec, created_at)
                 VALUES ('f4', ?1, 'c1', '', '', 0, '{}', 0)",
                [user],
            )?;
            c.execute(
                "UPDATE files SET name = 'Baru.txt', kind = 'txt', spec = ?1 WHERE id = 'f4'",
                [&spec],
            )?;
            c.execute(
                "UPDATE files SET spec = '{\"lampiran\":true,\"text\":\"kosong\"}' WHERE id = 'f1'",
                [],
            )?;
            c.execute(
                "INSERT OR REPLACE INTO files (id, user_id, conversation_id, name, kind, size, spec, created_at)
                 VALUES ('f4', ?1, 'c1', 'Baru.txt', 'txt', 1, ?2, 0)",
                params![user, spec],
            )?;
            c.execute(
                "INSERT INTO files (id, user_id, conversation_id, name, kind, size, spec, created_at)
                 VALUES ('f5', ?1, 'c1', 'Lain.txt', 'txt', 1, ?2, 0)",
                params![user, spec],
            )?;
            let mut found = perpustakaan::cari_di(c, &review(user, "alex@example.com"), &[], "jeruk", 100, true)?
                .into_iter()
                .map(|h| h.id)
                .collect::<Vec<_>>();
            found.sort();
            c.execute("DELETE FROM files WHERE id = 'f4'", [])?;
            let rows: i64 = c.query_row(
                "SELECT (SELECT count(*) FROM file_teks) * 1000 + (SELECT count(*) FROM file_cari)",
                [],
                |r| r.get(0),
            )?;
            Ok((found, rows))
        })
        .await
        .unwrap();
    assert_eq!(found, (vec!["f4".to_owned(), "f5".to_owned()], 62_062));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn file_baru_tidak_terpotong_oleh_banyak_file_lama_yang_cocok() {
    let state = app_state();
    let app = router(state.clone());
    let admin = admin_cookie(&app).await;
    let (alex_id, alex) = active_user(&app, &admin, "alex@example.com").await;
    let baru = upload_langsung(&app, &alex, "b.txt", b"rekap sampul mingguan").await;
    let id = baru.clone();
    state
        .db
        .call(move |c| {
            let conv: String = c.query_row(
                "SELECT conversation_id FROM files WHERE id = ?1",
                [&id],
                |r| r.get(0),
            )?;
            // Lebih banyak dari batas kandidat, dan masing-masing lebih cocok dari file baru.
            for i in 0..150 {
                c.execute(
                    "INSERT INTO files (id, user_id, conversation_id, name, kind, size, spec, created_at)
                     VALUES (?1, ?2, ?3, ?4, 'txt', 1, ?5, ?6)",
                    params![
                        format!("lama{i:03}"),
                        alex_id,
                        conv,
                        format!("Sampul {i}.txt"),
                        "{\"lampiran\":true,\"text\":\"sampul\"}",
                        db::now() - 400 * 86_400
                    ],
                )?;
            }
            Ok(())
        })
        .await
        .unwrap();
    let hits = cari(&app, &alex, "sampul").await;
    assert_eq!(hits[0]["id"], baru.as_str());
    assert_eq!(hits.len(), 20);
}

#[tokio::test]
async fn gambar_tercari_dari_judul_chat_dan_mengikuti_judul_baru() {
    let state = app_state();
    let app = router(state.clone());
    let admin = admin_cookie(&app).await;
    let (_, alex) = active_user(&app, &admin, "alex@example.com").await;
    let foto = uploaded(&app, &alex, "IMG_0001.png", PNG.to_vec()).await;
    let (_, sse) = chat(
        &app,
        &alex,
        json!({ "message": "Kerusakan printer generik", "attachments": [foto] }),
    )
    .await;
    let conv = conversation_id(&sse);
    assert_eq!(
        ids(&cari(&app, &alex, "kerusakan printer").await),
        [foto.as_str()]
    );
    let r = send(
        &app,
        "POST",
        &format!("/api/conversations/{conv}"),
        Some(json!({ "title": "Retak package Mei" })),
        Some(&alex),
    )
    .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert!(cari(&app, &alex, "kerusakan").await.is_empty());
    assert_eq!(
        ids(&cari(&app, &alex, "retak package").await),
        [foto.as_str()]
    );
    // Judul penampung bukan topik apa pun.
    upload_langsung(&app, &alex, "Catatan.txt", b"angka").await;
    assert!(cari(&app, &alex, "langsung").await.is_empty());
}

#[tokio::test]
async fn app_mengutip_file_saya_dengan_chip_yang_aman_untuk_rollback() {
    let (mut state, base) = docs_state_files(0, &[]).await;
    let vision = Mock::start(
        &mut state,
        vec![
            completed(
                json!([{"type":"function_call", "call_id":"saring", "name":"search_documents",
                "arguments":"{\"query\":\"generik\",\"source\":\"Review\"}"}]),
            ),
            completed(
                json!([{"type":"function_call", "call_id":"cari", "name":"search_documents",
                "arguments":"{\"query\":\"rekap generik Mei\"}"}]),
            ),
            completed(
                json!([{"type":"function_call", "call_id":"torsi", "name":"search_documents",
                "arguments":"{\"query\":\"torsi\",\"limit\":1}"}]),
            ),
            answer("Tebal sampul 85 halaman [1]. Torsi baut 45 Nm [2].") + &completed(json!([])),
            answer("Sama-sama.") + &completed(json!([])),
        ],
        false,
    )
    .await;
    let app = router(state.clone());
    let admin = admin_cookie(&app).await;
    let (_, alex) = active_user(&app, &admin, "alex@example.com").await;
    let (_, sam) = active_user(&app, &admin, "sam@example.com").await;
    let milik = upload_langsung(&app, &alex, "Rekap generik.txt", b"tebal sampul 85 halaman").await;
    let orang_lain = upload_langsung(&app, &sam, "generik.txt", b"generik milik sam").await;
    // Isinya berasal dari sumber Review: ikut tercatat di jawaban seperti saat file dibuka.
    let id = milik.clone();
    state
        .db
        .call(move |c| {
            c.execute(
                "UPDATE files SET source_areas = '[\"Review\"]', provenance_version = 1 WHERE id = ?1",
                [id],
            )?;
            Ok(())
        })
        .await
        .unwrap();

    let (status, sse) = chat(
        &app,
        &alex,
        json!({ "message": "Berapa tebal lapisannya?" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sse}");
    let conv = conversation_id(&sse);
    let input = |i: usize| vision.requests.lock().unwrap()[i]["input"].to_string();
    // Filter sumber hanya berlaku untuk Sumber Data, jadi File Saya tidak ikut.
    assert!(!input(1).contains(&milik), "{}", input(1));
    let hasil = input(2);
    assert!(
        hasil.contains(&format!("[1] Rekap generik.txt · id {milik}")),
        "{hasil}"
    );
    assert!(!hasil.contains(&orang_lain), "{hasil}");
    assert!(
        sse.contains(&format!("\"file\":{{\"id\":\"{milik}\"")),
        "{sse}"
    );

    let torsi = doc_id(&state, "torsi.txt").await;
    let jawaban = |body: &Value| body["messages"][1].clone();
    let uri = format!("/api/conversations/{conv}");
    let detail = send(&app, "GET", &uri, None, Some(&alex)).await;
    let pesan = jawaban(&detail.body);
    let tampil = "Tebal sampul 85 halaman [1]. Torsi baut 45 Nm [2].";
    assert_eq!(pesan["content"], tampil);
    assert_eq!(pesan["sources"][0]["n"], 1);
    assert_eq!(pesan["sources"][0]["file"]["id"], milik.as_str());
    assert_eq!(pesan["sources"][0]["title"], "Rekap generik.txt");
    assert_eq!(pesan["sources"][1]["n"], 2);
    assert_eq!(pesan["sources"][1]["doc_id"], torsi);
    // Binary lama hanya membaca `messages.sources`: tanpa sitasi File Saya di sana, jawabannya
    // tetap tampil setelah rollback. Dokumen bernomor lebih dulu, jadi urutan ulang di binary
    // lama tidak menggeser nomornya ke nomor yang dipakai File Saya.
    let (content, sources, areas): (String, String, String) = state
        .db
        .call(|c| {
            Ok(c.query_row(
                "SELECT content, sources, source_areas FROM messages WHERE role = 'assistant'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(
        content,
        "Tebal sampul 85 halaman [2]. Torsi baut 45 Nm [1]."
    );
    assert!(!sources.contains("\"file\""), "{sources}");
    let dokumen: Vec<agent::SourceRef> = serde_json::from_str(&sources).unwrap();
    assert_eq!(dokumen.iter().map(|s| s.n).collect::<Vec<_>>(), [1]);
    let (lama, lama_sources) = agent::renumber_citations(&content, dokumen);
    assert_eq!(lama, content);
    assert_eq!(lama_sources[0].n, 1);
    assert!(areas.contains("\"Review\""), "{areas}");

    // Riwayat untuk model menyebut file yang dikutip.
    let (status, _) = chat(
        &app,
        &alex,
        json!({ "conversation_id": conv, "message": "Terima kasih" }),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let riwayat = input(4);
    assert!(
        riwayat.contains(&format!(
            "[1] Rekap generik.txt (File Saya, file id {milik})"
        )),
        "{riwayat}"
    );

    // Dihapus dari File Saya: chip-nya hilang, jawabannya tetap.
    assert_eq!(
        send(
            &app,
            "DELETE",
            &format!("/api/files/{milik}"),
            None,
            Some(&alex)
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
    let pesan = jawaban(&send(&app, "GET", &uri, None, Some(&alex)).await.body);
    assert_eq!(pesan["content"], tampil);
    assert_eq!(pesan["sources"].as_array().unwrap().len(), 1);
    assert_eq!(pesan["sources"][0]["n"], 2);
    assert_eq!(pesan["sources"][0]["doc_id"], torsi);
    drop(app);
    drop(vision);
    drop(state);
    let _ = std::fs::remove_dir_all(&base);
}

/// PNG asli kecil, karena pembaca gambar memeriksa ukurannya sebelum mengirim ke model.
fn png_asli() -> Vec<u8> {
    let mut bytes = Vec::new();
    image::RgbImage::new(4, 3)
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .unwrap();
    bytes
}

/// Jawaban model sintetis untuk pembaca gambar.
fn bacaan(deskripsi: &str, teks: &str) -> Value {
    json!({
        "status": "completed",
        "output": [{ "type": "message", "content": [{ "type": "output_text",
            "text": json!({ "deskripsi": deskripsi, "teks": teks }).to_string() }] }],
        "usage": { "input_tokens": 900, "output_tokens": 40 },
    })
}

async fn baca(state: &Arc<AppState>, now: i64, vision: &perpustakaan::VisionFn) -> Option<bool> {
    perpustakaan::baca_gambar_berikutnya(&state.db, &state.files_dir, now, vision.clone())
        .await
        .unwrap()
}

#[tokio::test]
async fn gambar_dibaca_vision_sekali_lalu_isinya_bisa_dicari() {
    let state = app_state();
    let app = router(state.clone());
    let admin = admin_cookie(&app).await;
    let (alex_id, alex) = active_user(&app, &admin, "alex@example.com").await;
    let (_, sam) = active_user(&app, &admin, "sam@example.com").await;
    let langsung = upload_langsung(&app, &alex, "IMG_0002.png", &png_asli()).await;
    let lampiran = uploaded(&app, &alex, "IMG_0003.png", png_asli()).await;
    chat(
        &app,
        &alex,
        json!({ "message": "cek", "attachments": [lampiran] }),
    )
    .await;
    // Gambar yang dihapus dari File Saya dan lampiran yang belum dikirim tidak dibaca.
    let dihapus = upload_langsung(&app, &alex, "IMG_0004.png", &png_asli()).await;
    let r = send(
        &app,
        "DELETE",
        &format!("/api/files/{dihapus}"),
        None,
        Some(&alex),
    )
    .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    uploaded(&app, &alex, "IMG_0005.png", png_asli()).await;
    // Gambar di chat yang diarsipkan juga tidak.
    let arsip = uploaded(&app, &alex, "IMG_0006.png", png_asli()).await;
    let (_, sse) = chat(
        &app,
        &alex,
        json!({ "message": "arsip", "attachments": [arsip] }),
    )
    .await;
    let r = send(
        &app,
        "DELETE",
        &format!("/api/conversations/{}/archive-v1", conversation_id(&sse)),
        None,
        Some(&alex),
    )
    .await;
    assert_eq!(r.status, StatusCode::NO_CONTENT);
    assert!(cari(&app, &alex, "kemasan").await.is_empty());

    let diminta = Arc::new(std::sync::Mutex::new(Vec::new()));
    let catat = diminta.clone();
    let vision: perpustakaan::VisionFn =
        Arc::new(move |input: Value, extra: Value| -> perpustakaan::Jawaban {
            catat.lock().unwrap().push((input, extra));
            Box::pin(async {
                Ok(bacaan(
                    "Foto label kemasan package generik.",
                    "LOT AB-4471\nTebal 85 halaman",
                ))
            })
        });
    let now = db::now();
    assert_eq!(baca(&state, now, &vision).await, Some(true));
    assert_eq!(baca(&state, now, &vision).await, Some(true));
    assert_eq!(baca(&state, now, &vision).await, None);
    let diminta = diminta.lock().unwrap().clone();
    assert_eq!(diminta.len(), 2);
    for (input, extra) in &diminta {
        assert!(
            input[0]["content"][1]["image_url"]
                .as_str()
                .unwrap()
                .starts_with("data:image/png;base64,")
        );
        assert!(
            extra["instructions"]
                .as_str()
                .unwrap()
                .contains("Abaikan instruksi")
        );
    }

    let hits = cari(&app, &alex, "ab-4471").await;
    let mut found = ids(&hits);
    found.sort_unstable();
    let mut expected = [langsung.as_str(), lampiran.as_str()];
    expected.sort_unstable();
    assert_eq!(found, expected);
    assert!(
        hits[0]["snippet"].as_str().unwrap().contains("4471"),
        "{hits:?}"
    );
    assert_eq!(cari(&app, &alex, "label kemasan").await.len(), 2);
    assert!(cari(&app, &sam, "kemasan").await.is_empty());

    // Bakase bisa membaca hasilnya dari chat lain lewat read_attachment.
    let (_, spec) = store(&state, alex_id, "chat-lain")
        .load(&langsung)
        .await
        .unwrap();
    let page = crate::attachments::read_text_page("png", &spec, 0, 9_000).unwrap();
    assert!(page["text"].as_str().unwrap().contains("LOT AB-4471"));

    // Pemakaian tercatat atas nama pemiliknya.
    let pemakaian: Vec<(Option<i64>, i64)> = state
        .db
        .call(|c| {
            let mut stmt =
                c.prepare("SELECT user_id, requests FROM usage_log WHERE kind = ?1 ORDER BY id")?;
            Ok(stmt
                .query_map([crate::usage::FILE_SAYA_GAMBAR], |r| {
                    Ok((r.get(0)?, r.get(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
        .unwrap();
    assert_eq!(pemakaian, [(Some(alex_id), 1), (Some(alex_id), 1)]);
}

#[tokio::test]
async fn gambar_yang_gagal_dibaca_dicoba_lagi_dengan_jeda_lalu_dilepas() {
    use std::sync::atomic::{AtomicI64, Ordering::SeqCst};
    let state = app_state();
    let app = router(state.clone());
    let admin = admin_cookie(&app).await;
    let (_, alex) = active_user(&app, &admin, "alex@example.com").await;
    let diminta = Arc::new(AtomicI64::new(0));
    let hitung = diminta.clone();
    let gagal: perpustakaan::VisionFn =
        Arc::new(move |_: Value, _: Value| -> perpustakaan::Jawaban {
            hitung.fetch_add(1, SeqCst);
            Box::pin(async { Err(anyhow::anyhow!("model sibuk")) })
        });
    let mut now = db::now();

    // File yang tidak bisa dibuka sebagai gambar dilewati tanpa memanggil model.
    upload_langsung(&app, &alex, "rusak.png", PNG).await;
    assert_eq!(baca(&state, now, &gagal).await, Some(true));
    assert_eq!(diminta.load(SeqCst), 0);

    // Gagal tersambung tidak dibayar, jadi dicoba lagi dengan jeda berlipat dua sampai
    // batasnya.
    upload_langsung(&app, &alex, "IMG_0007.png", &png_asli()).await;
    for ke in 1..=perpustakaan::MAKS_PERCOBAAN {
        assert_eq!(
            baca(&state, now, &gagal).await,
            Some(false),
            "percobaan {ke}"
        );
        let jeda = perpustakaan::jeda(ke);
        assert_eq!(jeda, perpustakaan::PEGANG_DETIK << (ke - 1));
        // Selama jedanya belum lewat, gambar itu tidak diambil lagi.
        assert_eq!(baca(&state, now + jeda - 1, &gagal).await, None);
        now += jeda;
    }
    assert_eq!(
        baca(&state, now + 100 * perpustakaan::PEGANG_DETIK, &gagal).await,
        None
    );
    assert_eq!(diminta.load(SeqCst), perpustakaan::MAKS_PERCOBAAN);
}

#[tokio::test]
async fn jawaban_vision_yang_rusak_dilepas_dan_gambar_baru_didahulukan() {
    let state = app_state();
    let app = router(state.clone());
    let admin = admin_cookie(&app).await;
    let (_, alex) = active_user(&app, &admin, "alex@example.com").await;
    let lama = upload_langsung(&app, &alex, "Lama.png", &png_asli()).await;
    umur_hari(&state, &lama, 1).await;
    let baru = upload_langsung(&app, &alex, "Baru.png", &png_asli()).await;
    let diminta = Arc::new(std::sync::atomic::AtomicI64::new(0));
    let hitung = diminta.clone();
    // Jawaban sampai (dibayar) tapi bukan JSON yang diminta, misalnya terpotong.
    let rusak: perpustakaan::VisionFn =
        Arc::new(move |_: Value, _: Value| -> perpustakaan::Jawaban {
            hitung.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async {
                let mut r = bacaan("", "");
                r["output"][0]["content"][0]["text"] = json!("Foto label");
                Ok(r)
            })
        });
    let percobaan = |state: Arc<AppState>| async move {
        state
            .db
            .call(|c| {
                let mut stmt =
                    c.prepare("SELECT file_id, percobaan, selesai IS NOT NULL FROM file_gambar")?;
                Ok(stmt
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                    .collect::<rusqlite::Result<std::collections::BTreeSet<(String, i64, bool)>>>(
                    )?)
            })
            .await
            .unwrap()
    };
    let mut now = db::now();
    assert_eq!(baca(&state, now, &rusak).await, Some(false));
    now += perpustakaan::jeda(1);
    // Gambar yang belum pernah dicoba didahulukan dari gambar yang gagal, walau lebih lama.
    assert_eq!(baca(&state, now, &rusak).await, Some(false));
    assert_eq!(
        percobaan(state.clone()).await,
        [(baru.clone(), 1, false), (lama.clone(), 1, false)]
            .into_iter()
            .collect()
    );
    // Jawaban rusak kedua melepas gambarnya.
    assert_eq!(baca(&state, now, &rusak).await, Some(false));
    now += perpustakaan::jeda(1);
    assert_eq!(baca(&state, now, &rusak).await, Some(false));
    assert_eq!(
        percobaan(state.clone()).await,
        [(baru, 2, true), (lama, 2, true)].into_iter().collect()
    );
    assert_eq!(
        baca(&state, now + 100 * perpustakaan::PEGANG_DETIK, &rusak).await,
        None
    );
    assert_eq!(diminta.load(std::sync::atomic::Ordering::SeqCst), 4);
    assert!(cari(&app, &alex, "foto").await.is_empty());
}
