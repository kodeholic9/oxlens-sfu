// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:CHAT.http.FILE_CREATE · 연:CHAT.http.FILE_PUT · 연:CHAT.http.FILE_POSTER · 연:CHAT.http.FILE_DONE · 연:CHAT.http.FILE_GET · 연:CHAT.http.FILE_THUMBNAIL · 연:CHAT.http.FILE_PREVIEW · 연:RULE-CHAT-FILE-SWITCH · 연:RULE-CHAT-FILE-UPLOAD · 연:RULE-CHAT-FILE-PUT · 연:RULE-CHAT-FILE-POSTER · 연:RULE-CHAT-FILE-DONE · 연:RULE-CHAT-FILE-DOWNLOAD · 연:RULE-CHAT-FILE-THUMB · 연:RULE-CHAT-FILE-PREVIEW · 연:RULE-TRN-CORS · 정:IMPL-CHAT-FILE-STORE · 정:IMPL-CHAT-FILE-GUARD · model: claude-opus-5-5
//! 파일 접속점 — Bearer 만 · 파일 기능이 없으면 경로는 두고 `FILE_DISABLED` · 만들기(공간 · 멤버 — 녹화 참가자 토큰은 멤버 검사 없이 녹취) · 바이트(local 만 · 받는 대로 디스크 · 길이 = 선언 · 덮어쓰기 거절) · 포스터(2 MiB · 그림만) · 끝(바이트 수 대조 · 썸네일 · 멱등) · 내려받기(올린 사람 · 묶인 메시지가 보이는 멤버 · Range · `If-Range` · `nosniff` · `attachment` · `ETag` · 304 는 권한 검사 뒤 · s3 면 307) · 바이트 흐름은 상한에서 기다리고 줄 · 시한을 넘으면 503(`Retry-After`) · 옛 녹취 경로도 같은 스트리밍 응답 · 모든 처리는 파일 런타임에서 돈다(`on_plane`).

use std::path::Path;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Extension, Path as UrlPath, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::extract::Request;
use axum::middleware::Next;
use oxsig::msg::{FileCreateRes, FileInfo};
use oxsig::{Code, Failure};
use serde_json::{Value, json};

use super::disk::{Fault, Held};
use super::flow::{self, Cut, Small};
use super::local::PutFault;
use super::disk::Anchor;
use super::plane::{DONE_MAX, Lane, Plane, Ticket};
use super::thumb::Made;
use super::{EXPIRES_MS, Files, NAME_MAX, POSTER_MAX, Served, Variant, thumb};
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

pub const RETRY_AFTER_SECS: u64 = 5;

#[derive(Debug, Clone, PartialEq)]
pub enum No {
    Busy,
    Big,
    Fail(Failure),
}

impl From<Failure> for No {
    fn from(f: Failure) -> No {
        No::Fail(f)
    }
}

impl From<Fault> for No {
    fn from(f: Fault) -> No {
        match f {
            Fault::Busy | Fault::Away | Fault::Io(_) => No::Busy,
        }
    }
}

pub fn refuse(n: No, fail: impl FnOnce(Failure) -> Response) -> Response {
    match n {
        No::Busy => busy(),
        No::Big => StatusCode::PAYLOAD_TOO_LARGE.into_response(),
        No::Fail(f) => fail(f),
    }
}

fn busy() -> Response {
    let mut r = fail_status(503, Code::InternalError.failure().with_message("the file store is busy or not available — try again"));
    r.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from(RETRY_AFTER_SECS));
    r
}

pub async fn on_plane(State(hub): St, req: Request, next: Next) -> Response {
    let Ok(plane) = hub.ses.plane() else { return file_fail(Code::InternalError.failure()) };
    match plane.on(next.run(req)).await {
        Some(r) => r,
        None => file_fail(Code::InternalError.failure()),
    }
}

pub async fn elsewhere(State(hub): St, req: Request, next: Next) -> Response {
    let moved = hub.ses.files.get().is_some_and(|f| f.cfg.listen.is_some());
    if !moved {
        return next.run(req).await;
    }
    let headers = req.headers().clone();
    if req.method() == Method::OPTIONS {
        return cors(&hub, &headers, StatusCode::NO_CONTENT.into_response());
    }
    cors(&hub, &headers, file_fail(Code::FileDisabled.failure()))
}

async fn lane(l: &Arc<Lane>, user: &str) -> Result<Ticket, No> {
    l.enter(user).await.map_err(|_| No::Busy)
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

fn answer(hub: &Hub, headers: &HeaderMap, r: Result<Response, No>) -> Response {
    cors(hub, headers, r.unwrap_or_else(|n| refuse(n, file_fail)))
}

pub async fn root(State(hub): St, method: Method, headers: HeaderMap, body: Body) -> Response {
    if let Some(r) = preflight(&hub, &method, &headers, &[Method::POST]) {
        return r;
    }
    let r = create(&hub, &headers, body).await;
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

async fn create(hub: &Hub, headers: &HeaderMap, body: Body) -> Result<Response, No> {
    let fs = files(hub)?;
    let who = caller(hub, headers)?;
    let body = small_body(body, SMALL_MAX, fs.plane.knobs.stall).await?;
    let (space, name, size, mime) = create_req(&body, fs.cfg.max_bytes())?;
    fs.room(size).await?;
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
    let upload = fs.upload(&row.id, row.size, row.expires_at).await?;
    let res = FileCreateRes { id: row.id, upload, expires_at: row.expires_at };
    Ok((StatusCode::CREATED, axum::Json(res)).into_response())
}

pub fn cut_of(t: Option<Extension<Cut>>) -> Cut {
    t.map_or_else(Cut::default, |Extension(t)| t)
}

pub async fn one(State(hub): St, method: Method, UrlPath(id): UrlPath<String>, cut: Option<Extension<Cut>>, headers: HeaderMap, body: Body) -> Response {
    if let Some(r) = preflight(&hub, &method, &headers, &[Method::GET, Method::PUT]) {
        return r;
    }
    let r = if method == Method::PUT { put(&hub, &id, &headers, body).await } else { get(&hub, &id, Variant::Original, &headers, cut_of(cut)).await };
    answer(&hub, &headers, r)
}

pub async fn sub(State(hub): St, method: Method, UrlPath((id, what)): UrlPath<(String, String)>, cut: Option<Extension<Cut>>, headers: HeaderMap, body: Body) -> Response {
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
            get(&hub, &id, v, &headers, cut_of(cut)).await
        }
        _ => return cors(&hub, &headers, StatusCode::NOT_FOUND.into_response()),
    };
    answer(&hub, &headers, r)
}

async fn put(hub: &Hub, id: &str, headers: &HeaderMap, body: Body) -> Result<Response, No> {
    let fs = files(hub)?;
    let who = caller(hub, headers)?;
    let row = own_row(&fs, id, &who.user).await?;
    let Some(local) = fs.local() else { return Err(Code::InvalidPayload.failure().with_message("s3 — send the bytes to the signed url").into()) };
    if row.state != FileState::Created {
        return Err(Code::InvalidPayload.failure().with_message("bytes already done").into());
    }
    let Some(len) = headers.get(header::CONTENT_LENGTH).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok()) else {
        return Err(Code::MissingField.failure().with_message("content-length").into());
    };
    if len != row.size {
        return Err(Code::InvalidPayload.failure().with_message("content-length differs from size").into());
    }
    let _ticket = lane(&fs.plane.up, &who.user).await?;
    local.room(row.size).await?;
    let _room = local.take(row.size);
    let bad = |m: &str| No::Fail(Code::InvalidPayload.failure().with_message(m));
    match local.put(id, row.size, body.into_data_stream(), fs.plane.knobs.stall).await {
        Ok(()) => match own_row(&fs, id, &who.user).await {
            Err(f) if f.code == Code::FileNotFound.num() => {
                local.remove(id).await?;
                Err(f.into())
            }
            _ => Ok(cors_free(StatusCode::NO_CONTENT)),
        },
        Err(PutFault::Exists) => Err(bad("bytes already there — not overwritten")),
        Err(PutFault::Length) => Err(bad("byte count differs from size")),
        Err(PutFault::Stalled) => Err(bad("the bytes stopped")),
        Err(PutFault::Store(f)) => Err(f.into()),
    }
}

fn cors_free(st: StatusCode) -> Response {
    st.into_response()
}

pub const SMALL_MAX: usize = 2 * 1024 * 1024;

async fn small_body(body: Body, cap: usize, stall: std::time::Duration) -> Result<Vec<u8>, No> {
    let bad = |m: &str| No::Fail(Code::InvalidPayload.failure().with_message(m));
    flow::small(body.into_data_stream(), cap, stall).await.map_err(|s| match s {
        Small::Over => No::Big,
        Small::Stalled => bad("the bytes stopped"),
        Small::Body => bad("body"),
    })
}

async fn poster(hub: &Hub, id: &str, headers: &HeaderMap, body: Body) -> Result<Response, No> {
    let fs = files(hub)?;
    let who = caller(hub, headers)?;
    let row = own_row(&fs, id, &who.user).await?;
    if row.state != FileState::Created {
        return Err(Code::InvalidPayload.failure().with_message("poster after done").into());
    }
    let _ticket = lane(&fs.plane.up, &who.user).await?;
    let bytes = small_body(body, POSTER_MAX, fs.plane.knobs.stall).await.map_err(|n| match n {
        No::Big => No::Fail(Code::InvalidPayload.failure().with_message("poster over 2 MiB")),
        n => n,
    })?;
    if thumb::shape_of_bytes(&bytes).is_none() {
        return Err(Code::InvalidPayload.failure().with_message("poster is not a picture").into());
    }
    fs.put_small(id, Variant::Poster, bytes, "application/octet-stream").await?;
    Ok(StatusCode::NO_CONTENT.into_response())
}

async fn done(hub: &Hub, id: &str, headers: &HeaderMap) -> Result<Response, No> {
    let fs = files(hub)?;
    let who = caller(hub, headers)?;
    tokio::time::timeout(DONE_MAX, end(&fs, id, &who.user)).await.unwrap_or(Err(No::Busy)).map(|i| axum::Json(i).into_response())
}

async fn end(fs: &Files, id: &str, user: &str) -> Result<FileInfo, No> {
    let row = own_row(fs, id, user).await?;
    if row.state == FileState::Done {
        return Ok(row.info());
    }
    let _alone = fs.doing.enter(id).await;
    let row = own_row(fs, id, user).await?;
    if row.state == FileState::Done {
        return Ok(row.info());
    }
    if fs.size(id, Variant::Original).await? != Some(row.size) {
        return Err(Code::InvalidPayload.failure().with_message("byte count differs from size").into());
    }
    let made = pictures(fs, &row).await?;
    let thumbed = made.thumb.is_some() && made.preview.is_some();
    if let (Some(t), Some(p)) = (made.thumb, made.preview) {
        fs.put_small(&row.id, Variant::Thumbnail, t, "image/jpeg").await?;
        fs.put_small(&row.id, Variant::Preview, p, "image/jpeg").await?;
    }
    let (st, id, size, shape) = (fs.store.clone(), row.id.clone(), row.size, (made.w, made.h, thumbed));
    let done = blocking(move || st.file_done(&id, size, shape, common::now_ms())).await?;
    Ok(done.info())
}

async fn pictures(fs: &Files, row: &FileRow) -> Result<Made, No> {
    let Some(v) = fs.picture(&row.id).await? else { return Ok(Made::default()) };
    let _ticket = lane(&fs.plane.thumbs, &row.uploader).await?;
    let src = Arc::new(fs.source(&row.id, v).await?);
    let (d, s) = (fs.plane.disk.clone(), src.clone());
    Ok(fs.plane.thumb.run(move || thumb::make(&d, &s.path, v == Variant::Poster)).await??)
}

pub fn etag(id: &str, v: Variant) -> String {
    match v {
        Variant::Original => format!("\"{id}\""),
        _ => format!("\"{id}.{}\"", v.leaf()),
    }
}

fn same_tag(list: &str, tag: &str) -> bool {
    list.split(',').map(str::trim).any(|t| t == "*" || t.strip_prefix("W/").unwrap_or(t) == tag)
}

fn cached(h: &mut HeaderMap, tag: &str) {
    if let Ok(v) = HeaderValue::from_str(tag) {
        h.insert(header::ETAG, v);
    }
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=31536000, immutable"));
    h.append(header::VARY, HeaderValue::from_static("Authorization, Origin"));
}

async fn get(hub: &Hub, id: &str, v: Variant, headers: &HeaderMap, cut: Cut) -> Result<Response, No> {
    let fs = files(hub)?;
    let who = caller(hub, headers)?;
    if !file_id_form(id) {
        return Err(Code::FileNotFound.failure().into());
    }
    let (st, u, i) = (fs.store.clone(), who.user.clone(), id.to_string());
    let row = blocking(move || st.file_access(&u, &i)).await?;
    if row.state != FileState::Done || (v != Variant::Original && !row.thumb) {
        return Err(Code::FileNotFound.failure().into());
    }
    let tag = etag(id, v);
    if headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).is_some_and(|l| same_tag(l, &tag)) {
        let mut r = StatusCode::NOT_MODIFIED.into_response();
        cached(r.headers_mut(), &tag);
        return Ok(r);
    }
    let (name, mime) = match v {
        Variant::Original => (row.name.clone(), row.mime.clone()),
        _ => (format!("{}.{}", row.name, v.leaf()), "image/jpeg".to_string()),
    };
    match fs.served(id, v, &name, &mime).await? {
        Served::Redirect(url) => {
            let mut r = StatusCode::TEMPORARY_REDIRECT.into_response();
            if let Ok(h) = HeaderValue::from_str(&url) {
                r.headers_mut().insert(header::LOCATION, h);
            }
            Ok(r)
        }
        Served::Path(p, a) => stream(&fs.plane, &who.user, Shown { path: &p, anchor: Some(a), mime: &mime, name: &name, tag: Some(&tag) }, headers, cut).await,
    }
}

pub struct Shown<'a> {
    pub path: &'a Path,
    pub anchor: Option<Anchor>,
    pub mime: &'a str,
    pub name: &'a str,
    pub tag: Option<&'a str>,
}

pub async fn stream(plane: &Arc<Plane>, user: &str, show: Shown<'_>, headers: &HeaderMap, cut: Cut) -> Result<Response, No> {
    let ticket = lane(&plane.down, user).await?;
    let file = Held::open(&plane.disk, show.anchor.clone(), show.path).await.map_err(|f| match f {
        Fault::Io(std::io::ErrorKind::NotFound) => No::Fail(Code::FileNotFound.failure()),
        f => f.into(),
    })?;
    let total = file.len;
    let whole = headers.get(header::IF_RANGE).is_some_and(|v| v.to_str().ok() != show.tag);
    let range = headers.get(header::RANGE).and_then(|v| v.to_str().ok()).filter(|_| !whole);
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
    let mut r = Response::new(if len == 0 { Body::empty() } else { flow::send(plane, ticket, file, start, len, cut) });
    *r.status_mut() = status;
    let h = r.headers_mut();
    if let Ok(v) = HeaderValue::from_str(show.mime) {
        h.insert(header::CONTENT_TYPE, v);
    }
    if let Ok(v) = HeaderValue::from_str(&disposition(show.name)) {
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
    if let Some(t) = show.tag {
        cached(h, t);
    }
    Ok(r)
}
