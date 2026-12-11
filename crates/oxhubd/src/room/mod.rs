// author: kodeholic (powered by Claude)
// spec: v1.6 · 정:RULE-BUS-PLACEMENT · 정:RULE-BUS-REQUEST · 정:IMPL-ROOM-LIFE · 연:ROOM.http.CREATE_ROOM · 연:ROOM.http.GET_ROOM · 연:ROOM.http.LIST_ROOMS · 연:RULE-ROOM-CREATE-FORM · 정:CAND-ROOM-CREATE-WAITS-TOKEN · 정:CAND-ROOM-TTL-PERMANENT-MARK · 정:RULE-HOOK-STATUS · 연:RULE-ROOM-BOT-ROOM · 정:IMPL-OPS-BOT-UNIT · model: claude-opus-5-5
//! hub 의 방 HTTP — 생성은 배치(HRW) 뒤 그 node 로 · 맵에 보일 때까지 응답을 미룬다 · 봇 방은 미디어 서버에 넘기기 전에 가른다(`room_id` · `capacity` · 두 TTL · 지원 종류 밖 = `1002`) · 서버가 uuid 를 짓고 봇 방 TTL 을 싣는다 · 상세는 방 → node 맵으로 · 목록은 전 node 병합(클라 길은 못 닿은 node 를 경고하고 나머지로 · ★대외 현황 조회는 엄격 — 못 닿은 node 가 하나라도 있으면 그 Call 의 실패 코드 그대로).

pub mod bot;

use std::time::Duration;

use common::envelope::{CallKind, Envelope, Reply};
use common::keyspace::Piece;
use common::policy::Policy;
use oxsig::msg::{CreateRoomReq, ListRoomsRes, RoomSummary};
use oxsig::{Code, Failure};

use crate::bus::Bus;

pub const CREATE_VISIBLE_WAIT: Duration = Duration::from_secs(1);
pub const PERMANENT_TTL: u32 = u32::MAX;
pub const MAX_CAPACITY: u32 = 1_000;
pub const BOT_ROOM_UNUSED_TTL_SECS: u32 = 60;
pub const BOT_ROOM_DEPARTURE_TTL_SECS: u32 = 0;

pub const ROOM_ID_MAX: usize = 255;

pub fn capacity_ok(c: u32) -> bool {
    (1..=MAX_CAPACITY).contains(&c)
}

pub fn room_id_fault(r: &str) -> Result<Piece<'_>, String> {
    if r.len() > ROOM_ID_MAX {
        return Err(format!("longer than {ROOM_ID_MAX} bytes"));
    }
    Piece::new(r).map_err(|f| f.to_string())
}

pub fn room_id(r: &str) -> Result<Piece<'_>, Failure> {
    room_id_fault(r).map_err(|why| {
        tracing::info!(kind = "diag", spec = "SV-RULE-BUS-KEYSPACE", "in.why" = %why, "room_id refused at the hub entry");
        Code::InvalidPayload.failure().with_message("room_id")
    })
}

pub fn locate(bus: &Bus, room: &str) -> Result<crate::bus::view::Loc, Failure> {
    bus.room_route(room_id(room)?).ok_or_else(|| Code::RoomNotFound.failure())
}

fn unwrap(r: Reply) -> Result<serde_json::Value, Failure> {
    match r {
        Reply::Ok { body } => Ok(body),
        Reply::Fail { failure } => Err(failure),
        Reply::Http { body, .. } => Ok(body),
    }
}

pub fn record_kinds_of(req: Option<&serde_json::Value>, supported: Option<&[String]>) -> Result<Vec<String>, Failure> {
    let list = match req {
        None | Some(serde_json::Value::Null) => return Ok(Vec::new()),
        Some(serde_json::Value::Array(a)) => a,
        Some(_) => return Err(Code::InvalidPayload.failure().with_message("record")),
    };
    let mut out: Vec<String> = Vec::with_capacity(list.len());
    for v in list {
        let Some(k) = v.as_str() else { return Err(Code::InvalidPayload.failure().with_message("record")) };
        if supported.is_some_and(|s| !s.iter().any(|x| x == k)) {
            return Err(Code::InvalidPayload.failure().with_message("record"));
        }
        if !out.iter().any(|o| o == k) {
            out.push(k.to_string());
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Supported<'a> {
    pub record: Option<&'a [String]>,
    pub bot: Option<&'a [String]>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotRoom {
    pub kind: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BotRefusal {
    RoomId,
    Capacity,
    UnusedTtl,
    DepartureTtl,
    UnknownKind,
}

impl BotRefusal {
    pub fn as_str(self) -> &'static str {
        match self {
            BotRefusal::RoomId => "room_id",
            BotRefusal::Capacity => "capacity",
            BotRefusal::UnusedTtl => "unused_ttl_secs",
            BotRefusal::DepartureTtl => "departure_ttl_secs",
            BotRefusal::UnknownKind => "bot",
        }
    }
}

pub fn bot_room_of(req: &CreateRoomReq, supported: Option<&[String]>) -> Result<Option<BotRoom>, BotRefusal> {
    let Some(kind) = req.bot.as_deref().filter(|k| !k.is_empty()) else { return Ok(None) };
    if req.room_id.as_deref().is_some_and(|r| !r.is_empty()) {
        return Err(BotRefusal::RoomId);
    }
    if req.capacity.is_some() {
        return Err(BotRefusal::Capacity);
    }
    if req.unused_ttl_secs.is_some() {
        return Err(BotRefusal::UnusedTtl);
    }
    if req.departure_ttl_secs.is_some() {
        return Err(BotRefusal::DepartureTtl);
    }
    if supported.is_some_and(|s| !s.iter().any(|x| x == kind)) {
        return Err(BotRefusal::UnknownKind);
    }
    Ok(Some(BotRoom { kind: kind.to_string() }))
}

pub fn settle(mut req: CreateRoomReq, record: Vec<String>, bot: Option<BotRoom>, policy: &Policy) -> CreateRoomReq {
    let permanent = |v: u32| if v == 0 { PERMANENT_TTL } else { v };
    req.record = Some(record);
    match bot {
        Some(b) => {
            req.room_id = Some(uuid::Uuid::new_v4().to_string());
            req.unused_ttl_secs = Some(BOT_ROOM_UNUSED_TTL_SECS);
            req.departure_ttl_secs = Some(BOT_ROOM_DEPARTURE_TTL_SECS);
            req.bot = Some(b.kind);
        }
        None => {
            req.bot = None;
            if req.room_id.as_deref().is_none_or(str::is_empty) {
                req.room_id = Some(uuid::Uuid::new_v4().to_string());
            }
            req.unused_ttl_secs.get_or_insert(permanent(policy.hub.room_unused_ttl_secs));
            req.departure_ttl_secs.get_or_insert(permanent(policy.hub.room_departure_ttl_secs));
        }
    }
    req
}

pub async fn create(bus: &Bus, policy: &Policy, supported: Supported<'_>, body: serde_json::Value) -> Result<serde_json::Value, Failure> {
    let Some(obj) = body.as_object() else {
        return Err(Code::InvalidPayload.failure());
    };
    let record = record_kinds_of(obj.get("record"), supported.record)?;
    match obj.get("name") {
        Some(serde_json::Value::String(n)) if !n.is_empty() => {}
        Some(serde_json::Value::String(_)) | None | Some(serde_json::Value::Null) => {
            return Err(Code::MissingField.failure().with_message("name"));
        }
        Some(_) => return Err(Code::InvalidPayload.failure().with_message("name")),
    }
    match obj.get("room_id") {
        None | Some(serde_json::Value::Null) | Some(serde_json::Value::String(_)) => {}
        Some(_) => return Err(Code::InvalidPayload.failure().with_message("room_id")),
    }
    if oxsig::code::field::<u32>(&body, "capacity")?.is_some_and(|c| !capacity_ok(c)) {
        return Err(Code::InvalidPayload.failure().with_message("capacity"));
    }
    let mut ask = obj.clone();
    ask.remove("record");
    let ask: CreateRoomReq = serde_json::from_value(serde_json::Value::Object(ask)).map_err(|_| Code::InvalidPayload.failure())?;
    let bot = bot_room_of(&ask, supported.bot).map_err(|r| {
        tracing::info!(kind = "diag", spec = "SV-IMPL-ROOM-LIFE", "in.refused" = r.as_str(), "bot room refused");
        Code::InvalidPayload.failure().with_message(r.as_str())
    })?;
    let req = settle(ask, record, bot, policy);
    let room = req.room_id.clone().unwrap_or_default();
    let id = room_id(&room)?;
    let body = serde_json::to_value(&req).map_err(|_| Code::InternalError.failure())?;
    if policy.quota.max_rooms > 0 {
        let n = bus.view.lock().map(|v| v.routing.len()).unwrap_or(0) as u32;
        if n >= policy.quota.max_rooms && bus.room_route(id).is_none() {
            return Err(oxsig::code::quota_exceeded(policy.quota.max_rooms));
        }
    }
    let node = match bus.room_route(id) {
        Some(loc) => loc.node,
        None => {
            let (node, live) = bus.place(&room).ok_or_else(|| Code::SfuUnavailable.failure())?;
            if !live {
                return Err(Code::SfuUnavailable.failure().with_details(serde_json::json!({ "node": node })));
            }
            node
        }
    };
    let mut env = Envelope::new(CallKind::CreateRoom);
    env.body = body;
    let out = unwrap(bus.call(&node, &env).await)?;
    let until = tokio::time::Instant::now() + CREATE_VISIBLE_WAIT;
    while bus.room_route(id).is_none() && tokio::time::Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    Ok(out)
}

pub async fn get(bus: &Bus, room: &str, user: Option<&str>, me_allowed: bool, tracks: bool) -> Result<serde_json::Value, Failure> {
    let loc = locate(bus, room)?;
    let mut env = Envelope::new(CallKind::GetRoom);
    env.body = serde_json::json!({ "room_id": room, "tracks": tracks, "me": me_allowed });
    env.user_id = user.map(|u| u.to_string());
    unwrap(bus.call(&loc.node, &env).await)
}

pub async fn list(bus: &Bus) -> Result<ListRoomsRes, Failure> {
    gather(bus, false).await
}

pub async fn list_strict(bus: &Bus) -> Result<ListRoomsRes, Failure> {
    gather(bus, true).await
}

async fn gather(bus: &Bus, strict: bool) -> Result<ListRoomsRes, Failure> {
    let mut rooms: Vec<RoomSummary> = Vec::new();
    for (node, _) in bus.live_nodes() {
        let env = Envelope::new(CallKind::ListRooms);
        match unwrap(bus.call(&node, &env).await) {
            Ok(v) => match serde_json::from_value::<ListRoomsRes>(v) {
                Ok(r) => rooms.extend(r.rooms),
                Err(_) if strict => return Err(Code::SfuError.failure()),
                Err(_) => {}
            },
            Err(f) => {
                tracing::warn!(kind = "diag", spec = "SV-RULE-BUS-REQUEST", target_node = %node, code = f.code, strict = strict, "room list — node did not answer");
                if strict {
                    return Err(f);
                }
            }
        }
    }
    rooms.sort_by(|a, b| a.room_id.cmp(&b.room_id));
    let total = rooms.len() as u32;
    Ok(ListRoomsRes { rooms, total })
}
