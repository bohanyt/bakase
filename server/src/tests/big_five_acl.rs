use super::{
    chat_trace::{Mock, answer, completed},
    *,
};
use sha2::{Digest, Sha256};

const PROTECTED: &str = "Kalimat osilasi sintetis.";

pub(super) async fn microsoft_cookie(
    state: &AppState,
    id: i64,
    linked_email: &str,
    verified_email: &str,
) -> String {
    let token = auth::new_token();
    let hash = auth::token_hash(&token);
    let email = linked_email.to_owned();
    let verified = verified_email.to_ascii_lowercase();
    state
        .db
        .call(move |c| {
            c.execute(
                "INSERT OR IGNORE INTO microsoft_identities VALUES ('tenant-uji', ?1, ?1)",
                [id],
            )?;
            c.execute(
                "INSERT OR IGNORE INTO microsoft_addresses VALUES (?1, ?2, 1)",
                rusqlite::params![email, id],
            )?;
            c.execute(
                "INSERT INTO microsoft_primary_emails VALUES (?1, ?2) ON CONFLICT(user_id) DO UPDATE SET email = excluded.email",
                rusqlite::params![id, verified],
            )?;
            c.execute(
            "INSERT INTO sessions (token_hash, user_id, created_at, expires_at,
                                   microsoft_tenant, microsoft_oid, microsoft_email, microsoft_verified_emails)
             VALUES (?1, ?2, ?3, ?4, 'tenant-uji', ?5, ?6, json_array(?6))",
            rusqlite::params![hash, id, db::now(), db::now() + 3600, id.to_string(), verified],
        )?;
            Ok(())
        })
        .await
        .unwrap();
    format!("{}={token}", auth::SESSION_COOKIE)
}

async fn fixture() -> (Arc<AppState>, std::path::PathBuf, i64, String) {
    let pdf = ingest::minimal_pdf(&[""]);
    fixture_with("scan.pdf", pdf, Some(PROTECTED), true).await
}

/// Satu dokumen ARCHIVE di sumber Big Five. Akses Big Five user datang dari grant dan sesi
/// Microsoft. Label `Big Five` lama di `user_departments` (`stored_label`) dihapus saat startup,
/// tetapi kalau masih ada, sesi membuangnya dan label itu tidak memberi akses.
async fn fixture_with(
    title: &str,
    document: Vec<u8>,
    text: Option<&str>,
    stored_label: bool,
) -> (Arc<AppState>, std::path::PathBuf, i64, String) {
    let root = std::env::temp_dir().join(format!("rag-hub-akses-{}", rand::random::<u64>()));
    let area = root.join("source");
    std::fs::create_dir_all(area.join(".extracted-text")).unwrap();
    let id = "0123abcd-fake";
    let revision = hex::encode(Sha256::digest(&document));
    let name = format!("{id}_{revision}_{title}");
    std::fs::write(area.join(&name), document).unwrap();
    if let Some(text) = text {
        std::fs::write(
            area.join(".extracted-text")
                .join(format!("{id}_{revision}.md")),
            text,
        )
        .unwrap();
    }
    let digest = text.map(|text| hex::encode(Sha256::digest(text)));
    std::fs::write(
        area.join(".archive-snapshot.json"),
        json!({
            "expectedApproved": 1,
            "documents": [{"id": id, "revision": revision, "name": name, "textSha256": digest}]
        })
        .to_string(),
    )
    .unwrap();
    let cfg_path = root.join("config.toml");
    std::fs::write(
        &cfg_path,
        r#"
data_dir = "data"
[azure]
endpoint = "http://127.0.0.1:9"
deployment = "uji"
[[sources]]
name = "Big Five"
path = "source"
visibility = { type = "departemen", departments = ["Big Five"] }
"#,
    )
    .unwrap();
    let cfg = config::Config::load(&cfg_path).unwrap();
    ingest::run(&cfg, false, None).await.unwrap();
    let mut state = state_with(
        db::Db::open(&cfg.data_dir).unwrap(),
        Some(Arc::new(search::DocIndex::open(&cfg.data_dir).unwrap())),
        cfg.sources,
    );
    Arc::get_mut(&mut state).unwrap().files_dir = root.join("files");
    let (id, email) = state
        .db
        .call(move |c| {
            let (id, email): (i64, String) = c.query_row(
                "SELECT id,email FROM users WHERE email = ?1",
                [ADMIN_EMAIL],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            if stored_label {
                store_label(c, id)?;
            }
            c.execute("INSERT INTO big_five_grants VALUES (?1)", [&email])?;
            Ok((id, email))
        })
        .await
        .unwrap();
    (state, root, id, email)
}

fn tool(name: &str, args: Value) -> String {
    completed(
        json!([{"type":"function_call","call_id":name,"name":name,"arguments":args.to_string()}]),
    )
}

fn store_label(c: &rusqlite::Connection, user: i64) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO user_departments VALUES (?1, 'Big Five')",
        [user],
    )?;
    Ok(())
}

async fn revoke(state: &AppState) {
    state
        .db
        .call(|c| {
            c.execute("DELETE FROM big_five_grants", [])?;
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn derived_content_checks_current_areas_in_every_reader() {
    let (mut state, root, user, email) = fixture().await;
    let vision = Mock::start(
        &mut state,
        vec![
            tool("search_documents", json!({"query":"osilasi"})),
            tool(
                "create_xlsx",
                json!({
                "filename":"Uji", "sheets":[{"name":"Data", "columns":[{"header":"Uji"}], "rows":[[PROTECTED]]}]
                }),
            ),
            answer(PROTECTED) + &completed(json!([])),
            answer("Jawaban lanjutan.") + &completed(json!([])),
        ],
        false,
    )
    .await;
    let app = router(state.clone());
    let password = admin_cookie(&app).await;
    let microsoft = microsoft_cookie(&state, user, &email, &email).await;
    let (_, sse) = chat(&app, &microsoft, json!({"message":"Buat berkas."})).await;
    assert!(sse.contains(PROTECTED) && sse.contains("event: file"));
    let id = conversation_id(&sse);
    let uri = format!("/api/conversations/{id}");
    let detail = send(&app, "GET", &uri, None, Some(&microsoft)).await.body;
    assert_eq!(detail["messages"][1]["content"], PROTECTED);
    let message = detail["messages"][1]["id"].as_i64().unwrap();
    let file = detail["messages"][1]["files"][0]["id"].as_str().unwrap();
    let submit = format!("/api/messages/{message}/feedback");
    let feedback = "/api/admin/feedback";
    assert_eq!(
        send(
            &app,
            "POST",
            &submit,
            Some(json!({"rating":"down","comment":PROTECTED})),
            Some(&microsoft)
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
    let own_feedback = send(&app, "GET", feedback, None, Some(&microsoft))
        .await
        .body;
    assert_eq!(own_feedback["items"][0]["comment"], PROTECTED);
    let password_feedback = send(&app, "GET", feedback, None, Some(&password))
        .await
        .body;
    assert_eq!(
        password_feedback["items"][0]["comment"],
        acl::ACCESS_REVOKED
    );
    assert!(password_feedback["items"][0]["answer"].is_null());
    assert_eq!(
        send(
            &app,
            "POST",
            &format!("/api/messages/{message}/feedback"),
            Some(json!({"rating":"down","share":true})),
            Some(&microsoft)
        )
        .await
        .status,
        StatusCode::NO_CONTENT
    );
    let client = |cookie: &str| files::FileStore::User {
        db: state.db.clone(),
        dir: state.files_dir.clone(),
        user_id: user,
        conversation_id: id.clone(),
        access: Some(files::FileAccess {
            user: acl::AuthUser {
                id: user,
                email: email.clone(),
                name: "Uji".into(),
                departments: vec![],
                big_five: true,
                role: acl::Role::Admin,
            },
            session: auth::token_hash(cookie.split_once('=').unwrap().1),
            sources: state.sources.clone(),
            areas: Default::default(),
        }),
    };
    let store = client(&microsoft);
    assert!(store.load(file).await.is_some());
    let api_file = format!("/api/files/{file}");
    for target in [
        &api_file,
        &format!("{api_file}/preview"),
        &format!("{api_file}/sheet"),
    ] {
        assert_eq!(get_raw(&app, target, &microsoft).await.0, StatusCode::OK);
        assert_eq!(
            get_raw(&app, target, &password).await.0,
            StatusCode::NOT_FOUND
        );
    }
    let search = json!({"q":"osilasi"});
    let found = send(
        &app,
        "POST",
        "/api/conversations/search",
        Some(search.clone()),
        Some(&microsoft),
    )
    .await;
    assert_eq!(found.body[0]["id"], id);
    let raw = app
        .clone()
        .oneshot(
            Request::builder()
                .uri(&uri)
                .header(header::COOKIE, &microsoft)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(raw.headers()[header::CACHE_CONTROL], "private, no-store");
    assert_eq!(
        send(&app, "GET", feedback, None, Some(&microsoft))
            .await
            .body["items"][0]["answer"],
        PROTECTED
    );
    assert_eq!(
        send(&app, "GET", feedback, None, Some(&password))
            .await
            .body["items"][0]["answer"],
        acl::ACCESS_REVOKED
    );

    revoke(&state).await;
    let detail = send(&app, "GET", &uri, None, Some(&microsoft)).await.body;
    assert_eq!(detail["messages"][1]["content"], acl::ACCESS_REVOKED);
    assert_eq!(detail["messages"][1]["files"], json!([]));
    assert_eq!(
        send(
            &app,
            "POST",
            "/api/conversations/search",
            Some(search),
            Some(&microsoft)
        )
        .await
        .body,
        json!([])
    );
    assert_eq!(
        send(&app, "GET", "/api/files", None, Some(&microsoft))
            .await
            .body,
        json!([])
    );
    assert!(store.load(file).await.is_none());
    let (_, sse) = chat(
        &app,
        &microsoft,
        json!({"conversation_id":id,"message":"Lanjutkan."}),
    )
    .await;
    assert!(sse.contains("Jawaban lanjutan."));
    {
        let requests = vision.requests.lock().unwrap();
        assert!(!requests[3]["input"].to_string().contains(PROTECTED));
        assert!(!requests[3]["input"].to_string().contains(file));
    }
    let archive = format!("{uri}/archive-v1");
    assert_eq!(
        send(&app, "DELETE", &archive, None, Some(&microsoft))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    let stored = send(&app, "GET", feedback, None, Some(&microsoft))
        .await
        .body;
    assert_eq!(stored["items"][0]["answer"], acl::ACCESS_REVOKED);
    assert!(stored["items"][0]["conversation_id"].is_null());
    drop((store, app, state));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn compaction_summary_checks_its_own_provenance() {
    let (mut state, root, user, email) = fixture().await;
    let vision = Mock::start(
        &mut state,
        vec![answer("Lanjut.") + &completed(json!([]))],
        false,
    )
    .await;
    let turn = conversations::begin_turn(&state, user, None, "Awal uji.".into(), Vec::new())
        .await
        .unwrap();
    let id = turn.id;
    let seed = id.clone();
    state.db.call(move |c| {
        c.execute(
            "INSERT INTO conversation_compactions (conversation_id, through_message_id, content, source_areas, provenance_version)
             VALUES (?1, ?2, ?3, '[\"Big Five\"]', 1)",
            rusqlite::params![seed, turn.question_id, PROTECTED],
        )?;
        Ok(())
    }).await.unwrap();
    let app = router(state.clone());
    let microsoft = microsoft_cookie(&state, user, &email, &email).await;
    let password = admin_cookie(&app).await;
    let url = format!("/api/conversations/{id}");
    assert_eq!(
        send(&app, "GET", &url, None, Some(&microsoft)).await.body["summary"]["content"],
        PROTECTED
    );
    assert!(send(&app, "GET", &url, None, Some(&password)).await.body["summary"].is_null());
    let (_, stream) = chat(
        &app,
        &password,
        json!({"conversation_id":id,"message":"Lanjutkan."}),
    )
    .await;
    assert!(!stream.contains(PROTECTED));
    assert!(
        !vision.requests.lock().unwrap()[0]["input"]
            .to_string()
            .contains(PROTECTED)
    );
    drop((app, state));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn a_running_turn_stops_before_releasing_output_from_a_revoked_tool_result() {
    let (mut state, root, user, email) = fixture().await;
    let gate = Arc::new(tokio::sync::Notify::new());
    let vision = Mock::gated(
        &mut state,
        vec![
            tool("list_documents", json!({"source":"Big Five"})),
            answer(PROTECTED) + &completed(json!([])),
        ],
        false,
        Some(gate.clone()),
    )
    .await;
    let cookie = microsoft_cookie(&state, user, &email, &email).await;
    let sse = revoke_after_first_tool(&state, cookie, &vision, &gate, "Daftar dokumen uji.").await;
    assert!(sse.contains(ACCESS_CHANGED_MESSAGE));
    assert!(!sse.contains(PROTECTED));
    assert!(!sse.contains("event: delta"));
    drop((vision, state));
    let _ = std::fs::remove_dir_all(root);
}

/// Giliran chat yang grant Big Five-nya dicabut setelah tool pertama selesai, sebelum model
/// menjawab lagi. Mengembalikan seluruh SSE giliran itu.
async fn revoke_after_first_tool(
    state: &Arc<AppState>,
    cookie: String,
    vision: &Mock,
    gate: &tokio::sync::Notify,
    message: &str,
) -> String {
    let res = router(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/api/chat")
                .header(header::COOKIE, cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(json!({ "message": message }).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    let mut body = res.into_body();
    let mut sse = String::new();
    // Cabut grant setelah model menerima permintaan kedua. Semua pemeriksaan akses sebelum
    // permintaan itu sudah lewat, dan model menahan jawabannya sampai gate dibuka. Menunggu
    // event SSE saja berlomba dengan pemeriksaan di awal putaran berikutnya.
    let arrived = vision.arrived.notified();
    tokio::pin!(arrived);
    loop {
        tokio::select! {
            () = &mut arrived => break,
            frame = body.frame() => {
                let Some(frame) = frame else {
                    panic!("giliran selesai sebelum permintaan kedua: {sse}");
                };
                let frame = frame.unwrap().into_data().unwrap();
                sse.push_str(std::str::from_utf8(&frame).unwrap());
            }
        }
    }
    revoke(state).await;
    gate.notify_one();
    let remaining = body.collect().await.unwrap().to_bytes();
    sse.push_str(std::str::from_utf8(&remaining).unwrap());
    sse
}

/// Konteks tool seperti giliran chat: user dan hash sesi diambil dari cookie.
async fn session_tools(state: &AppState, cookie: &str) -> agent::ToolContext {
    let token = cookie.split_once('=').unwrap().1;
    let user = auth::session_user(state, token).await.unwrap().0.unwrap();
    agent::ToolContext {
        files: files::FileStore::Local {
            dir: state.files_dir.clone(),
        },
        docs: Some(agent::DocAccess {
            semantic: None,
            images: None,
            index: state.docs.clone().unwrap(),
            db: state.db.clone(),
            user,
            sources: state.sources.clone(),
            session: Some(auth::token_hash(token)),
            bc_page: None,
        }),
    }
}

/// Workbook sintetis di sumber Big Five; `SUM(A)` sheet Data bernilai 16.
async fn workbook_fixture() -> (Arc<AppState>, std::path::PathBuf, i64, String) {
    let mut book = rust_xlsxwriter::Workbook::new();
    let sheet = book.add_worksheet().set_name("Data").unwrap();
    sheet.write(0, 0, "Nilai").unwrap();
    sheet.write(0, 1, "Osilasi sintetis").unwrap();
    sheet.write(1, 0, 7).unwrap();
    sheet.write(2, 0, 9).unwrap();
    let workbook = book.save_to_buffer().unwrap();
    fixture_with("Rekap Osilasi.xlsx", workbook, None, false).await
}

fn search_workbook() -> Value {
    json!({"query": "Rekap Osilasi", "limit": 1})
}

fn sum_column_a() -> Value {
    json!({"sitasi": 1, "sheet": "*", "sql": "SELECT SUM(A) FROM data"})
}

#[tokio::test]
async fn hitung_xlsx_reads_a_big_five_workbook_with_the_session_grant() {
    let (state, root, user, email) = workbook_fixture().await;
    let app = router(state.clone());
    let password = admin_cookie(&app).await;
    let microsoft = microsoft_cookie(&state, user, &email, &email).await;
    let call = |name: &str, args: Value| agent::ToolCall {
        id: name.into(),
        name: name.into(),
        arguments: args.to_string(),
    };
    let calculate = call("hitung_xlsx", sum_column_a());
    let granted = session_tools(&state, &microsoft).await;
    let mut sources = Vec::new();
    let search = call("search_documents", search_workbook());
    let found = agent::run_tool(&search, &granted, 120_000, &mut sources).await;
    assert!(found.ok, "{}", found.output);
    assert_eq!(sources.len(), 1);
    let result = agent::run_tool(&calculate, &granted, 120_000, &mut sources).await;
    assert!(result.ok, "{}", result.output);
    let output: Value = serde_json::from_str(&result.output).unwrap();
    assert_eq!(output["hasil"], json!([[16]]));

    // Sesi tanpa grant Big Five tetap ditolak, walau nomor sitasinya sama dan label Big Five
    // masih tersimpan di tabel user.
    state
        .db
        .call(move |c| Ok(store_label(c, user)?))
        .await
        .unwrap();
    let denied = session_tools(&state, &password).await;
    let mut cited = sources[..1].to_vec();
    let result = agent::run_tool(&calculate, &denied, 120_000, &mut cited).await;
    assert_eq!(result.output, documents::NOT_FOUND);

    // Grant dicabut setelah sitasi didapat: sesi diperiksa lagi tepat sebelum workbook dibaca.
    revoke(&state).await;
    let result = agent::run_tool(&calculate, &granted, 120_000, &mut sources).await;
    assert_eq!(result.output, agent::ACCESS_CHANGED);
    drop((granted, denied, app, state));
    let _ = std::fs::remove_dir_all(root);
}

#[tokio::test]
async fn hitung_xlsx_in_a_chat_turn_stops_after_the_grant_is_revoked() {
    let (mut state, root, user, email) = workbook_fixture().await;
    let gate = Arc::new(tokio::sync::Notify::new());
    let vision = Mock::gated(
        &mut state,
        vec![
            tool("search_documents", search_workbook()),
            tool("hitung_xlsx", sum_column_a()),
            answer("Total sintetis.") + &completed(json!([])),
        ],
        false,
        Some(gate.clone()),
    )
    .await;
    let cookie = microsoft_cookie(&state, user, &email, &email).await;
    let sse = revoke_after_first_tool(&state, cookie, &vision, &gate, "Jumlahkan rekap uji.").await;
    assert!(sse.contains(ACCESS_CHANGED_MESSAGE), "{sse}");
    assert!(!sse.contains("Excel dihitung"));
    assert!(!sse.contains("event: delta"));
    // Hasil hitung tidak pernah dikirim ke model.
    assert_eq!(vision.requests.lock().unwrap().len(), 2);
    drop((vision, state));
    let _ = std::fs::remove_dir_all(root);
}
