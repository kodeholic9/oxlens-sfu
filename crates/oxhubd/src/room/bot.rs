// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-ROOM-BOT-COMMAND · 연:RULE-ROOM-BOT-COMMAND · 연:ROOM.http.BOT_COMMAND · 정:IMPL-OPS-BOT-UNIT · 정:RULE-BUS-KEYSPACE · model: claude-opus-5-5
//! 봇 명령의 게이트웨이 몫 — 본문 상한 · 꼴 · 배치 없는 방 · 방 상세(부른 사람의 `me`)로 봇 방인지 · 그 방의 사람인지 가르고(순수 함수 `judge`) · 그 방이 놓인 node 의 봇 유닛에 운영 봉투 `POST /unit/command` 로 넘긴다(같은 node 는 Handle `Call` · 다른 node 는 버스 `q/node/{node}/bot`) · 응답 시한을 넘기면 `BOT_TIMEOUT` · 봇 유닛의 `Failure` 는 그대로. 메서드의 뜻은 모른다.

use common::envelope::{BOT_COMMAND_MAX_BYTES, BOT_COMMAND_TIMEOUT, CallKind, Envelope, Reply, UNIT_COMMAND_PATH, UnitCommand};
use common::envelope::handle::CallReq;
use oxsig::msg::{BotCommandReq, BotCommandRes, GetRoomRes};
use oxsig::{Code, Failure};

use crate::bus::Bus;
use crate::ops::supervisor::{Role, Supervisor, UnitState};

pub fn parse(body: &[u8]) -> Result<BotCommandReq, Failure> {
    if body.len() > BOT_COMMAND_MAX_BYTES {
        return Err(Code::InvalidPayload.failure().with_message("body over the bot command limit"));
    }
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|_| Code::InvalidPayload.failure())?;
    let method: String = oxsig::code::need(&v, "method")?;
    if method.is_empty() {
        return Err(Code::MissingField.failure().with_message("method"));
    }
    serde_json::from_value(v).map_err(|_| Code::InvalidPayload.failure())
}

pub fn judge(detail: &GetRoomRes) -> Result<(), Code> {
    if detail.bot.as_deref().is_none_or(str::is_empty) {
        return Err(Code::NotBotRoom);
    }
    match &detail.me {
        Some(me) if me.participant_type == 0 => Ok(()),
        _ => Err(Code::NotInRoom),
    }
}

pub fn envelope(room: &str, caller: &str, req: BotCommandReq) -> Envelope {
    let mut env = Envelope::new(CallKind::Admin);
    env.method = Some("POST".into());
    env.path = Some(format!("/{UNIT_COMMAND_PATH}"));
    env.user_id = Some(caller.to_string());
    let cmd = UnitCommand { room_id: room.to_string(), caller: caller.to_string(), method: req.method, params: req.params.unwrap_or_default() };
    env.body = serde_json::to_value(cmd).unwrap_or_default();
    env
}

pub fn answer(r: Reply) -> Result<BotCommandRes, Failure> {
    match r {
        Reply::Ok { body } | Reply::Http { body, .. } => serde_json::from_value::<BotCommandRes>(body).map_err(|_| Code::BotError.failure().with_message("bot answer not read")),
        Reply::Fail { failure } => Err(failure),
    }
}

pub async fn command(bus: &Bus, sup: &Supervisor, room: &str, caller: &str, req: BotCommandReq) -> Result<BotCommandRes, Failure> {
    if !super::valid_room_id(room) {
        return Err(Code::InvalidPayload.failure().with_message("room_id"));
    }
    let node = bus.room_route(room).ok_or_else(|| Code::RoomNotFound.failure())?.node;
    let detail: GetRoomRes = serde_json::from_value(super::get(bus, room, Some(caller), true, false).await?).map_err(|_| Code::SfuError.failure())?;
    if let Err(c) = judge(&detail) {
        tracing::info!(kind = "diag", spec = "SV-IMPL-ROOM-BOT-COMMAND", room = %room, user = %caller, code = c.num(), "bot command refused");
        return Err(c.failure());
    }
    let env = envelope(room, caller, req);
    let reply = if node == bus.node {
        local_unit(sup, &env).await
    } else {
        match tokio::time::timeout(BOT_COMMAND_TIMEOUT, bus.query_for(&node, "bot", env.encode(), BOT_COMMAND_TIMEOUT + std::time::Duration::from_secs(1))).await {
            Ok(Ok(b)) => Reply::decode(&b).unwrap_or_else(|_| Reply::fail(Code::BotError)),
            Ok(Err(c)) => Reply::fail(c),
            Err(_) => Reply::fail(Code::BotTimeout),
        }
    };
    answer(reply)
}

pub async fn local_unit(sup: &Supervisor, env: &Envelope) -> Reply {
    local_unit_within(sup, env, BOT_COMMAND_TIMEOUT).await
}

pub async fn local_unit_within(sup: &Supervisor, env: &Envelope, within: std::time::Duration) -> Reply {
    let client = sup
        .units
        .iter()
        .filter(|u| u.role == Role::Bot && u.state() == UnitState::Running)
        .find_map(|u| u.handle.lock().ok().and_then(|h| h.as_ref().map(|l| l.client.clone())));
    let Some(mut client) = client else {
        return Reply::fail(Code::BotNotJoined);
    };
    match tokio::time::timeout(within, client.call(CallReq { envelope: env.encode() })).await {
        Ok(Ok(r)) => Reply::decode(&r.into_inner().reply).unwrap_or_else(|_| Reply::fail(Code::BotError)),
        Ok(Err(_)) => Reply::fail(Code::BotNotJoined),
        Err(_) => Reply::fail(Code::BotTimeout),
    }
}
