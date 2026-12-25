// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:RULE-TRN-ENDPOINTS · 연:RULE-TRN-HTTP-AUTH-TWO · 연:RULE-TRN-CORS · 연:DEV-TRN-WS-ORIGIN · 연:RULE-TRN-SESSION-HEADER-SCOPE · 정:IMPL-ERR-ISSUERS · 정:RULE-OPS-SURFACE · 정:RULE-OPS-TOKEN · 운영:RULE-AUTH-THREE · 운영:BOOT.http.HEALTH_READY · 정:CAND-ERR-HTTP-MAP · 정:CAND-ROOM-CORS-MAX-AGE · 정:IMPL-CHAT-TALK · 연:CHAT.http.REC_FILE · 연:RULE-CHAT-REC-FILE · 연:ROOM.http.BOT_PROBE · 운영:RULE-READ-BOT-DIAG · 연:CHAT.http.CREATE_SPACE · 연:CHAT.http.ADD_MEMBER · 연:CHAT.http.REMOVE_MEMBER · 연:RULE-CHAT-SPACE-ADMIN · 연:RULE-CHAT-FILE-DOWNLOAD · 정:IMPL-CHAT-FILE-GUARD · model: claude-opus-5-5
//! HTTP 표면 — `{base}/ws` · `{base}/auth/token` · `{base}/rooms` 셋(CORS) · `{base}/rec/{space_id}/{file}`(녹취 내려받기 — Bearer · 멤버 · 보이기 시작점 · `Range`) · `/healthz` · `/admin`(루트에만 — `{base}` 밑에 두지 않는다 · 운영 토큰 또는 loopback) · HTTP 상태 번호는 일반 사상 하나.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{ConnectInfo, Path, Query, State, WebSocketUpgrade};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use oxsig::msg::TokenReq;
use oxsig::{Code, Failure};
use serde_json::{Value, json};

use super::{Hub, admin};
use crate::chat::file::flow::Cut;
use crate::chat::file::http as file;
use crate::ses;

pub fn status_of(code: u16) -> StatusCode {
    let s = match code {
        2005 => 400,
        1000..=1999 => 400,
        2001..=2004 | 2008 => 401,
        2000..=2999 => 401,
        3001 => 404,
        3009 => 409,
        3000..=3999 => 409,
        4000..=4999 => 429,
        5001 => 503,
        5002 => 502,
        _ => 500,
    };
    StatusCode::from_u16(s).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR)
}

#[derive(Clone, Copy)]
struct Failed(u16);

fn fail(f: Failure) -> Response {
    let st = status_of(f.code);
    fail_as(st, f)
}

pub fn fail_status(st: u16, f: Failure) -> Response {
    fail_as(StatusCode::from_u16(st).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR), f)
}

fn fail_as(st: StatusCode, f: Failure) -> Response {
    crate::ses::code_line(&f, "HTTP", None, None);
    let code = f.code;
    let mut r = (st, axum::Json(f)).into_response();
    r.extensions_mut().insert(Failed(code));
    r
}

async fn count_failed(State(hub): St, r: Response) -> Response {
    if let Some(Failed(c)) = r.extensions().get::<Failed>() {
        hub.ses.counters.code(*c);
    }
    r
}

fn ok(v: Value) -> Response {
    (StatusCode::OK, axum::Json(v)).into_response()
}

type St = State<Arc<Hub>>;

pub fn router(hub: Arc<Hub>) -> Router {
    let base = hub.base_path.trim_end_matches('/').to_string();
    let ops = Router::new()
        .route("/healthz/live", get(live))
        .route("/healthz/ready", get(ready))
        .route("/admin/sfus", get(a_sfus))
        .route("/admin/rooms", get(a_rooms))
        .route("/admin/users", get(a_users))
        .route("/admin/snapshot", get(a_snapshot))
        .route("/admin/drops", get(a_drops))
        .route("/admin/transit", get(a_transit))
        .route("/admin/bus", get(a_bus))
        .route("/admin/bus/links", get(a_bus_links))
        .route("/admin/history", get(a_history))
        .route("/admin/rooms/:room/bot-diag", get(a_bot_diag))
        .route("/admin/rooms/:room/snapshot", get(a_room_snapshot))
        .route("/admin/rooms/:room/matrix", get(a_room_matrix))
        .route("/admin/sfus/:id/rooms", get(a_sfu_rooms))
        .route("/admin/users/:user/media", get(a_user_media))
        .route("/admin/users/:user/probe", get(a_user_probe))
        .route("/admin/users/:user/cut", post(a_cut))
        .route("/admin/rooms/:room/reap/:user", post(a_reap))
        .route("/admin/rooms/:room/destroy", post(a_destroy))
        .route("/admin/supervisor/status", get(a_sup_status))
        .route("/admin/supervisor/load/:id", post(a_sup_load))
        .route("/admin/supervisor/stop/:id", post(a_sup_stop))
        .route("/admin/supervisor/kill/:id", post(a_sup_kill))
        .route("/admin/supervisor/shutdown", post(a_shutdown))
        .route("/admin/log-level", post(a_log_level));
    let client = Router::new()
        .route("/ws", get(ws))
        .route("/auth/token", post(token))
        .route("/rooms", any(rooms))
        .route("/rooms/:room", any(room))
        .route("/rooms/:room/bot", any(bot_command))
        .route("/rooms/:room/probe/:user", any(bot_probe))
        .route("/spaces", any(spaces))
        .route("/spaces/:space/members", any(space_members))
        .route("/spaces/:space/members/:user", any(space_member))
        .merge(Router::new().route("/rec/:space/:file", any(rec_file)).route_layer(axum::middleware::from_fn_with_state(hub.clone(), file::on_plane)))
        .merge(file_routes(&hub).route_layer(axum::middleware::from_fn_with_state(hub.clone(), file::elsewhere)));
    let r = if base.is_empty() { ops.merge(client) } else { ops.nest(&base, client) };
    r.layer(axum::middleware::map_response_with_state(hub.clone(), count_failed)).with_state(hub)
}

fn file_routes(hub: &Arc<Hub>) -> Router<Arc<Hub>> {
    Router::new()
        .route("/files", any(file::root))
        .route("/files/:id", any(file::one))
        .route("/files/:id/:what", any(file::sub))
        .route_layer(axum::middleware::from_fn_with_state(hub.clone(), file::on_plane))
}

pub fn file_router(hub: Arc<Hub>) -> Router {
    let base = hub.base_path.trim_end_matches('/').to_string();
    let r = file_routes(&hub);
    let r = if base.is_empty() { r } else { Router::new().nest(&base, r) };
    r.layer(axum::middleware::map_response_with_state(hub.clone(), count_failed)).with_state(hub)
}

async fn live() -> Response {
    ok(json!({ "live": true }))
}

async fn ready(State(hub): St) -> Response {
    let (r, down) = hub.ready();
    let body = json!({ "ready": r, "build": hub.build, "down": down });
    (if r { StatusCode::OK } else { StatusCode::SERVICE_UNAVAILABLE }, axum::Json(body)).into_response()
}

fn origin_ok(hub: &Hub, headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else { return true };
    let list = &hub.policy.hub.allowed_origins;
    if list.iter().any(|o| o == "*" || o == origin) {
        return true;
    }
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    origin.split("://").nth(1).map(|h| h == host).unwrap_or(false)
}

async fn ws(State(hub): St, headers: HeaderMap, up: WebSocketUpgrade) -> Response {
    if !origin_ok(&hub, &headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let ctx = hub.ses.clone();
    up.max_message_size(oxsig::frame::MAX_FRAME_BYTES * 2)
        .max_frame_size(oxsig::frame::MAX_FRAME_BYTES * 2)
        .on_upgrade(move |sock| ses::conn::serve(sock, ctx))
}

async fn token(State(hub): St, body: Bytes) -> Response {
    let req: TokenReq = match serde_json::from_slice(&body) {
        Ok(r) => r,
        Err(e) => {
            let missing = e.to_string().contains("missing field");
            return fail(if missing { Code::MissingField.failure() } else { Code::InvalidPayload.failure() });
        }
    };
    match hub.ses.accounts.issue(&req, hub.policy.hub.token_ttl_secs, hub.policy.hub.metadata_max_bytes) {
        Ok(t) => ok(serde_json::to_value(t).unwrap_or_default()),
        Err(f) => fail(f),
    }
}

pub fn cors(hub: &Hub, headers: &HeaderMap, mut r: Response) -> Response {
    let list = &hub.policy.hub.allowed_origins;
    if list.is_empty() {
        return r;
    }
    let origin = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()).unwrap_or("*");
    let allow = if list.iter().any(|o| o == "*") { "*".to_string() } else if list.iter().any(|o| o == origin) { origin.to_string() } else { return r };
    let h = r.headers_mut();
    if let Ok(v) = HeaderValue::from_str(&allow) {
        h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
    }
    h.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("authorization, content-type, x-oxlens-session"));
    h.insert(header::ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static("GET, POST, PUT, DELETE, OPTIONS"));
    h.insert(header::ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("600"));
    r
}

enum Who {
    Bearer(String),
    Session(String),
}

async fn who(hub: &Hub, headers: &HeaderMap) -> Result<Who, Failure> {
    let bearer = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer "));
    if let Some(sid) = headers.get("x-oxlens-session").and_then(|v| v.to_str().ok()) {
        if let Some(s) = hub.ses.session(sid) {
            return Ok(Who::Session(s.user_id.clone()));
        }
        if let Some(piece) = crate::bus::key_piece("session_id", sid) {
            match hub.bus.find_sess(piece).await {
                Ok(Some((user, _node))) => return Ok(Who::Session(user)),
                Ok(None) => {}
                Err(e) => {
                    tracing::warn!(kind = "diag", spec = "SV-RULE-BUS-REQUEST", "session header lookup failed: {e}");
                    if bearer.is_none() {
                        return Err(Code::SfuError.failure());
                    }
                }
            }
        }
        if bearer.is_none() {
            return Err(Code::SessionNotFound.failure());
        }
    }
    let tok = bearer.ok_or_else(|| Code::TokenInvalid.failure())?;
    hub.ses.accounts.verify_user(tok).map(|id| Who::Bearer(id.user_id)).map_err(|c| c.failure())
}

impl Who {
    fn user(self) -> String {
        match self {
            Who::Bearer(u) | Who::Session(u) => u,
        }
    }
}

fn space_fail(c: Code) -> Response {
    match c {
        Code::SpaceNotFound => fail_status(404, c.failure()),
        _ => fail(c.failure()),
    }
}

fn space_shape(space: &str, users: &[&str]) -> Result<(), Failure> {
    let space_ok = !space.is_empty() && crate::room::room_id_fault(space).is_ok();
    match space_ok && users.iter().all(|u| common::keyspace::valid_piece(u)) {
        true => Ok(()),
        false => Err(Code::InvalidPayload.failure()),
    }
}

fn body_of<T: serde::de::DeserializeOwned>(body: &[u8]) -> Result<T, Failure> {
    serde_json::from_slice(body).map_err(|e| match e.to_string().contains("missing field") {
        true => Code::MissingField.failure(),
        false => Code::InvalidPayload.failure(),
    })
}

fn spread(hub: &Hub, chat: &Arc<crate::chat::Chat>, delivers: Vec<crate::chat::Deliver>) {
    for d in delivers {
        let (ctx, chat) = (hub.ses.clone(), chat.clone());
        tokio::spawn(async move { ses::chat_fanout(&ctx, &chat, d).await });
    }
}

async fn spaces(State(hub): St, method: Method, headers: HeaderMap, body: Bytes) -> Response {
    if method == Method::OPTIONS {
        return cors(&hub, &headers, StatusCode::NO_CONTENT.into_response());
    }
    let r = match who(&hub, &headers).await {
        Err(f) => fail(f),
        Ok(w) if method == Method::POST => space_create(&hub, &w.user(), &body).await,
        Ok(_) => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    };
    cors(&hub, &headers, r)
}

async fn space_create(hub: &Hub, user: &str, body: &[u8]) -> Response {
    let Some(chat) = hub.ses.chat.get().cloned() else { return fail(Code::ChatDisabled.failure()) };
    let req: oxsig::msg::CreateSpaceReq = match body_of(body) {
        Ok(r) => r,
        Err(f) => return fail(f),
    };
    let users: Vec<&str> = req.members.iter().flatten().map(String::as_str).collect();
    if let Err(f) = space_shape(&req.space_id, &users) {
        return fail(f);
    }
    match chat.open_space(user, req).await {
        Ok((res, delivers)) => {
            spread(hub, &chat, delivers);
            (StatusCode::CREATED, axum::Json(res)).into_response()
        }
        Err(c) => space_fail(c),
    }
}

async fn space_members(State(hub): St, method: Method, Path(space): Path<String>, headers: HeaderMap, body: Bytes) -> Response {
    if method == Method::OPTIONS {
        return cors(&hub, &headers, StatusCode::NO_CONTENT.into_response());
    }
    let r = match who(&hub, &headers).await {
        Err(f) => fail(f),
        Ok(w) if method == Method::POST => match body_of::<oxsig::msg::AddMemberReq>(&body) {
            Ok(req) => member_set(&hub, &w.user(), &space, &req.user_id, true).await,
            Err(f) => fail(f),
        },
        Ok(_) => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    };
    cors(&hub, &headers, r)
}

async fn space_member(State(hub): St, method: Method, Path((space, user)): Path<(String, String)>, headers: HeaderMap) -> Response {
    if method == Method::OPTIONS {
        return cors(&hub, &headers, StatusCode::NO_CONTENT.into_response());
    }
    let r = match who(&hub, &headers).await {
        Err(f) => fail(f),
        Ok(w) if method == Method::DELETE => member_set(&hub, &w.user(), &space, &user, false).await,
        Ok(_) => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    };
    cors(&hub, &headers, r)
}

async fn member_set(hub: &Hub, by: &str, space: &str, user: &str, member: bool) -> Response {
    let Some(chat) = hub.ses.chat.get().cloned() else { return fail(Code::ChatDisabled.failure()) };
    if let Err(f) = space_shape(space, &[user]) {
        return fail(f);
    }
    match chat.set_member(by, space, user, member).await {
        Ok(d) => {
            spread(hub, &chat, d.into_iter().collect());
            ok(json!({}))
        }
        Err(c) => space_fail(c),
    }
}

async fn rooms(State(hub): St, method: Method, headers: HeaderMap, body: Bytes) -> Response {
    if method == Method::OPTIONS {
        return cors(&hub, &headers, StatusCode::NO_CONTENT.into_response());
    }
    let r = match who(&hub, &headers).await {
        Err(f) => fail(f),
        Ok(_) if method == Method::GET => match crate::room::list(&hub.bus).await {
            Ok(l) => ok(serde_json::to_value(l).unwrap_or_default()),
            Err(f) => fail(f),
        },
        Ok(_) if method == Method::POST => {
            let v: Value = match serde_json::from_slice(&body) {
                Ok(v) => v,
                Err(_) => return cors(&hub, &headers, fail(Code::InvalidPayload.failure())),
            };
            let (record, bot) = (hub.sup.record_kinds(), hub.sup.bot_kinds());
            match crate::room::create(&hub.bus, &hub.policy, crate::room::Supported { record: record.as_deref(), bot: bot.as_deref() }, v).await {
                Ok(v) => (StatusCode::CREATED, axum::Json(v)).into_response(),
                Err(f) => fail(f),
            }
        }
        Ok(_) => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    };
    cors(&hub, &headers, r)
}

async fn room(
    State(hub): St,
    method: Method,
    Path(room): Path<String>,
    Query(q): Query<std::collections::HashMap<String, String>>,
    headers: HeaderMap,
) -> Response {
    if method == Method::OPTIONS {
        return cors(&hub, &headers, StatusCode::NO_CONTENT.into_response());
    }
    if method != Method::GET {
        return cors(&hub, &headers, StatusCode::METHOD_NOT_ALLOWED.into_response());
    }
    let tracks = q.get("tracks").map(|v| v == "1").unwrap_or(false);
    let r = match who(&hub, &headers).await {
        Err(f) => fail(f),
        Ok(w) => {
            let (Who::Session(user) | Who::Bearer(user)) = w;
            match crate::room::get(&hub.bus, &room, Some(&user), true, tracks).await {
                Ok(v) => ok(v),
                Err(f) => fail(f),
            }
        }
    };
    cors(&hub, &headers, r)
}

async fn caller(hub: &Hub, headers: &HeaderMap) -> Result<String, Failure> {
    let (Who::Session(u) | Who::Bearer(u)) = who(hub, headers).await?;
    Ok(u)
}

pub fn bot_status(f: &Failure) -> u16 {
    match Code::from_num(f.code) {
        Some(Code::NotInRoom) => 403,
        Some(Code::BotTimeout) => 504,
        Some(Code::BotError) => 502,
        _ => status_of(f.code).as_u16(),
    }
}

async fn bot_command(State(hub): St, method: Method, Path(room): Path<String>, headers: HeaderMap, body: Bytes) -> Response {
    if method == Method::OPTIONS {
        return cors(&hub, &headers, StatusCode::NO_CONTENT.into_response());
    }
    if method != Method::POST {
        return cors(&hub, &headers, StatusCode::METHOD_NOT_ALLOWED.into_response());
    }
    let done = async {
        let user = caller(&hub, &headers).await?;
        let req = crate::room::bot::parse(&body)?;
        crate::room::bot::command(&hub.bus, &hub.sup, &room, &user, req).await
    }
    .await;
    let r = match done {
        Ok(res) => ok(serde_json::to_value(res).unwrap_or_default()),
        Err(f) => {
            let st = bot_status(&f);
            fail_status(st, f)
        }
    };
    cors(&hub, &headers, r)
}

async fn bot_probe(State(hub): St, method: Method, Path((room, target)): Path<(String, String)>, Query(q): Query<std::collections::HashMap<String, String>>, headers: HeaderMap) -> Response {
    if method != Method::GET {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let unauth = |c: Code| (c.failure(), 401u16);
    let done = async {
        let tok = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).ok_or_else(|| unauth(Code::TokenInvalid))?;
        let caller = hub.ses.accounts.verify_user(tok).map_err(unauth)?.user_id;
        let bot_signed = hub.bot_account.as_ref().is_some_and(|a| ses::token::Accounts::signed_with(tok, &a.secret));
        crate::room::bot::probe(&hub, &room, &caller, bot_signed, &target, crate::room::bot::probe_params(&q)).await
    }
    .await;
    match done {
        Ok(res) => ok(serde_json::to_value(res).unwrap_or_default()),
        Err((f, st)) => fail_status(st, f),
    }
}

async fn rec_file(State(hub): St, method: Method, Path((space, name)): Path<(String, String)>, cut: Option<axum::extract::Extension<Cut>>, headers: HeaderMap) -> Response {
    if method == Method::OPTIONS {
        return cors(&hub, &headers, StatusCode::NO_CONTENT.into_response());
    }
    if method != Method::GET {
        return cors(&hub, &headers, StatusCode::METHOD_NOT_ALLOWED.into_response());
    }
    let r = rec_answer(&hub, &space, &name, &headers, file::cut_of(cut)).await;
    cors(&hub, &headers, r)
}

pub fn rec_talk_id<'a>(space: &str, file: &'a str) -> Option<&'a str> {
    let rest = file.strip_prefix(space)?.strip_prefix('-')?;
    rest.split_once('-').map(|(id, _)| id).filter(|id| !id.is_empty())
}

fn rec_fail(f: Failure) -> Response {
    match Code::from_num(f.code) {
        Some(Code::NotSpaceMember) => fail_status(403, f),
        Some(Code::FileNotFound) => fail_status(404, f),
        _ => fail(f),
    }
}

async fn rec_answer(hub: &Hub, space: &str, name: &str, headers: &HeaderMap, cut: Cut) -> Response {
    let Some(tok) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")) else {
        return fail(Code::TokenInvalid.failure());
    };
    let user = match hub.ses.accounts.verify_user(tok) {
        Ok(id) => id.user_id,
        Err(c) => return fail(c.failure()),
    };
    let Some(chat) = hub.ses.chat.get().cloned() else { return fail(Code::ChatDisabled.failure()) };
    if !common::keyspace::valid_piece(space) || !crate::chat::store::rec_file_ok(name) {
        return fail(Code::InvalidPayload.failure());
    }
    let Some(talk_id) = rec_talk_id(space, name) else { return rec_fail(Code::FileNotFound.failure()) };
    if let Err(c) = chat.rec_seen(&user, space, talk_id).await {
        return rec_fail(c.failure());
    }
    let Some(root) = &hub.data_root else { return rec_fail(Code::FileNotFound.failure()) };
    let path = root.join("rec").join(space).join(name);
    let mime = if name.ends_with(".mkv") { "video/x-matroska" } else if name.ends_with(".ogg") { "audio/ogg" } else { "application/octet-stream" };
    let Ok(plane) = hub.ses.plane() else { return rec_fail(Code::InternalError.failure()) };
    match file::stream(&plane, &user, file::Shown { path: &path, anchor: None, mime, name, tag: None }, headers, cut).await {
        Ok(r) => r,
        Err(n) => file::refuse(n, rec_fail),
    }
}

pub fn byte_range(spec: &str, len: u64) -> Option<(u64, u64)> {
    let r = spec.trim().strip_prefix("bytes=")?;
    if r.contains(',') || len == 0 {
        return None;
    }
    let (a, b) = r.split_once('-')?;
    let (a, b) = (a.trim(), b.trim());
    let (start, end) = if a.is_empty() {
        let n: u64 = b.parse().ok()?;
        if n == 0 {
            return None;
        }
        (len.saturating_sub(n), len - 1)
    } else {
        let s: u64 = a.parse().ok()?;
        let e: u64 = if b.is_empty() { len - 1 } else { b.parse::<u64>().ok()?.min(len - 1) };
        (s, e)
    };
    (start <= end && start < len).then_some((start, end))
}

fn admin_auth(hub: &Hub, peer: SocketAddr, headers: &HeaderMap) -> Result<(), Failure> {
    if peer.ip().is_loopback() && headers.get(header::AUTHORIZATION).is_none() {
        return Ok(());
    }
    let tok = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or_else(|| Code::TokenInvalid.failure())?;
    hub.ses.accounts.verify_ops(tok).map(|_| ()).map_err(|c| c.failure())
}

macro_rules! guard {
    ($hub:expr, $peer:expr, $h:expr) => {
        if let Err(f) = admin_auth(&$hub, $peer, &$h) {
            return fail_status(401, f);
        }
    };
}

fn res(r: admin::AdminResult) -> Response {
    match r {
        Ok(v) => ok(v),
        Err(f) => fail(f),
    }
}

type Peer = ConnectInfo<SocketAddr>;

async fn a_sfus(State(hub): St, ConnectInfo(p): Peer, h: HeaderMap) -> Response {
    guard!(hub, p, h);
    ok(admin::sfus(&hub))
}
async fn a_rooms(State(hub): St, ConnectInfo(p): Peer, h: HeaderMap) -> Response {
    guard!(hub, p, h);
    ok(admin::rooms(&hub))
}
async fn a_users(State(hub): St, ConnectInfo(p): Peer, h: HeaderMap) -> Response {
    guard!(hub, p, h);
    ok(admin::users(&hub).await)
}
async fn a_snapshot(State(hub): St, ConnectInfo(p): Peer, h: HeaderMap) -> Response {
    guard!(hub, p, h);
    ok(admin::snapshot(&hub))
}
async fn a_drops(State(hub): St, ConnectInfo(p): Peer, h: HeaderMap) -> Response {
    guard!(hub, p, h);
    ok(admin::drops(&hub).await)
}
async fn a_transit(State(hub): St, ConnectInfo(p): Peer, h: HeaderMap) -> Response {
    guard!(hub, p, h);
    ok(admin::transit(&hub).await)
}
async fn a_bus(State(hub): St, ConnectInfo(p): Peer, Query(q): Query<std::collections::HashMap<String, String>>, h: HeaderMap) -> Response {
    guard!(hub, p, h);
    let user = q.get("user").map(|u| u.as_str()).filter(|u| !u.is_empty());
    if q.get("all").map(|v| v == "1").unwrap_or(false) {
        return ok(admin::bus_all(&hub, user).await);
    }
    res(admin::bus_view(&hub, user).await)
}
async fn a_bus_links(State(hub): St, ConnectInfo(p): Peer, h: HeaderMap) -> Response {
    guard!(hub, p, h);
    res(admin::bus_links(&hub).await)
}
async fn a_history(State(hub): St, ConnectInfo(p): Peer, Query(q): Query<std::collections::HashMap<String, String>>, h: HeaderMap) -> Response {
    guard!(hub, p, h);
    match admin::history_ask(&q, &hub.policy.logging, common::now_ms()) {
        Ok(ask) => ok(admin::history(&hub, ask).await),
        Err(f) => fail(f),
    }
}
async fn a_bot_diag(State(hub): St, ConnectInfo(p): Peer, Path(room): Path<String>, Query(q): Query<std::collections::HashMap<String, String>>, h: HeaderMap) -> Response {
    guard!(hub, p, h);
    match admin::bot_diag_ask(&room, &q) {
        Ok((since, until)) => res(admin::bot_diag(&hub, &room, since, until).await),
        Err(f) => fail(f),
    }
}
async fn a_room_snapshot(State(hub): St, ConnectInfo(p): Peer, Path(room): Path<String>, h: HeaderMap) -> Response {
    guard!(hub, p, h);
    res(admin::room_snapshot(&hub, &room).await)
}
async fn a_room_matrix(State(hub): St, ConnectInfo(p): Peer, Path(room): Path<String>, Query(q): Query<std::collections::HashMap<String, String>>, h: HeaderMap) -> Response {
    guard!(hub, p, h);
    res(admin::room_matrix(&hub, &room, q.get("since").map(|s| s.as_str())).await)
}
fn unit_res(r: admin::AdminResult) -> Response {
    match r {
        Ok(v) => ok(v),
        Err(f) if f.code == Code::PeerNotFound.num() => fail_status(404, f),
        Err(f) => fail(f),
    }
}
async fn a_sfu_rooms(State(hub): St, ConnectInfo(p): Peer, Path(id): Path<String>, h: HeaderMap) -> Response {
    guard!(hub, p, h);
    unit_res(admin::sfu_rooms(&hub, &id).await)
}
async fn a_user_media(State(hub): St, ConnectInfo(p): Peer, Path(user): Path<String>, h: HeaderMap) -> Response {
    guard!(hub, p, h);
    match admin::user_media(&hub, &user).await {
        Ok(v) => ok(v),
        Err(f) if f.code == Code::SessionNotFound.num() => fail_status(404, f),
        Err(f) => fail(f),
    }
}
async fn a_user_probe(State(hub): St, ConnectInfo(p): Peer, Path(user): Path<String>, h: HeaderMap) -> Response {
    guard!(hub, p, h);
    match admin::probe(&hub, &user).await {
        Ok(v) => ok(v),
        Err(f) if f.code == Code::SessionNotFound.num() => fail_status(404, f),
        Err(f) => fail(f),
    }
}
async fn a_cut(State(hub): St, ConnectInfo(p): Peer, Path(user): Path<String>, h: HeaderMap) -> Response {
    guard!(hub, p, h);
    match admin::cut(&hub, &user).await {
        Ok(v) => ok(v),
        Err(f) if f.code == Code::SessionNotFound.num() => fail_status(404, f),
        Err(f) => fail(f),
    }
}
async fn a_reap(State(hub): St, ConnectInfo(p): Peer, Path((room, user)): Path<(String, String)>, h: HeaderMap) -> Response {
    guard!(hub, p, h);
    match admin::reap(&hub, &room, &user).await {
        Ok(v) => ok(v),
        Err(f) if f.code == Code::NotInRoom.num() || f.code == Code::RoomNotFound.num() => fail_status(404, f),
        Err(f) => fail(f),
    }
}
async fn a_destroy(
    State(hub): St,
    ConnectInfo(p): Peer,
    Path(room): Path<String>,
    Query(q): Query<std::collections::HashMap<String, String>>,
    h: HeaderMap,
) -> Response {
    guard!(hub, p, h);
    res(admin::destroy(&hub, &room, q.get("if_version").map(|s| s.as_str())).await)
}
async fn a_sup_status(State(hub): St, ConnectInfo(p): Peer, h: HeaderMap) -> Response {
    guard!(hub, p, h);
    ok(admin::sup_status(&hub))
}
fn confirm_of(q: &std::collections::HashMap<String, String>) -> admin::Confirm<'_> {
    admin::Confirm { if_epoch: q.get("if_epoch").map(|s| s.as_str()), confirm: q.get("confirm").map(|s| s.as_str()) }
}
async fn a_sup_load(State(hub): St, ConnectInfo(p): Peer, Path(id): Path<String>, h: HeaderMap) -> Response {
    guard!(hub, p, h);
    unit_res(admin::sup_ctl(&hub, &id, "load", admin::Confirm::default()).await)
}
async fn a_sup_stop(
    State(hub): St,
    ConnectInfo(p): Peer,
    Path(id): Path<String>,
    Query(q): Query<std::collections::HashMap<String, String>>,
    h: HeaderMap,
) -> Response {
    guard!(hub, p, h);
    unit_res(admin::sup_ctl(&hub, &id, "stop", confirm_of(&q)).await)
}
async fn a_sup_kill(
    State(hub): St,
    ConnectInfo(p): Peer,
    Path(id): Path<String>,
    Query(q): Query<std::collections::HashMap<String, String>>,
    h: HeaderMap,
) -> Response {
    guard!(hub, p, h);
    unit_res(admin::sup_ctl(&hub, &id, "kill", confirm_of(&q)).await)
}
async fn a_shutdown(State(hub): St, ConnectInfo(p): Peer, Query(q): Query<std::collections::HashMap<String, String>>, h: HeaderMap) -> Response {
    guard!(hub, p, h);
    res(admin::shutdown(&hub, q.get("confirm").map(|s| s.as_str())))
}
async fn a_log_level(State(hub): St, ConnectInfo(p): Peer, h: HeaderMap, body: Bytes) -> Response {
    guard!(hub, p, h);
    let Ok(v) = serde_json::from_slice::<Value>(&body) else {
        return fail(Code::InvalidPayload.failure());
    };
    res(admin::log_level(&hub, &v).await)
}

pub const HEAD_WAIT: Duration = Duration::from_secs(30);
pub const FILE_CONNS: usize = 1_024;

pub async fn serve(hub: Arc<Hub>, listen: &str, tls: Option<(String, String)>) -> Result<(), String> {
    let app = router(hub.clone());
    let lis = tokio::net::TcpListener::bind(listen).await.map_err(|e| format!("listen {listen}: {e}"))?;
    let tls = tls.map(|(c, k)| tls_acceptor(&c, &k)).transpose()?;
    tokio::spawn(accept(lis, app, tls, None));
    Ok(())
}

pub async fn serve_files(hub: Arc<Hub>, listen: &str, tls: Option<(String, String)>) -> Result<SocketAddr, String> {
    let app = file_router(hub.clone());
    let plane = hub.ses.plane()?;
    let tls = tls.map(|(c, k)| tls_acceptor(&c, &k)).transpose()?;
    let at = listen.to_string();
    let lis = plane.on(async move { tokio::net::TcpListener::bind(&at).await.map_err(|e| format!("file.listen {at}: {e}")) }).await.ok_or("file runtime")??;
    let addr = lis.local_addr().map_err(|e| format!("file.listen: {e}"))?;
    plane.rt.spawn(accept(lis, app, tls, Some(Arc::new(tokio::sync::Semaphore::new(FILE_CONNS)))));
    Ok(addr)
}

async fn accept(lis: tokio::net::TcpListener, app: Router, tls: Option<tokio_rustls::TlsAcceptor>, files: Option<Arc<tokio::sync::Semaphore>>) {
    loop {
        let conn = match &files {
            Some(s) => s.clone().acquire_owned().await.ok(),
            None => None,
        };
        let (stream, peer) = match lis.accept().await {
            Ok(x) => x,
            Err(e) => {
                if !matches!(e.kind(), std::io::ErrorKind::ConnectionRefused | std::io::ErrorKind::ConnectionAborted | std::io::ErrorKind::ConnectionReset) {
                    tracing::warn!(kind = "diag", spec = "SV-IMPL-CFG-SYSTEM-FILE", "accept: {e}");
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                continue;
            }
        };
        let (app, tls, only_files) = (app.clone(), tls.clone(), files.is_some());
        tokio::spawn(async move {
            let _conn = conn;
            if only_files {
                let _ = stream.set_nodelay(true);
            }
            let cut = Cut::default();
            match tls {
                None => talk(stream, app, peer, cut, only_files).await,
                Some(a) => {
                    let Ok(Ok(io)) = tokio::time::timeout(HEAD_WAIT, a.accept(stream)).await else { return };
                    talk(io, app, peer, cut, only_files).await;
                }
            }
        });
    }
}

async fn talk<I>(io: I, app: Router, peer: SocketAddr, cut: Cut, only_files: bool)
where
    I: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let end = cut.0.clone();
    let svc = hyper::service::service_fn(move |mut req: hyper::Request<hyper::body::Incoming>| {
        req.extensions_mut().insert(ConnectInfo(peer));
        req.extensions_mut().insert(cut.clone());
        let app = app.clone();
        async move { tower::ServiceExt::oneshot(app, req).await }
    });
    let io = hyper_util::rt::TokioIo::new(io);
    if only_files {
        let mut b = hyper::server::conn::http1::Builder::new();
        b.timer(hyper_util::rt::TokioTimer::new()).header_read_timeout(HEAD_WAIT);
        tokio::select! {
            _ = b.serve_connection(io, svc) => {}
            () = end.cancelled() => {}
        }
    } else {
        let b = hyper_util::server::conn::auto::Builder::new(hyper_util::rt::TokioExecutor::new());
        tokio::select! {
            _ = b.serve_connection_with_upgrades(io, svc) => {}
            () = end.cancelled() => {}
        }
    }
}

fn tls_acceptor(cert: &str, key: &str) -> Result<tokio_rustls::TlsAcceptor, String> {
    let certs: Vec<_> = rustls_pemfile::certs(&mut std::io::BufReader::new(std::fs::File::open(cert).map_err(|e| format!("tls cert: {e}"))?))
        .filter_map(|c| c.ok())
        .collect();
    let key = rustls_pemfile::private_key(&mut std::io::BufReader::new(std::fs::File::open(key).map_err(|e| format!("tls key: {e}"))?))
        .map_err(|e| format!("tls key: {e}"))?
        .ok_or_else(|| "tls key: none".to_string())?;
    let cfg = tokio_rustls::rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .map_err(|e| format!("tls: {e}"))?;
    Ok(tokio_rustls::TlsAcceptor::from(Arc::new(cfg)))
}
