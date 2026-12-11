// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-BOT-UNIT · 정:IMPL-SES-TOKEN-ISSUE · 정:RULE-OPS-DROPS · 연:RULE-ROOM-BOT-ROOM · 연:ROOM.http.GET_ROOM · 연:RULE-ROOM-BOT-COMMAND · 연:RULE-ROOM-BOT-METHODS · 연:ROOM.http.BOT_PROBE · model: claude-opus-5-5
//! 봇 유닛 라이브러리 — 얇은 실행 파일이 `unit::main_with(등록부)` 를 부른다 · 종류 등록부(`Registry` — 기본 `echo` · 같은 이름은 바꾸고 새 이름은 더할 뿐 빼지 못한다 · 운영 표면을 열기 전에 끝난다) · 종류 trait `BotKind`(방 일 하나 `run` + 메서드 표 `methods` — 방 작업이 넘긴 방 세션 · 명령 통로로 돈다) · 방마다 신원 `bot-{종류}-{node}-{room}` · 운영 표면(Handle `Call` 은 `/admin/drops` 의 로그 버림 · 지원 종류 `GET /unit/bot_kinds` = 등록된 이름 전부 · 봇 명령 `POST /unit/command` — 그 방에 든 방 작업이 없으면 `BOT_NOT_JOINED` · 메서드 표 밖 `UNKNOWN_METHOD` · `params` 꼴 `INVALID_PAYLOAD` · 그 방 작업에 넘겨 답을 기다린다) · 봇 방 진단(방 하나 = 파일 하나 — `diag`) · 녹음 유닛과 같은 유닛 장치(로컬 게이트웨이 HTTP · 되살림 · 사다리 · 방 토큰 발견)는 `oxtapd` 라이브러리를 쓴다.

pub mod diag;
pub mod echo;
pub mod job;
pub mod unit;

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use std::collections::HashMap;
use std::sync::Mutex;

use common::envelope::UnitCommand;
use oxsig::msg::{BotCommandRes, TokenReq};
use oxsig::{Code, Failure};
use tokio::sync::{mpsc, oneshot};

pub const SPEC: &str = "SV-IMPL-OPS-BOT-UNIT";
pub const PARTICIPANT_TYPE: u8 = 2;

pub type RoomRun = Pin<Box<dyn Future<Output = Result<(), String>> + Send>>;

pub type Params = serde_json::Map<String, serde_json::Value>;

pub struct Command {
    pub caller: String,
    pub method: String,
    pub params: Params,
    pub reply: oneshot::Sender<Result<Option<Params>, Failure>>,
}

pub struct RoomSession {
    pub room: String,
    pub me: String,
    pub client: oxpeer::Client,
    pub events: mpsc::UnboundedReceiver<oxpeer::Event>,
    pub media: oxpeer::Media,
    pub frames: oxpeer::Frames,
    pub commands: mpsc::UnboundedReceiver<Command>,
    pub diag: diag::Diag,
}

pub struct Method {
    pub name: &'static str,
    pub check: fn(&Params) -> Result<(), String>,
}

pub trait BotKind: Send + Sync {
    fn run(&self, s: RoomSession) -> RoomRun;
    fn methods(&self) -> &'static [Method];
}

pub fn check_command(kind: &dyn BotKind, method: &str, params: &Params) -> Result<(), Failure> {
    let m = kind.methods().iter().find(|m| m.name == method).ok_or_else(|| Code::UnknownMethod.failure().with_message(method.to_string()))?;
    (m.check)(params).map_err(|e| Code::InvalidPayload.failure().with_message(e))
}

#[derive(Clone)]
pub struct Joined {
    pub kind: Arc<dyn BotKind>,
    pub tx: mpsc::UnboundedSender<Command>,
}

#[derive(Default)]
pub struct Rooms {
    map: Mutex<HashMap<String, Joined>>,
}

impl Rooms {
    pub fn open(&self, room: &str, kind: Arc<dyn BotKind>, tx: mpsc::UnboundedSender<Command>) {
        if let Ok(mut g) = self.map.lock() {
            g.insert(room.to_string(), Joined { kind, tx });
        }
    }

    pub fn close(&self, room: &str, tx: &mpsc::UnboundedSender<Command>) {
        if let Ok(mut g) = self.map.lock()
            && g.get(room).is_some_and(|j| j.tx.same_channel(tx))
        {
            g.remove(room);
        }
    }

    pub fn find(&self, room: &str) -> Option<Joined> {
        self.map.lock().ok().and_then(|g| g.get(room).cloned())
    }
}

pub async fn command(rooms: &Rooms, cmd: UnitCommand) -> Result<Option<Params>, Failure> {
    let Some(Joined { kind, tx }) = rooms.find(&cmd.room_id) else {
        return Err(Code::BotNotJoined.failure());
    };
    check_command(kind.as_ref(), &cmd.method, &cmd.params)?;
    let (reply, rx) = oneshot::channel();
    tx.send(Command { caller: cmd.caller, method: cmd.method, params: cmd.params, reply }).map_err(|_| Code::BotNotJoined.failure())?;
    rx.await.map_err(|_| Code::BotNotJoined.failure())?
}

#[derive(Clone, Default)]
pub struct Registry {
    kinds: BTreeMap<String, Arc<dyn BotKind>>,
}

impl Registry {
    pub fn empty() -> Registry {
        Registry::default()
    }

    pub fn defaults() -> Registry {
        let mut r = Registry::empty();
        r.register(echo::KIND, Arc::new(echo::Echo));
        r
    }

    pub fn register(&mut self, name: &str, kind: Arc<dyn BotKind>) {
        if !name.is_empty() {
            self.kinds.insert(name.to_string(), kind);
        }
    }

    pub fn names(&self) -> Vec<String> {
        self.kinds.keys().cloned().collect()
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn BotKind>> {
        self.kinds.get(name).cloned()
    }
}

pub fn bot_room_user(kind: &str, node: &str, room: &str) -> String {
    format!("bot-{kind}-{node}-{room}")
}

pub fn reader_user(node: &str, room: &str) -> String {
    format!("bot-{node}-{room}")
}

pub fn token_request(acct: &oxtapd::Account, user_id: &str) -> TokenReq {
    TokenReq { api_key: acct.key.clone(), api_secret: acct.secret.clone(), user_id: user_id.to_string(), participant_type: Some(PARTICIPANT_TYPE), hidden: None, metadata: None, permission: None }
}

pub async fn room_token(hub: &oxtapd::Hub, acct: &oxtapd::Account, user_id: &str) -> Result<String, String> {
    let body = serde_json::to_value(token_request(acct, user_id)).map_err(|e| e.to_string())?;
    match oxtapd::request_json(hub, "POST", "/auth/token", "", Some(&body)).await {
        Some((200, b)) => serde_json::from_value::<oxsig::msg::TokenRes>(b).map(|t| t.token).map_err(|e| format!("token answer not read: {e}")),
        Some((status, b)) => Err(format!("refused {status} {}", b.get("name").and_then(serde_json::Value::as_str).unwrap_or(""))),
        None => Err("not read".to_string()),
    }
}

pub struct Svc {
    pub epoch: String,
    pub build: String,
    pub kinds: Vec<String>,
    pub rooms: Arc<Rooms>,
}

#[tonic::async_trait]
impl common::envelope::handle::handle_server::Handle for Svc {
    async fn hello(&self, req: tonic::Request<common::envelope::handle::HelloReq>) -> Result<tonic::Response<common::envelope::handle::HelloRes>, tonic::Status> {
        let r = req.into_inner();
        tracing::info!(kind = "diag", spec = SPEC, "hello from hub {} ({})", r.node, r.hub_inst);
        Ok(tonic::Response::new(common::envelope::handle::HelloRes { epoch: self.epoch.clone(), build: self.build.clone() }))
    }

    async fn call(&self, req: tonic::Request<common::envelope::handle::CallReq>) -> Result<tonic::Response<common::envelope::handle::CallRes>, tonic::Status> {
        let env = common::envelope::Envelope::decode(&req.into_inner().envelope).map_err(|e| tonic::Status::invalid_argument(e.to_string()))?;
        let reply = if is_command(&env) {
            match serde_json::from_value::<UnitCommand>(env.body.clone()) {
                Ok(cmd) => {
                    let (room, method) = (cmd.room_id.clone(), cmd.method.clone());
                    match command(&self.rooms, cmd).await {
                        Ok(result) => common::envelope::Reply::ok(serde_json::to_value(BotCommandRes { result }).unwrap_or_default()),
                        Err(f) => {
                            tracing::info!(kind = "diag", spec = SPEC, room = %room, method = %method, code = f.code, "bot command refused");
                            common::envelope::Reply::fail(f)
                        }
                    }
                }
                Err(_) => common::envelope::Reply::fail(Code::InvalidPayload.failure()),
            }
        } else {
            let log = common::log::global().map(|l| (l.counters.queue_full.load(Ordering::Relaxed), l.counters.spool_full.load(Ordering::Relaxed)));
            admin_answer(&env, log, &self.kinds)
        };
        Ok(tonic::Response::new(common::envelope::handle::CallRes { reply: reply.encode() }))
    }
}

pub fn is_command(env: &common::envelope::Envelope) -> bool {
    env.kind == common::envelope::CallKind::Admin && env.method.as_deref() == Some("POST") && env.path.as_deref().map(|p| p.trim_matches('/')) == Some(common::envelope::UNIT_COMMAND_PATH)
}

pub fn admin_answer(env: &common::envelope::Envelope, log: Option<(u64, u64)>, kinds: &[String]) -> common::envelope::Reply {
    use common::envelope::{CallKind, Reply};
    let get = env.method.as_deref().unwrap_or("GET") == "GET";
    match (&env.kind, get, env.path.as_deref().map(|p| p.trim_matches('/'))) {
        (CallKind::Admin, true, Some("admin/drops")) => {
            let (q, s) = log.unwrap_or_default();
            Reply::ok(serde_json::to_value(LogDrops { log_queue_full: q, log_spool_full: s }).unwrap_or_default())
        }
        (CallKind::Admin, true, Some(common::system::BOT_KINDS_PATH)) => Reply::ok(serde_json::to_value(Kinds { kinds: kinds.to_vec() }).unwrap_or_default()),
        (CallKind::LogLevel, _, _) => match common::log::apply_level(&env.body) {
            Ok(v) => Reply::ok(v),
            Err(f) => Reply::fail(f),
        },
        _ => Reply::fail(oxsig::Code::UnknownOp.failure().with_message(format!("{:?} {}", env.kind, env.path.as_deref().unwrap_or("")))),
    }
}

#[derive(serde::Serialize)]
struct LogDrops {
    log_queue_full: u64,
    log_spool_full: u64,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub struct Kinds {
    pub kinds: Vec<String>,
}
