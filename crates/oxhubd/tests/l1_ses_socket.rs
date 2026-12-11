// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-SES-BIND · 정:IMPL-OPS-CUT · 정:IMPL-SES-SOCKET-LIFE · 연:RULE-SES-BIND-PROC · 연:RULE-SES-HEARTBEAT · 연:RULE-SES-EVICT-OLD · 연:RULE-TRN-CLOSE · 연:SES.fact.LeaveReasons · model: claude-opus-5-5
//! 1층 소켓 수명 — 실제 WS 위에서 `ses::conn::serve` 를 돈다. 서버가 `LEAVE` 를 보낸 소켓(축출 2010 · 절단 2009 · 이어받기로 밀린 옛 소켓 2010)은 그 뒤 보낸 요청을 처리하지 않고 실제로 닫힌다 · `BIND` 전 다른 op 은 `LEAVE 2001` · 묶인 소켓의 두 번째 `BIND` 는 `LEAVE 1008` · 침묵 시한은 `LEAVE 4008` · `BIND` 전 10초는 ping 으로 미뤄지지 않는다(context 202612/20261210c 수리 M3 — U1-1 · U1-17).

use std::sync::Arc;
use std::time::Duration;

use axum::extract::{State, WebSocketUpgrade};
use axum::routing::get;
use common::system::ApiKey;
use futures_util::{SinkExt, StreamExt};
use oxhubd::bus::{Bus, BusCfg};
use oxhubd::ses::Ctx;
use oxhubd::ses::token::Accounts;
use oxsig::Code;
use oxsig::frame::{self, FrameKind};
use oxsig::msg::TokenReq;
use oxsig::op::Op;
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;

type Ws = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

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

async fn hub(ns: &str, heartbeat_ms: u32) -> (Arc<Ctx>, Arc<Bus>, String) {
    let mut pol = common::policy::Policy::default();
    pol.hub.heartbeat_timeout_ms = heartbeat_ms;
    let (bus, _ev) = Bus::open("n1", "e1", 1_000, BusCfg { listen: vec!["127.0.0.1:0".into()], advertise: vec![], connect: vec![], namespace: ns.into() }).await.expect("bus");
    let ctx = Ctx::new(pol, accounts(), bus.clone(), 4 << 20);
    let app = axum::Router::new()
        .route(
            "/ws",
            get(|State(ctx): State<Arc<Ctx>>, up: WebSocketUpgrade| async move {
                up.max_message_size(frame::MAX_FRAME_BYTES * 2).max_frame_size(frame::MAX_FRAME_BYTES * 2).on_upgrade(move |s| oxhubd::ses::conn::serve(s, ctx))
            }),
        )
        .with_state(ctx.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("listen");
    let url = format!("ws://{}/ws", l.local_addr().expect("addr"));
    tokio::spawn(async move {
        let _ = axum::serve(l, app).await;
    });
    (ctx, bus, url)
}

fn req(op: Op, pid: u32, body: serde_json::Value) -> Message {
    Message::Binary(frame::encode(FrameKind::Request, op.as_u16(), pid, &serde_json::to_vec(&body).expect("body")))
}

#[derive(Debug, PartialEq)]
enum Got {
    Frame(u8, u16, serde_json::Value),
    Closed,
    Silent,
}

async fn next(ws: &mut Ws, ms: u64) -> Got {
    loop {
        match tokio::time::timeout(Duration::from_millis(ms), ws.next()).await {
            Err(_) => return Got::Silent,
            Ok(Some(Ok(Message::Binary(b)))) => {
                let f = frame::decode(&b).expect("frame");
                return Got::Frame(f.header.flags & 0b11, f.header.op, serde_json::from_slice(f.body).unwrap_or(json!(null)));
            }
            Ok(Some(Ok(Message::Close(_)))) | Ok(None) | Ok(Some(Err(_))) => return Got::Closed,
            Ok(Some(Ok(_))) => continue,
        }
    }
}

fn leave_code(g: &Got) -> Option<u64> {
    match g {
        Got::Frame(_, op, body) if *op == Op::Leave.as_u16() => body["code"].as_u64(),
        _ => None,
    }
}

async fn bound(url: &str, user: &str, session_id: Option<&str>) -> (Ws, String) {
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.expect("ws");
    let body = match session_id {
        Some(sid) => json!({ "session_id": sid }),
        None => json!({ "token": token(user) }),
    };
    ws.send(req(Op::Bind, 1, body)).await.expect("send BIND");
    match next(&mut ws, 2_000).await {
        Got::Frame(0b01, _, b) => {
            let sid = b["session_id"].as_str().expect("session_id").to_string();
            (ws, sid)
        }
        other => panic!("BIND 응답이 성공이 아니다: {other:?}"),
    }
}

fn count(ctx: &Ctx, code: Code) -> u64 {
    ctx.counters.codes.lock().map(|g| g.get(&code.num()).copied().unwrap_or(0)).unwrap_or(0)
}

async fn keep_writing(ws: &mut Ws, n: u32) {
    for i in 0..n {
        tokio::time::sleep(Duration::from_millis(100)).await;
        if ws.send(req(Op::RoomJoin, 100 + i, json!({ "room_id": "no-such-room" }))).await.is_err() {
            return;
        }
    }
}

async fn closed_within(ws: &mut Ws, ms: u64) -> bool {
    let until = tokio::time::Instant::now() + Duration::from_millis(ms);
    loop {
        let left = until.saturating_duration_since(tokio::time::Instant::now()).as_millis() as u64;
        if left == 0 {
            return false;
        }
        match next(ws, left).await {
            Got::Closed => return true,
            Got::Silent => return false,
            Got::Frame(..) => continue,
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_evicted_socket_is_not_served_and_is_closed() {
    let (ctx, bus, url) = hub("m3sock1", 20_000).await;
    let (mut old, old_sid) = bound(&url, "ev", None).await;
    let (_new, new_sid) = bound(&url, "ev", None).await;
    assert_ne!(old_sid, new_sid, "형상 — 새 세션");
    assert_eq!(leave_code(&next(&mut old, 2_000).await), Some(Code::DuplicateSession.num() as u64), "연:RULE-SES-EVICT-OLD — 옛 소켓은 LEAVE 2010 을 받는다");
    let before = count(&ctx, Code::RoomNotFound);
    keep_writing(&mut old, 10).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(count(&ctx, Code::RoomNotFound) - before, 0, "정:IMPL-SES-BIND 「소켓을 실제로 닫는다」 — 축출된 소켓이 보낸 요청은 처리되지 않는다");
    assert!(closed_within(&mut old, 2_000).await, "정:IMPL-SES-BIND — 축출된 소켓은 실제로 닫힌다(읽기가 끝난다)");
    bus.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cut_socket_is_not_served_and_is_closed() {
    let (ctx, bus, url) = hub("m3sock2", 20_000).await;
    let (mut ws, sid) = bound(&url, "cu", None).await;
    assert_eq!(oxhubd::ses::cut(&ctx, "cu").await.len(), 1, "형상 — 절단 하나");
    assert_eq!(leave_code(&next(&mut ws, 2_000).await), Some(Code::SessionRevoked.num() as u64), "정:IMPL-OPS-CUT — LEAVE 2009");
    assert!(ctx.session(&sid).is_none(), "형상 — 세션은 폐기됐다");
    let before = count(&ctx, Code::RoomNotFound);
    keep_writing(&mut ws, 5).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(count(&ctx, Code::RoomNotFound) - before, 0, "정:IMPL-OPS-CUT 「축출과 같은 경로 · 소켓을 실제로 닫는다」 — 절단된 소켓의 요청은 처리되지 않는다");
    assert!(closed_within(&mut ws, 2_000).await, "정:IMPL-OPS-CUT — 절단된 소켓은 실제로 닫힌다");
    bus.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_socket_pushed_out_by_resume_is_not_served_as_the_session() {
    let (ctx, bus, url) = hub("m3sock3", 20_000).await;
    let (mut old, sid) = bound(&url, "rs", None).await;
    let (mut new, again) = bound(&url, "rs", Some(&sid)).await;
    assert_eq!(again, sid, "형상 — 같은 세션을 이어받았다");
    assert_eq!(leave_code(&next(&mut old, 2_000).await), Some(Code::DuplicateSession.num() as u64), "정:IMPL-SES-BIND 「옛 소켓이 아직 살아 있으면 닫는다」 — LEAVE 2010");
    let before = count(&ctx, Code::RoomNotFound);
    keep_writing(&mut old, 5).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(count(&ctx, Code::RoomNotFound) - before, 0, "정:IMPL-SES-BIND 「한 세션에 소켓 하나다」 — 밀린 옛 소켓의 요청이 살아 있는 세션의 신원으로 처리되지 않는다");
    assert!(closed_within(&mut old, 2_000).await, "정:IMPL-SES-BIND — 밀린 옛 소켓은 실제로 닫힌다");
    new.send(req(Op::RoomJoin, 7, json!({ "room_id": "no-such-room" }))).await.expect("send");
    match next(&mut new, 2_000).await {
        Got::Frame(0b10, _, b) => assert_eq!(b["code"].as_u64(), Some(Code::RoomNotFound.num() as u64), "대조 — 새 소켓의 요청은 처리된다"),
        other => panic!("대조 — 새 소켓의 요청은 처리된다: {other:?}"),
    }
    bus.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_op_before_bind_is_cut_with_not_bound() {
    let (_ctx, bus, url) = hub("m3sock4", 20_000).await;
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.expect("ws");
    ws.send(req(Op::RoomJoin, 1, json!({ "room_id": "r" }))).await.expect("send");
    assert_eq!(leave_code(&next(&mut ws, 2_000).await), Some(Code::NotBound.num() as u64), "연:RULE-SES-BIND-PROC — BIND 전의 다른 op 은 LEAVE 2001");
    assert!(closed_within(&mut ws, 2_000).await, "연:RULE-SES-BIND-PROC — 받지 않고 끊는다");
    bus.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_bind_on_a_bound_socket_is_a_protocol_error() {
    let (_ctx, bus, url) = hub("m3sock5", 20_000).await;
    let (mut ws, _) = bound(&url, "sb", None).await;
    ws.send(req(Op::Bind, 2, json!({ "token": token("sb") }))).await.expect("send");
    match next(&mut ws, 2_000).await {
        Got::Frame(0b10, _, b) => assert_eq!(b["code"].as_u64(), Some(Code::ProtocolError.num() as u64), "연:RULE-TRN-CLOSE — 두 번째 BIND 의 응답은 1008"),
        other => panic!("두 번째 BIND 의 실패 응답이 없다: {other:?}"),
    }
    assert_eq!(leave_code(&next(&mut ws, 2_000).await), Some(Code::ProtocolError.num() as u64), "연:RULE-TRN-CLOSE — 그리고 LEAVE 1008");
    bus.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_silent_bound_socket_is_cut_at_the_heartbeat_timeout() {
    let (_ctx, bus, url) = hub("m3sock6", 1_000).await;
    let (mut ws, _) = bound(&url, "hb", None).await;
    let t0 = tokio::time::Instant::now();
    assert_eq!(leave_code(&next(&mut ws, 3_000).await), Some(Code::HeartbeatTimeout.num() as u64), "연:RULE-SES-HEARTBEAT — 침묵 시한에 LEAVE 4008");
    let ms = t0.elapsed().as_millis();
    assert!((800..2_500).contains(&ms), "연:RULE-SES-HEARTBEAT — 시한(1,000 ms)에 끊긴다({ms} ms)");
    bus.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_unbound_socket_that_only_pings_is_cut_at_t_bind() {
    let (_ctx, bus, url) = hub("m3sock7", 20_000).await;
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.expect("ws");
    let t0 = tokio::time::Instant::now();
    let got = loop {
        tokio::select! {
            g = next(&mut ws, 15_000) => break g,
            _ = tokio::time::sleep(Duration::from_millis(2_000)) => {
                let _ = ws.send(Message::Ping(vec![1])).await;
            }
        }
    };
    let ms = t0.elapsed().as_millis();
    assert_eq!(leave_code(&got), Some(Code::HeartbeatTimeout.num() as u64), "연:RULE-SES-BIND-PROC — 10초 안에 BIND 가 없으면 LEAVE 4008({got:?})");
    assert!((9_500..12_000).contains(&ms), "연:RULE-SES-BIND-PROC — ping 이 시한을 미루지 않는다({ms} ms)");
    bus.close().await;
}
