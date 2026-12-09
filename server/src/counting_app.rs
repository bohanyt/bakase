//! Counting app: unggahan sesi, pengaturan, dan rekonsiliasi.

mod input;
mod reconcile;
mod xlsx;

#[cfg(test)]
mod tests;

use crate::{
    AppState,
    acl::{AuthUser, Role},
    attachments, auth,
    error::ApiError,
};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, FromRequest, FromRequestParts, Path, Request},
    http::{StatusCode, header, request::Parts},
    response::IntoResponse,
    routing::{post, put},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::Semaphore, time::Instant};

const FILE_LIMIT: usize = 6 * 1024 * 1024;
const REQUEST_LIMIT: usize = attachments::PART_BYTES + 64 * 1024;
const FILE_SLOTS: u8 = 6;
const SESSION_LIMIT: usize = 8;
const SESSION_TTL: Duration = Duration::from_secs(30 * 60);
const SIZE_ERROR: &str = "Ukuran tiap file maksimal 6 MiB. Pecah workbook atau kecilkan file.";
static PROCESSING: Semaphore = Semaphore::const_new(2);

type Sessions = Arc<Mutex<HashMap<String, Session>>>;

struct Session {
    owner: i64,
    expires: Instant,
    files: BTreeMap<u8, Arc<InputFile>>,
}

struct InputFile {
    name: String,
    bytes: Vec<u8>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Upload {
    name: String,
    base64: String,
}

#[derive(Serialize)]
struct Created {
    id: String,
}

pub fn router() -> Router<Arc<AppState>> {
    Router::new()
        .route("/sessions", post(create))
        .route("/sessions/{id}", axum::routing::delete(close))
        .route(
            "/sessions/{id}/files/{slot}",
            put(upload).layer(DefaultBodyLimit::max(REQUEST_LIMIT)),
        )
        .route("/sessions/{id}/inspect", post(inspect))
        .route("/sessions/{id}/process", post(process))
        .layer(Extension(Sessions::default()))
}

/// Departemen akses yang membuka Counting app untuk user selain admin. Departemen ini tidak
/// dipakai folder dokumen mana pun, jadi admin bisa mencentangnya per orang tanpa membuka dokumen.
pub const DEPARTEMEN: &str = "Counting app";

pub fn boleh(role: Role, departemen: &[String]) -> bool {
    role == Role::Admin
        || departemen
            .iter()
            .any(|d| d.trim().eq_ignore_ascii_case(DEPARTEMEN))
}

/// User yang boleh memakai Counting app: admin atau pemegang departemen `DEPARTEMEN`.
struct Pengguna(AuthUser);

impl FromRequestParts<Arc<AppState>> for Pengguna {
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &Arc<AppState>,
    ) -> Result<Self, ApiError> {
        let user = AuthUser::from_request_parts(parts, state).await?;
        if !boleh(user.role, &user.departments) {
            return Err(ApiError::new(
                StatusCode::FORBIDDEN,
                "Kamu tidak punya akses ke Counting app.",
            ));
        }
        Ok(Self(user))
    }
}

fn private_json<T: Serialize>(value: T) -> impl IntoResponse {
    ([(header::CACHE_CONTROL, "private, no-store")], Json(value))
}

async fn create(
    Pengguna(user): Pengguna,
    Extension(sessions): Extension<Sessions>,
) -> Result<impl IntoResponse, ApiError> {
    let id = auth::new_token();
    let expires = Instant::now() + SESSION_TTL;
    {
        let mut sessions = sessions.lock().unwrap();
        // Satu sesi per user: sesi lama dari tab yang ditutup atau dimuat ulang tidak ikut
        // memenuhi batas bersama.
        sessions.retain(|_, session| Instant::now() < session.expires && session.owner != user.id);
        if sessions.len() >= SESSION_LIMIT {
            return Err(ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "Sesi Counting app sedang penuh. Tutup sesi lama atau coba lagi nanti.",
            ));
        }
        sessions.insert(
            id.clone(),
            Session {
                owner: user.id,
                expires,
                files: BTreeMap::new(),
            },
        );
    }
    let registry = Arc::downgrade(&sessions);
    let expired_id = id.clone();
    tokio::spawn(async move {
        tokio::time::sleep_until(expires).await;
        if let Some(registry) = registry.upgrade() {
            registry.lock().unwrap().remove(&expired_id);
        }
    });
    Ok(private_json(Created { id }))
}

fn session<'a>(
    sessions: &'a mut HashMap<String, Session>,
    id: &str,
    owner: i64,
) -> Result<&'a mut Session, ApiError> {
    sessions
        .get_mut(id)
        .filter(|session| session.owner == owner && Instant::now() < session.expires)
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::NOT_FOUND,
                "Sesi Counting app tidak tersedia. Unggah file lagi.",
            )
        })
}

async fn close(
    Pengguna(user): Pengguna,
    Extension(sessions): Extension<Sessions>,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    let mut sessions = sessions.lock().unwrap();
    session(&mut sessions, &id, user.id)?;
    sessions.remove(&id);
    Ok(StatusCode::NO_CONTENT)
}

async fn upload(
    Pengguna(user): Pengguna,
    Extension(sessions): Extension<Sessions>,
    Path((id, slot)): Path<(String, u8)>,
    request: Request,
) -> Result<StatusCode, ApiError> {
    session(&mut sessions.lock().unwrap(), &id, user.id)?;
    if slot >= FILE_SLOTS {
        return Err(ApiError::bad_request("Pilih maksimal 6 file Excel."));
    }
    let Json(file) = Json::<Upload>::from_request(request, &())
        .await
        .map_err(|error| {
            if error.status() == StatusCode::PAYLOAD_TOO_LARGE {
                file_too_large()
            } else {
                ApiError::bad_request("Unggah kembali file Excel.")
            }
        })?;
    let file = decode(file)?;
    session(&mut sessions.lock().unwrap(), &id, user.id)?
        .files
        .insert(slot, Arc::new(file));
    Ok(StatusCode::NO_CONTENT)
}

fn file_too_large() -> ApiError {
    ApiError::new(StatusCode::PAYLOAD_TOO_LARGE, SIZE_ERROR)
}

fn decode(file: Upload) -> Result<InputFile, ApiError> {
    let ext = extension(&file.name);
    if file.name.len() > 1024
        || !(ext.eq_ignore_ascii_case("xlsx") || ext.eq_ignore_ascii_case("xls"))
    {
        return Err(ApiError::bad_request(
            "Pilih file Excel berformat .xlsx atau .xls.",
        ));
    }
    if file.base64.len() > FILE_LIMIT / 3 * 4 {
        return Err(file_too_large());
    }
    let bytes = STANDARD
        .decode(file.base64)
        .map_err(|_| ApiError::bad_request("File belum bisa dibaca. Unggah kembali file Excel."))?;
    if bytes.is_empty() {
        return Err(ApiError::bad_request("File Excel kosong."));
    }
    Ok(InputFile {
        name: file.name,
        bytes,
    })
}

fn extension(name: &str) -> &str {
    name.rsplit_once('.').map_or("", |(_, extension)| extension)
}

async fn with_inputs<T: Send + 'static>(
    sessions: Sessions,
    id: String,
    owner: i64,
    work: impl FnOnce(input::Inputs) -> Result<T, String> + Send + 'static,
) -> Result<T, ApiError> {
    let files: Vec<_> = session(&mut sessions.lock().unwrap(), &id, owner)?
        .files
        .values()
        .cloned()
        .collect();
    if files.is_empty() {
        return Err(ApiError::bad_request("Unggah file Excel terlebih dahulu."));
    }
    let permit = PROCESSING.try_acquire().map_err(|_| {
        ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "Counting app sedang sibuk. Coba lagi.",
        )
    })?;
    let result = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        work(input::read(&files)?)
    })
    .await
    .map_err(|_| {
        ApiError::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "File belum bisa diproses. Coba lagi atau hubungi IT.",
        )
    })?;
    // Saat tab menutup sesi atau sesi habis, hasil pekerjaan yang masih berjalan ikut gugur.
    session(&mut sessions.lock().unwrap(), &id, owner)?;
    result.map_err(ApiError::bad_request)
}

async fn inspect(
    Pengguna(user): Pengguna,
    Extension(sessions): Extension<Sessions>,
    Path(id): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    let preview = with_inputs(sessions, id, user.id, |inputs| Ok(inputs.preview())).await?;
    Ok(private_json(preview))
}

async fn process(
    Pengguna(user): Pengguna,
    Extension(sessions): Extension<Sessions>,
    Path(id): Path<String>,
    Json(settings): Json<reconcile::Settings>,
) -> Result<impl IntoResponse, ApiError> {
    let result = with_inputs(sessions, id, user.id, move |inputs| {
        reconcile::run(&inputs, settings)
    })
    .await?;
    Ok(private_json(result))
}
