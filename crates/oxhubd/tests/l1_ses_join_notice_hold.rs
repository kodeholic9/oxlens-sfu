// author: kodeholic (powered by Claude)
// spec: v1.6 · 정:RULE-BUS-EVENTS · model: claude-opus-5-5
//! 1층 hub 세션 — 입장(ROOM_JOIN)이 노드에서 도는 사이 hub 에 닿은 그 방 통지는 버려지지 않고 그 세션의 입장 응답 뒤에 간다. 실제 버스(루프백) · 실제 `bind` · `handle_request` · `deliver_room` 위에 가짜 노드(gRPC Handle)를 두고 ROOM_JOIN 응답을 시험이 붙잡아 경합 창(스냅샷 뒤 · 방 집합 반영 전)을 결정적으로 만든다(3층 live-20261212-155842 BOT-DIAG-01 · context 202612/20261210c · 제품 코드에 손잡이 없음).

use std::sync::Arc;
use std::time::Duration;

use common::envelope::handle::handle_client::HandleClient;
use common::envelope::handle::handle_server::{Handle, HandleServer};
use common::envelope::handle::{CallReq, CallRes, HelloReq, HelloRes};
use common::envelope::{Envelope, Notice, Reply};
use common::system::ApiKey;
use oxhubd::bus::view::TokenEv;
use oxhubd::bus::{Bus, BusCfg, Local};
use oxhubd::ses::conn::{Conn, Held, Out, Request};
use oxhubd::ses::token::Accounts;
use oxhubd::ses::{Ctx, Session, bind, deliver_room, handle_request};
use oxsig::msg::TokenReq;
use oxsig::op::Op;
use serde_json::json;
use tokio::sync::{Notify, mpsc};

const ROOM: &str = "r764";

struct Node {
    arrived: Arc<Notify>,
    release: Arc<Notify>,
    joined: bool,
}

fn join_res(room: &str, user: &str) -> serde_json::Value {
    let me = json!({ "user_id": user, "select": false, "participant_type": 0 });
    json!({
        "room_id": room, "join_id": format!("j-{user}"), "participants": [me.clone()], "me": me,
        "affiliation": { "sub_rooms": [room], "pub_room": null },
        "server_config": {
            "sfu_id": "e1", "pc_mode": "2pc",
            "ice": { "ip": "127.0.0.1", "port": 7000, "publish_ufrag": "pu", "publish_pwd": "pp", "subscribe_ufrag": "su", "subscribe_pwd": "sp" },
            "dtls": { "fingerprint": "sha-256 00", "setup": "passive" },
            "codecs": [{ "kind": "audio", "name": "opus", "rtcp_fb": [] }], "extmap": [], "max_bitrate_bps": 800000
        },
        "tracks": [], "version": { "epoch": "e1", "seq": 1 }, "media_codecs": { "audio": "opus", "video": "H264" },
        "mline_table": { "sfu_id": "e1", "arev": 1, "codecs": { "audio": [], "video": [] }, "mlines": [] }
    })
}

#[tonic::async_trait]
impl Handle for Node {
    async fn hello(&self, _req: tonic::Request<HelloReq>) -> Result<tonic::Response<HelloRes>, tonic::Status> {
        Ok(tonic::Response::new(HelloRes { epoch: "e1".into(), build: "t".into() }))
    }

    async fn call(&self, req: tonic::Request<CallReq>) -> Result<tonic::Response<CallRes>, tonic::Status> {
        let env = Envelope::decode(&req.into_inner().envelope).map_err(|e| tonic::Status::invalid_argument(e.to_string()))?;
        let user = env.user_id.clone().unwrap_or_default();
        let reply = match env.op {
            Some(op) if op == Op::RoomJoin.as_u16() => {
                self.arrived.notify_one();
                self.release.notified().await;
                if self.joined {
                    Reply::Ok { body: join_res(ROOM, &user) }
                } else {
                    Reply::Fail { failure: oxsig::Code::RoomFull.failure() }
                }
            }
            _ => Reply::Ok { body: json!({}) },
        };
        Ok(tonic::Response::new(CallRes { reply: reply.encode() }))
    }
}

fn conn(id: u64) -> (Conn, mpsc::Receiver<Out>) {
    let (tx, rx) = mpsc::channel(256);
    (Conn { id, tx, over: Arc::new(Notify::new()), held: Held::new(1 << 20) }, rx)
}

fn req(op: Op, pid: u32, body: serde_json::Value) -> Request {
    Request { op, op_num: op.as_u16(), pid, flags: 0, body: serde_json::to_vec(&body).expect("body") }
}

fn notice(seq: u64) -> Notice {
    Notice { op: Op::ParticipantEvent.as_u16(), body: json!({ "room_id": ROOM, "version": { "epoch": "e1", "seq": seq } }), exclude: Vec::new(), room_id: Some(ROOM.into()), sfu_id: None }
}

fn drained(rx: &mut mpsc::Receiver<Out>) -> Vec<String> {
    let mut out = Vec::new();
    while let Ok(o) = rx.try_recv() {
        match o {
            Out::Reply { op, flags, .. } => out.push(format!("reply {op:#x} kind {}", flags & 0b11)),
            Out::Notice { op, body, .. } => {
                let seq = serde_json::from_slice::<serde_json::Value>(&body).ok().and_then(|b| b["version"]["seq"].as_u64()).unwrap_or(0);
                out.push(format!("notice {:#x} seq {seq}", op.as_u16()))
            }
            _ => out.push("other".into()),
        }
    }
    out
}

async fn setup(joined: bool, ns: &str) -> (Arc<Bus>, Arc<Ctx>, Arc<Session>, Conn, mpsc::Receiver<Out>, Arc<Notify>, Arc<Notify>) {
    let (bus, _events) = Bus::open("n1", "e1", 1_000, BusCfg { listen: vec!["127.0.0.1:0".into()], advertise: vec![], connect: vec![], namespace: ns.into() }).await.expect("bus");
    let now = common::clock::steady_ms();
    if let Ok(mut v) = bus.view.lock() {
        v.on_token(TokenEv::NodePut { node: "n1".into(), inst: "e1".into() }, now);
        v.on_token(TokenEv::RoomPut { room: ROOM.into(), node: "n1".into(), inst: "e1".into() }, now);
    }
    let probe = std::net::TcpListener::bind("127.0.0.1:0").expect("port");
    let addr = probe.local_addr().expect("addr");
    drop(probe);
    let arrived = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    tokio::spawn(tonic::transport::Server::builder().add_service(HandleServer::new(Node { arrived: arrived.clone(), release: release.clone(), joined })).serve(addr));
    let mut client = None;
    for _ in 0..50 {
        if let Ok(x) = HandleClient::connect(format!("http://{addr}")).await {
            client = Some(x);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    bus.set_local(Some(Local { client: client.expect("node listens"), epoch: "e1".into(), unit: "sfu".into() }));
    let key = ApiKey { key: "k".into(), secret: "s".into(), name: None, participant_types: vec![0], hidden_allowed: false, ops_allowed: false, hook_allowed: false, subscribe: None, facts: None };
    let accounts = Accounts { keys: vec![key.clone()], jwt_secret: None };
    let ctx = Ctx::new(common::policy::Policy::default(), Accounts { keys: vec![key], jwt_secret: None }, bus.clone(), 1 << 20);
    let tok = accounts
        .issue(&TokenReq { api_key: "k".into(), api_secret: "s".into(), user_id: "u764".into(), participant_type: None, hidden: None, metadata: None, permission: None }, 60, 2048)
        .expect("token")
        .token;
    let (c, mut rx) = conn(1);
    let body = serde_json::to_vec(&json!({ "token": tok, "pc_mode": "2pc" })).expect("bind body");
    let s = bind(&ctx, &c, Op::Bind.as_u16(), 1, 0, &body).await.expect("bound");
    let _ = drained(&mut rx);
    (bus, ctx, s, c, rx, arrived, release)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_room_notice_that_arrives_while_the_join_is_in_flight_follows_the_join_reply() {
    let (bus, ctx, s, c, mut rx, arrived, release) = setup(true, "t764a").await;
    let joining = {
        let (ctx, s, c) = (ctx.clone(), s.clone(), c.clone());
        tokio::spawn(async move { handle_request(&ctx, &s, &c, req(Op::RoomJoin, 2, json!({ "room_id": ROOM, "select": false }))).await })
    };
    tokio::time::timeout(Duration::from_secs(5), arrived.notified()).await.expect("the ROOM_JOIN reached the node");
    assert!(!s.in_room(ROOM), "positive control — the join is in flight: the room is not yet in the session's room set");
    deliver_room(&ctx, ROOM, &notice(2));
    assert!(drained(&mut rx).is_empty(), "S-sym-RULE-BUS-EVENTS-12① a notice for the room being joined does not go out before the join reply");
    release.notify_one();
    tokio::time::timeout(Duration::from_secs(5), joining).await.expect("join finishes").expect("join task");
    deliver_room(&ctx, ROOM, &notice(3));
    let got = drained(&mut rx);
    assert_eq!(
        got,
        vec![format!("reply {:#x} kind 1", Op::RoomJoin.as_u16()), format!("notice {:#x} seq 2", Op::ParticipantEvent.as_u16()), format!("notice {:#x} seq 3", Op::ParticipantEvent.as_u16())],
        "S-sym-RULE-BUS-EVENTS-12① the notice that reached the hub after the snapshot but before the room set was updated is not filtered out — it goes right after the join reply, in arrival order"
    );
    bus.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_room_notice_held_for_a_join_that_fails_is_not_delivered() {
    let (bus, ctx, s, c, mut rx, arrived, release) = setup(false, "t764b").await;
    let joining = {
        let (ctx, s, c) = (ctx.clone(), s.clone(), c.clone());
        tokio::spawn(async move { handle_request(&ctx, &s, &c, req(Op::RoomJoin, 2, json!({ "room_id": ROOM, "select": false }))).await })
    };
    tokio::time::timeout(Duration::from_secs(5), arrived.notified()).await.expect("the ROOM_JOIN reached the node");
    deliver_room(&ctx, ROOM, &notice(2));
    release.notify_one();
    tokio::time::timeout(Duration::from_secs(5), joining).await.expect("join finishes").expect("join task");
    deliver_room(&ctx, ROOM, &notice(3));
    assert_eq!(drained(&mut rx), vec![format!("reply {:#x} kind 2", Op::RoomJoin.as_u16())], "S-sym-RULE-BUS-EVENTS-12② a failed join leaves the session out of the room: the held notice is let go, later ones are not delivered");
    assert!(!s.in_room(ROOM), "positive control — the session is not in the room");
    bus.close().await;
}
