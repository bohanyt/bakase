//! Klien REST GLPI (`apirest.php`) untuk Laporan IT. Sesuai aturan proyek, Bakase hanya membuat
//! tiket baru beserta lampirannya; tidak membaca, mengubah, atau menghapus tiket lain.
//! Membaca daftar pilihan (kategori, lokasi, sumber permintaan) dan sesi sendiri diperlukan
//! untuk mengisi form tiket.

use anyhow::{Context, bail};
use reqwest::header::HeaderValue;
use serde::Deserialize;
use serde_json::{Value, json};

/// Batas lampiran GLPI kantor.
pub const MAKS_LAMPIRAN: usize = 2 * 1024 * 1024;
/// Panjang kolom link dokumen GLPI.
pub const MAKS_LINK: usize = 255;

pub struct Glpi {
    jalur: Jalur,
    dasar: String,
    app_token: HeaderValue,
    sesi: HeaderValue,
}

/// Cara server menghubungi GLPI: langsung, atau lewat browser user kalau server tidak
/// bisa menjangkau GLPI.
#[derive(Clone)]
pub enum Jalur {
    Langsung(reqwest::Client),
    Browser {
        jembatan: std::sync::Arc<crate::jembatan::Jembatan>,
        user: i64,
    },
}

impl Jalur {
    pub fn langsung() -> anyhow::Result<Self> {
        // Tanpa redirect: header token tidak boleh ikut ke host lain.
        Ok(Self::Langsung(
            reqwest::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(10))
                .timeout(std::time::Duration::from_secs(120))
                .redirect(reqwest::redirect::Policy::none())
                .retry(reqwest::retry::never())
                .build()?,
        ))
    }
}

/// Tidak ada tab hub milik user yang bisa menjalankan permintaan ke GLPI; permintaan belum
/// sampai ke GLPI.
#[derive(Debug)]
pub struct BrowserTidakTersambung;

impl std::fmt::Display for BrowserTidakTersambung {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GLPI dihubungi lewat browser, tetapi tidak ada tab hub yang terbuka")
    }
}

impl std::error::Error for BrowserTidakTersambung {}

/// Browser sudah mengambil permintaan, tetapi jawabannya tidak datang (misalnya tab ditutup).
/// Untuk panggilan baca, aman diulang nanti; untuk membuat tiket, hasilnya belum pasti.
#[derive(Debug)]
pub struct BrowserTerputus;

impl std::fmt::Display for BrowserTerputus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("jawaban GLPI dari browser tidak datang")
    }
}

impl std::error::Error for BrowserTerputus {}

struct Jawab {
    status: reqwest::StatusCode,
    isi: Vec<u8>,
}

impl Jawab {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.isi).unwrap_or(Value::Null)
    }
}

enum GagalPanggil {
    /// Pasti belum sampai ke GLPI.
    Belum,
    /// Mungkin sudah sampai (jalur langsung).
    Putus(String),
    /// Mungkin sudah sampai (jalur browser, jawaban tidak datang).
    PutusBrowser,
}

impl GagalPanggil {
    fn jadi_error(self) -> anyhow::Error {
        match self {
            Self::Belum => anyhow::Error::new(BrowserTidakTersambung),
            Self::PutusBrowser => anyhow::Error::new(BrowserTerputus),
            Self::Putus(s) => anyhow::anyhow!("GLPI tidak bisa dihubungi ({s})"),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Pilihan {
    pub id: i64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub completename: Option<String>,
}

impl Pilihan {
    pub fn nama(&self) -> &str {
        self.completename
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or(&self.name)
    }
}

/// Isi form tiket GLPI. Angka mengikuti kode GLPI: type 1 Incident, 2 Request; status 2
/// Processing (assigned), 4 Pending, 6 Closed; urgency 3 Medium.
#[derive(Debug, Clone, PartialEq)]
pub struct TiketBaru {
    pub judul: String,
    pub isi_html: String,
    pub dibuka: String,
    pub selesai: Option<String>,
    pub tipe: u8,
    pub status: u8,
    pub kategori: Option<i64>,
    pub lokasi: Option<i64>,
    pub sumber: Option<i64>,
    pub urgensi: u8,
    pub peminta: i64,
    pub teknisi: i64,
}

fn url(dasar: &str, jalur: &str) -> String {
    format!(
        "{}/apirest.php/{}",
        dasar.trim_end_matches('/'),
        jalur.trim_start_matches('/')
    )
}

/// Satu-satunya GLPI yang diizinkan konfigurasi. Token hanya dikirim ke alamat ini.
pub const GLPI_KANTOR: &str = "https://glpi.example.com";

/// Alamat GLPI harus GLPI kantor, supaya token dan isi tiket tidak terkirim ke server lain.
/// Server uji HTTP di mesin sendiri hanya diterima di build tes.
pub fn cek_alamat(dasar: &str) -> anyhow::Result<String> {
    let u = reqwest::Url::parse(dasar.trim()).context("Alamat --glpi tidak valid.")?;
    let alamat = u.as_str().trim_end_matches('/');
    if alamat == GLPI_KANTOR {
        return Ok(alamat.to_string());
    }
    #[cfg(test)]
    if u.scheme() == "http"
        && matches!(u.host_str(), Some("127.0.0.1"))
        && u.username().is_empty()
        && u.query().is_none()
    {
        return Ok(alamat.to_string());
    }
    bail!("Hanya GLPI kantor ({GLPI_KANTOR}) yang diizinkan.")
}

/// Kode error GLPI berbentuk `ERROR_...` (huruf besar dan garis bawah). Selain bentuk itu
/// tidak ditampilkan, supaya teks dari server (bisa berisi data) tidak sampai ke layar.
fn kode_aman(body: &Value) -> &str {
    body.get(0)
        .and_then(Value::as_str)
        .filter(|k| {
            k.len() <= 64
                && k.starts_with("ERROR_")
                && k.chars().all(|c| c.is_ascii_uppercase() || c == '_')
        })
        .unwrap_or("")
}

fn json_atau_gagal(jawab: Jawab, apa: &str) -> anyhow::Result<Value> {
    let body = jawab.json();
    if !jawab.status.is_success() {
        bail!("GLPI menolak {apa} ({} {})", jawab.status, kode_aman(&body));
    }
    Ok(body)
}

/// Satu panggilan ke `apirest.php/<jalur>`. Pesan error tidak memuat alamat lengkap.
async fn panggil(
    jalur: &Jalur,
    dasar: &str,
    cara: &'static str,
    api: &str,
    header: Vec<(&'static str, &HeaderValue)>,
    isi: Option<(String, Vec<u8>)>,
) -> Result<Jawab, GagalPanggil> {
    match jalur {
        Jalur::Langsung(http) => {
            let cara = if cara == "POST" {
                reqwest::Method::POST
            } else {
                reqwest::Method::GET
            };
            let mut rb = http.request(cara, url(dasar, api));
            for (k, v) in header {
                rb = rb.header(k, v);
            }
            if let Some((tipe, isi)) = isi {
                rb = rb.header("Content-Type", tipe).body(isi);
            }
            let resp = rb
                .send()
                .await
                .map_err(|e| GagalPanggil::Putus(e.without_url().to_string()))?;
            let status = resp.status();
            let isi = resp.bytes().await.map(|b| b.to_vec()).unwrap_or_default();
            Ok(Jawab { status, isi })
        }
        Jalur::Browser { jembatan, user } => {
            let mut h = Vec::new();
            for (k, v) in header {
                let v = v.to_str().map_err(|_| GagalPanggil::Belum)?;
                h.push((k, v.to_string()));
            }
            let isi = isi.map(|(tipe, isi)| {
                h.push(("content-type", tipe));
                isi
            });
            let p = crate::jembatan::Permintaan {
                sistem: "glpi",
                metode: cara,
                jalur: api.to_string(),
                header: h.into_iter().map(|(k, v)| (header_kecil(k), v)).collect(),
                isi,
            };
            match jembatan.kirim(*user, p).await {
                Ok(j) => Ok(Jawab {
                    status: reqwest::StatusCode::from_u16(j.status)
                        .unwrap_or(reqwest::StatusCode::BAD_GATEWAY),
                    isi: j.isi,
                }),
                Err(crate::jembatan::Gagal::BelumTerkirim) => Err(GagalPanggil::Belum),
                Err(crate::jembatan::Gagal::Putus) => Err(GagalPanggil::PutusBrowser),
                Err(crate::jembatan::Gagal::SistemTakTerjangkau) => Err(GagalPanggil::Putus(
                    "browser tidak bisa menghubungi GLPI".into(),
                )),
            }
        }
    }
}

/// Nama header untuk jembatan (huruf kecil, sesuai daftar yang diizinkan).
fn header_kecil(nama: &'static str) -> &'static str {
    match nama {
        "App-Token" => "app-token",
        "Session-Token" => "session-token",
        "Authorization" => "authorization",
        "Content-Type" => "content-type",
        lain => lain,
    }
}

/// Hasil membuat tiket. `TidakPasti` berarti GLPI mungkin sudah menyimpan tiketnya (koneksi
/// putus atau jawaban tidak terbaca), jadi tiket itu tidak boleh dikirim ulang otomatis.
#[derive(Debug)]
pub enum GagalTiket {
    Ditolak(String),
    TidakPasti(String),
    /// Lewat jembatan browser, tetapi tidak ada tab yang mengambil permintaannya: pasti belum
    /// sampai ke GLPI, jadi boleh dikirim lagi nanti.
    BelumTerkirim(String),
}

impl std::fmt::Display for GagalTiket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ditolak(s) | Self::TidakPasti(s) | Self::BelumTerkirim(s) => f.write_str(s),
        }
    }
}

fn header_rahasia(isi: &str) -> anyhow::Result<HeaderValue> {
    let mut nilai = HeaderValue::from_str(isi).context("Token GLPI tidak valid.")?;
    nilai.set_sensitive(true);
    Ok(nilai)
}

fn id_sesi(sesi: &Value) -> anyhow::Result<i64> {
    sesi["glpiID"]
        .as_i64()
        .filter(|&id| id > 0)
        .context("ID user tidak ada di sesi GLPI")
}

impl Glpi {
    pub async fn masuk(dasar: &str, app_token: &str, user_token: &str) -> anyhow::Result<Self> {
        Self::masuk_lewat(Jalur::langsung()?, dasar, app_token, user_token).await
    }

    pub async fn masuk_lewat(
        jalur: Jalur,
        dasar: &str,
        app_token: &str,
        user_token: &str,
    ) -> anyhow::Result<Self> {
        let dasar = cek_alamat(dasar)?;
        if matches!(jalur, Jalur::Browser { .. }) {
            // Browser hanya boleh menghubungi alamat yang dikunci di jembatan.
            anyhow::ensure!(
                dasar == GLPI_KANTOR,
                "Jembatan browser hanya untuk GLPI kantor."
            );
        }
        let app_token = header_rahasia(app_token)?;
        let user_token = header_rahasia(&format!("user_token {user_token}"))?;
        let jawab = panggil(
            &jalur,
            &dasar,
            "GET",
            "initSession",
            vec![("App-Token", &app_token), ("Authorization", &user_token)],
            None,
        )
        .await
        .map_err(GagalPanggil::jadi_error)?;
        let body = json_atau_gagal(jawab, "login")?;
        let sesi = header_rahasia(
            body["session_token"]
                .as_str()
                .filter(|s| !s.is_empty())
                .context("GLPI tidak memberi sesi")?,
        )?;
        Ok(Self {
            jalur,
            dasar,
            app_token,
            sesi,
        })
    }

    /// Alamat GLPI yang sudah dicek, untuk mengikat catatan kiriman ke server ini.
    pub fn alamat(&self) -> &str {
        &self.dasar
    }

    async fn minta(
        &self,
        cara: &'static str,
        api: &str,
        isi: Option<(String, Vec<u8>)>,
    ) -> Result<Jawab, GagalPanggil> {
        panggil(
            &self.jalur,
            &self.dasar,
            cara,
            api,
            vec![
                ("App-Token", &self.app_token),
                ("Session-Token", &self.sesi),
            ],
            isi,
        )
        .await
    }

    async fn sesi_penuh(&self) -> anyhow::Result<Value> {
        let jawab = self
            .minta("GET", "getFullSession", None)
            .await
            .map_err(GagalPanggil::jadi_error)?;
        Ok(json_atau_gagal(jawab, "sesi")?["session"].clone())
    }

    pub async fn saya(&self) -> anyhow::Result<i64> {
        id_sesi(&self.sesi_penuh().await?)
    }

    pub async fn pemilik(&self) -> anyhow::Result<(i64, String)> {
        let sesi = self.sesi_penuh().await?;
        let nama = sesi["glpiname"]
            .as_str()
            .filter(|nama| !nama.trim().is_empty())
            .context("Nama user tidak ada di sesi GLPI")?;
        Ok((id_sesi(&sesi)?, nama.to_string()))
    }

    /// Daftar pilihan dropdown, misalnya `ITILCategory`, `Location`, `RequestType`.
    pub async fn pilihan(&self, jenis: &str) -> anyhow::Result<Vec<Pilihan>> {
        let jawab = self
            .minta("GET", &format!("{jenis}/?range=0-9999"), None)
            .await
            .map_err(GagalPanggil::jadi_error)?;
        serde_json::from_value(json_atau_gagal(jawab, jenis)?)
            .map_err(|_| anyhow::anyhow!("Daftar {jenis} dari GLPI tidak terbaca"))
    }

    pub async fn buat_tiket(&self, t: &TiketBaru) -> Result<i64, GagalTiket> {
        let mut input = json!({
            "name": t.judul, "content": t.isi_html, "date": t.dibuka, "type": t.tipe, "status": t.status,
            "urgency": t.urgensi, "_users_id_requester": t.peminta, "_users_id_assign": t.teknisi,
            "_disablenotif": true,
        });
        for (kunci, nilai) in [
            ("itilcategories_id", t.kategori),
            ("locations_id", t.lokasi),
            ("requesttypes_id", t.sumber),
        ] {
            if let Some(id) = nilai {
                input[kunci] = json!(id);
            }
        }
        if let Some(selesai) = &t.selesai {
            input["solvedate"] = json!(selesai);
            if t.status == 6 {
                input["closedate"] = json!(selesai);
            }
        }
        let isi = serde_json::to_vec(&json!({ "input": input }))
            .map_err(|e| GagalTiket::Ditolak(format!("tiket tidak bisa disusun ({e})")))?;
        let jawab = self
            .minta("POST", "Ticket/", Some(("application/json".into(), isi)))
            .await
            .map_err(|e| match e {
                GagalPanggil::Belum => {
                    GagalTiket::BelumTerkirim(BrowserTidakTersambung.to_string())
                }
                GagalPanggil::Putus(s) => {
                    GagalTiket::TidakPasti(format!("GLPI tidak bisa dihubungi ({s})"))
                }
                GagalPanggil::PutusBrowser => GagalTiket::TidakPasti(BrowserTerputus.to_string()),
            })?;
        let status = jawab.status;
        let body = jawab.json();
        // Kode 4xx berarti GLPI menolak sebelum menyimpan. Selain itu, termasuk 5xx dan jawaban
        // yang tidak terbaca, tiket mungkin sudah tersimpan.
        if status.is_client_error() {
            return Err(GagalTiket::Ditolak(format!(
                "GLPI menolak tiket ({status} {})",
                kode_aman(&body)
            )));
        }
        match (
            status.is_success(),
            body["id"].as_i64().filter(|&id| id > 0),
        ) {
            (true, Some(id)) => Ok(id),
            _ => Err(GagalTiket::TidakPasti(format!(
                "jawaban GLPI untuk tiket tidak pasti ({status})"
            ))),
        }
    }

    /// Link bukti di tab Documents tiket. GLPI hanya mengizinkan dokumen menempel ke tiket yang
    /// sudah Closed lewat unggahan file, jadi link dilampirkan sebagai file teks kecil berisi
    /// link itu; kolom link dokumen (maksimal 255 karakter) ikut diisi kalau muat.
    pub async fn lampirkan_link(&self, tiket: i64, link: &str) -> anyhow::Result<()> {
        let nama = "bukti-link.txt";
        let mut input = json!({
            "name": format!("Bukti link: {link}").chars().take(200).collect::<String>(),
            "_filename": [nama], "itemtype": "Ticket", "items_id": tiket, "_disablenotif": true,
        });
        if link.len() <= MAKS_LINK {
            input["link"] = json!(link);
        }
        let manifest = json!({ "input": input });
        let (tipe, body) = multipart(
            &manifest.to_string(),
            nama,
            format!("{link}\r\n").as_bytes(),
        );
        let jawab = self
            .minta("POST", "Document/", Some((tipe, body)))
            .await
            .map_err(GagalPanggil::jadi_error)?;
        json_atau_gagal(jawab, "link").map(|_| ())
    }

    /// Lampiran (foto) yang langsung ditautkan ke tiket.
    pub async fn lampirkan(&self, tiket: i64, nama: &str, isi: Vec<u8>) -> anyhow::Result<()> {
        if isi.len() > MAKS_LAMPIRAN {
            bail!("lampiran melebihi 2 MB");
        }
        let manifest = json!({ "input": { "name": nama, "_filename": [nama], "itemtype": "Ticket", "items_id": tiket, "_disablenotif": true } });
        let (tipe, body) = multipart(&manifest.to_string(), nama, &isi);
        let jawab = self
            .minta("POST", "Document/", Some((tipe, body)))
            .await
            .map_err(GagalPanggil::jadi_error)?;
        json_atau_gagal(jawab, "lampiran").map(|_| ())
    }

    pub async fn keluar(self) {
        if let Jalur::Langsung(http) = &self.jalur {
            // Cukup sampai header diterima, seperti sebelumnya.
            let _ = http
                .get(url(&self.dasar, "killSession"))
                .header("App-Token", &self.app_token)
                .header("Session-Token", &self.sesi)
                .send()
                .await;
            return;
        }
        let _ = self.minta("GET", "killSession", None).await;
    }
}

/// Badan multipart/form-data dengan `uploadManifest` dan satu file `filename[0]`.
pub fn multipart(manifest: &str, nama: &str, isi: &[u8]) -> (String, Vec<u8>) {
    let batas = format!("apphub{:016x}", rand::random::<u64>());
    let aman: String = nama
        .chars()
        .map(|c| if c == '"' || c.is_control() { '_' } else { c })
        .collect();
    let mut body = Vec::with_capacity(isi.len() + manifest.len() + 400);
    body.extend_from_slice(format!("--{batas}\r\nContent-Disposition: form-data; name=\"uploadManifest\"\r\nContent-Type: application/json\r\n\r\n{manifest}\r\n").as_bytes());
    body.extend_from_slice(format!("--{batas}\r\nContent-Disposition: form-data; name=\"filename[0]\"; filename=\"{aman}\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes());
    body.extend_from_slice(isi);
    body.extend_from_slice(format!("\r\n--{batas}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={batas}"), body)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use axum::{
        Router,
        extract::State,
        http::HeaderMap,
        routing::{get, post},
    };
    use std::sync::{Arc, Mutex};

    pub(in crate::laporan) type Log = Arc<Mutex<Vec<(String, HeaderMap, Vec<u8>)>>>;

    pub(in crate::laporan) async fn server() -> (String, Log) {
        server_gagal_sekali(None).await
    }

    pub(in crate::laporan) async fn server_gagal_sekali(
        gagal: Option<(&'static str, axum::http::StatusCode)>,
    ) -> (String, Log) {
        server_dengan(gagal, |app| app).await
    }

    pub(in crate::laporan) async fn server_dengan(
        gagal: Option<(&'static str, axum::http::StatusCode)>,
        atur: impl FnOnce(Router) -> Router,
    ) -> (String, Log) {
        let log: Log = Arc::default();
        let gagal = Arc::new(Mutex::new(gagal));
        let catat = |jalur: &'static str, jawab: Value| {
            let gagal = gagal.clone();
            move |State(log): State<Log>, headers: HeaderMap, body: axum::body::Bytes| {
                let jawab = jawab.clone();
                let gagal = gagal.clone();
                async move {
                    log.lock()
                        .unwrap()
                        .push((jalur.to_string(), headers, body.to_vec()));
                    let mut gagal = gagal.lock().unwrap();
                    if gagal.as_ref().is_some_and(|(path, _)| *path == jalur) {
                        return (
                            gagal.take().unwrap().1,
                            axum::Json(json!(["ERROR_UJI", "rincian uji"])),
                        );
                    }
                    (axum::http::StatusCode::CREATED, axum::Json(jawab))
                }
            }
        };
        let app = Router::new()
            .route(
                "/apirest.php/initSession",
                get(catat("initSession", json!({"session_token":"sesi-1"}))),
            )
            .route(
                "/apirest.php/getFullSession",
                get(catat(
                    "getFullSession",
                    json!({"session":{"glpiID":7,"glpiname":"akun-uji"}}),
                )),
            )
            .route(
                "/apirest.php/ITILCategory/",
                get(catat(
                    "ITILCategory",
                    json!([{"id":3,"name":"Printer","completename":"Hardware > Printer"}]),
                )),
            )
            .route("/apirest.php/Location/", get(catat("Location", json!([]))))
            .route(
                "/apirest.php/RequestType/",
                get(catat("RequestType", json!([]))),
            )
            .route(
                "/apirest.php/killSession",
                get(catat("killSession", json!({}))),
            )
            .route(
                "/apirest.php/Ticket/",
                post(catat("Ticket", json!({"id":101,"message":""}))),
            )
            .route(
                "/apirest.php/Document/",
                post(catat("Document", json!({"id":9}))),
            )
            .route(
                "/apirest.php/Document_Item/",
                post(catat("Document_Item", json!({"id":12}))),
            )
            .with_state(log.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = atur(app);
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (format!("http://{addr}"), log)
    }

    #[tokio::test]
    async fn membuat_tiket_tanpa_notifikasi_tanpa_task_dan_dengan_foto() {
        let (dasar, log) = server().await;
        let g = Glpi::masuk(&dasar, "app-1", "user-1").await.unwrap();
        assert_eq!(g.saya().await.unwrap(), 7);
        let kategori = g.pilihan("ITILCategory").await.unwrap();
        assert_eq!(kategori[0].nama(), "Hardware > Printer");
        let id = g
            .buat_tiket(&TiketBaru {
                judul: "PRINTER ERROR".into(),
                isi_html: "<p>x</p>".into(),
                dibuka: "2026-01-12 09:10:00".into(),
                selesai: Some("2026-01-12 09:40:00".into()),
                tipe: 1,
                status: 6,
                kategori: Some(3),
                lokasi: None,
                sumber: Some(4),
                urgensi: 3,
                peminta: 7,
                teknisi: 7,
            })
            .await
            .unwrap();
        assert_eq!(id, 101);
        g.lampirkan(id, "IMG-1.jpg", vec![1, 2, 3]).await.unwrap();
        assert!(
            g.lampirkan(id, "besar.jpg", vec![0; MAKS_LAMPIRAN + 1])
                .await
                .is_err()
        );
        g.keluar().await;

        let log = log.lock().unwrap();
        let (_, h, _) = &log[0];
        assert_eq!(h["app-token"], "app-1");
        assert_eq!(h["authorization"], "user_token user-1");
        let tiket = log.iter().find(|(j, _, _)| j == "Ticket").unwrap();
        assert_eq!(tiket.1["session-token"], "sesi-1");
        let input: Value = serde_json::from_slice(&tiket.2).unwrap();
        let input = &input["input"];
        assert_eq!(input["_disablenotif"], true);
        assert_eq!(
            (input["type"].as_i64(), input["status"].as_i64()),
            (Some(1), Some(6))
        );
        assert_eq!(input["closedate"], "2026-01-12 09:40:00");
        assert_eq!(input["itilcategories_id"], 3);
        assert!(input.get("locations_id").is_none());
        // Durasi tidak dikirim: GLPI membuat "Auto-created task" kosong dari actiontime.
        assert!(input.get("actiontime").is_none());
        let dok = log.iter().find(|(j, _, _)| j == "Document").unwrap();
        assert!(
            dok.1["content-type"]
                .to_str()
                .unwrap()
                .starts_with("multipart/form-data; boundary=")
        );
        let badan = String::from_utf8_lossy(&dok.2);
        assert!(badan.contains("name=\"uploadManifest\"") && badan.contains("\"items_id\":101"));
        assert!(badan.contains("name=\"filename[0]\"; filename=\"IMG-1.jpg\""));
        assert_eq!(log.iter().filter(|(j, _, _)| j == "Document").count(), 1);
    }

    #[tokio::test]
    async fn link_dilampirkan_sebagai_file_teks_dan_kolom_link_hanya_kalau_muat() {
        let (dasar, log) = server().await;
        let g = Glpi::masuk(&dasar, "app-1", "user-1").await.unwrap();
        g.lampirkan_link(101, "https://contoh.test/bukti")
            .await
            .unwrap();
        let panjang = format!("https://contoh.test/{}", "a".repeat(MAKS_LINK));
        g.lampirkan_link(101, &panjang).await.unwrap();
        let log = log.lock().unwrap();
        let dok: Vec<String> = log
            .iter()
            .filter(|(j, _, _)| j == "Document")
            .map(|(_, _, b)| String::from_utf8_lossy(b).to_string())
            .collect();
        assert_eq!(dok.len(), 2);
        assert!(
            dok[0].contains("\"link\":\"https://contoh.test/bukti\"")
                && dok[0].contains("\"items_id\":101")
        );
        assert!(
            dok[0].contains("filename=\"bukti-link.txt\"")
                && dok[0].contains("\r\nhttps://contoh.test/bukti\r\n")
        );
        assert!(
            !dok[1].contains("\"link\":"),
            "link di atas 255 karakter hanya di isi file"
        );
        assert!(dok[1].contains(&panjang));
        assert!(log.iter().all(|(j, _, _)| j != "Document_Item"));
    }

    async fn server_status(login: axum::http::StatusCode, tiket: axum::http::StatusCode) -> String {
        let app = Router::new()
            .route(
                "/apirest.php/initSession",
                get(move || async move {
                    (
                        login,
                        [("location", "http://127.0.0.1:9/apirest.php/initSession")],
                        axum::Json(json!({"session_token":"sesi-1"})),
                    )
                }),
            )
            .route(
                "/apirest.php/Ticket/",
                post(move || async move {
                    (tiket, axum::Json(json!(["ERROR_UJI", "isi tiket rahasia"])))
                }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    }

    fn tiket_uji() -> TiketBaru {
        TiketBaru {
            judul: "UJI".into(),
            isi_html: "<p>uji</p>".into(),
            dibuka: "2026-01-12 09:10:00".into(),
            selesai: None,
            tipe: 1,
            status: 2,
            kategori: None,
            lokasi: None,
            sumber: None,
            urgensi: 3,
            peminta: 7,
            teknisi: 7,
        }
    }

    #[tokio::test]
    async fn alamat_dicek_redirect_tidak_diikuti_dan_gagal_tiket_dibedakan() {
        use axum::http::StatusCode;
        assert!(cek_alamat("http://glpi.example.com").is_err());
        assert!(cek_alamat("https://glpi.contoh.test").is_err());
        assert!(cek_alamat("https://glpi.example.com/?token=1").is_err());
        assert!(cek_alamat("https://user:pw@example.test").is_err());
        assert!(cek_alamat("https://glpi.example.com.contoh.test").is_err());
        assert_eq!(
            cek_alamat("https://GLPI.example.com/").unwrap(),
            GLPI_KANTOR
        );
        assert_eq!(kode_aman(&json!(["ERROR_X", "pesan"])), "ERROR_X");
        assert_eq!(kode_aman(&json!(["isi tiket rahasia"])), "");
        assert_eq!(kode_aman(&json!(["ABC123SECRET"])), "");
        assert_eq!(kode_aman(&json!(["ERROR_ABC123"])), "");

        // Redirect saat login tidak diikuti, jadi token tidak pindah ke host lain.
        let dasar = server_status(StatusCode::TEMPORARY_REDIRECT, StatusCode::CREATED).await;
        let e = Glpi::masuk(&dasar, "app-1", "user-1").await.err().unwrap();
        assert!(!e.to_string().contains("rahasia"));

        let dasar = server_status(StatusCode::OK, StatusCode::BAD_REQUEST).await;
        let g = Glpi::masuk(&dasar, "app-1", "user-1").await.unwrap();
        match g.buat_tiket(&tiket_uji()).await {
            Err(GagalTiket::Ditolak(s)) => {
                assert!(s.contains("ERROR_UJI") && !s.contains("rahasia"))
            }
            lain => panic!("harus ditolak: {lain:?}"),
        }
        let dasar = server_status(StatusCode::OK, StatusCode::INTERNAL_SERVER_ERROR).await;
        let g = Glpi::masuk(&dasar, "app-1", "user-1").await.unwrap();
        assert!(matches!(
            g.buat_tiket(&tiket_uji()).await,
            Err(GagalTiket::TidakPasti(_))
        ));
    }

    /// Uji manual ke GLPI kantor lewat jalur langsung: hanya sesi sendiri dan daftar kategori.
    /// `APP_UJI_GLPI_APP` dan `APP_UJI_GLPI_USER` berisi jalur file token.
    #[tokio::test]
    #[ignore = "butuh jaringan kantor dan token GLPI"]
    async fn glpi_kantor_langsung_hanya_baca_sesi_dan_kategori() {
        let baca = |k: &str| std::fs::read_to_string(std::env::var(k).ok()?).ok();
        let (Some(app), Some(user)) = (baca("APP_UJI_GLPI_APP"), baca("APP_UJI_GLPI_USER")) else {
            return;
        };
        let g = Glpi::masuk(GLPI_KANTOR, app.trim(), user.trim())
            .await
            .unwrap();
        let (id, _) = g.pemilik().await.unwrap();
        let kategori = g.pilihan("ITILCategory").await.unwrap();
        println!("id ada: {}, kategori: {}", id > 0, kategori.len());
        assert!(id > 0 && !kategori.is_empty());
        g.keluar().await;
    }
}
