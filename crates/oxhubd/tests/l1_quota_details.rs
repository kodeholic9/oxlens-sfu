// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:ERR.band.4 · 정:IMPL-SES-ADMISSION · 정:IMPL-ERR-ISSUERS · model: claude-opus-5-5
//! 1층 — `QUOTA_EXCEEDED`(4003)는 `details.limit`(걸린 상한)을 싣는다 · 창 없는 상한(동시 세션 수 · 방 생성 수)은 `window_ms` 를 싣지 않는다. `BIND` 는 실제 `bind` 위에서 · 방 생성과 같이 쓰는 꼴은 `oxsig::code::quota_exceeded` 하나에서 본다(context 202612/20261210c 수리 M3 — U1-3).

use std::sync::Arc;

use common::system::ApiKey;
use oxhubd::bus::{Bus, BusCfg};
use oxhubd::ses::conn::{Conn, Held, Out};
use oxhubd::ses::token::Accounts;
use oxhubd::ses::{Ctx, bind};
use oxsig::Code;
use oxsig::msg::TokenReq;
use oxsig::op::Op;
use serde_json::json;
use tokio::sync::{Notify, mpsc};

fn key() -> ApiKey {
    ApiKey { key: "k".into(), secret: "s".into(), name: None, participant_types: vec![0], hidden_allowed: false, ops_allowed: false, hook_allowed: false, subscribe: None, facts: None }
}

fn accounts() -> Accounts {
    Accounts { keys: vec![key()], jwt_secret: None }
}

fn bind_body(user: &str) -> Vec<u8> {
    let tok = accounts()
        .issue(&TokenReq { api_key: "k".into(), api_secret: "s".into(), user_id: user.into(), participant_type: None, hidden: None, metadata: None, permission: None }, 60, 2048)
        .expect("token")
        .token;
    serde_json::to_vec(&json!({ "token": tok })).expect("body")
}

fn conn(id: u64) -> (Conn, mpsc::Receiver<Out>) {
    let (tx, rx) = mpsc::channel(64);
    (Conn { id, tx, over: Arc::new(Notify::new()), held: Held::new(1 << 20) }, rx)
}

fn failures(rx: &mut mpsc::Receiver<Out>) -> Vec<serde_json::Value> {
    let mut v = Vec::new();
    while let Ok(o) = rx.try_recv() {
        if let Out::Reply { flags, body, .. } = o
            && flags & 0b11 == 0b10
        {
            v.push(serde_json::from_slice(&body).unwrap_or_default());
        }
    }
    v
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bind_over_the_session_quota_carries_the_limit() {
    let (bus, _ev) = Bus::open("n1", "e1", 1_000, BusCfg { listen: vec!["127.0.0.1:0".into()], advertise: vec![], connect: vec![], namespace: "m3quota".into() }).await.expect("bus");
    let mut pol = common::policy::Policy::default();
    pol.quota.max_sessions = 1;
    let ctx = Ctx::new(pol, accounts(), bus.clone(), 1 << 20);
    let (c1, _r1) = conn(1);
    assert!(bind(&ctx, &c1, Op::Bind.as_u16(), 1, 0, &bind_body("qa")).await.is_some(), "형상 — 첫 세션은 선다");
    let (c2, mut r2) = conn(2);
    assert!(bind(&ctx, &c2, Op::Bind.as_u16(), 1, 0, &bind_body("qb")).await.is_none(), "형상 — 둘째 사용자는 상한에 걸린다");
    let got = failures(&mut r2);
    assert_eq!(got.len(), 1, "형상 — 실패 응답 하나({got:?})");
    assert_eq!(got[0]["code"].as_u64(), Some(Code::QuotaExceeded.num() as u64), "정:IMPL-SES-ADMISSION — 동시 세션 상한은 4003");
    assert_eq!(got[0]["details"], json!({ "limit": 1 }), "연:ERR.band.4 — details.limit 는 걸린 상한 · 창 없는 상한은 window_ms 를 싣지 않는다");
    bus.close().await;
}

#[test]
fn the_one_quota_failure_shape_carries_the_limit_without_a_window() {
    let f = oxsig::code::quota_exceeded(7);
    assert_eq!(f.code, Code::QuotaExceeded.num(), "정:IMPL-ERR-ISSUERS — 4003");
    assert_eq!(serde_json::to_value(&f).expect("failure")["details"], json!({ "limit": 7 }), "연:ERR.band.4 — 방 생성 수 상한도 같은 꼴(limit 만)");
}
