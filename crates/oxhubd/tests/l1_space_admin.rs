// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:CHAT.http.CREATE_SPACE · 연:CHAT.http.ADD_MEMBER · 연:CHAT.http.REMOVE_MEMBER · 연:RULE-CHAT-SPACE-ADMIN · 연:RULE-CHAT-MEMBER-NOTICE · 정:IMPL-CHAT-MEMBERSHIP · model: claude-opus-5-5
//! 1층 동작 — 공간 관리 입구(HTTP 셋)를 실제 라우터로 부른다: 만들기 · 넣기 · 빼기가 멱등이고 · 멤버 변경 메시지가 붙어 있는 멤버 세션에 통지로 가고 · 빠진 사람도 그 메시지를 받고 미전송 기록을 갖는다 · 채팅 없음 · 공간 없음 · 꼴 오류 · 인증 없음(context 202612/20261214a §7).

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use common::system::{ApiKey, Visibility};
use oxhubd::bus::{Bus, BusCfg};
use oxhubd::chat::store::Store;
use oxhubd::chat::{Chat, Limits};
use oxhubd::ops::Hub;
use oxhubd::ops::supervisor::{SupCfg, Supervisor};
use oxhubd::ses::conn::{Conn, Held, Out};
use oxhubd::ses::token::Accounts;
use oxhubd::ses::{Ctx, Session, bind};
use oxsig::Code;
use oxsig::msg::{ChatKind, ChatMessage, TokenReq};
use oxsig::op::Op;
use serde_json::{Value, json};
use tokio::sync::{Notify, mpsc};
use tower::ServiceExt;

fn key() -> ApiKey {
    ApiKey { key: "k".into(), secret: "s".into(), name: None, participant_types: vec![0], hidden_allowed: false, ops_allowed: false, hook_allowed: false, subscribe: None, facts: None }
}

fn accounts() -> Accounts {
    Accounts { keys: vec![key()], jwt_secret: None }
}

fn token(user: &str) -> String {
    accounts()
        .issue(&TokenReq { api_key: "k".into(), api_secret: "s".into(), user_id: user.into(), participant_type: None, hidden: None, metadata: None, permission: None }, 60, 2048)
        .expect("token")
        .token
}

async fn hub(ns: &str, chat: bool) -> (Arc<Hub>, Option<Arc<Chat>>) {
    let (b, _rx) = Bus::open("n1", "n1-e", 30_000, BusCfg { listen: vec!["127.0.0.1:0".into()], advertise: vec![], connect: vec![], namespace: ns.into() }).await.expect("bus");
    b.declare_self().await.expect("self");
    let policy = common::policy::Policy::parse("").expect("policy");
    let ses = Ctx::new(policy.clone(), accounts(), b.clone(), 1 << 20);
    let chat = chat.then(|| Arc::new(Chat::new(Store::open("memory:", Visibility::Shared).expect("store"), Limits::default())));
    if let Some(c) = &chat {
        let _ = ses.chat.set(c.clone());
    }
    let (fatal, _) = tokio::sync::mpsc::unbounded_channel();
    let cfg = SupCfg {
        node: b.node.clone(),
        hub_inst: b.inst.clone(),
        build_label: None,
        backoff_ms: vec![100],
        intensity_max: 5,
        intensity_window: Duration::from_secs(60),
        hello_timeout: Duration::from_secs(1),
        extra_args: Vec::new(),
        sfu_args: Vec::new(),
        launch: Vec::new(),
    };
    let sup = Supervisor::new(&[], cfg, fatal);
    let sender = common::log::Sender::start(common::log::SenderConfig {
        node: b.node.clone(),
        proc_name: "oxhubd",
        epoch: None,
        sink: common::log::Sink::Stdout,
        log_dir: None,
        line_max: 2_047,
        queue_max: 64,
        spool_max: 0,
        level: common::policy::LoggingLevel::Warn,
    });
    let (shutdown, _) = tokio::sync::mpsc::unbounded_channel();
    let hook = Arc::new(oxhubd::hook::Hook::new(&b.inst, Vec::new(), 100));
    let h = Arc::new(Hub {
        node: b.node.clone(),
        inst: b.inst.clone(),
        build: "l1".into(),
        base_path: String::new(),
        policy,
        ses,
        bus: b.clone(),
        sup,
        sender,
        namespace: ns.into(),
        shutdown,
        log_files: None,
        data_root: None,
        bot_account: None,
        hook,
    });
    (h, chat)
}

async fn session(h: &Arc<Hub>, user: &str, id: u64) -> (Arc<Session>, Conn, mpsc::Receiver<Out>) {
    let (tx, rx) = mpsc::channel(256);
    let c = Conn { id, tx, over: Arc::new(Notify::new()), held: Held::new(1 << 20) };
    let body = serde_json::to_vec(&json!({ "token": token(user), "pc_mode": "2pc" })).expect("bind body");
    let s = bind(&h.ses, &c, Op::Bind.as_u16(), 1, 0, &body).await.expect("bound");
    (s, c, rx)
}

async fn call(h: &Arc<Hub>, method: Method, path: &str, auth: Option<&str>, body: Option<Value>) -> (StatusCode, Value) {
    let mut b = Request::builder().method(method).uri(path).header("content-type", "application/json");
    if let Some(user) = auth {
        b = b.header("authorization", format!("Bearer {}", token(user)));
    }
    let req = b.body(body.map(|v| Body::from(v.to_string())).unwrap_or_else(Body::empty)).expect("request");
    let r = oxhubd::ops::http::router(h.clone()).oneshot(req).await.expect("answer");
    let st = r.status();
    let bytes = axum::body::to_bytes(r.into_body(), 1 << 20).await.expect("body");
    (st, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

fn member_notices(rx: &mut mpsc::Receiver<Out>) -> Vec<ChatMessage> {
    let mut v = Vec::new();
    while let Ok(o) = rx.try_recv() {
        if let Out::Notice { op: Op::Message, body, .. } = o
            && let Ok(m) = serde_json::from_slice::<ChatMessage>(&body)
            && matches!(m.kind, Some(ChatKind::Join | ChatKind::Add | ChatKind::Leave | ChatKind::Remove))
        {
            v.push(m);
        }
    }
    v
}

async fn notices_until(rx: &mut mpsc::Receiver<Out>, want: usize) -> Vec<ChatMessage> {
    let mut got = Vec::new();
    let end = tokio::time::Instant::now() + Duration::from_secs(3);
    while tokio::time::Instant::now() < end && got.len() < want {
        got.extend(member_notices(rx));
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    got.extend(member_notices(rx));
    got
}

fn code(v: &Value) -> Option<u16> {
    v.get("code").and_then(Value::as_u64).and_then(|c| u16::try_from(c).ok())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn create_space_makes_the_space_and_its_members_once_and_tells_them() {
    let (h, chat) = hub("sa-create", true).await;
    let chat = chat.expect("chat");
    let (_sa, _ca, mut ra) = session(&h, "alice", 1).await;
    let (st, v) = call(&h, Method::POST, "/spaces", Some("app"), Some(json!({ "space_id": "team-a", "members": ["alice", "bob", "alice"] }))).await;
    assert_eq!(st, StatusCode::CREATED, "연:CHAT.http.CREATE_SPACE — 201 · body {v}");
    assert_eq!(v, json!({ "space_id": "team-a", "visibility": "shared" }), "연:CHAT.http.CREATE_SPACE — 응답은 공간 id 와 지금 보이기 값");
    let roster = chat.store.roster("team-a").expect("roster");
    assert_eq!(roster.at(u64::MAX - 1), vec!["alice".to_string(), "bob".to_string()], "연:RULE-CHAT-SPACE-ADMIN — members 를 넣는다 · 같은 이름 둘은 한 번");
    let seen = notices_until(&mut ra, 2).await;
    let adds: Vec<_> = seen.iter().filter(|m| m.kind == Some(ChatKind::Add)).map(|m| (m.user_id.clone(), m.target.clone().unwrap_or_default())).collect();
    assert_eq!(adds.len(), 2, "정:IMPL-CHAT-MEMBERSHIP — 멤버 변경 메시지를 뿌린다: 붙어 있는 alice 세션이 넣기 둘(alice · bob)을 통지로 받는다 · 받은 것 {adds:?}");
    assert!(adds.iter().all(|(actor, _)| actor == "app"), "연:RULE-CHAT-MEMBER-NOTICE — 행위자는 부른 토큰의 user_id · {adds:?}");
    let (st, v) = call(&h, Method::POST, "/spaces", Some("app"), Some(json!({ "space_id": "team-a", "members": ["alice", "bob"], "visibility": "joined" }))).await;
    assert_eq!((st, v), (StatusCode::CREATED, json!({ "space_id": "team-a", "visibility": "shared" })), "연:CHAT.http.CREATE_SPACE — 있는 공간이면 그대로(멱등) · 다른 보이기 값은 바꾸지 않고 지금 값을 돌려준다");
    assert!(notices_until(&mut ra, 1).await.is_empty(), "연:RULE-CHAT-SPACE-ADMIN — 이미 멤버면 아무것도 안 한다 — 멤버 변경 메시지 0");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn add_and_remove_member_are_idempotent_and_the_removed_one_hears_it() {
    let (h, chat) = hub("sa-member", true).await;
    let chat = chat.expect("chat");
    assert_eq!(call(&h, Method::POST, "/spaces", Some("alice"), Some(json!({ "space_id": "S", "members": ["alice"] }))).await.0, StatusCode::CREATED, "stand check — the space exists");
    let (_sc, _cc, mut rc) = session(&h, "carol", 2).await;
    let (st, v) = call(&h, Method::POST, "/spaces/S/members", Some("alice"), Some(json!({ "user_id": "carol" }))).await;
    assert_eq!((st, v), (StatusCode::OK, json!({})), "연:CHAT.http.ADD_MEMBER — 넣기 200");
    let added = notices_until(&mut rc, 1).await;
    assert!(
        added.iter().any(|m| m.kind == Some(ChatKind::Add) && m.user_id == "alice" && m.target.as_deref() == Some("carol")),
        "연:RULE-CHAT-MEMBER-NOTICE — 넣은 사람이 남이면 `add` · 대상은 target · 넣어진 carol 이 통지를 받는다 · {added:?}"
    );
    assert_eq!(call(&h, Method::POST, "/spaces/S/members", Some("alice"), Some(json!({ "user_id": "carol" }))).await.0, StatusCode::OK, "연:CHAT.http.ADD_MEMBER — 이미 멤버면 성공(멱등)");
    assert!(notices_until(&mut rc, 1).await.is_empty(), "이미 멤버 — 멤버 변경 메시지 0");
    let (st, _) = call(&h, Method::DELETE, "/spaces/S/members/carol", Some("alice"), None).await;
    assert_eq!(st, StatusCode::OK, "연:CHAT.http.REMOVE_MEMBER — 빼기 200");
    let removed = notices_until(&mut rc, 1).await;
    let rm = removed.iter().find(|m| m.kind == Some(ChatKind::Remove) && m.target.as_deref() == Some("carol"));
    assert!(rm.is_some(), "연:RULE-CHAT-MEMBER-NOTICE 「빠진 사람도 받는다」 — 빠진 carol 의 세션이 `remove` 통지를 받는다 · 받은 것 {removed:?}");
    let pending = chat.store.pending("carol").expect("pending");
    assert!(rm.is_some_and(|m| pending.contains(&m.msg_id)), "정:IMPL-CHAT-MEMBERSHIP — 빠진 사람 몫 미전송 기록 한 행(ACK 전) · carol 몫 {pending:?}");
    assert_eq!(call(&h, Method::DELETE, "/spaces/S/members/carol", Some("alice"), None).await.0, StatusCode::OK, "연:CHAT.http.REMOVE_MEMBER — 멤버가 아니면 성공(멱등)");
    assert!(notices_until(&mut rc, 1).await.is_empty(), "멤버 아님 — 멤버 변경 메시지 0");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_member_leaving_by_itself_is_a_leave_and_hears_it_too() {
    let (h, chat) = hub("sa-leave", true).await;
    let chat = chat.expect("chat");
    assert_eq!(call(&h, Method::POST, "/spaces", Some("app"), Some(json!({ "space_id": "L", "members": ["dave"] }))).await.0, StatusCode::CREATED, "stand check");
    let (_sd, _cd, mut rd) = session(&h, "dave", 3).await;
    assert_eq!(call(&h, Method::DELETE, "/spaces/L/members/dave", Some("dave"), None).await.0, StatusCode::OK, "연:CHAT.http.REMOVE_MEMBER — 자기 빼기");
    let seen = notices_until(&mut rd, 1).await;
    assert!(seen.iter().any(|m| m.kind == Some(ChatKind::Leave) && m.user_id == "dave" && m.target.is_none()), "연:RULE-CHAT-MEMBER-NOTICE — 자기 빼기는 `leave` · 나간 사람도 받는다 · {seen:?}");
    assert!(chat.store.roster("L").expect("roster").at(u64::MAX - 1).is_empty(), "빠졌다");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_space_entry_refuses_what_it_must() {
    let (off, _) = hub("sa-off", false).await;
    let (st, v) = call(&off, Method::POST, "/spaces", Some("app"), Some(json!({ "space_id": "X" }))).await;
    assert_eq!(code(&v), Some(Code::ChatDisabled.num()), "연:RULE-CHAT-DISABLED — 채팅 저장소 없는 배포 · {st} {v}");
    let (h, _) = hub("sa-refuse", true).await;
    let (st, v) = call(&h, Method::POST, "/spaces/none/members", Some("app"), Some(json!({ "user_id": "u" }))).await;
    assert_eq!((st, code(&v)), (StatusCode::NOT_FOUND, Some(Code::SpaceNotFound.num())), "연:CHAT.http.ADD_MEMBER — 없는 공간 404 SPACE_NOT_FOUND");
    let (st, v) = call(&h, Method::DELETE, "/spaces/none/members/u", Some("app"), None).await;
    assert_eq!((st, code(&v)), (StatusCode::NOT_FOUND, Some(Code::SpaceNotFound.num())), "연:CHAT.http.REMOVE_MEMBER — 없는 공간 404 SPACE_NOT_FOUND");
    for bad in ["a/b", "a*", "a$", "a?", "a#", ""] {
        let (_, v) = call(&h, Method::POST, "/spaces", Some("app"), Some(json!({ "space_id": bad }))).await;
        assert_eq!(code(&v), Some(Code::InvalidPayload.num()), "연:CHAT.http.CREATE_SPACE — space_id {bad:?} 는 room_id 꼴 밖 · {v}");
    }
    let long = "x".repeat(256);
    let (_, v) = call(&h, Method::POST, "/spaces", Some("app"), Some(json!({ "space_id": long }))).await;
    assert_eq!(code(&v), Some(Code::InvalidPayload.num()), "space_id 255 바이트 넘음");
    let (_, v) = call(&h, Method::POST, "/spaces", Some("app"), Some(json!({ "space_id": "ok", "members": ["a/b"] }))).await;
    assert_eq!(code(&v), Some(Code::InvalidPayload.num()), "members 에 버스 키 금지 글자");
    let (_, v) = call(&h, Method::POST, "/spaces", Some("app"), Some(json!({ "members": ["a"] }))).await;
    assert_eq!(code(&v), Some(Code::MissingField.num()), "space_id 없음 MISSING_FIELD");
    let (st, _) = call(&h, Method::POST, "/spaces", None, Some(json!({ "space_id": "ok" }))).await;
    assert_eq!(st, StatusCode::UNAUTHORIZED, "연:RULE-TRN-HTTP-AUTH-TWO — 인증 없음");
}
