// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:CHAT.http.FILE_CREATE · 연:CHAT.http.FILE_PUT · 연:CHAT.http.FILE_POSTER · 연:CHAT.http.FILE_DONE · 연:CHAT.http.FILE_GET · 연:CHAT.http.FILE_THUMBNAIL · 연:CHAT.http.FILE_PREVIEW · 연:RULE-CHAT-FILE-SWITCH · 연:RULE-CHAT-FILE-UPLOAD · 연:RULE-CHAT-FILE-PUT · 연:RULE-CHAT-FILE-POSTER · 연:RULE-CHAT-FILE-DONE · 연:RULE-CHAT-FILE-DOWNLOAD · 연:RULE-CHAT-FILE-THUMB · 연:RULE-CHAT-FILE-PREVIEW · 연:RULE-TRN-CORS · 정:IMPL-CHAT-FILE-STORE · 정:IMPL-CHAT-FILE-GUARD · model: claude-opus-5-5
//! 파일 접속점 — Bearer 만 · 파일 기능이 없으면 경로는 두고 `FILE_DISABLED` · 만들기(공간 · 멤버 — 녹화 참가자 토큰은 멤버 검사 없이 녹취) · 바이트(local 만 · 받는 대로 디스크 · 길이 = 선언 · 덮어쓰기 거절) · 포스터(2 MiB · 그림만) · 끝(바이트 수 대조 · 썸네일 · 멱등) · 내려받기(올린 사람 · 묶인 메시지가 보이는 멤버 · Range · `nosniff` · `attachment` · s3 면 307) · 바이트 흐름은 동시 수 상한에서 기다린다 · 옛 녹취 경로도 같은 스트리밍 응답.

use std::path::Path;
use std::sync::Arc;

use axum::body::{Body, Bytes};
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use futures_util::StreamExt;
use oxsig::msg::{FileCreateRes, FileInfo};
use oxsig::{Code, Failure};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use super::local::PutFault;
use super::{CHUNK, EXPIRES_MS, Files, NAME_MAX, POSTER_MAX, Served, Variant, thumb};
use crate::chat::store::{FileRow, FileState, Origin, file_id_form, new_file_id};
use crate::ops::Hub;
use crate::ops::http::{byte_range, cors, fail_status};

type St = State<Arc<Hub>>;

pub const REC_PARTICIPANT: u8 = 1;

pub fn file_status(c: Code) -> u16 {
    match c {
        Code::FileDisabled | Code::NotSpaceMember => 403,
        Code::FileNotFound | Code::SpaceNotFound => 404,
        Code::FileTooLarge => 413,
        Code::InvalidPayload | Code::MissingField => 400,
        _ => crate::ops::http::status_of(c.num()).as_u16(),
    }
}

pub fn file_fail(f: Failure) -> Response {
    let st = Code::from_num(f.code).map_or(crate::ops::http::status_of(f.code).as_u16(), file_status);
    fail_status(st, f)
}

pub fn disposition(name: &str) -> String {
    format!("attachment; filename*=UTF-8''{}", super::sigv4::enc(name))
}

fn files(hub: &Hub) -> Result<Arc<Files>, Failure> {
    hub.ses.files.get().cloned().ok_or_else(|| Code::FileDisabled.failure())
}

struct Caller {
    user: String,
    rec: bool,
}

fn caller(hub: &Hub, headers: &HeaderMap) -> Result<Caller, Failure> {
    let tok = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).ok_or_else(|| Code::TokenInvalid.failure())?;
    let id = hub.ses.accounts.verify_user(tok).map_err(Code::failure)?;
    Ok(Caller { user: id.user_id, rec: id.claims.participant_type == REC_PARTICIPANT })
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, Code> + Send + 'static) -> Result<T, Failure> {
    tokio::task::spawn_blocking(f).await.unwrap_or(Err(Code::InternalError)).map_err(Code::failure)
}

async fn own_row(fs: &Files, id: &str, user: &str) -> Result<FileRow, Failure> {
    if !file_id_form(id) {
        return Err(Code::FileNotFound.failure());
    }
    let (st, i) = (fs.store.clone(), id.to_string());
    let row = blocking(move || st.file_row(&i)).await?;
    row.filter(|r| r.uploader == user && r.state != FileState::Deleted).ok_or_else(|| Code::FileNotFound.failure())
}

fn preflight(hub: &Hub, method: &Method, headers: &HeaderMap, allow: &[Method]) -> Option<Response> {
    if method == Method::OPTIONS {
        return Some(cors(hub, headers, StatusCode::NO_CONTENT.into_response()));
    }
    if !allow.contains(method) {
        return Some(cors(hub, headers, StatusCode::METHOD_NOT_ALLOWED.into_response()));
    }
    None
}

fn answer(hub: &Hub, headers: &HeaderMap, r: Result<Response, Failure>) -> Response {
    cors(hub, headers, r.unwrap_or_else(file_fail))
}

pub async fn root(State(hub): St, method: Method, headers: HeaderMap, body: Bytes) -> Response {
    if let Some(r) = preflight(&hub, &method, &headers, &[Method::POST]) {
        return r;
    }
    let r = create(&hub, &headers, &body).await;
    answer(&hub, &headers, r)
}

pub fn create_req(body: &[u8], max: u64) -> Result<(String, String, u64, String), Failure> {
    let v: Value = serde_json::from_slice(body).map_err(|_| Code::InvalidPayload.failure().with_message("json"))?;
    let space: String = oxsig::code::need(&v, "space_id")?;
    let name: String = oxsig::code::need(&v, "name")?;
    let size: u64 = oxsig::code::need(&v, "size")?;
    let mime: String = oxsig::code::need(&v, "mime")?;
    if name.is_empty() || name.len() > NAME_MAX {
        return Err(Code::InvalidPayload.failure().with_message("name"));
    }
    if mime.is_empty() {
        return Err(Code::InvalidPayload.failure().with_message("mime"));
    }
    if size > max {
        return Err(Code::FileTooLarge.failure().with_details(json!({ "limit": max })));
    }
    Ok((space, name, size, mime))
}

async fn create(hub: &Hub, headers: &HeaderMap, body: &[u8]) -> Result<Response, Failure> {
    let fs = files(hub)?;
    let who = caller(hub, headers)?;
    let (space, name, size, mime) = create_req(body, fs.cfg.max_bytes())?;
    let now = common::now_ms();
    let row = FileRow {
        id: new_file_id(),
        space_id: space,
        uploader: who.user.clone(),
        origin: if who.rec { Origin::Rec } else { Origin::Attach },
        name,
        mime,
        size,
        state: FileState::Created,
        w: None,
        h: None,
        thumb: false,
        msg_id: None,
        created_t: now,
        expires_at: now + EXPIRES_MS,
    };
    let (st, r, check) = (fs.store.clone(), row.clone(), !who.rec);
    blocking(move || st.file_create(&r, check)).await?;
    let upload = fs.upload(&row.id, row.expires_at).await.map_err(Code::failure)?;
    let res = FileCreateRes { id: row.id, upload, expires_at: row.expires_at };
    Ok((StatusCode::CREATED, axum::Json(res)).into_response())
}

pub async fn one(State(hub): St, method: Method, UrlPath(id): UrlPath<String>, headers: HeaderMap, body: Body) -> Response {
    if let Some(r) = preflight(&hub, &method, &headers, &[Method::GET, Method::PUT]) {
        return r;
    }
    let r = if method == Method::PUT { put(&hub, &id, &headers, body).await } else { get(&hub, &id, Variant::Original, &headers).await };
    answer(&hub, &headers, r)
}

pub async fn sub(State(hub): St, method: Method, UrlPath((id, what)): UrlPath<(String, String)>, headers: HeaderMap, body: Body) -> Response {
    let r = match what.as_str() {
        "poster" => {
            if let Some(r) = preflight(&hub, &method, &headers, &[Method::PUT]) {
                return r;
            }
            poster(&hub, &id, &headers, body).await
        }
        "done" => {
            if let Some(r) = preflight(&hub, &method, &headers, &[Method::POST]) {
                return r;
            }
            done(&hub, &id, &headers).await
        }
        "thumbnail" | "preview" => {
            if let Some(r) = preflight(&hub, &method, &headers, &[Method::GET]) {
                return r;
            }
            let v = if what == "thumbnail" { Variant::Thumbnail } else { Variant::Preview };
            get(&hub, &id, v, &headers).await
        }
        _ => return cors(&hub, &headers, StatusCode::NOT_FOUND.into_response()),
    };
    answer(&hub, &headers, r)
}

async fn put(hub: &Hub, id: &str, headers: &HeaderMap, body: Body) -> Result<Response, Failure> {
    let fs = files(hub)?;
    let who = caller(hub, headers)?;
    let row = own_row(&fs, id, &who.user).await?;
    let Some(local) = fs.local() else { return Err(Code::InvalidPayload.failure().with_message("s3 — send the bytes to the signed url")) };
    if row.state != FileState::Created {
        return Err(Code::InvalidPayload.failure().with_message("bytes already done"));
    }
    let Some(len) = headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok()) else {
        return Err(Code::MissingField.failure().with_message("content-length"));
    };
    if len != row.size {
        return Err(Code::InvalidPayload.failure().with_message("content-length differs from size"));
    }
    let _permit = fs.streams.clone().acquire_owned().await.map_err(|_| Code::InternalError.failure())?;
    match local.put(id, row.size, body.into_data_stream()).await {
        Ok(_) => Ok(cors_free(StatusCode::NO_CONTENT)),
        Err(PutFault::Exists) => Err(Code::InvalidPayload.failure().with_message("bytes already there — not overwritten")),
        Err(PutFault::Length) => Err(Code::InvalidPayload.failure().with_message("byte count differs from size")),
        Err(PutFault::Io) => Err(Code::InternalError.failure()),
    }
}

fn cors_free(st: StatusCode) -> Response {
    st.into_response()
}

pub async fn read_capped(body: Body, cap: usize) -> Result<Vec<u8>, Failure> {
    let mut s = body.into_data_stream();
    let mut out = Vec::new();
    while let Some(c) = s.next().await {
        let c = c.map_err(|_| Code::InvalidPayload.failure().with_message("body"))?;
        if out.len() + c.len() > cap {
            return Err(Code::InvalidPayload.failure().with_message("poster over 2 MiB"));
        }
        out.extend_from_slice(&c);
    }
    Ok(out)
}

async fn poster(hub: &Hub, id: &str, headers: &HeaderMap, body: Body) -> Result<Response, Failure> {
    let fs = files(hub)?;
    let who = caller(hub, headers)?;
    let row = own_row(&fs, id, &who.user).await?;
    if row.state != FileState::Created {
        return Err(Code::InvalidPayload.failure().with_message("poster after done"));
    }
    let bytes = read_capped(body, POSTER_MAX).await?;
    if thumb::shape_of_bytes(&bytes).is_none() {
        return Err(Code::InvalidPayload.failure().with_message("poster is not a picture"));
    }
    fs.put_small(id, Variant::Poster, bytes, "application/octet-stream").await.map_err(Code::failure)?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn done(hub: &Hub, id: &str, headers: &HeaderMap) -> Result<Response, Failure> {
    let fs = files(hub)?;
    let who = caller(hub, headers)?;
    let row = own_row(&fs, id, &who.user).await?;
    if row.state == FileState::Done {
        return Ok(axum::Json(row.info()).into_response());
    }
    let got = fs.size(id).await.map_err(Code::failure)?;
    if got != Some(row.size) {
        return Err(Code::InvalidPayload.failure().with_message("byte count differs from size"));
    }
    let info = finish(&fs, &row).await?;
    Ok(axum::Json(info).into_response())
}

async fn finish(fs: &Files, row: &FileRow) -> Result<FileInfo, Failure> {
    let original = fs.source(&row.id, Variant::Original).await.map_err(Code::failure)?.ok_or_else(|| Code::InvalidPayload.failure().with_message("no bytes"))?;
    let poster = fs.source(&row.id, Variant::Poster).await.map_err(Code::failure)?;
    let (o, p) = (original.clone(), poster.clone());
    let made = tokio::task::spawn_blocking(move || thumb::make(&o, p.as_deref())).await.unwrap_or_default();
    fs.release(&original);
    if let Some(p) = &poster {
        fs.release(p);
    }
    let thumbed = made.thumb.is_some() && made.preview.is_some();
    if let (Some(t), Some(p)) = (made.thumb, made.preview) {
        fs.put_small(&row.id, Variant::Thumbnail, t, "image/jpeg").await.map_err(Code::failure)?;
        fs.put_small(&row.id, Variant::Preview, p, "image/jpeg").await.map_err(Code::failure)?;
    }
    let (st, id, size, shape) = (fs.store.clone(), row.id.clone(), row.size, (made.w, made.h, thumbed));
    let done = blocking(move || st.file_done(&id, size, shape, common::now_ms())).await?;
    Ok(done.info())
}

async fn get(hub: &Hub, id: &str, v: Variant, headers: &HeaderMap) -> Result<Response, Failure> {
    let fs = files(hub)?;
    let who = caller(hub, headers)?;
    if !file_id_form(id) {
        return Err(Code::FileNotFound.failure());
    }
    let (st, u, i) = (fs.store.clone(), who.user.clone(), id.to_string());
    let row = blocking(move || st.file_access(&u, &i)).await?;
    if row.state != FileState::Done || (v != Variant::Original && !row.thumb) {
        return Err(Code::FileNotFound.failure());
    }
    let (name, mime) = match v {
        Variant::Original => (row.name.clone(), row.mime.clone()),
        _ => (format!("{}.{}", row.name, v.leaf()), "image/jpeg".to_string()),
    };
    match fs.served(id, v, &name, &mime).await.map_err(Code::failure)? {
        Served::Redirect(url) => {
            let mut r = StatusCode::TEMPORARY_REDIRECT.into_response();
            if let Ok(h) = HeaderValue::from_str(&url) {
                r.headers_mut().insert(header::LOCATION, h);
            }
            Ok(r)
        }
        Served::Path(p) => stream(&fs.streams, &p, &mime, &name, headers).await,
    }
}

pub async fn stream(streams: &Arc<tokio::sync::Semaphore>, path: &Path, mime: &str, name: &str, headers: &HeaderMap) -> Result<Response, Failure> {
    let mut f = tokio::fs::File::open(path).await.map_err(|_| Code::FileNotFound.failure())?;
    let total = f.metadata().await.map_err(|_| Code::FileNotFound.failure())?.len();
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let (status, start, end) = match range.map(|r| byte_range(r, total)) {
        None => (StatusCode::OK, 0, total.saturating_sub(1)),
        Some(Some((a, b))) => (StatusCode::PARTIAL_CONTENT, a, b),
        Some(None) => {
            let mut r = StatusCode::RANGE_NOT_SATISFIABLE.into_response();
            if let Ok(v) = HeaderValue::from_str(&format!("bytes */{total}")) {
                r.headers_mut().insert(header::CONTENT_RANGE, v);
            }
            return Ok(r);
        }
    };
    let len = if total == 0 { 0 } else { end - start + 1 };
    f.seek(std::io::SeekFrom::Start(start)).await.map_err(|_| Code::InternalError.failure())?;
    let permit = streams.clone().acquire_owned().await.map_err(|_| Code::InternalError.failure())?;
    let s = futures_util::stream::unfold((f, len, permit), |(mut f, left, permit)| async move {
        if left == 0 {
            return None;
        }
        let want = usize::try_from(left.min(CHUNK as u64)).unwrap_or(CHUNK);
        let mut buf = vec![0u8; want];
        match f.read(&mut buf).await {
            Ok(0) => None,
            Ok(n) => {
                buf.truncate(n);
                Some((Ok::<Bytes, std::io::Error>(Bytes::from(buf)), (f, left - n as u64, permit)))
            }
            Err(e) => Some((Err(e), (f, 0, permit))),
        }
    });
    let mut r = Response::new(Body::from_stream(s));
    *r.status_mut() = status;
    let h = r.headers_mut();
    if let Ok(v) = HeaderValue::from_str(mime) {
        h.insert(header::CONTENT_TYPE, v);
    }
    if let Ok(v) = HeaderValue::from_str(&disposition(name)) {
        h.insert(header::CONTENT_DISPOSITION, v);
    }
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    h.insert(header::CONTENT_LENGTH, HeaderValue::from(len));
    if status == StatusCode::PARTIAL_CONTENT
        && let Ok(v) = HeaderValue::from_str(&format!("bytes {start}-{end}/{total}"))
    {
        h.insert(header::CONTENT_RANGE, v);
    }
    Ok(r)
}
