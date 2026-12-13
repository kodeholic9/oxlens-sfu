// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-SES-DATA · 연:SES.S.TWindow · 운영:RULE-LOG-KEYS · model: claude-opus-5-5
//! 1층 동작 — 소켓이 죽은 세션은 이어받기 창(`resume_window_ms`)이 지나서야 · 지나면 한 sweep 안에 거둔다 · 창은 단조 시계로 잰다(벽시계가 뒤로 가거나 멈추거나 앞으로 뛰어도 이르지도 늦지도 않다 — context 202612/20261210c hub 단조 시계).

use std::sync::Arc;
use std::time::{Duration, Instant};

use common::system::ApiKey;
use futures_util::SinkExt;
use oxhubd::bus::{Bus, BusCfg};
use oxhubd::ses::Ctx;
use oxhubd::ses::token::Accounts;
use oxsig::frame::{self, FrameKind};
use oxsig::msg::TokenReq;
use oxsig::op::Op;
use serde_json::json;
use tokio_tungstenite::tungstenite::Message;

const WINDOW_MS: u32 = 3_000;

fn accounts() -> Accounts {
    Accounts {
        keys: vec![ApiKey { key: "k".into(), secret: "s".into(), name: None, participant_types: vec![0], hidden_allowed: false, ops_allowed: false, hook_allowed: false, subscribe: None, facts: None }],
        jwt_secret: None,
    }
}

async fn hub() -> (Arc<Ctx>, Arc<Bus>, String) {
    let mut pol = common::policy::Policy::default();
    pol.hub.resume_window_ms = WINDOW_MS;
    let (bus, _ev) = Bus::open("n1", "e1", 1_000, BusCfg { listen: vec!["127.0.0.1:0".into()], advertise: vec![], connect: vec![], namespace: "rwtimer".into() }).await.expect("bus");
    let ctx = Ctx::new(pol, accounts(), bus.clone(), 4 << 20);
    let app = axum::Router::new()
        .route(
            "/ws",
            axum::routing::get(|axum::extract::State(ctx): axum::extract::State<Arc<Ctx>>, up: axum::extract::WebSocketUpgrade| async move {
                up.on_upgrade(move |s| oxhubd::ses::conn::serve(s, ctx))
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dropped_session_is_reaped_when_the_window_is_over_whatever_the_wall_clock_does() {
    let (ctx, bus, url) = hub().await;
    let token = accounts()
        .issue(&TokenReq { api_key: "k".into(), api_secret: "s".into(), user_id: "rw".into(), participant_type: None, hidden: None, metadata: None, permission: None }, 60, 2048)
        .expect("token")
        .token;
    let (mut ws, _) = tokio_tungstenite::connect_async(&url).await.expect("ws");
    ws.send(Message::Binary(frame::encode(FrameKind::Request, Op::Bind.as_u16(), 1, &serde_json::to_vec(&json!({ "token": token })).expect("body"))))
        .await
        .expect("send BIND");
    let bound = Instant::now();
    while ctx.session_of_user("rw").is_none() && bound.elapsed() < Duration::from_secs(2) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let s = ctx.session_of_user("rw").expect("stand check — the session is bound");
    drop(ws);
    let dropped = Instant::now();
    while s.conn().is_some() && dropped.elapsed() < Duration::from_secs(2) {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(s.conn().is_none(), "stand check — the socket drop reached the session");
    let gone = Instant::now();
    let win = Duration::from_millis(u64::from(WINDOW_MS));
    while ctx.session(&s.sid).is_some() && gone.elapsed() < win * 3 {
        oxhubd::ses::sweep(&ctx).await;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let took = gone.elapsed();
    assert!(
        ctx.session(&s.sid).is_none() && took + Duration::from_millis(50) >= win && took <= win + Duration::from_millis(1_000),
        "정:IMPL-SES-DATA 끊김 시각 · 연:SES.S.TWindow — the dropped session lives the window and is reaped one sweep after it, whatever the wall clock does: took {took:?} · window {win:?} · still there {}",
        ctx.session(&s.sid).is_some()
    );
    bus.close().await;
}
