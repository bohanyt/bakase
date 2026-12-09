use std::{collections::HashMap, io::Write, sync::Mutex};

use axum::http::{Method, Request};
use http_body_util::BodyExt;
use rusqlite::params;
use tower::ServiceExt;

use super::*;
use crate::{
    auth,
    config::AzureConfig,
    laporan::{PengaturanKirim, catatan, glpi, kirim_tiket},
};

const API: &str = "/api/laporan-it/pekerjaan";
const GLPI: &str = "/api/laporan-it/glpi";
const CHAT: &str = "1/12/26, 09:00 - Akun A: Pemeriksaan perangkat dimulai.\n\
1/12/26, 09:01 - Akun B: Bukti di https://contoh.test/bukti\n\
1/12/26, 09:02 - Akun A: IMG-1.png (file attached)\n\
1/12/26, 09:03 - Akun A: Pemeriksaan selesai.\n\
1/13/26, 08:00 - Akun B: Selamat pagi.\n";

#[derive(Default)]
struct TokenUji(Mutex<HashMap<i64, String>>);

impl SimpanTokenGlpi for TokenUji {
    fn baca(&self, pengguna: i64) -> anyhow::Result<Option<TokenGlpi>> {
        self.0
            .lock()
            .unwrap()
            .get(&pengguna)
            .map(|s| serde_json::from_str(s).map_err(Into::into))
            .transpose()
    }

    fn simpan(&self, pengguna: i64, token: &TokenGlpi) -> anyhow::Result<()> {
        self.0
            .lock()
            .unwrap()
            .insert(pengguna, serde_json::to_string(token)?);
        Ok(())
    }

    fn hapus(&self, pengguna: i64) -> anyhow::Result<()> {
        self.0.lock().unwrap().remove(&pengguna);
        Ok(())
    }
}

async fn akun(state: &AppState, id: i64, dept: &str) -> String {
    let dept = dept.to_string();
    state
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            tx.execute(
                "INSERT INTO users (id,email,name,password_hash,role,status,created_at,department)
             VALUES (?1, ?2, 'Akun uji', 'hash-uji', 'user', 'active', 0, ?3)",
                params![id, format!("akun{id}@example.test"), dept],
            )?;
            assert!(auth::insert_session(
                &tx,
                &auth::token_hash(&format!("sesi-{id}")),
                id,
                3600,
                None,
                false
            )?);
            tx.commit()?;
            Ok(())
        })
        .await
        .unwrap();
    auth::session_cookie(format!("sesi-{id}"), state)
        .stripped()
        .to_string()
}

async fn request(
    router: &Router,
    method: Method,
    url: &str,
    cookie: &str,
    input: Option<Value>,
) -> (StatusCode, Value) {
    let mut req = Request::builder()
        .method(method)
        .uri(url)
        .header(header::COOKIE, cookie);
    let body = if let Some(input) = input {
        req = req.header(header::CONTENT_TYPE, "application/json");
        Body::from(input.to_string())
    } else {
        Body::empty()
    };
    let res = router
        .clone()
        .oneshot(req.body(body).unwrap())
        .await
        .unwrap();
    let status = res.status();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

async fn potong(
    router: &Router,
    id: &str,
    cookie: &str,
    ofset: usize,
    isi: &[u8],
) -> (StatusCode, Value) {
    let res = router
        .clone()
        .oneshot(
            Request::post(format!("{API}/{id}/parts"))
                .header(header::COOKIE, cookie)
                .header(header::CONTENT_TYPE, "application/octet-stream")
                .header("x-upload-offset", ofset)
                .body(Body::from(isi.to_vec()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    let isi = res.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&isi).unwrap())
}

async fn mulai_uji(router: &Router, cookie: &str, nama: &str, ukuran: usize) -> String {
    let (status, json) = request(
        router,
        Method::POST,
        API,
        cookie,
        Some(json!({
            "nama_file": nama, "ukuran": ukuran
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(json["status"], "mengunggah");
    json["id"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn semua_jalur_memerlukan_it_atau_admin_dan_pekerjaan_hanya_untuk_pemilik() {
    let state = crate::tests::app_state();
    let review = akun(&state, 2, "Review").await;
    let it = akun(&state, 3, "iT").await;
    let lain = akun(&state, 4, "IT").await;
    let router = crate::router(state);
    let admin = crate::tests::admin_cookie(&router).await;
    let id = mulai_uji(&router, &it, "Ekspor uji.txt", 10).await;
    let url = format!("{API}/{id}");

    for (method, jalur) in [
        (Method::GET, GLPI.to_string()),
        (Method::POST, GLPI.to_string()),
        (Method::DELETE, GLPI.to_string()),
        (Method::GET, API.to_string()),
        (Method::POST, API.to_string()),
        (Method::GET, url.clone()),
        (Method::DELETE, url.clone()),
        (Method::POST, format!("{url}/parts")),
        (Method::POST, format!("{url}/pemilik")),
        (Method::POST, format!("{url}/kirim")),
        (Method::POST, format!("{url}/ulang")),
        (
            Method::GET,
            format!("{url}/foto/2026-01-12-1234567890123456"),
        ),
    ] {
        assert_eq!(
            request(&router, method.clone(), &jalur, "", None).await.0,
            StatusCode::UNAUTHORIZED
        );
        assert_eq!(
            request(&router, method, &jalur, &review, None).await.0,
            StatusCode::FORBIDDEN
        );
    }
    assert_eq!(
        request(&router, Method::GET, "/api/apps", &review, None)
            .await
            .1,
        json!([])
    );
    assert_eq!(
        request(&router, Method::GET, "/api/apps", &it, None)
            .await
            .1[0]["ready"],
        true
    );
    assert_eq!(
        request(&router, Method::GET, API, &admin, None).await.0,
        StatusCode::OK
    );
    for cookie in [&lain, &admin] {
        assert_eq!(
            request(&router, Method::GET, &url, cookie, None).await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            request(&router, Method::DELETE, &url, cookie, None).await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            potong(&router, &id, cookie, 0, b"uji").await.0,
            StatusCode::NOT_FOUND
        );
    }
}

#[tokio::test]
async fn sambungan_glpi_menyimpan_token_per_akun_dan_hanya_mengirim_status() {
    let (alamat, log) = glpi::tests::server().await;
    let mut state = crate::tests::app_state();
    let aplikasi = &mut Arc::get_mut(&mut state).unwrap().laporan_it;
    let simpan = Arc::new(TokenUji::default());
    aplikasi.token = simpan.clone();
    aplikasi.config.app_token = Some("app-uji".into());
    aplikasi.alamat_glpi = alamat;
    let a = akun(&state, 2, "IT").await;
    let b = akun(&state, 3, "IT").await;
    let router = crate::router(state);

    let (status, respons) = request(
        &router,
        Method::POST,
        GLPI,
        &a,
        Some(json!({"token": "dummy-token-uji-a"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(respons, json!({"terhubung": true, "nama": "akun-uji"}));
    assert_eq!(
        request(&router, Method::GET, GLPI, &a, None).await.1,
        respons
    );
    assert_eq!(
        request(&router, Method::GET, GLPI, &b, None).await.1,
        json!({"terhubung": false, "nama": null})
    );
    assert_eq!(simpan.baca(2).unwrap().unwrap().token, "dummy-token-uji-a");
    assert!(simpan.baca(3).unwrap().is_none());
    let (status, respons) = request(
        &router,
        Method::POST,
        GLPI,
        &a,
        Some(json!({"token": "token uji"})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(!respons.to_string().contains("token uji"));
    assert_eq!(simpan.baca(2).unwrap().unwrap().token, "dummy-token-uji-a");
    assert_eq!(
        request(&router, Method::DELETE, GLPI, &a, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert!(simpan.baca(2).unwrap().is_none());
    let log = log.lock().unwrap();
    assert_eq!(
        log.iter()
            .map(|(jalur, _, _)| jalur.as_str())
            .collect::<Vec<_>>(),
        // Kategori ikut diambil saat menghubungkan, untuk draf saat GLPI tidak terjangkau.
        [
            "initSession",
            "getFullSession",
            "ITILCategory",
            "killSession"
        ]
    );
    assert_eq!(log[0].1["authorization"], "user_token dummy-token-uji-a");
}

fn tiket_uji() -> Value {
    json!({
        "judul":"Uji perangkat", "deskripsi":"Pemeriksaan", "solusi":"Cek perangkat",
        "mulai":"09:00", "selesai":"09:03", "status":"selesai", "tipe":"Incident",
        "kategori":"Hardware > Printer", "lokasi":"Lokasi 1", "peminta":"Akun B",
        "kejadian":[1], "foto_sebelum":[], "foto_sesudah":["IMG-1.png"],
        "tautan":["https://contoh.test/bukti"], "yakin":0.6, "alasan_ragu":"Bukti terbatas"
    })
}

async fn model_uji(state: &mut AppState) -> tokio::task::JoinHandle<()> {
    let app = Router::new().route(
        "/openai/v1/responses",
        post(|Json(body): Json<Value>| async move {
            assert_eq!(body["text"]["format"]["strict"], true);
            assert!(
                body["instructions"]
                    .as_str()
                    .unwrap()
                    .contains("Hardware > Printer")
            );
            Json(json!({
                "status":"completed", "output":[{"type":"message","content":[{
                    "type":"output_text", "text":json!({"tiket":[tiket_uji()]}).to_string()
                }]}],
                "usage":{"input_tokens":12,"output_tokens":4}
            }))
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    state.llm = crate::llm::Llm::new(&AzureConfig {
        endpoint: format!("http://{}", listener.local_addr().unwrap()),
        deployment: "sintetis".into(),
        api_version: String::new(),
        api_key: "sintetis".into(),
        context_tokens: 128_000,
    });
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() })
}

fn zip_uji() -> Vec<u8> {
    let mut foto = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(2, 2)
        .write_to(&mut foto, image::ImageFormat::Png)
        .unwrap();
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (nama, isi) in [
        ("dokumen.txt", b"Bukan ekspor".as_slice()),
        ("sub/_chat.txt", CHAT.as_bytes()),
        ("sub/IMG-1.png", foto.get_ref().as_slice()),
    ] {
        zip.start_file(nama, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(isi).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

#[tokio::test]
async fn unggah_pilih_draf_kirim_bersihkan_dan_hapus() {
    let (alamat, log) = glpi::tests::server().await;
    let mut state = crate::tests::app_state();
    let state_mut = Arc::get_mut(&mut state).unwrap();
    state_mut.laporan_it.alamat_glpi = alamat;
    state_mut.laporan_it.config.app_token = Some("app-uji".into());
    state_mut.laporan_it.token = Arc::new(TokenUji::default());
    let model = model_uji(state_mut).await;
    let cookie = akun(&state, 2, "IT").await;
    let router = crate::router(state.clone());
    let dasar = &state.laporan_it.dasar;
    let arsip = zip_uji();
    let id = mulai_uji(
        &router,
        &cookie,
        "WhatsApp Chat with Pengujian.ZIP",
        arsip.len(),
    )
    .await;
    let url = format!("{API}/{id}");
    let folder = dasar.join("2").join(&id);

    let (_, awal) = potong(&router, &id, &cookie, 0, &arsip[..64]).await;
    assert_eq!(awal["diterima"], 64);
    assert_eq!(
        potong(&router, &id, &cookie, 65, &[1]).await.0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        potong(&router, &id, &cookie, 0, &arsip[..64]).await.0,
        StatusCode::OK
    );
    let (_, akhir) = potong(&router, &id, &cookie, 64, &arsip[64..]).await;
    assert_eq!(akhir["status"], "diproses");
    assert_eq!(
        request(&router, Method::DELETE, &url, &cookie, None)
            .await
            .0,
        StatusCode::CONFLICT
    );
    assert!(pekerja::satu_pekerjaan(&state, dasar).await.unwrap());
    let (_, pilih) = request(&router, Method::GET, &url, &cookie, None).await;
    assert_eq!(pilih["pekerjaan"]["status"], "perlu_pilih_nama");
    assert_eq!(pilih["pengirim"], json!(["Akun A", "Akun B"]));
    assert!(pilih["pilihan_awal"].is_null());
    assert!(!pilih.to_string().contains("Pemeriksaan perangkat"));
    assert_eq!(
        request(
            &router,
            Method::POST,
            GLPI,
            &cookie,
            Some(json!({"token":"dummy-token-uji"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        request(
            &router,
            Method::POST,
            &format!("{url}/pemilik"),
            &cookie,
            Some(json!({"nama":"Akun C"}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        request(
            &router,
            Method::POST,
            &format!("{url}/pemilik"),
            &cookie,
            Some(json!({"nama":"Akun A"}))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert!(pekerja::satu_pekerjaan(&state, dasar).await.unwrap());
    let (_, siap) = request(&router, Method::GET, &url, &cookie, None).await;
    assert_eq!(siap["pekerjaan"]["status"], "siap_dicek");
    assert_eq!(siap["kartu"][0]["ragu"], true);
    assert_eq!(siap["kartu"][0]["alasan_ragu"], "Bukti terbatas");
    assert_eq!(siap["kartu"][0]["foto"], true);
    assert_eq!(siap["kartu"][0]["link"], 1);
    let tiket = siap["kartu"][0]["id"].as_str().unwrap();
    let endpoint = format!("{url}/kirim");
    assert_eq!(
        request(
            &router,
            Method::POST,
            &endpoint,
            &cookie,
            Some(json!({"buang":[tiket]}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        request(
            &router,
            Method::POST,
            &endpoint,
            &cookie,
            Some(json!({"buang":[]}))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert!(pekerja::satu_pekerjaan(&state, dasar).await.unwrap());
    assert!(folder.join("export.zip").exists());
    assert!(pekerja::satu_pekerjaan(&state, dasar).await.unwrap());
    let (_, terkirim) = request(&router, Method::GET, &url, &cookie, None).await;
    assert_eq!(terkirim["pekerjaan"]["status"], "terkirim");
    assert_eq!(terkirim["hasil"]["tiket"][tiket], 101);
    assert_eq!(terkirim["hasil"]["foto"], 1);
    assert_eq!(terkirim["hasil"]["link"], 1);
    assert!(!folder.join("export.zip").exists());
    assert!(!folder.join("kejadian").exists());
    assert!(folder.join("draf").exists() && folder.join("terkirim.json").exists());

    let foto = router
        .clone()
        .oneshot(
            Request::get(format!("{url}/foto/{tiket}"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(foto.status(), StatusCode::OK);
    assert_eq!(foto.headers()[header::CONTENT_TYPE], "image/jpeg");
    assert_eq!(foto.headers()[header::CACHE_CONTROL], "private, no-store");
    assert_eq!(
        state
            .db
            .call(|c| Ok(c.query_row(
                "SELECT user_id, input_tokens FROM usage_log WHERE kind='laporan_it'",
                [],
                |r| { Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)) }
            )?))
            .await
            .unwrap(),
        (2, 12)
    );
    state
        .db
        .call(|c| {
            c.execute("UPDATE usage_log SET created_at = 1768208400", [])?;
            c.execute(
            "INSERT INTO usage_log (created_at,kind,user_id,input_tokens,requests,reported_requests)
             VALUES (1768208400,'chat',2,5,1,1)", [],
        )?;
            Ok(())
        })
        .await
        .unwrap();
    let admin = crate::tests::admin_cookie(&router).await;
    let (status, penggunaan) = request(
        &router,
        Method::GET,
        "/api/admin/usage?month=2026-01",
        &admin,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let baris = penggunaan["users"].as_array().unwrap();
    assert_eq!(baris.len(), 1);
    assert_eq!(baris[0]["user_id"], 2);
    assert_eq!(baris[0]["input"], 17);
    assert_eq!(baris[0]["turns"], 1);
    assert_eq!(
        log.lock()
            .unwrap()
            .iter()
            .filter(|(p, _, _)| p == "Ticket")
            .count(),
        1
    );

    let kedua = mulai_uji(&router, &cookie, "Pengujian.txt", CHAT.len()).await;
    assert_eq!(
        potong(&router, &kedua, &cookie, 0, CHAT.as_bytes()).await.0,
        StatusCode::OK
    );
    assert!(pekerja::satu_pekerjaan(&state, dasar).await.unwrap());
    assert_eq!(
        request(
            &router,
            Method::GET,
            &format!("{API}/{kedua}"),
            &cookie,
            None
        )
        .await
        .1["pilihan_awal"],
        "Akun A"
    );
    // Ekspor chat yang sama diunggah lagi: pesan yang tiketnya sudah terkirim tidak disusun
    // ulang, jadi tidak ada kartu dan model tidak dipanggil.
    assert_eq!(
        request(
            &router,
            Method::POST,
            &format!("{API}/{kedua}/pemilik"),
            &cookie,
            Some(json!({"nama":"Akun A"}))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert!(pekerja::satu_pekerjaan(&state, dasar).await.unwrap());
    let (_, ulang) = request(
        &router,
        Method::GET,
        &format!("{API}/{kedua}"),
        &cookie,
        None,
    )
    .await;
    assert_eq!(ulang["pekerjaan"]["status"], "siap_dicek");
    assert_eq!(ulang["kartu"], json!([]));
    assert_eq!(ulang["hari_terkirim"], 1);
    assert_eq!(ulang["hari_nama_sama"], 0);
    // Hari terakhir ekspor belum tentu selesai.
    assert_eq!(ulang["ditunda"], "2026-01-13");
    assert_eq!(
        request(&router, Method::DELETE, &url, &cookie, None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert!(!folder.exists());
    assert_eq!(
        request(&router, Method::GET, API, &cookie, None)
            .await
            .1
            .as_array()
            .unwrap()
            .len(),
        1
    );
    model.abort();
    std::fs::remove_dir_all(dasar.parent().unwrap()).unwrap();
}

#[tokio::test]
async fn ekspor_rusak_gagal_dengan_pesan_singkat() {
    let state = crate::tests::app_state();
    let cookie = akun(&state, 2, "IT").await;
    let router = crate::router(state.clone());
    let dasar = &state.laporan_it.dasar;
    let isi = b"isi contoh";
    let id = mulai_uji(&router, &cookie, "Rusak.zip", isi.len()).await;
    assert_eq!(
        potong(&router, &id, &cookie, 0, isi).await.0,
        StatusCode::OK
    );
    assert!(pekerja::satu_pekerjaan(&state, dasar).await.unwrap());
    let (_, job) = request(&router, Method::GET, &format!("{API}/{id}"), &cookie, None).await;
    assert_eq!(job["pekerjaan"]["status"], "gagal");
    assert_eq!(job["bisa_diulang"], false);
    assert!(!job.to_string().contains("isi contoh"));
    assert!(!pekerja::satu_pekerjaan(&state, dasar).await.unwrap());
    std::fs::remove_dir_all(dasar.parent().unwrap()).unwrap();
}

#[tokio::test]
async fn pengirim_bersama_menahan_hasil_tidak_pasti_dan_mengulang_lampiran_tanpa_tiket_ganda() {
    for (jalur, status) in [
        ("Ticket", StatusCode::INTERNAL_SERVER_ERROR),
        ("Document", StatusCode::BAD_REQUEST),
    ] {
        let (alamat, log) = glpi::tests::server_gagal_sekali(Some((jalur, status))).await;
        let g = Glpi::masuk(&alamat, "app-uji", "dummy-token-uji")
            .await
            .unwrap();
        let folder =
            std::env::temp_dir().join(format!("laporan-kirim-uji-{:016x}", rand::random::<u64>()));
        std::fs::create_dir_all(folder.join("draf")).unwrap();
        let tanggal = "2026-01-12";
        let file = folder.join("draf").join(format!("{tanggal}.json"));
        let link = "https://contoh.test/bukti";
        let mut tiket = tiket_uji();
        tiket["foto_sesudah"] = json!([]);
        tiket["kejadian"] = json!([]);
        let kunci =
            crate::laporan::kirim::kunci(tanggal, &serde_json::from_value(tiket.clone()).unwrap());
        std::fs::write(file, json!({"tiket":[tiket]}).to_string()).unwrap();
        let hari = [(tanggal.to_string(), PathBuf::new())];
        let buang = HashSet::new();
        let jalankan = || {
            kirim_tiket(
                &g,
                &folder,
                &hari,
                PengaturanKirim {
                    coba: false,
                    termasuk_ragu: true,
                    ulang_lampiran: false,
                    ulang_saat_kirim: true,
                    sumber_nama: "Helpdesk",
                    tutup_hari: 7,
                    buang: &buang,
                    pemilik_glpi: Some(7),
                    sidik_tinjauan: None,
                },
                |_| async { None },
            )
        };
        let pertama = jalankan().await.unwrap();
        if jalur == "Ticket" {
            assert_eq!(pertama.tertunda_total, 1);
            assert_eq!(jalankan().await.unwrap().hari_tertunda, 1);
            let mut ledger = catatan::Catatan::buka(&folder, &alamat, false).unwrap();
            assert!(ledger.tertunda.contains(&kunci));
            // Operator memeriksa GLPI lalu memilih --tidak-ada.
            ledger.lepas(&kunci).unwrap();
        } else {
            assert_eq!(pertama.nomor[&kunci], 101);
            assert_eq!(pertama.lampiran_gagal, 1);
            assert_eq!(pertama.lampiran_total, (0, 0));
        }
        let ulang = jalankan().await.unwrap();
        assert_eq!(ulang.nomor[&kunci], 101);
        assert_eq!(ulang.lampiran_total, (0, 1));
        assert_eq!(jalankan().await.unwrap().sudah, 1);
        g.keluar().await;
        let log = log.lock().unwrap();
        assert_eq!(
            log.iter().filter(|(p, _, _)| p == "Ticket").count(),
            if jalur == "Ticket" { 2 } else { 1 }
        );
        let dok: Vec<_> = log.iter().filter(|(p, _, _)| p == "Document").collect();
        assert_eq!(dok.len(), if jalur == "Document" { 2 } else { 1 });
        assert!(String::from_utf8_lossy(&dok.last().unwrap().2).contains(link));
        std::fs::remove_dir_all(folder).unwrap();
    }
}

async fn siapkan_kiriman_uji(state: &AppState) -> (String, PathBuf, String) {
    let job = state
        .db
        .call(|c| {
            let job = pekerjaan::buat(c, 2, "txt", "Uji", "Uji.txt", 1)?;
            c.execute(
                "UPDATE laporan_it_pekerjaan SET tahap='kirim', jumlah=2, buang='[]',
                 pemilik_glpi=7 WHERE id=?",
                [&job.id],
            )?;
            Ok(job)
        })
        .await
        .unwrap();
    let folder = job.folder(&state.laporan_it.dasar);
    let tanggal = "2026-01-12";
    std::fs::create_dir_all(folder.join("draf")).unwrap();
    std::fs::create_dir_all(folder.join("kejadian")).unwrap();
    std::fs::write(folder.join("kejadian").join(format!("{tanggal}.jsonl")), []).unwrap();
    let mut satu = tiket_uji();
    satu["foto_sesudah"] = json!([]);
    satu["kejadian"] = json!([]);
    let mut dua = satu.clone();
    dua["judul"] = json!("Uji perangkat berikutnya");
    let isi = serde_json::to_vec(&json!({
        "kejadian_sha": catatan::sidik(b""), "tiket": [satu, dua]
    }))
    .unwrap();
    let (tiket, _) =
        crate::laporan::baca_draf(std::str::from_utf8(&isi).unwrap(), tanggal).unwrap();
    let kartu: Vec<_> = tiket
        .iter()
        .map(|t| Kartu {
            id: crate::laporan::kirim::kunci(tanggal, t),
            tanggal: tanggal.into(),
            judul: t.judul.clone(),
            mulai: t.mulai.clone(),
            selesai: t.selesai.clone(),
            kategori: t.kategori.clone(),
            status: t.status.clone(),
            ragu: true,
            alasan_ragu: t.alasan_ragu.clone(),
            foto: false,
            link: 1,
            dokumen: 0,
        })
        .collect();
    let pertama = kartu[0].id.clone();
    std::fs::write(
        jalur_tinjau(&folder),
        serde_json::to_vec(&Tinjauan {
            kartu,
            sidik_draf: BTreeMap::from([(tanggal.into(), catatan::sidik(&isi))]),
            kunci: BTreeMap::from([(tanggal.into(), "sidik-uji".into())]),
            pencatatan_hari: true,
            ..Default::default()
        })
        .unwrap(),
    )
    .unwrap();
    std::fs::write(folder.join("draf").join(format!("{tanggal}.json")), isi).unwrap();
    state
        .laporan_it
        .token
        .simpan(
            2,
            &TokenGlpi {
                token: "dummy-token-uji".into(),
                id: 7,
                nama: "akun-uji".into(),
            },
        )
        .unwrap();
    (job.id, folder, pertama)
}

#[tokio::test]
async fn sidik_draf_dan_jumlah_diperiksa_sebelum_menghubungi_glpi() {
    let (alamat, log) = glpi::tests::server().await;
    let mut state = crate::tests::app_state();
    let app = &mut Arc::get_mut(&mut state).unwrap().laporan_it;
    app.alamat_glpi = alamat;
    app.config.app_token = Some("app-uji".into());
    app.token = Arc::new(TokenUji::default());
    akun(&state, 2, "IT").await;
    let dasar = &state.laporan_it.dasar;
    for ubah_draf in [true, false] {
        let (id, folder, _) = siapkan_kiriman_uji(&state).await;
        if ubah_draf {
            let path = folder.join("draf/2026-01-12.json");
            let isi = std::fs::read_to_string(&path)
                .unwrap()
                .replace("Cek perangkat", "Uji ulang");
            std::fs::write(path, isi).unwrap();
        } else {
            let id = id.clone();
            state
                .db
                .call(move |c| {
                    c.execute("UPDATE laporan_it_pekerjaan SET jumlah=3 WHERE id=?", [id])?;
                    Ok(())
                })
                .await
                .unwrap();
        }
        assert!(pekerja::satu_pekerjaan(&state, dasar).await.unwrap());
        let job = pekerjaan::milik(&state.db, 2, id).await.unwrap();
        assert_eq!(job.tahap, Tahap::Gagal);
        assert_eq!(job.alasan.as_deref(), Some(TINJAUAN_BERUBAH));
        assert!(job.hasil.is_none());
        assert!(log.lock().unwrap().is_empty(), "GLPI tidak boleh dihubungi");
    }
    std::fs::remove_dir_all(dasar.parent().unwrap()).unwrap();
}

#[tokio::test]
async fn kiriman_berhenti_saat_token_dihapus_atau_akses_dicabut() {
    for putus in [true, false] {
        let mut state = crate::tests::app_state();
        let simpan = Arc::new(TokenUji::default());
        let db = state.db.clone();
        let (alamat, log) = glpi::tests::server_dengan(None, {
            let simpan = simpan.clone();
            move |app| {
                app.layer(axum::middleware::from_fn(
                    move |req: Request<Body>, berikut: axum::middleware::Next| {
                        let simpan = simpan.clone();
                        let db = db.clone();
                        async move {
                            let path = req.uri().path().to_string();
                            let respons = berikut.run(req).await;
                            if putus && path.ends_with("/Ticket/") {
                                simpan.hapus(2).unwrap();
                            } else if !putus && path.ends_with("/Document/") {
                                db.call(|c| {
                                    c.execute("UPDATE users SET status='disabled' WHERE id=2", [])?;
                                    Ok(())
                                })
                                .await
                                .unwrap();
                            }
                            respons
                        }
                    },
                ))
            }
        })
        .await;
        let app = &mut Arc::get_mut(&mut state).unwrap().laporan_it;
        app.alamat_glpi = alamat;
        app.config.app_token = Some("app-uji".into());
        app.token = simpan;
        akun(&state, 2, "IT").await;
        let (id, _, pertama) = siapkan_kiriman_uji(&state).await;
        assert!(
            pekerja::satu_pekerjaan(&state, &state.laporan_it.dasar)
                .await
                .unwrap()
        );
        let job = pekerjaan::milik(&state.db, 2, id).await.unwrap();
        assert_eq!(job.tahap, Tahap::Gagal);
        assert_eq!(
            job.alasan.as_deref(),
            Some(if putus {
                "Hubungkan kembali akun GLPI yang dipakai untuk kiriman ini."
            } else {
                "Akses ke Laporan IT sudah berubah."
            })
        );
        let hasil = job.hasil.unwrap();
        assert_eq!(hasil.tiket, BTreeMap::from([(pertama, 101)]));
        assert_eq!(hasil.link, usize::from(!putus));
        assert_eq!(hasil.tertunda, 0);
        let log = log.lock().unwrap();
        assert_eq!(
            log.iter().filter(|(path, _, _)| path == "Ticket").count(),
            1
        );
        assert_eq!(
            log.iter().filter(|(path, _, _)| path == "Document").count(),
            usize::from(!putus),
        );
        std::fs::remove_dir_all(state.laporan_it.dasar.parent().unwrap()).unwrap();
    }
}

#[tokio::test]
async fn hapus_menunggu_pengirim_cli_dan_pemeriksaan_tiket_tertunda() {
    let state = crate::tests::app_state();
    let cookie = akun(&state, 2, "IT").await;
    let router = crate::router(state.clone());
    let id = mulai_uji(&router, &cookie, "Uji.txt", CHAT.len()).await;
    let url = format!("{API}/{id}");
    let folder = state.laporan_it.dasar.join("2").join(&id);
    std::fs::create_dir_all(&folder).unwrap();
    let mut catatan = catatan::Catatan::buka(&folder, glpi::GLPI_KANTOR, true).unwrap();
    let kunci = "2026-01-12-a";
    catatan.tunda(kunci).unwrap();
    let (status, isi) = request(&router, Method::DELETE, &url, &cookie, None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(
        isi.to_string()
            .contains("Pekerjaan ini sedang dikirim; coba lagi nanti")
    );
    drop(catatan);

    let penanda_lama = folder.join("kirim.lock");
    std::fs::write(&penanda_lama, []).unwrap();
    let galat = crate::laporan::tertunda(&[folder.to_str().unwrap().into()]).unwrap_err();
    assert!(
        galat
            .to_string()
            .contains("Hapus file itu kalau yakin tidak ada.")
    );
    let (status, isi) = request(&router, Method::DELETE, &url, &cookie, None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(isi.to_string().contains("Pekerjaan ini sedang dikirim"));
    std::fs::remove_file(penanda_lama).unwrap();

    let (status, isi) = request(&router, Method::DELETE, &url, &cookie, None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(isi.to_string().contains("Ada tiket yang belum pasti"));
    let mut catatan = catatan::Catatan::buka(&folder, glpi::GLPI_KANTOR, false).unwrap();
    assert!(catatan.tertunda.contains(kunci));
    catatan.lepas(kunci).unwrap();
    drop(catatan);
    assert_eq!(
        request(&router, Method::DELETE, &url, &cookie, None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert!(!folder.exists());
    std::fs::remove_dir_all(state.laporan_it.dasar.parent().unwrap()).unwrap();
}

#[tokio::test]
async fn ganti_otomatis_menolak_pekerjaan_yang_pernah_masuk_tahap_kirim() {
    let state = crate::tests::app_state();
    let cookie = akun(&state, 2, "IT").await;
    let router = crate::router(state.clone());

    // Pekerjaan yang belum pernah dikirim boleh diganti oleh Tarik ulang.
    let bersih = mulai_uji(&router, &cookie, "Uji.txt", CHAT.len()).await;
    let url = format!("{API}/{bersih}?ganti=true");
    let (status, _) = request(&router, Method::DELETE, &url, &cookie, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // Tiket sudah dibuat di GLPI walaupun `hasil` belum tertulis (kiriman berhenti di tengah).
    let id = mulai_uji(&router, &cookie, "Uji.txt", CHAT.len()).await;
    let url = format!("{API}/{id}");
    let ganti = format!("{url}?ganti=true");
    let folder = state.laporan_it.dasar.join("2").join(&id);
    std::fs::create_dir_all(&folder).unwrap();
    let mut catatan = catatan::Catatan::buka(&folder, glpi::GLPI_KANTOR, true).unwrap();
    catatan
        .terkirim("2026-01-12-a", 41, "2026-01-12", "sidik")
        .unwrap();
    drop(catatan);
    let (status, isi) = request(&router, Method::DELETE, &ganti, &cookie, None).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(isi.to_string().contains("pernah masuk tahap kirim"));
    assert!(folder.join("terkirim.json").exists());

    // Pernah masuk tahap kirim walaupun belum ada tiket yang tercatat.
    std::fs::remove_file(folder.join("terkirim.json")).unwrap();
    state
        .db
        .call({
            let id = id.clone();
            move |c| {
                c.execute(
                    "UPDATE laporan_it_pekerjaan SET pemilik_glpi=7 WHERE id=?",
                    [&id],
                )?;
                Ok(())
            }
        })
        .await
        .unwrap();
    let (status, _) = request(&router, Method::DELETE, &ganti, &cookie, None).await;
    assert_eq!(status, StatusCode::CONFLICT);

    // Hapus manual dari daftar tetap bisa.
    let (status, _) = request(&router, Method::DELETE, &url, &cookie, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!folder.exists());
    std::fs::remove_dir_all(state.laporan_it.dasar.parent().unwrap()).unwrap();
}

#[tokio::test]
async fn pembersihan_hanya_menghapus_unggahan_yang_kedaluwarsa() {
    let state = crate::tests::app_state();
    let dasar = state.laporan_it.dasar.clone();
    state
        .db
        .call(move |c| {
            let kedaluwarsa = pekerjaan::buat(c, 2, "txt", "Uji", "Uji.txt", 2)?;
            let aktif = pekerjaan::buat(c, 2, "txt", "Uji", "Uji.txt", 2)?;
            let lengkap = pekerjaan::buat(c, 2, "txt", "Uji", "Uji.txt", 2)?;
            let batas = 100_000;
            for (job, isi, waktu) in [
                (&kedaluwarsa, &b"a"[..], batas - 1),
                (&aktif, &b"a"[..], batas),
                (&lengkap, &b"ab"[..], batas - 1),
            ] {
                pekerjaan::tulis_potongan(c, &dasar, 2, &job.id, 0, isi)?.unwrap();
                c.execute(
                    "UPDATE laporan_it_pekerjaan SET diperbarui=? WHERE id=?",
                    params![waktu, job.id],
                )?;
            }
            pekerjaan::hapus_unggahan_lama(c, &dasar, batas)?;
            assert!(!kedaluwarsa.folder(&dasar).exists());
            assert_eq!(std::fs::read(aktif.export(&dasar))?, b"a");
            assert_eq!(std::fs::read(lengkap.export(&dasar))?, b"ab");
            let ids: HashSet<_> = pekerjaan::daftar(c, 2)?.into_iter().map(|j| j.id).collect();
            assert_eq!(ids, HashSet::from([aktif.id, lengkap.id]));
            std::fs::remove_dir_all(dasar.parent().unwrap())?;
            Ok(())
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn instansi_token_tetap_di_dua_slot_dan_berbeda_antar_database() {
    let folder =
        std::env::temp_dir().join(format!("laporan-instansi-{:016x}", rand::random::<u64>()));
    let dasar = folder.join("bersama");
    let a = crate::db::Db::open(&dasar).unwrap();
    let b = crate::db::Db::open(&dasar).unwrap();
    let lain = crate::db::Db::open_in_memory().unwrap();
    let id = LaporanIt::instansi(&a).await.unwrap();
    assert_eq!(id.len(), 32);
    assert_eq!(id, LaporanIt::instansi(&b).await.unwrap());
    assert_ne!(id, LaporanIt::instansi(&lain).await.unwrap());
    let salinan = folder.join("salinan");
    crate::backup_db(&dasar, &salinan.join("rag-hub.sqlite")).unwrap();
    let salinan_db = crate::db::Db::open(&salinan).unwrap();
    let id_salinan = LaporanIt::instansi(&salinan_db).await.unwrap();
    assert_eq!(id, id_salinan);
    let token_a = TokenGlpiWindows::baru(id.clone(), &dasar).unwrap();
    let token_b = TokenGlpiWindows::baru(id, &dasar.join(".")).unwrap();
    let token_salinan = TokenGlpiWindows::baru(id_salinan, &salinan).unwrap();
    assert_eq!(token_a.nama(2), token_b.nama(2));
    assert_ne!(token_a.nama(2), token_b.nama(3));
    assert_ne!(token_a.nama(2), token_salinan.nama(2));
    drop((a, b, lain, salinan_db));
    std::fs::remove_dir_all(folder).unwrap();
}

#[tokio::test]
async fn penyimpanan_token_gagal_dengan_pesan_tersendiri() {
    struct TokenGagal;
    impl SimpanTokenGlpi for TokenGagal {
        fn baca(&self, _: i64) -> anyhow::Result<Option<TokenGlpi>> {
            anyhow::bail!("Galat uji")
        }
        fn simpan(&self, _: i64, _: &TokenGlpi) -> anyhow::Result<()> {
            anyhow::bail!("Galat uji")
        }
        fn hapus(&self, _: i64) -> anyhow::Result<()> {
            anyhow::bail!("Galat uji")
        }
    }
    let (alamat, _) = glpi::tests::server().await;
    let mut state = crate::tests::app_state();
    let app = &mut Arc::get_mut(&mut state).unwrap().laporan_it;
    app.alamat_glpi = alamat;
    app.config.app_token = Some("app-uji".into());
    app.token = Arc::new(TokenGagal);
    let cookie = akun(&state, 2, "IT").await;
    let router = crate::router(state.clone());
    for (metode, body) in [
        (Method::GET, None),
        (Method::POST, Some(json!({"token":"dummy-token-uji"}))),
        (Method::DELETE, None),
    ] {
        let (status, isi) = request(&router, metode, GLPI, &cookie, body).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(isi.to_string().contains(PENYIMPANAN_TOKEN_GAGAL));
        assert!(!isi.to_string().contains("Galat uji"));
    }

    let dasar = &state.laporan_it.dasar;
    let id = mulai_uji(&router, &cookie, "Uji.txt", CHAT.len()).await;
    assert_eq!(
        potong(&router, &id, &cookie, 0, CHAT.as_bytes()).await.0,
        StatusCode::OK
    );
    assert!(pekerja::satu_pekerjaan(&state, dasar).await.unwrap());
    // Sambungan bisa gagal setelah pemilik dipilih dan draf masuk antrean.
    let id_draf = id.clone();
    state
        .db
        .call(move |c| pekerjaan::pilih(c, 2, &id_draf, "Akun A"))
        .await
        .unwrap()
        .unwrap();
    assert!(pekerja::satu_pekerjaan(&state, dasar).await.unwrap());
    let (_, draf) = request(&router, Method::GET, &format!("{API}/{id}"), &cookie, None).await;
    assert_eq!(draf["pekerjaan"]["alasan"], PENYIMPANAN_TOKEN_GAGAL);
    assert_eq!(draf["bisa_diulang"], true);
    std::fs::remove_dir_all(dasar.parent().unwrap()).unwrap();
}

#[test]
fn baris_dari_versi_lebih_baru_dilewati_saat_membaca_daftar() {
    let c = rusqlite::Connection::open_in_memory().unwrap();
    c.execute_batch(
        "CREATE TABLE laporan_it_pekerjaan (
            id TEXT PRIMARY KEY, user_id INTEGER NOT NULL, jenis TEXT NOT NULL,
            nama TEXT NOT NULL, nama_file TEXT NOT NULL, tahap TEXT NOT NULL DEFAULT 'unggah',
            ukuran INTEGER NOT NULL, diterima INTEGER NOT NULL DEFAULT 0,
            pengirim TEXT NOT NULL DEFAULT '[]', pemilik_chat TEXT,
            jumlah INTEGER NOT NULL DEFAULT 0, ragu INTEGER NOT NULL DEFAULT 0,
            buang TEXT, pemilik_glpi INTEGER, hasil TEXT, alasan TEXT, ulang TEXT,
            dibuat INTEGER NOT NULL, diperbarui INTEGER NOT NULL, langkah TEXT,
            mulai_tanggal TEXT, sampai_tanggal TEXT);
         INSERT INTO laporan_it_pekerjaan (id,user_id,jenis,nama,nama_file,tahap,ukuran,dibuat,diperbarui) VALUES
            ('00000000000000000000000000000001', 2, 'zip', 'Uji', 'Uji.zip', 'cek', 10, 1, 1),
            ('00000000000000000000000000000002', 2, 'lain', 'Baru', 'Baru.bin', 'tahap_baru', 10, 2, 2),
            ('00000000000000000000000000000003', 2, 'txt', 'Besar', 'Besar.txt', 'unggah', 5000000000, 3, 0),
            ('00000000000000000000000000000004', 2, 'lain', 'Rekaman', 'Rekaman.mp4', 'unggah', 10, 4, 4);",
    )
    .unwrap();
    let daftar = pekerjaan::daftar(&c, 2).unwrap();
    assert_eq!(daftar.len(), 2);
    assert_eq!(daftar[0].ukuran, 5_000_000_000);
    assert_eq!(daftar[1].nama, "Uji");
    // Unggahan jenis baru tidak dilanjutkan di versi ini.
    let dasar = std::env::temp_dir().join("laporan-tidak-dipakai");
    let mut c = c;
    let lanjut = pekerjaan::tulis_potongan(
        &mut c,
        &dasar,
        2,
        "00000000000000000000000000000004",
        0,
        b"x",
    )
    .unwrap();
    assert!(lanjut.is_err());
    assert!(!dasar.exists());
}

#[test]
fn tabel_versi_pertama_disusun_ulang_tanpa_kehilangan_pekerjaan() {
    let c = rusqlite::Connection::open_in_memory().unwrap();
    c.execute_batch(
        "CREATE TABLE laporan_it_pekerjaan (
            id TEXT PRIMARY KEY, user_id INTEGER NOT NULL,
            jenis TEXT NOT NULL CHECK (jenis IN ('zip', 'txt')),
            nama TEXT NOT NULL, nama_file TEXT NOT NULL,
            tahap TEXT NOT NULL DEFAULT 'unggah'
                CHECK (tahap IN ('unggah','baca','pilih','draf','cek','kirim','bersihkan','terkirim','gagal')),
            ukuran INTEGER NOT NULL, diterima INTEGER NOT NULL DEFAULT 0,
            pengirim TEXT NOT NULL DEFAULT '[]', pemilik_chat TEXT,
            jumlah INTEGER NOT NULL DEFAULT 0, ragu INTEGER NOT NULL DEFAULT 0,
            buang TEXT, pemilik_glpi INTEGER, hasil TEXT, alasan TEXT, ulang TEXT,
            dibuat INTEGER NOT NULL, diperbarui INTEGER NOT NULL);
         CREATE INDEX laporan_it_pekerjaan_antrean ON laporan_it_pekerjaan (diperbarui, id)
            WHERE tahap IN ('baca','draf','kirim','bersihkan');
         INSERT INTO laporan_it_pekerjaan (id,user_id,jenis,nama,nama_file,tahap,ukuran,diterima,dibuat,diperbarui)
            VALUES ('00000000000000000000000000000001', 2, 'zip', 'Uji', 'Uji.zip', 'cek', 5000000000, 5000000000, 1, 2);",
    )
    .unwrap();
    pekerjaan::siapkan(&c).unwrap();
    pekerjaan::siapkan(&c).unwrap();
    let lama = &pekerjaan::daftar(&c, 2).unwrap()[0];
    assert_eq!(
        (
            lama.tahap,
            lama.ukuran,
            lama.langkah.as_deref(),
            lama.mulai_tanggal.as_deref()
        ),
        (Tahap::Cek, 5_000_000_000, None, None)
    );
    pekerjaan::atur_awal(&c, &lama.id, Some("2026-11-19"), None, None).unwrap();
    assert_eq!(
        pekerjaan::daftar(&c, 2).unwrap()[0]
            .mulai_tanggal
            .as_deref(),
        Some("2026-11-19")
    );
    let baru = pekerjaan::buat(&c, 2, "rekaman", "Rapat", "Rapat.MKV", 9).unwrap();
    assert!(baru.export(Jalur::new("d")).ends_with("export.mkv"));
    assert!(baru.rapat());
    let indeks: String = c
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE name='laporan_it_pekerjaan_antrean'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(indeks.contains("'transkrip'"));
}

fn rapat_uji() -> Value {
    let kartu = |judul: &str, yakin: f64, sensitif: bool| {
        json!({"jenis":"keputusan","judul":judul,"isi":"Isi kartu uji.","menit_mulai":1,
               "menit_selesai":2,"yakin":yakin,"alasan_ragu":"satu sumber","sensitif":sensitif})
    };
    json!({
        "ringkasan":["Poin uji"],
        "kartu":[kartu("Kartu pasti", 0.9, false), kartu("Kartu ragu", 0.5, false), kartu("Rahasia", 0.9, true)],
        "tidak_jelas":[{"menit_mulai":3,"menit_selesai":4}]
    })
}

async fn model_rapat(state: &mut AppState) -> Arc<Mutex<usize>> {
    let panggil = Arc::new(Mutex::new(0));
    let hitung = panggil.clone();
    let app = Router::new().route(
        "/openai/v1/responses",
        post(move |Json(body): Json<Value>| {
            let hitung = hitung.clone();
            async move {
                *hitung.lock().unwrap() += 1;
                assert_eq!(body["text"]["format"]["name"], "kartu_rapat");
                let masuk = body["input"].to_string();
                assert!(
                    masuk.contains("A/track1: halo semua") || masuk.contains("Teams: Akun A: halo"),
                    "{masuk}"
                );
                Json(json!({
                    "status":"completed", "output":[{"type":"message","content":[{
                        "type":"output_text", "text":rapat_uji().to_string()
                    }]}],
                    "usage":{"input_tokens":12,"output_tokens":4}
                }))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    state.llm = crate::llm::Llm::new(&AzureConfig {
        endpoint: format!("http://{}", listener.local_addr().unwrap()),
        deployment: "sintetis".into(),
        api_version: String::new(),
        api_key: "sintetis".into(),
        context_tokens: 128_000,
    });
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    panggil
}

async fn tahap(state: &AppState, id: &str) -> (String, Option<String>, Option<String>) {
    let id = id.to_string();
    state
        .db
        .call(move |c| {
            Ok(c.query_row(
                "SELECT tahap, alasan, ulang FROM laporan_it_pekerjaan WHERE id=?",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?)
        })
        .await
        .unwrap()
}

async fn unduh(router: &Router, url: &str, cookie: &str) -> (StatusCode, String, String) {
    let res = router
        .clone()
        .oneshot(
            Request::get(url)
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = res.status();
    let nama = res
        .headers()
        .get(header::CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let isi = res.into_body().collect().await.unwrap().to_bytes();
    (status, nama, String::from_utf8_lossy(&isi).into_owned())
}

#[tokio::test]
async fn rekaman_ditolak_tanpa_alat_dan_gagal_bisa_diulang_saat_alat_belum_lengkap() {
    let mut state = crate::tests::app_state();
    let cookie = akun(&state, 2, "IT").await;
    let router = crate::router(state.clone());
    let (status, _) = request(
        &router,
        Method::POST,
        API,
        &cookie,
        Some(json!({"nama_file":"Rapat Uji.mp4","ukuran":4})),
    )
    .await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    for (nama, ukuran) in [
        ("Transkrip.docx", 4u64),
        ("Rapat Teams.vtt", 33 * 1024 * 1024),
    ] {
        let (status, _) = request(
            &router,
            Method::POST,
            API,
            &cookie,
            Some(json!({"nama_file":nama,"ukuran":ukuran})),
        )
        .await;
        assert!(status.is_client_error(), "{nama}");
    }

    let kosong = std::env::temp_dir().join(format!("alat-kosong-{:016x}", rand::random::<u64>()));
    drop(router);
    Arc::get_mut(&mut state).unwrap().laporan_it.transkrip =
        Some(Alat::dari(&crate::config::TranskripConfig {
            alat: kosong,
            ..Default::default()
        }));
    let router = crate::router(state.clone());
    let dasar = state.laporan_it.dasar.clone();
    let (status, _) = request(
        &router,
        Method::POST,
        API,
        &cookie,
        Some(json!({"nama_file":"Rapat.mp4","ukuran":rekaman::MAKS_REKAMAN + 1})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let id = mulai_uji(&router, &cookie, "Rapat Uji.mp4", 4).await;
    let (_, job) = potong(&router, &id, &cookie, 0, b"abcd").await;
    assert_eq!(
        (job["status"].as_str(), job["jenis"].as_str()),
        (Some("diproses"), Some("rekaman"))
    );
    assert_eq!(job["nama"], "Rapat Uji");
    assert!(dasar.join("2").join(&id).join("export.mp4").is_file());
    // Pekerja utama tidak mengambil transkrip; pekerjaan yang sedang diproses tidak bisa dihapus.
    assert!(!pekerja::satu_pekerjaan(&state, &dasar).await.unwrap());
    let url = format!("{API}/{id}");
    assert_eq!(
        request(&router, Method::DELETE, &url, &cookie, None)
            .await
            .0,
        StatusCode::CONFLICT
    );
    assert!(
        rekaman::satu_transkrip(&state, &dasar, &tokio::sync::watch::channel(false).1)
            .await
            .unwrap()
    );
    let (tahap_kini, alasan, ulang) = tahap(&state, &id).await;
    assert_eq!(tahap_kini, "gagal");
    assert!(alasan.unwrap().contains("Alat transkrip"));
    assert_eq!(ulang.as_deref(), Some("transkrip"));
    let (_, detail) = request(&router, Method::GET, &url, &cookie, None).await;
    assert_eq!(detail["bisa_diulang"], true);
    assert!(detail["rapat"].is_null());
    assert_eq!(
        request(
            &router,
            Method::POST,
            &format!("{url}/ulang"),
            &cookie,
            None
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(tahap(&state, &id).await.0, "transkrip");
    let _ = std::fs::remove_dir_all(dasar.parent().unwrap());
}

#[tokio::test]
async fn transkrip_jadi_kartu_lalu_disimpan_dan_diunduh() {
    let mut state = crate::tests::app_state();
    let panggil = model_rapat(Arc::get_mut(&mut state).unwrap()).await;
    let cookie = akun(&state, 2, "IT").await;
    let lain = akun(&state, 3, "IT").await;
    let router = crate::router(state.clone());
    let dasar = state.laporan_it.dasar.clone();

    // Rekaman yang transkripnya sudah jadi: dua mesin untuk satu track.
    let rekaman_id = state
        .db
        .call(|c| Ok(pekerjaan::buat(c, 2, "rekaman", "Rapat Uji", "Rapat Uji.mkv", 4)?.id))
        .await
        .unwrap();
    let folder = dasar.join("2").join(&rekaman_id);
    std::fs::create_dir_all(folder.join("audio")).unwrap();
    std::fs::create_dir_all(folder.join("transkrip")).unwrap();
    std::fs::write(
        folder.join("audio").join("trek.json"),
        r#"{"durasi":300.0,"trek":[{"nomor":1,"db":-20.0,"peran":"dipakai"}],"audio":false}"#,
    )
    .unwrap();
    for (huruf, teks) in [("A", "halo semua"), ("B", "halo")] {
        std::fs::write(
            folder.join("transkrip").join(format!("{huruf}-t1.json")),
            json!({"transcription":[{"offsets":{"from":1000,"to":2000},"text":teks}]}).to_string(),
        )
        .unwrap();
    }
    let rid = rekaman_id.clone();
    state
        .db
        .call(move |c| {
            c.execute(
                "UPDATE laporan_it_pekerjaan SET tahap='rangkum', diterima=ukuran WHERE id=?",
                [rid],
            )?;
            Ok(())
        })
        .await
        .unwrap();
    assert!(pekerja::satu_pekerjaan(&state, &dasar).await.unwrap());
    assert_eq!(*panggil.lock().unwrap(), 1);
    let url = format!("{API}/{rekaman_id}");
    let (_, detail) = request(&router, Method::GET, &url, &cookie, None).await;
    assert_eq!(detail["pekerjaan"]["status"], "siap_dicek");
    assert_eq!(
        (
            detail["pekerjaan"]["jumlah"].as_u64(),
            detail["pekerjaan"]["ragu"].as_u64()
        ),
        (Some(2), Some(1))
    );
    let rapat = &detail["rapat"];
    assert_eq!(rapat["ringkasan"], json!(["Poin uji"]));
    assert_eq!(rapat["sumber"], json!(["A/track1", "B/track1"]));
    assert_eq!(rapat["kartu"][2]["judul"], "Kredensial (disembunyikan)");
    assert_eq!(rapat["kartu"][1]["ragu"], true);
    assert_eq!(rapat["durasi"], 300.0);
    assert!(detail["kartu"].as_array().unwrap().is_empty());

    // Pekerjaan orang lain tidak bisa dibuka atau diunduh.
    for akhir in ["", "/transkrip", "/kartu", "/audio"] {
        assert_eq!(
            request(&router, Method::GET, &format!("{url}{akhir}"), &lain, None)
                .await
                .0,
            StatusCode::NOT_FOUND
        );
    }
    let (status, nama, teks) = unduh(&router, &format!("{url}/transkrip"), &cookie).await;
    assert_eq!(status, StatusCode::OK);
    assert!(nama.contains("Transkrip Rapat Uji.txt"), "{nama}");
    assert!(teks.contains("== menit 0 ==\nA/track1: halo semua\nB/track1: halo\n"));
    assert_eq!(
        request(&router, Method::GET, &format!("{url}/audio"), &cookie, None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            &router,
            Method::POST,
            &format!("{url}/kirim"),
            &cookie,
            Some(json!({"buang":[]}))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let simpan = format!("{url}/simpan");
    for (buang, status) in [
        (json!(["k003"]), StatusCode::BAD_REQUEST),
        (json!(["k001"]), StatusCode::NO_CONTENT),
        (json!([]), StatusCode::CONFLICT),
    ] {
        assert_eq!(
            request(
                &router,
                Method::POST,
                &simpan,
                &cookie,
                Some(json!({"buang":buang}))
            )
            .await
            .0,
            status
        );
    }
    let (_, daftar) = request(&router, Method::GET, API, &cookie, None).await;
    let disimpan = daftar
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["id"] == rekaman_id.as_str())
        .unwrap();
    assert_eq!(
        (disimpan["status"].as_str(), disimpan["dibuang"].as_u64()),
        (Some("tersimpan"), Some(1))
    );
    let (_, nama, md) = unduh(&router, &format!("{url}/kartu"), &cookie).await;
    assert!(nama.contains("Kartu Rapat Uji.md"), "{nama}");
    assert!(
        md.contains("### Kartu ragu") && !md.contains("Kartu pasti") && !md.contains("Kredensial")
    );

    // Transkrip Teams memakai jalur yang sama, dengan nama pembicara di depan kalimat.
    let vtt = b"WEBVTT\n\n00:00:01.000 --> 00:00:02.000\n<v Akun A>halo semua</v>\n";
    let id = mulai_uji(&router, &cookie, "Rapat Teams.vtt", vtt.len()).await;
    potong(&router, &id, &cookie, 0, vtt).await;
    assert_eq!(tahap(&state, &id).await.0, "rangkum");
    assert!(pekerja::satu_pekerjaan(&state, &dasar).await.unwrap());
    let (_, teams) = request(&router, Method::GET, &format!("{API}/{id}"), &cookie, None).await;
    assert_eq!(teams["pekerjaan"]["nama"], "Rapat Teams");
    assert_eq!(teams["rapat"]["sumber"], json!(["Teams"]));
    assert!(teams["rapat"]["durasi"].is_null());
    assert_eq!(
        request(&router, Method::DELETE, &url, &cookie, None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert!(!folder.exists());
    let _ = std::fs::remove_dir_all(dasar.parent().unwrap());
}

/// Browser tiruan: mengambil permintaan dari `/api/jembatan/ambil` seperti `jembatan.ts`, lalu
/// menjawab seperti GLPI.
async fn browser_uji(router: Router, cookie: String, log: Arc<Mutex<Vec<(String, Value)>>>) {
    let mut tiket = 100;
    loop {
        let res = router
            .clone()
            .oneshot(
                Request::post("/api/jembatan/ambil")
                    .header(header::COOKIE, &cookie)
                    .header("x-app-user", "2")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        if res.status() == StatusCode::NO_CONTENT {
            continue;
        }
        assert_eq!(res.status(), StatusCode::OK);
        let tugas: Value =
            serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
        assert_eq!(tugas["sistem"], "glpi");
        let jalur = tugas["jalur"].as_str().unwrap().to_string();
        log.lock()
            .unwrap()
            .push((jalur.clone(), tugas["header"].clone()));
        let (status, isi) = match jalur.split('/').next().unwrap() {
            "initSession" => (200, json!({"session_token":"sesi-1"})),
            "getFullSession" => (200, json!({"session":{"glpiID":7,"glpiname":"akun-uji"}})),
            "ITILCategory" => (
                200,
                json!([{"id":3,"name":"Printer","completename":"Hardware > Printer"}]),
            ),
            "Location" | "RequestType" => (200, json!([])),
            "Ticket" => {
                tiket += 1;
                (201, json!({"id":tiket,"message":""}))
            }
            "Document" => (201, json!({"id":9})),
            _ => (200, json!({})),
        };
        let res = router
            .clone()
            .oneshot(
                Request::post(format!("/api/jembatan/{}", tugas["id"].as_str().unwrap()))
                    .header(header::COOKIE, &cookie)
                    .header("x-app-user", "2")
                    .header("x-jembatan-status", status.to_string())
                    .body(Body::from(isi.to_string()))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NO_CONTENT);
    }
}

#[tokio::test]
async fn glpi_lewat_browser_menunggu_tab_lalu_hubungkan_dan_kirim() {
    let mut state = crate::tests::app_state();
    let state_mut = Arc::get_mut(&mut state).unwrap();
    state_mut.laporan_it.config.app_token = Some("app-uji".into());
    state_mut.laporan_it.token = Arc::new(TokenUji::default());
    state_mut.laporan_it.jembatan = Some(state_mut.jembatan.clone());
    let cookie = akun(&state, 2, "IT").await;
    let router = crate::router(state.clone());
    let dasar = state.laporan_it.dasar.clone();
    let (id, _, _) = siapkan_kiriman_uji(&state).await;
    let url = format!("{API}/{id}");

    // Tanpa tab hub yang terbuka, kiriman menunggu dan tidak gagal.
    assert!(!pekerja::satu_pekerjaan(&state, &dasar).await.unwrap());
    let (_, detail) = request(&router, Method::GET, &url, &cookie, None).await;
    assert_eq!(detail["pekerjaan"]["mengirim"], true);
    assert_eq!(detail["pekerjaan"]["langkah"], pekerja::MENUNGGU_BROWSER);

    let log = Arc::new(Mutex::new(Vec::new()));
    let browser = tokio::spawn(browser_uji(router.clone(), cookie.clone(), log.clone()));

    // Hubungkan GLPI lewat browser; kategori ikut disimpan untuk draf.
    let (status, sambungan) = request(
        &router,
        Method::POST,
        GLPI,
        &cookie,
        Some(json!({"token":"dummy-token-uji"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{sambungan}");
    assert_eq!(sambungan["nama"], "akun-uji");
    let kategori = state
        .db
        .call(|c| pekerjaan::kategori_tersimpan(c, 2, 7))
        .await
        .unwrap();
    assert_eq!(kategori, Some(vec!["Hardware > Printer".to_string()]));

    // Kiriman jalan lewat browser sampai tiket tercatat.
    assert!(pekerja::satu_pekerjaan(&state, &dasar).await.unwrap());
    assert!(pekerja::satu_pekerjaan(&state, &dasar).await.unwrap());
    let (_, detail) = request(&router, Method::GET, &url, &cookie, None).await;
    assert_eq!(detail["pekerjaan"]["status"], "terkirim", "{detail}");
    assert_eq!(detail["hasil"]["tiket"].as_object().unwrap().len(), 2);
    assert!(detail["pekerjaan"]["langkah"].is_null());
    browser.abort();

    let log = log.lock().unwrap();
    let jalur: Vec<&str> = log.iter().map(|(j, _)| j.as_str()).collect();
    assert_eq!(jalur.iter().filter(|j| **j == "Ticket/").count(), 2);
    assert!(jalur.contains(&"initSession") && jalur.contains(&"killSession"));
    // Hanya header yang diizinkan; token user hanya di initSession.
    for (j, header) in log.iter() {
        for h in header.as_array().unwrap() {
            let nama = h[0].as_str().unwrap();
            assert!(crate::jembatan::HEADER_BOLEH.contains(&nama), "{nama}");
            if nama == "authorization" {
                assert_eq!(j, "initSession");
                assert_eq!(h[1], "user_token dummy-token-uji");
            }
        }
    }
    let _ = std::fs::remove_dir_all(dasar.parent().unwrap());
}

#[tokio::test]
async fn draf_memakai_kategori_tersimpan_saat_tab_tertutup() {
    let mut state = crate::tests::app_state();
    let state_mut = Arc::get_mut(&mut state).unwrap();
    state_mut.laporan_it.jembatan = Some(state_mut.jembatan.clone());
    state_mut.laporan_it.token = Arc::new(TokenUji::default());
    akun(&state, 2, "IT").await;
    // Belum menghubungkan GLPI: gagal dengan ajakan menghubungkan, bukan menunggu.
    assert_eq!(
        pekerja::kategori_glpi(&state, 2).await.unwrap_err().0,
        "Hubungkan GLPI untuk menyusun draf."
    );
    state
        .laporan_it
        .token
        .simpan(
            2,
            &TokenGlpi {
                token: "dummy-token-uji".into(),
                id: 7,
                nama: "akun-uji".into(),
            },
        )
        .unwrap();
    // Sudah terhubung, belum ada simpanan, dan tab tertutup: menunggu.
    assert_eq!(
        pekerja::kategori_glpi(&state, 2).await.unwrap_err().0,
        pekerja::MENUNGGU_BROWSER
    );
    // Simpanan milik akun GLPI lain tidak dipakai.
    state
        .db
        .call(|c| pekerjaan::simpan_kategori(c, 2, 8, &["Lain".to_string()]))
        .await
        .unwrap();
    assert_eq!(
        pekerja::kategori_glpi(&state, 2).await.unwrap_err().0,
        pekerja::MENUNGGU_BROWSER
    );
    state
        .db
        .call(|c| pekerjaan::simpan_kategori(c, 2, 7, &["Hardware > Printer".to_string()]))
        .await
        .unwrap();
    assert_eq!(
        pekerja::kategori_glpi(&state, 2).await.unwrap(),
        ["Hardware > Printer"]
    );
}

#[tokio::test]
async fn jembatan_menolak_tab_tanpa_akun_dan_akun_tanpa_akses() {
    let state = crate::tests::app_state();
    let review = akun(&state, 3, "Review").await;
    let router = crate::router(state.clone());
    let ambil = |cookie: &str, akun: Option<&str>| {
        let mut req = Request::post("/api/jembatan/ambil").header(header::COOKIE, cookie);
        if let Some(akun) = akun {
            req = req.header("x-app-user", akun);
        }
        router.clone().oneshot(req.body(Body::empty()).unwrap())
    };
    // Tanpa akun tab, atau akun tab yang berbeda dari cookie, ditolak.
    assert_eq!(
        ambil(&review, None).await.unwrap().status(),
        StatusCode::CONFLICT
    );
    assert_eq!(
        ambil(&review, Some("2")).await.unwrap().status(),
        StatusCode::CONFLICT
    );
    // Akun tanpa akses Laporan IT tidak pernah menerima permintaan GLPI.
    let kirim = tokio::spawn({
        let state = state.clone();
        async move {
            state
                .jembatan
                .kirim(
                    3,
                    crate::jembatan::Permintaan {
                        sistem: "glpi",
                        metode: "GET",
                        jalur: "initSession".into(),
                        header: vec![],
                        isi: None,
                    },
                )
                .await
        }
    });
    let res = ambil(&review, Some("3")).await.unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    // Ditolak sebelum diserahkan ke browser: pasti belum terkirim.
    assert_eq!(
        kirim.await.unwrap().unwrap_err(),
        crate::jembatan::Gagal::BelumTerkirim
    );
}

#[tokio::test]
async fn jawaban_terakhir_membawa_status_sibuk_terbaru() {
    let state = crate::tests::app_state();
    let cookie = akun(&state, 2, "IT").await;
    let router = crate::router(state.clone());
    let kirim = |jalur: &'static str| {
        let state = state.clone();
        tokio::spawn(async move {
            state
                .jembatan
                .kirim(
                    2,
                    crate::jembatan::Permintaan {
                        sistem: "glpi",
                        metode: "GET",
                        jalur: jalur.into(),
                        header: vec![],
                        isi: None,
                    },
                )
                .await
        })
    };
    let minta = |url: String| {
        Request::post(url)
            .header(header::COOKIE, &cookie)
            .header("x-app-user", "2")
    };
    let pertama = kirim("initSession");
    let res = router
        .clone()
        .oneshot(
            minta("/api/jembatan/ambil".into())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()["x-jembatan-sibuk"], "1");
    let tugas: Value =
        serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let res = router
        .clone()
        .oneshot(
            minta(format!("/api/jembatan/{}", tugas["id"].as_str().unwrap()))
                .header("x-jembatan-status", "200")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);
    // Tidak ada permintaan lain: tab langsung tahu sudah tidak sibuk.
    assert_eq!(res.headers()["x-jembatan-sibuk"], "0");
    assert_eq!(pertama.await.unwrap().unwrap().status, 200);
}

#[test]
fn hari_dilaporkan_tetap_milik_pencatat_pertama_dan_terpisah_per_akun() {
    let c = rusqlite::Connection::open_in_memory().unwrap();
    c.execute_batch(
        "CREATE TABLE users (id INTEGER PRIMARY KEY); INSERT INTO users VALUES (2), (3);",
    )
    .unwrap();
    pekerjaan::siapkan(&c).unwrap();
    let hari = [("2026-11-19".to_string(), "s1".to_string(), 0)];
    pekerjaan::catat_hari_dilaporkan(&c, 2, 7, "pengujian", "p1", &hari).unwrap();
    pekerjaan::catat_hari_dilaporkan(&c, 2, 7, "pengujian", "p2", &hari).unwrap();
    pekerjaan::catat_hari_dilaporkan(&c, 2, 7, "lain", "p3", &hari).unwrap();
    let tercatat = pekerjaan::hari_dilaporkan(&c, 2, 7).unwrap();
    assert_eq!(tercatat.len(), 2);
    assert!(
        tercatat
            .iter()
            .any(|h| h.chat == "pengujian" && h.pekerjaan == "p1")
    );
    assert!(pekerjaan::hari_dilaporkan(&c, 2, 8).unwrap().is_empty());
    assert!(pekerjaan::hari_dilaporkan(&c, 3, 7).unwrap().is_empty());
    // Hari tanpa tiket karena media hilang berpindah ke pekerjaan yang kemudian membuat tiketnya.
    let catat = |oleh: &str, hilang: usize| {
        let hari = [("2026-11-20".to_string(), "s2".to_string(), hilang)];
        pekerjaan::catat_hari_dilaporkan(&c, 2, 7, "pengujian", oleh, &hari).unwrap();
        let h = pekerjaan::hari_dilaporkan(&c, 2, 7)
            .unwrap()
            .into_iter()
            .find(|h| h.tanggal == "2026-11-20")
            .unwrap();
        (h.pekerjaan, h.media_hilang)
    };
    assert_eq!(catat("p1", 3), ("p1".to_string(), 3));
    // Ekspor yang lebih lengkap tetapi tetap tanpa tiket hanya menurunkan jumlahnya.
    assert_eq!(catat("p4", 1), ("p1".to_string(), 1));
    assert_eq!(catat("p5", 2), ("p1".to_string(), 1));
    assert_eq!(catat("p6", 0), ("p6".to_string(), 0));
    assert_eq!(catat("p7", 1), ("p6".to_string(), 0));
}

#[tokio::test]
async fn tanggal_mulai_hanya_untuk_ekspor_dan_harus_valid() {
    let state = crate::tests::app_state();
    let cookie = akun(&state, 2, "IT").await;
    let router = crate::router(state.clone());
    let mulai = |nama: &str, tanggal: &str| json!({"nama_file": nama, "ukuran": 10, "mulai_tanggal": tanggal});
    for salah in [
        "19-11-2026",
        "2026-13-01",
        "2026-11-32",
        "2026-02-31",
        "2026-1-19",
    ] {
        assert_eq!(
            request(
                &router,
                Method::POST,
                API,
                &cookie,
                Some(mulai("Pengujian.txt", salah))
            )
            .await
            .0,
            StatusCode::BAD_REQUEST,
            "{salah}"
        );
    }
    let (status, job) = request(
        &router,
        Method::POST,
        API,
        &cookie,
        Some(mulai("Pengujian.zip", "2026-11-19")),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let id = job["id"].as_str().unwrap();
    let (_, detail) = request(&router, Method::GET, &format!("{API}/{id}"), &cookie, None).await;
    assert_eq!(detail["mulai_tanggal"], "2026-11-19");
    // Kosong berarti seluruh riwayat; rekaman tidak memakai tanggal mulai.
    let (status, job) = request(
        &router,
        Method::POST,
        API,
        &cookie,
        Some(mulai("Pengujian.txt", "")),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, detail) = request(
        &router,
        Method::GET,
        &format!("{API}/{}", job["id"].as_str().unwrap()),
        &cookie,
        None,
    )
    .await;
    assert!(detail["mulai_tanggal"].is_null());
    std::fs::remove_dir_all(state.laporan_it.dasar.parent().unwrap()).ok();
}

#[tokio::test]
async fn rentang_dan_pemilik_tarikan_whatsapp_web_divalidasi() {
    let state = crate::tests::app_state();
    let cookie = akun(&state, 2, "IT").await;
    let router = crate::router(state.clone());
    let mulai = |isi: Value| {
        let (router, cookie) = (&router, &cookie);
        async move {
            let mut body = json!({"nama_file": "WhatsApp Chat with Pengujian.zip", "ukuran": 10});
            body.as_object_mut()
                .unwrap()
                .extend(isi.as_object().unwrap().clone());
            request(router, Method::POST, API, cookie, Some(body)).await
        }
    };
    for salah in [
        json!({"sampai_tanggal": "30-11-2026"}),
        json!({"mulai_tanggal": "2026-11-30", "sampai_tanggal": "2026-11-29"}),
        json!({"pemilik_chat": "Nama: palsu"}),
        json!({"pemilik_chat": "Baris\nbaru"}),
        json!({"pemilik_chat": "x".repeat(81)}),
    ] {
        assert_eq!(
            mulai(salah.clone()).await.0,
            StatusCode::BAD_REQUEST,
            "{salah}"
        );
    }
    let (status, job) = mulai(json!({
        "mulai_tanggal": "2026-11-28", "sampai_tanggal": "2026-11-30", "pemilik_chat": "Saya"
    }))
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, detail) = request(
        &router,
        Method::GET,
        &format!("{API}/{}", job["id"].as_str().unwrap()),
        &cookie,
        None,
    )
    .await;
    assert_eq!(
        (&detail["mulai_tanggal"], &detail["sampai_tanggal"]),
        (&json!("2026-11-28"), &json!("2026-11-30"))
    );
    std::fs::remove_dir_all(state.laporan_it.dasar.parent().unwrap()).ok();
}

#[tokio::test]
async fn pemilik_dari_tarikan_whatsapp_web_melewati_pilih_nama() {
    let state = crate::tests::app_state();
    let cookie = akun(&state, 2, "IT").await;
    let router = crate::router(state.clone());
    let dasar = &state.laporan_it.dasar;
    let chat = "11/28/26, 09:00 - Akun B: Printer lantai dua macet lagi\n\
11/28/26, 09:05 - Saya: Siap, segera dicek\n";
    let unggah = |pemilik: &'static str| {
        let router = router.clone();
        let cookie = cookie.clone();
        async move {
            let (_, job) = request(
                &router,
                Method::POST,
                API,
                &cookie,
                Some(json!({
                    "nama_file": "WhatsApp Chat with Pengujian.txt", "ukuran": chat.len(),
                    "mulai_tanggal": "2026-11-28", "sampai_tanggal": "2026-11-28", "pemilik_chat": pemilik
                })),
            )
            .await;
            let id = job["id"].as_str().unwrap().to_string();
            assert_eq!(
                potong(&router, &id, &cookie, 0, chat.as_bytes()).await.0,
                StatusCode::OK
            );
            id
        }
    };
    // Pemilik tidak ada di chat: user memilih nama seperti biasa.
    let tanpa = unggah("Orang Lain").await;
    assert!(pekerja::satu_pekerjaan(&state, dasar).await.unwrap());
    let (_, pilih) = request(
        &router,
        Method::GET,
        &format!("{API}/{tanpa}"),
        &cookie,
        None,
    )
    .await;
    assert_eq!(pilih["pekerjaan"]["status"], "perlu_pilih_nama");
    let pengirim = pilih["pengirim"].as_array().unwrap();
    assert!(
        pengirim.len() == 2
            && pengirim.contains(&json!("Saya"))
            && pengirim.contains(&json!("Akun B"))
    );
    // Pemilik ada di daftar pengirim: langsung ke draf.
    let langsung = unggah("Saya").await;
    assert!(pekerja::satu_pekerjaan(&state, dasar).await.unwrap());
    assert_eq!(tahap(&state, &langsung).await.0, "draf");
    std::fs::remove_dir_all(dasar.parent().unwrap()).ok();
}

#[tokio::test]
async fn konfigurasi_dan_pilihan_whatsapp_web() {
    let state = crate::tests::app_state();
    let cookie = akun(&state, 2, "IT").await;
    let lain = akun(&state, 3, "IT").await;
    let router = crate::router(state.clone());
    let url = "/api/laporan-it/wa-web";
    let (status, awal) = request(&router, Method::GET, url, &cookie, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(awal["konfigurasi"]["versi"], 1);
    assert!(awal["konfigurasi"]["pesan"].is_string());
    // Dokumen dari WhatsApp Web dibatasi batas lampiran GLPI, dan jenisnya sama dengan yang
    // dipakai sebagai bukti tiket.
    assert_eq!(
        awal["konfigurasi"]["maksByteDokumen"],
        crate::laporan::glpi::MAKS_LAMPIRAN
    );
    let jenis: Vec<String> = awal["konfigurasi"]["jenisDokumen"]
        .as_array()
        .unwrap()
        .iter()
        .map(|j| format!("DOC-20261202-WA0001.{}", j.as_str().unwrap()))
        .collect();
    assert!(
        !jenis.is_empty()
            && jenis
                .iter()
                .all(|nama| crate::laporan::kejadian::dokumen(nama))
    );
    assert_eq!(awal["pilihan"], json!([]));
    let (status, _) = request(
        &router,
        Method::PUT,
        &format!("{url}/pilihan"),
        &cookie,
        Some(json!({"nama": ["Grup B", " Grup A ", "Grup B", ""]})),
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        request(&router, Method::GET, url, &cookie, None).await.1["pilihan"],
        json!(["Grup A", "Grup B"])
    );
    // Pilihan milik user masing-masing.
    assert_eq!(
        request(&router, Method::GET, url, &lain, None).await.1["pilihan"],
        json!([])
    );
    let banyak: Vec<String> = (0..201).map(|i| format!("Chat {i}")).collect();
    assert_eq!(
        request(
            &router,
            Method::PUT,
            &format!("{url}/pilihan"),
            &cookie,
            Some(json!({"nama": banyak}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        request(
            &router,
            Method::POST,
            &format!("{url}/laporan"),
            &cookie,
            Some(json!({"berhasil": false, "kode": "struktur\n<isi>", "versi_extension": "0.5.0"}))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        request(
            &router,
            Method::POST,
            &format!("{url}/laporan"),
            &cookie,
            Some(json!({
                "berhasil": true,
                "versi_extension": "0.5.3",
                "dokumen_diambil": 2,
                "dokumen_gagal": {"menu": 1, "besar\n<isi>": 1}
            }))
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    std::fs::remove_dir_all(state.laporan_it.dasar.parent().unwrap()).ok();
}

#[test]
fn ringkasan_dokumen_gagal_hanya_kode_aman() {
    let gagal = BTreeMap::from([
        ("menu".to_string(), 2),
        ("besar\n<isi>".to_string(), 1),
        ("Laporan uji.pdf".to_string(), 3),
        ("simpan".to_string(), 0),
        ("waktu-habis".to_string(), 1),
    ]);
    // Kunci di luar daftar (bisa berisi nama file atau isi pesan) tidak pernah masuk log.
    assert_eq!(super::ringkas_gagal(&gagal), "lain=4,menu=2,waktu-habis=1");
    // Semua kode dokumen `{ gagal: "…" }` dari extension dikenal server. Kegagalan tingkat chat
    // membawa `pesan` juga, jadi tidak ikut.
    let sumber = include_str!("../../../../extension/lib/waweb.js");
    let pola = regex::Regex::new(r#"\{ gagal: "([a-z-]+)" \}"#).unwrap();
    let kode: std::collections::BTreeSet<&str> = pola
        .captures_iter(sumber)
        .map(|c| c.get(1).unwrap().as_str())
        .collect();
    assert!(kode.len() >= 8, "{kode:?}");
    for k in kode {
        assert!(super::KODE_DOKUMEN_GAGAL.contains(&k), "{k}");
    }
}
