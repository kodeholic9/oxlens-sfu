// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:DEV-SES-TOKEN-PROVIDER · 연:DEV-SES-GIVE-UP-CLOSES · 연:DEV-SES-CONNECT-NOW · 연:DEV-SES-FRESH-REJOIN · 연:DEV-LINK-GIVE-UP · 연:DEV-ROOM-LEAVE-OFFLINE · SDK:IMPL-SES-API · SDK:IMPL-FLR-BUTTON · SDK:RULE-FLR-ROOM-SWITCH · model: claude-opus-5-6
//! 복구 — 가짜 hub(진짜 WebSocket · HTTP) 위의 진짜 클라이언트가 토큰을 스스로 구하고 · 정한 만큼만 다시 해 보고 · 포기하면 스스로 닫는가. 방과 미디어 연결은 서로 다른 단계다.

use std::collections::{BTreeSet, VecDeque};
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;

use crate::generated::ws_wire::Op;
use crate::wire::frame::{self, Kind};
use crate::{Client, Config, Duplex, Event, Events, Frames, Health, LinkState, Media, SessionState, TrackSpec};

const DEAD_PORT: u16 = 9;
const PUSH_PID: u32 = 900_000;

#[derive(Default)]
struct World {
    socks: Mutex<Vec<Vec<(u16, Value)>>>,
    binds: Mutex<VecDeque<(u16, &'static str)>>,
    out: Mutex<Option<mpsc::UnboundedSender<Option<Vec<u8>>>>>,
    http: Mutex<Vec<String>>,
    deny: AtomicBool,
    cut_joins: AtomicUsize,
    sessions: AtomicUsize,
    joins: AtomicUsize,
    old_token: AtomicBool,
    inside: Mutex<BTreeSet<String>>,
    media: std::sync::OnceLock<u16>,
    renewed: AtomicBool,
    cut_leaves: AtomicUsize,
    lost: AtomicBool,
    stuck: AtomicBool,
    hush: AtomicBool,
    refuse_set: AtomicBool,
    keep: AtomicBool,
    unanswered: Mutex<Vec<(u32, Op, Value)>>,
    held: Mutex<BTreeSet<u16>>,
    fresh: AtomicBool,
    stood: AtomicUsize,
    refuse_far: AtomicBool,
    seats: Mutex<Vec<String>>,
    speaking: Mutex<Option<String>>,
    seqs: Mutex<std::collections::BTreeMap<String, u64>>,
    down: Mutex<BTreeSet<u16>>,
    pub_rooms: Mutex<Option<Vec<String>>>,
    listed_half: AtomicBool,
}

impl World {
    fn sockets(&self) -> usize {
        self.socks.lock().expect("기록").len()
    }

    fn sent(&self, op: Op) -> Vec<Value> {
        self.socks.lock().expect("기록").iter().flatten().filter(|(o, _)| *o == op.as_u16()).map(|(_, b)| b.clone()).collect()
    }

    fn rooms(&self) -> Vec<String> {
        self.inside.lock().expect("방").iter().cloned().collect()
    }

    fn tokens(&self) -> Vec<String> {
        self.sent(Op::Bind).iter().map(|b| b["token"].as_str().unwrap_or("").to_string()).collect()
    }

    fn refuse(&self, code: u16, name: &'static str) {
        self.binds.lock().expect("답").push_back((code, name));
    }

    fn push(&self, op: Op, body: &Value) {
        if let Some(o) = self.out.lock().expect("보냄").as_ref() {
            let _ = o.send(Some(frame::encode(Kind::Msg, op.as_u16(), PUSH_PID, body)));
        }
    }

    fn answer_late(&self) {
        let late: Vec<(u32, Op, Value)> = self.unanswered.lock().expect("안 한 답").drain(..).collect();
        for (pid, op, b) in late {
            if let Some((kind, body)) = self.answer(op, &b)
                && let Some(o) = self.out.lock().expect("보냄").as_ref()
            {
                let _ = o.send(Some(frame::encode(kind, op.as_u16(), pid, &body)));
            }
        }
    }

    fn hold(&self, op: Op) {
        self.held.lock().expect("막음").insert(op.as_u16());
    }

    fn free(&self) {
        self.held.lock().expect("막음").clear();
        self.stuck.store(false, Ordering::SeqCst);
        self.hush.store(false, Ordering::SeqCst);
    }

    fn adds(&self) -> usize {
        self.sent(Op::PublishTracks).iter().filter(|b| b["action"] == "add").count()
    }

    fn removes(&self) -> Vec<String> {
        let own = |b: &Value| self.sent(Op::RoomJoin).iter().any(|j| j["room_id"] == b["room_id"]) && b["join_id"].as_str().is_some_and(|j| !j.is_empty());
        self.sent(Op::PublishTracks).iter().filter(|b| b["action"] == "remove").map(|b| format!("{}:{}{}", b["room_id"].as_str().unwrap_or(""), b["track_ids"][0].as_str().unwrap_or(""), if own(b) { "" } else { ":입장 없음" })).collect()
    }

    fn kick(&self, room: &str) {
        self.inside.lock().expect("방").remove(room);
        self.push(Op::RoomEvent, &json!({ "type": "affiliation", "room_id": room, "affiliation": { "sub_rooms": self.rooms(), "pub_room": null }, "cause": "kick" }));
    }

    fn revoke_session(&self) {
        self.keep.store(false, Ordering::SeqCst);
        self.push(Op::Leave, &json!({ "code": 2009, "name": "SESSION_REVOKED", "permanent": false }));
        self.cut();
    }

    fn mutes(&self) -> Vec<bool> {
        self.sent(Op::TrackSet).iter().filter_map(|b| b["muted"].as_bool()).collect()
    }

    fn suspect(&self, sfu: &str) {
        self.push(Op::LinkEvent, &json!({ "type": "suspect", "sfu_id": sfu, "ufrag": "uf" }));
    }

    fn cut(&self) {
        if let Some(o) = self.out.lock().expect("보냄").take() {
            let _ = o.send(None);
        }
    }

    fn listing(&self, action: &str, room: &str) -> Value {
        let mut g = self.seqs.lock().expect("차례 수");
        let seq = g.entry(room.to_string()).or_insert(1);
        *seq += 1;
        json!({ "action": action, "room_id": room, "tracks": [{ "type": "individual", "room_id": room, "track_id": "T-1", "kind": "audio", "user_id": "u1" }], "version": { "epoch": "E1", "seq": *seq } })
    }

    fn moved(&self, op: Op, b: &Value) -> Vec<Value> {
        if op != Op::Affiliation {
            return Vec::new();
        }
        let to = b["pub_select"].as_str().map(str::to_string);
        let was = std::mem::replace(&mut *self.speaking.lock().expect("발언 방"), to.clone());
        let Some(was) = was.filter(|w| to.as_ref() != Some(w)) else { return Vec::new() };
        if !self.sent(Op::PublishTracks).iter().any(|p| p["action"] == "add") {
            return Vec::new();
        }
        let mut out = vec![self.listing("remove", &was)];
        if let Some(to) = to {
            out.push(self.listing("add", &to));
        }
        out
    }

    fn answer(&self, op: Op, b: &Value) -> Option<(Kind, Value)> {
        let room = b["room_id"].as_str().unwrap_or("").to_string();
        if self.down.lock().expect("먹통").contains(&op.as_u16()) {
            return Some((Kind::Fail, json!({ "code": 5002, "name": "SFU_ERROR", "permanent": false })));
        }
        Some(match op {
            Op::Bind => match self.binds.lock().expect("답").pop_front() {
                Some((code, name)) => (Kind::Fail, json!({ "code": code, "name": name, "permanent": false })),
                None => {
                    let sid = b["session_id"].as_str().map_or_else(
                        || {
                            self.inside.lock().expect("방").clear();
                            format!("S-{}", self.sessions.fetch_add(1, Ordering::SeqCst) + 1)
                        },
                        str::to_string,
                    );
                    (Kind::Ok, json!({ "user_id": "u1", "server_ver": 1, "heartbeat_interval": 30_000, "session_id": sid, "resume_window_ms": 60_000, "pc_mode": "1pc" }))
                }
            },
            Op::Resume => {
                let snap = |r: &str| (r.to_string(), json!({ "participants": [], "me": me(), "tracks": shown(r), "version": { "epoch": "E1", "seq": 1 } }));
                (Kind::Ok, json!({ "snapshot": self.rooms().iter().map(|r| snap(r)).collect::<serde_json::Map<String, Value>>(), "publications": if self.keep.load(Ordering::SeqCst) { json!([{ "track_id": "T-1", "mid": self.sent(Op::PublishTracks)[0]["tracks"][0]["mid"], "room_id": "r1", "kind": "audio", "duplex": if self.listed_half.load(Ordering::SeqCst) { "half" } else { "full" }, "codec": "opus", "simulcast": false }]) } else { json!([]) }, "mline_tables": [], "pub_rooms": *self.pub_rooms.lock().expect("발언 방 목록") }))
            }
            Op::RoomJoin if room == "shut" => (Kind::Fail, json!({ "code": 3001, "name": "ROOM_NOT_FOUND", "permanent": true })),
            Op::PublishTracks if self.stuck.load(Ordering::SeqCst) => return None,
            Op::RoomJoin => {
                let n = self.joins.fetch_add(1, Ordering::SeqCst);
                self.seats.lock().expect("차례").push("join".into());
                self.inside.lock().expect("방").insert(room.clone());
                let renewed = self.renewed.load(Ordering::SeqCst);
                let sfu = if room == "far" { "sfu-2" } else if renewed { "sfu-1b" } else { "sfu-1" };
                let epoch = if renewed { "E2" } else { "E1" };
                (Kind::Ok, json!({
                    "room_id": room, "join_id": b["join_id"].as_str().map_or(format!("J-{n}"), str::to_string), "participants": [], "me": me(), "affiliation": { "sub_rooms": self.rooms(), "pub_room": null },
                    "server_config": { "sfu_id": sfu, "pc_mode": "1pc", "ice": { "ip": "127.0.0.1", "port": self.media.get().copied().unwrap_or(DEAD_PORT), "publish_ufrag": "uf", "publish_pwd": "pw", "subscribe_ufrag": "uf", "subscribe_pwd": "pw" }, "dtls": { "fingerprint": "sha-256 00", "setup": "passive" }, "codecs": [], "extmap": [], "max_bitrate_bps": 1_000_000 },
                    "tracks": shown(&room), "version": { "epoch": epoch, "seq": 1 }, "media_codecs": { "audio": "opus", "video": "H264" }, "mline_table": { "sfu_id": sfu, "arev": 1, "codecs": { "audio": [], "video": [] }, "mlines": [] }
                }))
            }
            Op::RoomLeave => {
                if !self.inside.lock().expect("방").remove(&room) {
                    self.seats.lock().expect("차례").push("leave:3002".into());
                    return Some((Kind::Fail, json!({ "code": 3002, "name": "NOT_IN_ROOM", "permanent": false })));
                }
                self.seats.lock().expect("차례").push("leave".into());
                (Kind::Ok, json!({ "room_id": room, "affiliation": { "sub_rooms": self.rooms(), "pub_room": null } }))
            }
            Op::IceRestart => (Kind::Fail, json!({ "code": 5003, "name": "INTERNAL", "permanent": false })),
            Op::PublishTracks if b["action"] == "add" => {
                let n = if self.fresh.load(Ordering::SeqCst) { self.stood.fetch_add(1, Ordering::SeqCst) + 1 } else { 1 };
                (Kind::Ok, json!({ "tracks": [{ "track_id": format!("T-{n}"), "mid": b["tracks"][0]["mid"] }] }))
            }
            Op::Leave => return None,
            Op::TrackSet if self.refuse_set.load(Ordering::SeqCst) => (Kind::Fail, json!({ "code": 5003, "name": "INTERNAL", "permanent": false })),
            Op::TrackSet if !self.inside.lock().expect("방").contains(&room) => (Kind::Fail, json!({ "code": 3005, "name": "ROOM_NOT_JOINED", "permanent": false })),
            Op::TrackSet => (Kind::Ok, set_ok(b)),
            Op::Affiliation if b["pub_select"] == "far" && self.refuse_far.load(Ordering::SeqCst) => (Kind::Fail, json!({ "code": 3005, "name": "ROOM_NOT_JOINED", "permanent": false })),
            Op::Affiliation => (Kind::Ok, json!({ "sub_rooms": self.rooms(), "pub_room": *self.speaking.lock().expect("발언 방"), "cause": "user" })),
            _ => (Kind::Ok, Value::Null),
        })
    }

    async fn ws(self: Arc<Self>, s: tokio::net::TcpStream) {
        let Ok(ws) = tokio_tungstenite::accept_async(s).await else { return };
        let (mut tx, mut rx) = ws.split();
        let (out, mut outs) = mpsc::unbounded_channel::<Option<Vec<u8>>>();
        let n = {
            let mut g = self.socks.lock().expect("기록");
            g.push(Vec::new());
            g.len() - 1
        };
        self.out.lock().expect("보냄").replace(out);
        loop {
            tokio::select! {
                m = rx.next() => {
                    let Some(Ok(Message::Binary(b))) = m else { return };
                    let f = frame::decode(&b).expect("프레임");
                    if f.kind != Kind::Msg {
                        continue;
                    }
                    let Some(op) = Op::from_u16(f.op) else { continue };
                    self.socks.lock().expect("기록")[n].push((f.op, f.body.clone()));
                    if (op == Op::TrackSet && self.hush.load(Ordering::SeqCst)) || self.held.lock().expect("막음").contains(&f.op) {
                        self.unanswered.lock().expect("안 한 답").push((f.pid, op, f.body.clone()));
                        continue;
                    }
                    if op == Op::RoomJoin && self.cut_joins.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |k| k.checked_sub(1)).is_ok() {
                        return;
                    }
                    if op == Op::RoomLeave && self.cut_leaves.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |k| k.checked_sub(1)).is_ok() {
                        if self.lost.load(Ordering::SeqCst) {
                            self.answer(op, &f.body);
                        }
                        return;
                    }
                    for body in self.moved(op, &f.body) {
                        if tx.send(Message::Binary(frame::encode(Kind::Msg, Op::TrackEvent.as_u16(), PUSH_PID, &body))).await.is_err() {
                            return;
                        }
                    }
                    if let Some((kind, body)) = self.answer(op, &f.body)
                        && tx.send(Message::Binary(frame::encode(kind, f.op, f.pid, &body))).await.is_err()
                    {
                        return;
                    }
                }
                o = outs.recv() => match o {
                    Some(Some(b)) => { let _ = tx.send(Message::Binary(b)).await; }
                    _ => return,
                }
            }
        }
    }

    async fn rest(self: Arc<Self>, mut s: tokio::net::TcpStream) {
        let mut b = vec![0u8; 8_192];
        let Ok(n) = s.read(&mut b).await else { return };
        let head = String::from_utf8_lossy(&b[..n]).to_string();
        let auth = head.lines().find(|l| l.to_ascii_lowercase().starts_with("authorization:")).and_then(|l| l.split_once(':')).map(|x| x.1.trim().to_string()).unwrap_or_default();
        self.http.lock().expect("요청").push(auth.clone());
        let refused = self.old_token.load(Ordering::SeqCst) && (auth.is_empty() || auth == "Bearer t1");
        let (st, body) = if refused {
            ("401 Unauthorized", json!({ "code": 2003, "name": "TOKEN_EXPIRED", "permanent": false }))
        } else {
            ("200 OK", json!({ "room_id": "r1", "name": "r1", "capacity": 10, "user_count": 1, "participants": [], "me": me(), "created_at": 0, "record": [], "media_codecs": { "audio": "opus" }, "version": { "epoch": "E1", "seq": 9 }, "tracks": [] }))
        };
        let body = body.to_string();
        let _ = s.write_all(format!("HTTP/1.1 {st}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).as_bytes()).await;
        let _ = s.shutdown().await;
    }
}

fn set_ok(b: &Value) -> Value {
    let mut r = json!({ "ssrc": 1 });
    for k in ["muted", "duplex"] {
        if !b[k].is_null() {
            r[k] = b[k].clone();
        }
    }
    r
}

fn shown(room: &str) -> Value {
    if room == "show" { json!([{ "type": "individual", "room_id": room, "track_id": "V-1", "kind": "video", "user_id": "u2", "codec": "H264" }]) } else { json!([]) }
}

fn me() -> Value {
    json!({ "user_id": "u1", "select": false, "participant_type": 0 })
}

async fn hub() -> (String, Arc<World>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("포트");
    let base = format!("http://{}/media", l.local_addr().expect("주소"));
    let w: Arc<World> = Arc::default();
    let w2 = w.clone();
    tokio::spawn(async move {
        while let Ok((s, _)) = l.accept().await {
            let mut b = [0u8; 2_048];
            let n = s.peek(&mut b).await.unwrap_or(0);
            let upgrade = String::from_utf8_lossy(&b[..n]).to_ascii_lowercase().contains("upgrade: websocket");
            if upgrade && w2.deny.load(Ordering::SeqCst) {
                w2.socks.lock().expect("기록").push(Vec::new());
                continue;
            }
            if upgrade {
                tokio::spawn(w2.clone().ws(s));
            } else {
                tokio::spawn(w2.clone().rest(s));
            }
        }
    });
    (base, w)
}

type Answer = Result<Option<String>, String>;
type Opened = (Client, Events, Media, Frames);
type Calls = Arc<AtomicUsize>;

fn numbered(calls: &Calls, f: impl Fn(usize) -> Answer + Send + Sync + 'static) -> impl Fn() -> std::future::Ready<Answer> + Send + Sync + 'static {
    let calls = calls.clone();
    move || std::future::ready(f(calls.fetch_add(1, Ordering::SeqCst) + 1))
}

fn always(n: usize) -> Answer {
    Ok(Some(format!("t{n}")))
}

fn count(c: &Calls) -> usize {
    c.load(Ordering::SeqCst)
}

async fn opened(base: &str) -> (Opened, Calls) {
    let calls = Calls::default();
    (Client::open(Config::new(base, numbered(&calls, always))).await.expect("접속"), calls)
}

async fn until<T>(ev: &mut Events, secs: u64, what: &str, mut hit: impl FnMut(&Event) -> Option<T>) -> T {
    let r = tokio::time::timeout(Duration::from_secs(secs), async {
        while let Some(e) = ev.next().await {
            if let Some(x) = hit(&e) {
                return Some(x);
            }
        }
        None
    });
    r.await.ok().flatten().unwrap_or_else(|| panic!("{what}"))
}

async fn within<T>(ms: u64, what: &str, f: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_millis(ms), f).await.unwrap_or_else(|_| panic!("{what}"))
}

async fn enter(c: &Client, room: &str) {
    within(3_000, "입장이 끝난다", c.join(room)).await.expect("입장");
}

fn session(e: &Event, s: SessionState) -> Option<()> {
    matches!(e, Event::Session(i) if i.state == s).then_some(())
}

fn joined(e: &Event, r: &str) -> Option<()> {
    matches!(e, Event::Joined { room } if room == r).then_some(())
}

fn closed(e: &Event) -> Option<(String, bool)> {
    if let Event::Closed { name, retryable, .. } = e { Some((name.clone(), *retryable)) } else { None }
}

fn link(e: &Event, s: LinkState) -> Option<Option<String>> {
    if let Event::Link(l) = e { (l.state == s).then(|| l.cause.clone()) } else { None }
}

fn voice() -> TrackSpec {
    TrackSpec { kind: crate::Kind::Audio, duplex: Duplex::Full, simulcast: false, codec: None }
}

async fn pause(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

#[tokio::test]
async fn the_token_is_asked_at_connect_and_at_2003_only() {
    let (base, w) = hub().await;
    let ((c, mut ev, _m, _f), calls) = opened(&base).await;
    enter(&c, "r1").await;
    w.cut();
    until(&mut ev, 5, "끊김", |e| session(e, SessionState::Resuming)).await;
    until(&mut ev, 5, "같은 세션으로 다시 붙는다", |e| session(e, SessionState::Active)).await;
    assert_eq!((count(&calls), w.tokens()), (1, vec!["t1".to_string(), "t1".into()]), "DEV-SES-TOKEN-PROVIDER 끊겼다고 토큰을 다시 구하지 않는다");
    w.refuse(2003, "TOKEN_EXPIRED");
    w.cut();
    until(&mut ev, 5, "새 세션", |e| matches!(e, Event::Rebuilt).then_some(())).await;
    assert_eq!((count(&calls), w.tokens().last().cloned()), (2, Some("t2".into())), "DEV-SES-TOKEN-PROVIDER 2003 이면 함수를 한 번 불러 그 토큰으로 붙는다");
    until(&mut ev, 8, "DEV-SES-FRESH-REJOIN 방에 다시 든다", |e| joined(e, "r1")).await;
}

#[tokio::test]
async fn a_failing_provider_uses_up_an_attempt_and_is_called_again() {
    let (base, w) = hub().await;
    let calls = Calls::default();
    let provider = numbered(&calls, |n| match n {
        1 => Err("백엔드 500".into()),
        2 => Ok(Some(String::new())),
        _ => always(n),
    });
    let r = Client::open(Config::new(&base, provider)).await;
    assert!(r.is_ok(), "DEV-SES-TOKEN-PROVIDER 던짐 · 빈 값 뒤에 다시 불러 붙는다");
    assert_eq!((count(&calls), w.tokens()), (3, vec!["t3".to_string()]), "토큰 없이 소켓을 열지 않는다");
}

#[tokio::test]
async fn null_ends_the_connect_at_once() {
    let (base, w) = hub().await;
    let calls = Calls::default();
    let (c, mut ev, _m, _f) = Client::create(Config::new(&base, numbered(&calls, |_| Ok(None)))).expect("만들기");
    let e = within(1_000, "바로 끝난다", c.connect()).await.expect_err("거절");
    assert_eq!((e.name.as_str(), count(&calls), w.sockets()), ("TOKEN_REFUSED", 1, 0), "DEV-SES-TOKEN-PROVIDER 더는 줄 수 없다 → 바로 포기");
    pause(400).await;
    let mut told = 0;
    while let Ok(Some(e)) = tokio::time::timeout(Duration::from_millis(50), ev.next()).await {
        told += usize::from(closed(&e).is_some());
    }
    assert_eq!((told, count(&calls)), (0, 1), "처음 접속의 실패는 connect() 의 거절 하나다");
}

#[tokio::test]
async fn null_while_recovering_closes_everything_with_the_reason() {
    let (base, w) = hub().await;
    let calls = Calls::default();
    let (c, mut ev, _m, _f) = Client::open(Config::new(&base, numbered(&calls, |n| if n == 1 { always(1) } else { Ok(None) }))).await.expect("접속");
    enter(&c, "r1").await;
    w.refuse(2003, "TOKEN_EXPIRED");
    w.cut();
    until(&mut ev, 5, "끊김", |e| session(e, SessionState::Resuming)).await;
    let a = c.clone();
    let parked = tokio::spawn(async move { a.join("r2").await });
    let (name, retryable) = until(&mut ev, 5, "closed", closed).await;
    let e = within(500, "받아 둔 입장이 끝난다", parked).await.expect("일").expect_err("거절");
    assert_eq!(e.name, "CLOSED", "받아 둔 입장도 close() 와 같게 끝난다");
    let s = c.snapshot().await.expect("지금 값");
    assert_eq!((name.as_str(), retryable, s.session.map(|i| i.state), s.rooms.len()), ("TOKEN_REFUSED", false, Some(SessionState::Disconnected), 0), "DEV-SES-GIVE-UP-CLOSES 이유를 알리고 방을 놓는다");
}

#[tokio::test]
async fn a_silent_provider_is_given_ten_seconds() {
    let (base, w) = hub().await;
    let calls = Calls::default();
    let n = calls.clone();
    let t0 = Instant::now();
    let cfg = Config::new(&base, move || {
        let k = n.fetch_add(1, Ordering::SeqCst) + 1;
        async move {
            if k == 1 {
                std::future::pending::<()>().await;
            }
            always(k)
        }
    });
    let r = within(20_000, "T-token 무응답을 끝없이 기다리지 않는다", Client::open(cfg)).await;
    let took = t0.elapsed();
    assert!(r.is_ok() && took >= Duration::from_secs(9) && took < Duration::from_secs(13), "T-token 10초 뒤 다시 부른다: {took:?}");
    assert_eq!((count(&calls), w.tokens()), (2, vec!["t2".to_string()]), "무응답은 한 번의 실패다");
}

#[tokio::test]
async fn a_fresh_token_refused_with_2003_is_a_failed_attempt() {
    let (base, w) = hub().await;
    w.refuse(2003, "TOKEN_EXPIRED");
    let (_open, calls) = opened(&base).await;
    assert_eq!((count(&calls), w.tokens()), (2, vec!["t1".to_string(), "t2".into()]), "갓 받은 토큰도 2003 → 한 번을 쓰고 다시 구한다");
}

#[tokio::test]
async fn two_http_401_share_one_token_call() {
    let (base, w) = hub().await;
    let calls = Calls::default();
    let n = calls.clone();
    let (c, mut ev, _m, _f) = Client::open(Config::new(&base, move || {
        let k = n.fetch_add(1, Ordering::SeqCst) + 1;
        async move {
            pause(if k > 1 { 300 } else { 0 }).await;
            always(k)
        }
    }))
    .await
    .expect("접속");
    enter(&c, "r1").await;
    enter(&c, "r2").await;
    w.old_token.store(true, Ordering::SeqCst);
    for r in ["r1", "r2"] {
        w.push(Op::ParticipantEvent, &json!({ "type": "joined", "room_id": r, "user_id": "u2", "select": false, "participant_type": 0, "version": { "epoch": "E1", "seq": 5 } }));
    }
    for _ in 0..2 {
        until(&mut ev, 5, "재동기 둘", |e| matches!(e, Event::Resync { .. }).then_some(())).await;
    }
    let http = w.http.lock().expect("요청").clone();
    assert_eq!((count(&calls), http.iter().filter(|a| *a == "Bearer t2").count(), http.len()), (2, 2, 4), "DEV-SES-TOKEN-PROVIDER 401 둘이 호출 하나를 함께 기다리고 저마다 한 번 다시: {http:?}");
}

#[tokio::test]
async fn a_token_that_never_comes_ends_as_retryable() {
    let (base, w) = hub().await;
    let calls = Calls::default();
    let (c, mut ev, _m, _f) = Client::open(Config::new(&base, numbered(&calls, |n| if n == 1 { always(1) } else { Err("백엔드 500".into()) }))).await.expect("접속");
    enter(&c, "r1").await;
    w.refuse(2003, "TOKEN_EXPIRED");
    w.cut();
    let (name, retryable) = until(&mut ev, 100, "포기", closed).await;
    assert_eq!((name.as_str(), retryable, count(&calls) > 2), ("TOKEN_FAILED", true, true), "SDK:IMPL-SES-API closed 끝내 못 구하면 다시 해 볼 수 있는 끝이다");
}

#[tokio::test]
async fn ten_failures_give_up_and_close_and_nothing_comes_back_by_itself() {
    let (base, w) = hub().await;
    let ((c, mut ev, _m, _f), calls) = opened(&base).await;
    enter(&c, "r1").await;
    let before = w.sockets();
    w.deny.store(true, Ordering::SeqCst);
    w.cut();
    let (name, retryable) = until(&mut ev, 80, "포기", closed).await;
    let s = c.snapshot().await.expect("지금 값");
    assert_eq!((w.sockets() - before, name.as_str(), retryable), (10, "TRANSPORT", true), "DEV-SES-GIVE-UP-CLOSES 열 번 뒤 이유와 함께 끝난다");
    assert_eq!((s.session.map(|i| (i.state, i.recovering)), s.rooms.len()), (Some((SessionState::Disconnected, false)), 0), "close() 와 같이 방을 놓는다");
    w.deny.store(false, Ordering::SeqCst);
    pause(1_500).await;
    assert_eq!(w.sockets() - before, 10, "포기 뒤에는 스스로 붙지 않는다");
    within(3_000, "앱이 다시 접속", c.connect()).await.expect("다시 접속");
    pause(5_500).await;
    assert_eq!((count(&calls), w.sent(Op::RoomJoin).len(), w.sent(Op::Bind).last().map(|b| b["session_id"].is_null())), (2, 1, Some(true)), "포기 뒤 접속은 처음 접속과 같다 — 토큰부터 구하고 옛 방에 들어가지 않는다");
}

#[tokio::test]
async fn connect_while_recovering_skips_the_wait() {
    let (base, w) = hub().await;
    let ((c, _ev, _m, _f), _calls) = opened(&base).await;
    let before = w.sockets();
    w.deny.store(true, Ordering::SeqCst);
    w.cut();
    while w.sockets() - before < 3 {
        pause(20).await;
    }
    pause(100).await;
    w.deny.store(false, Ordering::SeqCst);
    within(1_500, "DEV-SES-CONNECT-NOW 남은 대기(2.7초)를 건너뛴다", c.connect()).await.expect("붙는다");
    assert_eq!(w.sent(Op::Bind).last().map(|b| b["session_id"].clone()), Some(json!("S-1")), "같은 세션으로 잇는다");
}

#[tokio::test]
async fn leaving_while_cut_ends_at_once_and_the_room_does_not_come_back() {
    let (base, w) = hub().await;
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    enter(&c, "r1").await;
    w.deny.store(true, Ordering::SeqCst);
    w.cut();
    until(&mut ev, 5, "끊김", |e| session(e, SessionState::Resuming)).await;
    within(500, "DEV-ROOM-LEAVE-OFFLINE 퇴장은 그 자리에서 끝난다", c.leave("r1")).await.expect("퇴장");
    assert_eq!(c.snapshot().await.expect("지금 값").rooms.len(), 0, "방 핸들이 없다");
    w.deny.store(false, Ordering::SeqCst);
    until(&mut ev, 10, "다시 붙는다", |e| session(e, SessionState::Active)).await;
    pause(300).await;
    assert!(w.sent(Op::RoomLeave).iter().any(|b| b["room_id"] == "r1"), "DEV-ROOM-LEAVE-OFFLINE 붙은 뒤 서버에도 나간다고 알린다");
    assert_eq!((w.sent(Op::RoomJoin).len(), c.snapshot().await.expect("지금 값").rooms.len()), (1, 0), "스냅샷에 남아 있어도 들어가지 않는다");
}

#[tokio::test]
async fn a_room_only_the_server_remembers_is_left() {
    let (base, w) = hub().await;
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    enter(&c, "r1").await;
    w.inside.lock().expect("방").insert("ghost".into());
    w.cut();
    until(&mut ev, 5, "끊김", |e| session(e, SessionState::Resuming)).await;
    until(&mut ev, 5, "다시 붙는다", |e| session(e, SessionState::Active)).await;
    pause(300).await;
    let left: Vec<Value> = w.sent(Op::RoomLeave).iter().map(|b| b["room_id"].clone()).collect();
    assert_eq!((left, c.snapshot().await.expect("지금 값").rooms.len()), (vec![json!("ghost")], 1), "DEV-ROOM-LEAVE-OFFLINE 앱이 갖지 않은 방은 서버에서도 나간다");
}

#[tokio::test]
async fn joining_while_cut_waits_and_can_be_taken_back() {
    let (base, w) = hub().await;
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    w.deny.store(true, Ordering::SeqCst);
    w.cut();
    until(&mut ev, 5, "끊김", |e| session(e, SessionState::Resuming)).await;
    let (a, b) = (c.clone(), c.clone());
    let kept = tokio::spawn(async move { a.join("r2").await });
    let dropped = tokio::spawn(async move { b.join("far").await });
    pause(50).await;
    within(500, "퇴장", c.leave("far")).await.expect("퇴장");
    let e = within(500, "받아 둔 입장을 거둔다", dropped).await.expect("일").expect_err("거절");
    assert_eq!(e.name, "LEFT", "받아 둔 입장은 퇴장으로 끝난다");
    w.deny.store(false, Ordering::SeqCst);
    within(10_000, "붙은 뒤 든다", kept).await.expect("일").expect("입장");
    let rooms: Vec<Value> = w.sent(Op::RoomJoin).iter().map(|b| b["room_id"].clone()).collect();
    assert_eq!(rooms, vec![json!("r2")], "거둔 방에는 들어가지 않는다");
}

async fn leave_then_join_while_cut(how: &str) -> Vec<String> {
    let (base, w) = hub().await;
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    enter(&c, "r1").await;
    w.seats.lock().expect("차례").clear();
    w.deny.store(true, Ordering::SeqCst);
    w.cut();
    until(&mut ev, 5, "끊김", |e| session(e, SessionState::Resuming)).await;
    within(500, "퇴장", c.leave("r1")).await.expect("퇴장");
    let a = c.clone();
    let again = tokio::spawn(async move { a.join("r1").await });
    pause(50).await;
    match how {
        "cut_again" => w.cut_leaves.store(1, Ordering::SeqCst),
        "lost" => {
            w.lost.store(true, Ordering::SeqCst);
            w.cut_leaves.store(1, Ordering::SeqCst);
        }
        "fresh" => w.refuse(2003, "TOKEN_EXPIRED"),
        _ => {}
    }
    w.deny.store(false, Ordering::SeqCst);
    within(20_000, "붙은 뒤 다시 든다", again).await.expect("일").expect("입장");
    pause(500).await;
    let log = w.seats.lock().expect("차례").clone();
    let rooms: Vec<(String, bool)> = c.snapshot().await.expect("지금 값").rooms.into_iter().map(|r| (r.room, r.joined)).collect();
    assert_eq!((w.rooms(), rooms), (vec!["r1".to_string()], vec![("r1".to_string(), true)]), "{how} — 서버도 SDK 도 끝에는 방 안이다: {log:?}");
    assert_eq!((log.iter().filter(|x| *x == "join").count(), log.last().map(String::as_str)), (1, Some("join")), "{how} — 퇴장이 모두 입장보다 먼저 닿는다: {log:?}");
    log
}

#[tokio::test]
async fn leaving_and_joining_again_while_cut_ends_inside() {
    for how in ["same", "cut_again", "lost"] {
        let log = leave_then_join_while_cut(how).await;
        assert_eq!(log.first().map(String::as_str), Some("leave"), "DEV-ROOM-LEAVE-OFFLINE {how}");
    }
    assert_eq!(leave_then_join_while_cut("fresh").await, vec!["join".to_string()], "연:RULE-TRN-REQ-LIFE 4 새 세션이면 받아 둔 퇴장을 버린다");
}

#[tokio::test]
async fn a_room_survives_two_cuts_in_a_row() {
    let (base, w) = hub().await;
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    enter(&c, "r1").await;
    until(&mut ev, 3, "처음 입장", |e| joined(e, "r1")).await;
    w.refuse(2003, "TOKEN_EXPIRED");
    w.refuse(5003, "INTERNAL");
    w.cut_joins.store(1, Ordering::SeqCst);
    w.cut();
    until(&mut ev, 5, "새 세션을 여는 중", |e| session(e, SessionState::Connecting)).await;
    assert_eq!(c.ptt_press("r1", 0).await.err().map(|e| e.name).as_deref(), Some("STATE_RECOVERING"), "SDK:IMPL-FLR-BUTTON 방을 다시 세우는 중에는 그 자리에서 거절한다");
    until(&mut ev, 30, "DEV-SES-FRESH-REJOIN 다시 들어가는 중에 또 끊겨도 방에 든다", |e| joined(e, "r1")).await;
    let rooms: Vec<(String, bool)> = c.snapshot().await.expect("지금 값").rooms.into_iter().map(|r| (r.room, r.joined)).collect();
    assert_eq!((w.sent(Op::RoomJoin).len(), rooms), (3, vec![("r1".to_string(), true)]), "방은 앱의 지시로만 없어진다");
}

#[tokio::test]
async fn a_cut_during_the_spread_draws_the_spread_again() {
    let (base, w) = hub().await;
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    enter(&c, "r1").await;
    until(&mut ev, 3, "처음 입장", |e| joined(e, "r1")).await;
    let kick = || {
        w.push(Op::Leave, &json!({ "code": 2009, "name": "SESSION_REVOKED", "permanent": false }));
        w.cut();
    };
    kick();
    until(&mut ev, 5, "새 세션", |e| matches!(e, Event::Rebuilt).then_some(())).await;
    w.deny.store(true, Ordering::SeqCst);
    kick();
    until(&mut ev, 5, "또 끊김", |e| session(e, SessionState::Connecting)).await;
    pause(crate::generated::sdk_defaults::MASS_JITTER_MS as u64 + 200).await;
    w.deny.store(false, Ordering::SeqCst);
    until(&mut ev, 30, "DEV-SES-FRESH-REJOIN · 연:RULE-SES-REBUILD-JITTER 늦춰 둔 다시 들어가기는 버리고 새 세션이 새로 뽑는다", |e| joined(e, "r1")).await;
    assert_eq!(w.sent(Op::RoomJoin).len(), 2, "다시 들어가기는 하나다");
}

#[tokio::test]
async fn two_links_share_one_ws_check() {
    let (base, w) = hub().await;
    let ((c, _ev, _m, _f), _calls) = opened(&base).await;
    enter(&c, "r1").await;
    enter(&c, "far").await;
    let sent = w.sent(Op::Heartbeat).len();
    w.suspect("sfu-1");
    w.suspect("sfu-2");
    pause(250).await;
    let servers: Vec<Value> = w.sent(Op::IceRestart).iter().map(|b| b["sfu_id"].clone()).collect();
    assert_eq!((servers.contains(&json!("sfu-1")), servers.contains(&json!("sfu-2")), w.sent(Op::Heartbeat).len() - sent), (true, true, 1), "SDK:RULE-LINK-LAYERS WS 점검은 세션 하나의 것 — 답 하나로 두 연결이 저마다 다시 해 본다");
}

#[tokio::test]
async fn a_lost_link_leaves_the_session_and_the_room_alone() {
    let (base, w) = hub().await;
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    enter(&c, "r1").await;
    let _track = within(3_000, "발행", c.publish("r1", voice())).await.expect("발행");
    w.suspect("sfu-1");
    let (mut ended, mut cause) = (None, None);
    until(&mut ev, 90, "DEV-LINK-GIVE-UP 포기 · 트랙 끝", |e| {
        if let Event::TrackEnded { track_id, reason, .. } = e {
            ended = Some((track_id.clone(), reason.clone()));
        }
        if let Some(why) = link(e, LinkState::Lost) {
            cause = Some(why);
        }
        (ended.is_some() && cause.is_some()).then_some(())
    })
    .await;
    assert_eq!(ended, Some(("T-1".into(), "link_lost".into())), "켜져 있던 트랙이 끝난 이유");
    assert!(cause.flatten().is_some(), "포기한 까닭이 실린다");
    assert_eq!(w.sent(Op::IceRestart).len(), 10, "DEV-LINK-GIVE-UP 열 번까지만 다시 해 본다");
    let s = c.snapshot().await.expect("지금 값");
    let i = s.session.expect("세션");
    assert_eq!((i.state, i.recovering, i.health, s.rooms.len(), s.rooms[0].joined, s.rooms[0].published.len()), (SessionState::Active, false, Health::Offline, 1, true, 0), "WS 와 방은 그대로다");
    w.push(Op::ParticipantEvent, &json!({ "type": "joined", "room_id": "r1", "user_id": "u2", "select": false, "participant_type": 0, "version": { "epoch": "E1", "seq": 2 } }));
    until(&mut ev, 3, "명단은 그대로 온다", |e| matches!(e, Event::Participants { participants, .. } if participants.iter().any(|p| p.user_id == "u2")).then_some(())).await;
    let e = within(1_000, "발행 거절", c.publish("r1", voice())).await.err().map(|e| e.name);
    assert_eq!((e.as_deref(), c.ptt_press("r1", 0).await.err().map(|e| e.name).as_deref()), (Some("LINK_LOST"), Some("LINK_LOST")), "포기한 연결로는 발행 · 발언하지 못한다");
    let seen = (w.sent(Op::RoomJoin).len(), w.sent(Op::IceRestart).len());
    pause(1_500).await;
    assert_eq!((w.sent(Op::RoomJoin).len(), w.sent(Op::IceRestart).len()), seen, "포기 뒤 스스로 다시 하지 않는다");
    within(3_000, "퇴장", c.leave("r1")).await.expect("퇴장");
    enter(&c, "r1").await;
    until(&mut ev, 3, "나갔다 들어오면 다시 선다", |e| link(e, LinkState::Connecting)).await;
}

fn ended(e: &Event) -> Option<String> {
    if let Event::TrackEnded { reason, .. } = e { Some(reason.clone()) } else { None }
}

#[tokio::test]
async fn leaving_the_room_a_track_goes_to_ends_the_track_and_nothing_brings_it_back() {
    let (base, w) = hub().await;
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    enter(&c, "r1").await;
    enter(&c, "r2").await;
    let _track = within(3_000, "발행", c.publish("r1", voice())).await.expect("발행");
    within(3_000, "퇴장", c.leave("r1")).await.expect("퇴장");
    assert_eq!(until(&mut ev, 3, "SD-EFFECT-PUB-APP-STOPPED 갈 방이 없으면 끝난다", ended).await, "no_speaking_room");
    let before = w.sent(Op::PublishTracks).len();
    enter(&c, "r1").await;
    pause(300).await;
    let s = c.snapshot().await.expect("지금 값");
    assert_eq!((w.sent(Op::PublishTracks).len(), s.rooms.iter().map(|r| r.published.len()).sum::<usize>()), (before, 0), "스스로 다시 켜지지 않는다");
}

#[tokio::test]
async fn moving_the_speaking_room_on_one_server_keeps_the_track_and_a_real_revocation_ends_it() {
    let (base, w) = hub().await;
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    enter(&c, "r1").await;
    enter(&c, "r2").await;
    within(3_000, "발언 방", c.set_speaking_room("r1")).await.expect("발언 방");
    let _track = within(3_000, "발행", c.publish("r1", voice())).await.expect("발행");
    for to in ["r2", "r1"] {
        within(3_000, "옮기기", c.set_speaking_room(to)).await.expect("옮기기");
        pause(200).await;
        let s = c.snapshot().await.expect("지금 값");
        assert_eq!((s.speaking_room.as_deref(), s.rooms.iter().map(|r| r.published.len()).sum::<usize>()), (Some(to), 1), "RULE-PUB-REVOKED 4 — 옮긴 뒤에도 산다");
        while let Ok(Some(e)) = tokio::time::timeout(Duration::from_millis(50), ev.next()).await {
            assert_eq!(ended(&e), None, "RULE-PUB-REVOKED 4 — 옛 방의 빠짐은 회수가 아니다");
        }
    }
    assert_eq!(w.sent(Op::PublishTracks).len(), 1, "재발행 0");
    let gone = w.listing("remove", "r1");
    w.push(Op::TrackEvent, &gone);
    assert_eq!(until(&mut ev, 3, "진짜 회수는 끝난다", ended).await, "revoked");
}

async fn left_while_moving(half: bool, how: &str) -> (Vec<String>, Option<String>) {
    let (base, w) = hub().await;
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    enter(&c, "r1").await;
    enter(&c, "r2").await;
    within(3_000, "발언 방", c.set_speaking_room("r1")).await.expect("발언 방");
    let mut spec = voice();
    if half {
        spec.duplex = Duplex::Half;
    }
    let late = how == "late";
    let _track = if late {
        w.hold(Op::PublishTracks);
        let p = c.clone();
        tokio::spawn(async move { p.publish("r1", spec).await.map(|_| ()) });
        pause(200).await;
        None
    } else {
        Some(within(3_000, "발행", c.publish("r1", spec)).await.expect("발행"))
    };
    if how == "refused" {
        w.down.lock().expect("먹통").insert(Op::Affiliation.as_u16());
    }
    if how == "after" {
        within(3_000, "옮기기", c.set_speaking_room("r2")).await.expect("옮기기");
        within(3_000, "나가기", c.leave("r1")).await.expect("나가기");
        pause(300).await;
        let s = c.snapshot().await.expect("지금 값");
        assert_eq!(s.rooms.iter().map(|r| r.published.len()).sum::<usize>(), 1, "답 뒤에 나가면 새 방에서 산다");
        return (w.removes(), s.speaking_room);
    }
    w.hold(Op::Affiliation);
    let a = c.clone();
    let moving = tokio::spawn(async move { a.set_speaking_room("r2").await.is_ok() });
    pause(100).await;
    let b = c.clone();
    let leaving = tokio::spawn(async move { b.leave("r1").await.is_ok() });
    if late {
        pause(200).await;
    } else {
        assert_eq!(until(&mut ev, 3, "나가는 순간 끝난다", ended).await, "no_speaking_room");
    }
    assert_eq!(w.removes(), Vec::<String>::new(), "답 전에는 지우지 않는다");
    w.free();
    *w.speaking.lock().expect("발언 방") = Some("r2".into());
    w.answer_late();
    assert_eq!(within(3_000, "옮기기", moving).await.expect("일"), how != "refused");
    assert!(within(3_000, "나가기", leaving).await.expect("일"));
    pause(300).await;
    (w.removes(), c.snapshot().await.expect("지금 값").speaking_room)
}

#[tokio::test]
async fn leaving_the_old_room_before_the_move_is_answered_removes_what_the_server_moved() {
    for half in [false, true] {
        assert_eq!(left_while_moving(half, "before").await, (vec!["r2:T-1".to_string()], Some("r2".to_string())), "연:RULE-AFF-NO-ROOM — 옮겨졌다는 답이 오면 새 방에 남은 발행을 지운다 half={half}");
        assert_eq!(left_while_moving(half, "late").await, (vec!["r2:T-1".to_string()], Some("r2".to_string())), "올리는 답이 아직이어도 지운다 half={half}");
        assert_eq!(left_while_moving(half, "after").await, (vec![], Some("r2".to_string())), "답 뒤에 나가면 지울 것이 없다 half={half}");
        assert_eq!(left_while_moving(half, "refused").await, (vec![], None), "옮기기가 거절되면 방과 함께 정리됐다 half={half}");
    }
}

#[tokio::test]
async fn a_failed_speaking_join_with_nowhere_to_go_takes_the_track_down() {
    let (base, w) = hub().await;
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    enter(&c, "r1").await;
    let _track = within(3_000, "발행", c.publish("r1", voice())).await.expect("발행");
    let e = within(3_000, "입장 거절", c.join_speaking("shut")).await.err().map(|e| e.name);
    assert_eq!(e.as_deref(), Some("ROOM_NOT_FOUND"));
    assert_eq!(until(&mut ev, 3, "SD-ENTRY-PUB-NO-ROOM", ended).await, "no_speaking_room");
    pause(200).await;
    let removes: Vec<(Value, Value)> = w.sent(Op::PublishTracks).iter().filter(|b| b["action"] == "remove").map(|b| (b["room_id"].clone(), b["track_ids"].clone())).collect();
    assert_eq!(removes, vec![(json!("r1"), json!(["T-1"]))], "서버에서도 내린다");
}

#[tokio::test]
async fn a_publish_still_waiting_says_why_when_its_room_goes() {
    for other in [true, false] {
        let (base, w) = hub().await;
        let ((c, _ev, _m, _f), _calls) = opened(&base).await;
        enter(&c, "r1").await;
        if other {
            enter(&c, "r2").await;
        }
        w.stuck.store(true, Ordering::SeqCst);
        let a = c.clone();
        let waiting = tokio::spawn(async move { a.publish("r1", voice()).await.err().map(|e| e.name) });
        pause(200).await;
        let b = c.clone();
        let _leave = tokio::spawn(async move { b.leave("r1").await });
        let got = within(3_000, "기다리던 발행이 끝난다", waiting).await.expect("일");
        assert_eq!(got.as_deref(), Some("STATE_NO_SPEAKING_ROOM"), "다른 방이 남았나 {other}");
    }
}

#[tokio::test]
async fn entering_again_revives_the_link_for_every_room_on_it() {
    let (base, w) = hub().await;
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    enter(&c, "r1").await;
    enter(&c, "r2").await;
    w.suspect("sfu-1");
    until(&mut ev, 90, "DEV-LINK-GIVE-UP 미디어 연결을 포기한다", |e| link(e, LinkState::Lost)).await;
    within(3_000, "퇴장", c.leave("r1")).await.expect("퇴장");
    let before = w.sent(Op::RoomJoin).len();
    let a = c.clone();
    let j = tokio::spawn(async move { a.join("r1").await });
    until(&mut ev, 3, "DEV-LINK-GIVE-UP 앱이 다시 들어오면 세운다", |e| link(e, LinkState::Rebuilding)).await;
    let mut back: Vec<String> = Vec::new();
    until(&mut ev, 10, "두 방 모두 다시 든다", |e| {
        if let Event::Joined { room } = e {
            back.push(room.clone());
        }
        (back.len() >= 2).then_some(())
    })
    .await;
    within(5_000, "입장이 끝난다", j).await.expect("일").expect("입장");
    back.sort();
    let again = w.sent(Op::RoomJoin)[before..].iter().filter(|b| b["room_id"] == "r2").count();
    assert_eq!((back, again), (vec!["r1".to_string(), "r2".into()], 1), "같은 서버의 다른 방도 다시 들고 저마다 한 번 알린다");
}

#[tokio::test]
async fn a_lost_link_stays_closed_when_the_sdk_itself_enters_again() {
    let (base, w) = hub().await;
    let udp = tokio::net::UdpSocket::bind("127.0.0.1:0").await.expect("미디어 포트");
    w.media.set(udp.local_addr().expect("주소").port()).expect("한 번");
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    enter(&c, "r1").await;
    let mut b = [0u8; 1_500];
    within(3_000, "연결을 세우는 동안은 미디어 포트로 보낸다", udp.recv_from(&mut b)).await.expect("패킷");
    w.suspect("sfu-1");
    until(&mut ev, 90, "DEV-LINK-GIVE-UP 미디어 연결을 포기한다", |e| link(e, LinkState::Lost)).await;
    pause(200).await;
    while udp.try_recv_from(&mut b).is_ok() {}
    w.push(Op::Leave, &json!({ "code": 2009, "name": "SESSION_REVOKED", "permanent": false }));
    w.cut();
    until(&mut ev, 20, "새 세션에 다시 든다", |e| joined(e, "r1")).await;
    pause(1_500).await;
    assert!(udp.try_recv_from(&mut b).is_err(), "SDK 가 스스로 한 입장은 포기한 연결을 다시 세우지 않는다");
}

#[tokio::test]
async fn a_lost_link_stays_closed_when_the_server_comes_back_under_a_new_id() {
    let (base, w) = hub().await;
    let udp = tokio::net::UdpSocket::bind("127.0.0.1:0").await.expect("미디어 포트");
    w.media.set(udp.local_addr().expect("주소").port()).expect("한 번");
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    enter(&c, "r1").await;
    let mut b = [0u8; 1_500];
    within(3_000, "연결을 세우는 동안은 미디어 포트로 보낸다", udp.recv_from(&mut b)).await.expect("패킷");
    w.suspect("sfu-1");
    until(&mut ev, 90, "DEV-LINK-GIVE-UP 미디어 연결을 포기한다", |e| link(e, LinkState::Lost)).await;
    pause(200).await;
    while udp.try_recv_from(&mut b).is_ok() {}
    w.renewed.store(true, Ordering::SeqCst);
    w.push(Op::ParticipantEvent, &json!({ "type": "joined", "room_id": "r1", "user_id": "u2", "select": false, "participant_type": 0, "version": { "epoch": "E2", "seq": 1 } }));
    let mut lost = false;
    until(&mut ev, 20, "다시 뜬 서버의 방에 다시 든다", |e| {
        lost |= matches!(e, Event::Link(i) if i.server == "sfu-1b" && i.state == LinkState::Lost);
        joined(e, "r1")
    })
    .await;
    pause(1_500).await;
    assert!(udp.try_recv_from(&mut b).is_err() && lost, "이름이 새로 붙은 서버에서도 SDK 가 스스로 한 입장은 포기한 연결을 다시 세우지 않는다");
    within(3_000, "퇴장", c.leave("r1")).await.expect("퇴장");
    enter(&c, "r1").await;
    until(&mut ev, 3, "나갔다 들어오면 다시 선다", |e| link(e, LinkState::Connecting)).await;
}

type Call = tokio::task::JoinHandle<Result<(), String>>;

fn call(t: &Arc<crate::LocalTrack>, muted: bool) -> Call {
    let t = t.clone();
    tokio::spawn(async move { t.set_muted(muted).await.map_err(|e| e.name) })
}

async fn soon(h: &mut Call) -> Option<Result<(), String>> {
    tokio::time::timeout(Duration::from_millis(300), h).await.ok().map(|r| r.expect("일꾼"))
}

async fn flows(c: &Client, t: &crate::LocalTrack) -> bool {
    let was = c.stats().await.frames_sent;
    t.write(crate::OutFrame { data: bytes::Bytes::from_static(&[0xfc, 0, 0]), duration: Duration::from_millis(20), keyframe: false, audio_level: None, rtp_time: None }).await.expect("프레임");
    t.drain().await;
    c.stats().await.frames_sent > was
}

async fn muted_and_answered(w: &World, t: &crate::LocalTrack) {
    within(3_000, "음소거", t.set_muted(true)).await.expect("음소거");
    pause(100).await;
    assert_eq!(w.mutes(), vec![true], "판정 불가 — 음소거를 알렸다");
}

async fn talking() -> (Arc<World>, Client, Events, Arc<crate::LocalTrack>, (Media, Frames)) {
    let (base, w) = hub().await;
    w.keep.store(true, Ordering::SeqCst);
    let ((c, ev, m, f), _calls) = opened(&base).await;
    enter(&c, "r1").await;
    within(3_000, "발언 방", c.set_speaking_room("r1")).await.expect("발언 방");
    let t = Arc::new(within(3_000, "발행", c.publish("r1", voice())).await.expect("발행"));
    assert!(flows(&c, &t).await, "판정 불가 — 발행하면 프레임이 나간다");
    (w, c, ev, t, (m, f))
}

#[tokio::test]
async fn mute1_a_mute_stops_the_frames_at_once_even_if_the_server_never_answers() {
    let (w, c, _ev, t, _k) = talking().await;
    w.hush.store(true, Ordering::SeqCst);
    let mut m = call(&t, true);
    let r = soon(&mut m).await;
    assert_eq!((flows(&c, &t).await, r, w.mutes()), (false, Some(Ok(())), vec![true]), "멎음 · 호출 끝 · 알림 하나");
}

#[tokio::test]
async fn mute1b_a_mute_the_server_took_stops_the_frames() {
    let (w, c, _ev, t, _k) = talking().await;
    muted_and_answered(&w, &t).await;
    assert_eq!((flows(&c, &t).await, w.mutes()), (false, vec![true]));
    within(3_000, "풀기", t.set_muted(false)).await.expect("풀기");
    assert_eq!((flows(&c, &t).await, w.mutes()), (true, vec![true, false]));
}

#[tokio::test]
async fn mute2_an_unmute_lost_with_the_session_fails_and_the_track_stays_muted() {
    let (w, c, mut ev, t, _k) = talking().await;
    muted_and_answered(&w, &t).await;
    w.hush.store(true, Ordering::SeqCst);
    let mut u = call(&t, false);
    assert_eq!((soon(&mut u).await, flows(&c, &t).await), (None, false), "풀기는 답을 기다린다");
    w.keep.store(false, Ordering::SeqCst);
    w.push(Op::Leave, &json!({ "code": 2009, "name": "SESSION_REVOKED", "permanent": false }));
    w.cut();
    w.hush.store(false, Ordering::SeqCst);
    until(&mut ev, 20, "새 세션", |e| matches!(e, Event::Rebuilt).then_some(())).await;
    pause(crate::generated::sdk_defaults::MASS_JITTER_MS as u64 + 500).await;
    assert_eq!((soon(&mut u).await.map(|r| r.is_err()), flows(&c, &t).await, w.mutes().last().copied()), (Some(true), false, Some(true)), "풀기는 오류 · 음소거 그대로 · 다시 알린다");
}

#[tokio::test]
async fn mute2b_an_unmute_that_ran_out_of_time_fails_and_the_mute_is_told_again() {
    let (w, c, mut ev, t, _k) = talking().await;
    muted_and_answered(&w, &t).await;
    w.hush.store(true, Ordering::SeqCst);
    let u = call(&t, false);
    until(&mut ev, 45, "기한 초과로 끊는다", |e| session(e, SessionState::Resuming)).await;
    w.hush.store(false, Ordering::SeqCst);
    until(&mut ev, 20, "같은 세션으로 다시 붙는다", |e| session(e, SessionState::Active)).await;
    pause(500).await;
    let r = within(1_000, "풀기가 끝난다", u).await.expect("일꾼");
    assert_eq!((r, flows(&c, &t).await, w.mutes()), (Err("REQ_EXPIRED".into()), false, vec![true, false, true]));
}

#[tokio::test]
async fn mute3_a_mute_overtakes_an_unmute_that_is_waiting() {
    let (w, c, _ev, t, _k) = talking().await;
    muted_and_answered(&w, &t).await;
    w.hush.store(true, Ordering::SeqCst);
    let mut u = call(&t, false);
    assert_eq!(soon(&mut u).await, None, "판정 불가 — 풀기가 답을 기다린다");
    let mut m = call(&t, true);
    assert_eq!(soon(&mut m).await, Some(Ok(())), "앞 조작의 답을 기다리지 않는다");
    w.hush.store(false, Ordering::SeqCst);
    w.answer_late();
    pause(300).await;
    assert_eq!((flows(&c, &t).await, w.mutes()), (false, vec![true, false, true]), "늦은 답이 열지 않는다 · 다시 음소거를 알린다");
}

#[tokio::test]
async fn mute4_a_refused_mute_still_holds_on_the_device() {
    let (w, c, _ev, t, _k) = talking().await;
    w.refuse_set.store(true, Ordering::SeqCst);
    let mut m = call(&t, true);
    assert_eq!((soon(&mut m).await, flows(&c, &t).await), (Some(Ok(())), false));
}

#[tokio::test]
async fn mute5_a_mute_during_a_switch_to_half_stops_at_once_and_comes_back_with_the_full_duplex() {
    let (w, c, _ev, t, _k) = talking().await;
    w.hush.store(true, Ordering::SeqCst);
    let t2 = t.clone();
    let d = tokio::spawn(async move { t2.set_duplex(Duplex::Half).await.map_err(|e| e.name) });
    pause(100).await;
    let _m = call(&t, true);
    pause(100).await;
    assert!(!flows(&c, &t).await, "전환을 기다리지 않고 멎는다");
    w.hush.store(false, Ordering::SeqCst);
    w.answer_late();
    assert_eq!(within(1_000, "전환", d).await.expect("일꾼"), Ok(()));
    assert_eq!(w.mutes(), Vec::<bool>::new(), "반이중에 음소거를 보내지 않는다");
    within(3_000, "다시 전이중", t.set_duplex(Duplex::Full)).await.expect("전이중");
    pause(100).await;
    assert_eq!((flows(&c, &t).await, w.mutes()), (false, vec![true]), "앱의 음소거가 남아 다시 막고 다시 알린다");
}

#[tokio::test]
async fn mute6_a_muted_track_is_still_muted_after_a_round_trip_through_half() {
    let (w, c, _ev, t, _k) = talking().await;
    muted_and_answered(&w, &t).await;
    within(3_000, "반이중", t.set_duplex(Duplex::Half)).await.expect("반이중");
    within(3_000, "다시 전이중", t.set_duplex(Duplex::Full)).await.expect("전이중");
    pause(100).await;
    assert_eq!((flows(&c, &t).await, w.mutes()), (false, vec![true, true]), "음소거해 둔 사람이 회의로 돌아와도 음소거다 · 서버는 전환 뒤 풀림으로 시작하니 다시 알린다");
    within(3_000, "풀기", t.set_muted(false)).await.expect("풀기");
    assert_eq!((flows(&c, &t).await, w.mutes()), (true, vec![true, true, false]));
}

#[tokio::test]
async fn mute6b_a_round_trip_through_half_without_a_mute_keeps_the_sound() {
    let (w, c, _ev, t, _k) = talking().await;
    within(3_000, "반이중", t.set_duplex(Duplex::Half)).await.expect("반이중");
    within(3_000, "다시 전이중", t.set_duplex(Duplex::Full)).await.expect("전이중");
    pause(100).await;
    assert_eq!((flows(&c, &t).await, w.mutes()), (true, vec![]), "대조군");
}

#[tokio::test]
async fn mute3b_an_unmute_answered_after_a_resume_opens_and_no_stale_mute_follows() {
    let (w, c, mut ev, t, _k) = talking().await;
    muted_and_answered(&w, &t).await;
    w.hush.store(true, Ordering::SeqCst);
    let mut u = call(&t, false);
    assert_eq!(soon(&mut u).await, None, "판정 불가 — 풀기가 답을 기다린다");
    w.cut();
    w.hush.store(false, Ordering::SeqCst);
    until(&mut ev, 20, "같은 세션으로 다시 붙는다", |e| session(e, SessionState::Active)).await;
    let r = within(3_000, "풀기가 끝난다", u).await.expect("일꾼");
    pause(200).await;
    assert_eq!((r, flows(&c, &t).await, w.mutes().last().copied()), (Ok(()), true, Some(false)), "열렸으면 서버도 풀림으로 안다");
}

type Ending = Result<(), String>;

fn named(e: crate::Error) -> String {
    format!("{}:{}", e.category.as_str(), e.name)
}

async fn settled(h: tokio::task::JoinHandle<Ending>) -> Option<Ending> {
    tokio::time::timeout(Duration::from_secs(2), h).await.ok().map(|r| r.expect("일꾼"))
}

async fn published(c: &Client) -> usize {
    c.snapshot().await.map_or(0, |s| s.rooms.iter().map(|r| r.published.len()).sum())
}

async fn cut_off(how: &str, w: &World, c: &Client, ev: &mut Events) {
    match how {
        "expire" => {
            until(ev, 45, "연:RULE-TRN-REQ-ABANDON 기한을 넘기면 끊는다", |e| session(e, SessionState::Resuming)).await;
            w.free();
            until(ev, 20, "같은 세션으로 다시 붙는다", |e| session(e, SessionState::Active)).await;
        }
        "new" => {
            w.revoke_session();
            w.free();
            until(ev, 20, "새 세션", |e| matches!(e, Event::Rebuilt).then_some(())).await;
            pause(crate::generated::sdk_defaults::MASS_JITTER_MS as u64).await;
        }
        "kick" => w.kick("r1"),
        "leave" => {
            let a = c.clone();
            let l = tokio::spawn(async move { a.leave("r1").await });
            pause(200).await;
            w.free();
            w.answer_late();
            within(3_000, "퇴장", l).await.expect("일꾼").expect("퇴장");
        }
        "lost" => {
            until(ev, 90, "DEV-LINK-GIVE-UP 미디어 연결을 포기한다", |e| link(e, LinkState::Lost)).await;
        }
        "close" => {
            within(3_000, "닫기", c.close()).await;
        }
        _ => w.free(),
    }
    pause(1_000).await;
}

async fn publish_cut_by(how: &'static str, want: &str, removes: &[&str]) {
    let (base, w) = hub().await;
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    enter(&c, "r1").await;
    w.hold(Op::PublishTracks);
    w.keep.store(how == "expire", Ordering::SeqCst);
    let a = c.clone();
    let p = tokio::spawn(async move { a.publish("r1", voice()).await.map(|_| ()).map_err(named) });
    pause(300).await;
    assert_eq!(w.adds(), 1, "판정 불가 — 답을 기다리는 중");
    cut_off(how, &w, &c, &mut ev).await;
    assert_eq!((settled(p).await, published(&c).await), (Some(Err(want.into())), 0), "{how}");
    assert_eq!(w.removes(), removes, "{how} · 서버에 남긴 발행");
    if how != "close" && how != "new" {
        cut_off("new", &w, &c, &mut ev).await;
    }
    assert_eq!((w.adds(), published(&c).await), (1, 0), "SD-EFFECT-PUB-APP-PUBLISH-FAILED② · {how} · 연:RULE-PUB-ONE-ROLLBACK 스스로 다시 켜지 않는다");
}

#[tokio::test]
async fn ends_a_publish_out_of_time_and_the_leftover_is_removed() {
    publish_cut_by("expire", "closed:REQ_EXPIRED", &["r1:T-1"]).await;
}

#[tokio::test]
async fn ends_a_publish_with_the_name_of_what_happened() {
    for (how, want) in [("new", "closed:TRANSPORT"), ("kick", "state:STATE_NO_SPEAKING_ROOM"), ("leave", "state:STATE_NO_SPEAKING_ROOM"), ("close", "closed:CLOSED")] {
        publish_cut_by(how, want, &[]).await;
    }
}

async fn duplex_cut_by(how: &'static str, want: &str, left: usize) {
    let (w, c, mut ev, t, _k) = talking().await;
    if how == "lost" {
        w.suspect("sfu-1");
        within(90_000, "포기하기 직전까지", async {
            while w.sent(Op::IceRestart).len() < 10 {
                pause(100).await;
            }
        })
        .await;
    }
    w.hush.store(true, Ordering::SeqCst);
    let d = tokio::spawn({
        let t = t.clone();
        async move { t.set_duplex(Duplex::Half).await.map_err(named) }
    });
    pause(200).await;
    cut_off(how, &w, &c, &mut ev).await;
    assert_eq!((settled(d).await, published(&c).await), (Some(Err(want.into())), left), "{how}");
}

#[tokio::test]
async fn ends_a_switch_out_of_time() {
    duplex_cut_by("expire", "closed:REQ_EXPIRED", 1).await;
}

#[tokio::test]
async fn ends_a_switch_when_the_media_link_is_given_up() {
    duplex_cut_by("lost", "closed:LINK_LOST", 0).await;
}

#[tokio::test]
async fn ends_a_switch_with_the_name_of_what_happened() {
    duplex_cut_by("new", "closed:TRANSPORT", 1).await;
    duplex_cut_by("close", "closed:CLOSED", 0).await;
}

async fn switch_ends_with_its_room(two: bool, how: &'static str, want: Ending, ends: &[&str]) {
    let (w, c, mut ev, t, _k) = talking().await;
    if two {
        enter(&c, "r2").await;
    }
    w.hush.store(true, Ordering::SeqCst);
    w.hold(Op::RoomLeave);
    let d = tokio::spawn({
        let t = t.clone();
        async move { t.set_duplex(Duplex::Half).await.map_err(named) }
    });
    pause(200).await;
    if how.starts_with("leave") {
        let a = c.clone();
        tokio::spawn(async move { a.leave("r1").await });
    } else {
        w.kick("r1");
    }
    pause(500).await;
    if how.ends_with("new") {
        w.keep.store(false, Ordering::SeqCst);
        w.revoke_session();
        pause(500).await;
    }
    w.refuse_set.store(how.ends_with("refused"), Ordering::SeqCst);
    w.free();
    w.answer_late();
    let mut got = Vec::new();
    let end = tokio::time::Instant::now() + Duration::from_millis(crate::generated::sdk_defaults::MASS_JITTER_MS as u64 + 500);
    while let Ok(Some(e)) = tokio::time::timeout_at(end, ev.next()).await {
        got.extend(ended(&e));
    }
    assert_eq!((settled(d).await, got.iter().map(String::as_str).collect::<Vec<_>>()), (Some(want), ends.to_vec()), "SD-ENTRY-PUB-DROP-SERVER③ {how} · 다른 방 {two}");
}

#[tokio::test]
async fn ends_a_switch_and_its_track_once_when_the_room_goes() {
    for two in [false, true] {
        tokio::join!(
            switch_ends_with_its_room(two, "kick", Err("closed:CLOSED".into()), &["no_speaking_room"]),
            switch_ends_with_its_room(two, "kick · new", Err("closed:CLOSED".into()), &["no_speaking_room"]),
            switch_ends_with_its_room(two, "leave", Err("closed:CLOSED".into()), &["no_speaking_room"]),
            switch_ends_with_its_room(two, "leave · refused", Err("closed:CLOSED".into()), &["no_speaking_room"]),
            switch_ends_with_its_room(two, "leave · new", Err("closed:CLOSED".into()), &["no_speaking_room"]),
        );
    }
}

async fn unmute_cut_by(how: &'static str, want: &str) {
    let (w, c, mut ev, t, _k) = talking().await;
    muted_and_answered(&w, &t).await;
    w.hush.store(true, Ordering::SeqCst);
    let u = tokio::spawn({
        let t = t.clone();
        async move { t.set_muted(false).await.map_err(named) }
    });
    pause(200).await;
    cut_off(how, &w, &c, &mut ev).await;
    assert_eq!(settled(u).await, Some(Err(want.into())), "{how}");
}

#[tokio::test]
async fn ends_an_unmute_with_the_name_of_what_happened() {
    tokio::join!(unmute_cut_by("expire", "closed:REQ_EXPIRED"), unmute_cut_by("new", "closed:TRANSPORT"), unmute_cut_by("close", "closed:CLOSED"));
}

async fn speaking_cut_by(how: &'static str, want: &str) {
    let (base, w) = hub().await;
    w.keep.store(false, Ordering::SeqCst);
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    enter(&c, "r1").await;
    w.hold(Op::Affiliation);
    let a = c.clone();
    let s = tokio::spawn(async move { a.set_speaking_room("r1").await.map_err(named) });
    pause(200).await;
    cut_off(how, &w, &c, &mut ev).await;
    assert_eq!(settled(s).await, Some(Err(want.into())), "{how}");
}

#[tokio::test]
async fn ends_a_speaking_room_change_with_the_name_of_what_happened() {
    tokio::join!(speaking_cut_by("expire", "closed:REQ_EXPIRED"), speaking_cut_by("new", "closed:TRANSPORT"), speaking_cut_by("close", "closed:CLOSED"));
}

#[tokio::test]
async fn ends_the_track_of_the_only_room_on_a_kick_or_when_the_room_is_gone_after_a_cut() {
    for (how, two) in [("kick", false), ("kick", true), ("gone", false), ("gone", true)] {
        let (w, c, mut ev, _t, _k) = talking().await;
        if two {
            enter(&c, "r2").await;
        }
        if how == "kick" {
            w.kick("r1");
        } else {
            w.keep.store(false, Ordering::SeqCst);
            w.inside.lock().expect("방").remove("r1");
            w.cut();
        }
        assert_eq!(until(&mut ev, 20, "끝을 알린다", ended).await, "no_speaking_room", "{how} · 다른 방 {two}");
        assert_eq!(published(&c).await, 0, "{how} · 다른 방 {two}");
    }
}

#[tokio::test]
async fn ends_a_revoked_track_for_good() {
    let (w, c, mut ev, _t, _k) = talking().await;
    within(3_000, "발언 방", c.set_speaking_room("r1")).await.expect("발언 방");
    for action in ["add", "remove"] {
        let b = w.listing(action, "r1");
        w.push(Op::TrackEvent, &b);
    }
    assert_eq!(until(&mut ev, 3, "회수", ended).await, "revoked");
    cut_off("new", &w, &c, &mut ev).await;
    assert_eq!((w.adds(), published(&c).await), (1, 0), "연:RULE-PUB-ONE-ROLLBACK 회수된 트랙을 재구축이 다시 켜지 않는다");
}

#[tokio::test]
async fn ends_an_unpublish_out_of_time_by_asking_again_once() {
    let (w, c, mut ev, t, _k) = talking().await;
    w.stuck.store(true, Ordering::SeqCst);
    Arc::try_unwrap(t).ok().expect("하나").unpublish();
    pause(200).await;
    assert_eq!(w.removes(), ["r1:T-1"]);
    cut_off("expire", &w, &c, &mut ev).await;
    assert_eq!((w.removes(), published(&c).await), (vec!["r1:T-1".to_string(), "r1:T-1".into()], 0), "연:RULE-TRN-REQ-ABANDON 끄기는 다시 보낸다");
}

#[tokio::test]
async fn ends_nothing_that_is_still_waited_for_after_a_resume() {
    let (base, w) = hub().await;
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    enter(&c, "r1").await;
    w.hold(Op::PublishTracks);
    w.keep.store(true, Ordering::SeqCst);
    let a = c.clone();
    let p: tokio::task::JoinHandle<Ending> = tokio::spawn(async move {
        let t = a.publish("r1", voice()).await.map_err(named)?;
        pause(3_000).await;
        drop(t);
        Ok(())
    });
    pause(200).await;
    w.cut();
    until(&mut ev, 20, "같은 세션으로 다시 붙는다", |e| session(e, SessionState::Active)).await;
    pause(300).await;
    assert_eq!((w.removes(), p.is_finished()), (vec![], false), "연:RULE-TRN-REQ-ABANDON 답을 기다리는 add 는 지우지 않는다");
    w.free();
    w.answer_late();
    pause(300).await;
    assert_eq!((w.removes(), published(&c).await), (vec![], 1));
    assert_eq!(within(5_000, "발행", p).await.expect("일꾼"), Ok(()));
}

#[tokio::test]
async fn ends_the_old_server_copy_of_a_publish_that_moved_while_waiting() {
    for refused in [false, true] {
        let (base, w) = hub().await;
        w.fresh.store(true, Ordering::SeqCst);
        w.refuse_far.store(refused, Ordering::SeqCst);
        let ((c, _ev, _m, _f), _calls) = opened(&base).await;
        enter(&c, "r1").await;
        enter(&c, "far").await;
        within(3_000, "발언 방", c.set_speaking_room("r1")).await.expect("발언 방");
        w.hold(Op::PublishTracks);
        w.hold(Op::Affiliation);
        let a = c.clone();
        let p = tokio::spawn(async move { a.publish("r1", voice()).await.map(|t| t.track_id.clone()).map_err(named) });
        pause(200).await;
        let b = c.clone();
        let m = tokio::spawn(async move { b.set_speaking_room("far").await.map_err(named) });
        pause(200).await;
        w.free();
        w.answer_late();
        let moved = settled(m).await.map(|r| r.is_ok());
        let got = within(3_000, "발행", p).await.expect("일꾼");
        pause(300).await;
        let to: Vec<Value> = w.sent(Op::PublishTracks).iter().filter(|b| b["action"] == "add").map(|b| b["room_id"].clone()).collect();
        assert_eq!((moved, w.removes(), to), (Some(!refused), vec!["r1:T-1".to_string()], vec![json!("r1"), json!(if refused { "r1" } else { "far" })]), "연:RULE-PUB-REMOVE-FORM 옮기기 거절 {refused}");
        assert_eq!((got, published(&c).await), (Ok("T-2".into()), 1), "SD-ENTRY-PUB-PUB-RES② 새로 올린 발행은 지우지 않는다");
    }
}

async fn back(w: &World, ev: &mut Events, pub_rooms: &[&str]) {
    w.down.lock().expect("먹통").clear();
    w.pub_rooms.lock().expect("발언 방 목록").replace(pub_rooms.iter().map(|r| (*r).to_string()).collect());
    let n = w.sockets();
    w.cut();
    until(ev, 5, "끊김", |e| session(e, SessionState::Resuming)).await;
    until(ev, 10, "다시 붙는다", |e| session(e, SessionState::Active)).await;
    pause(300).await;
    assert_eq!(w.sockets(), n + 1, "판정 불가 — 한 번 다시 붙었다");
}

fn last_sock(w: &World, op: Op) -> Vec<Value> {
    w.socks.lock().expect("기록").last().into_iter().flatten().filter(|(o, _)| *o == op.as_u16()).map(|(_, b)| b.clone()).collect()
}

#[tokio::test]
async fn setfail_a_lost_speaking_room_change_is_undone_on_the_server_after_a_resume() {
    let (base, w) = hub().await;
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    for r in ["r1", "r2", "far"] {
        enter(&c, r).await;
    }
    within(3_000, "발언 방", c.set_speaking_room("r1")).await.expect("발언 방");
    w.down.lock().expect("먹통").insert(Op::Affiliation.as_u16());
    let r = within(3_000, "전환", c.set_speaking_room("r2")).await.map_err(named);
    assert_eq!((r, c.snapshot().await.expect("지금 값").speaking_room.as_deref()), (Err("transport:SFU_ERROR".into()), Some("r1")), "SDK:RULE-API-SET-FAIL 앱에 실패 · 이전 방");
    back(&w, &mut ev, &["r2", "far"]).await;
    let sent: BTreeSet<(Option<String>, Option<String>)> = last_sock(&w, Op::Affiliation).iter().map(|b| (b["pub_select"].as_str().map(str::to_string), b["pub_deselect"].as_str().map(str::to_string))).collect();
    assert_eq!(sent, [(Some("r1".to_string()), None), (None, Some("far".to_string()))].into(), "AFF.C.PUB.resume_again · AFF.C.any.resume_stray");
    assert_eq!(c.snapshot().await.expect("지금 값").speaking_room.as_deref(), Some("r1"), "RULE-SES-RESUME-APP-VALUE");
}

#[tokio::test]
async fn setfail_a_lost_switch_to_half_is_undone_on_the_server_after_a_resume() {
    let (w, c, mut ev, t, _k) = talking().await;
    w.down.lock().expect("먹통").insert(Op::TrackSet.as_u16());
    assert_eq!(within(3_000, "전환", t.set_duplex(Duplex::Half)).await.map_err(named), Err("transport:SFU_ERROR".into()), "SDK:RULE-API-SET-FAIL");
    w.listed_half.store(true, Ordering::SeqCst);
    back(&w, &mut ev, &[]).await;
    let sent: Vec<Value> = last_sock(&w, Op::TrackSet).iter().filter(|b| !b["duplex"].is_null()).map(|b| b["duplex"].clone()).collect();
    assert_eq!(sent, vec![json!("full")], "PUB.C.any.resume_set_again");
    assert!(flows(&c, &t).await, "단말은 전이중 그대로다");
}

#[tokio::test]
async fn setfail_leaving_ends_at_once_and_the_failure_is_not_told() {
    let (base, w) = hub().await;
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    enter(&c, "r1").await;
    w.hold(Op::RoomLeave);
    within(500, "DEV-ROOM-LEAVE-AT-ONCE", c.leave("r1")).await.expect("퇴장");
    assert_eq!(c.snapshot().await.expect("지금 값").rooms.len(), 0, "방 핸들이 없다");
    w.down.lock().expect("먹통").insert(Op::RoomLeave.as_u16());
    w.free();
    w.answer_late();
    let mut errs = 0;
    let end = tokio::time::Instant::now() + Duration::from_millis(500);
    while let Ok(Some(e)) = tokio::time::timeout_at(end, ev.next()).await {
        errs += usize::from(matches!(e, Event::Error { .. }));
    }
    assert_eq!((errs, w.sent(Op::RoomLeave).len()), (0, 1), "RULE-ROOM-ON-LEAVE-FAIL");
    back(&w, &mut ev, &["r1"]).await;
    assert_eq!((last_sock(&w, Op::RoomLeave).len(), last_sock(&w, Op::Affiliation).len()), (1, 0), "ROOM.C.NONE.resume_orphan");
}

#[tokio::test]
async fn setfail_a_lost_layer_goes_back_to_what_it_was() {
    let (base, w) = hub().await;
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    enter(&c, "show").await;
    let layer = |paused, priority| crate::Layer { paused, priority, ..Default::default() };
    within(3_000, "우선순위", c.set_layer("V-1", layer(None, Some(9)))).await.expect("받음");
    w.down.lock().expect("먹통").insert(Op::SubscribeLayer.as_u16());
    assert_eq!(within(3_000, "멈춤", c.set_layer("V-1", layer(Some(true), None))).await.map_err(named), Err("transport:SFU_ERROR".into()), "SDK:RULE-API-SET-FAIL");
    back(&w, &mut ev, &[]).await;
    let sent: Vec<(Value, Value)> = last_sock(&w, Op::SubscribeLayer).iter().map(|b| (b["targets"][0]["paused"].clone(), b["targets"][0]["priority"].clone())).collect();
    assert_eq!(sent, vec![(json!(false), json!(9))], "RULE-TRN-REQ-ABANDON SUBSCRIBE_LAYER");
}

#[tokio::test]
async fn setfail_two_lost_layers_go_back_to_the_first_value() {
    let (base, w) = hub().await;
    let ((c, mut ev, _m, _f), _calls) = opened(&base).await;
    enter(&c, "show").await;
    let ask = |priority| {
        let c = c.clone();
        tokio::spawn(async move { c.set_layer("V-1", crate::Layer { priority: Some(priority), ..Default::default() }).await.map_err(named) })
    };
    within(3_000, "우선순위", ask(9)).await.expect("일꾼").expect("받음");
    w.hold(Op::SubscribeLayer);
    let a = ask(10);
    pause(100).await;
    let b = ask(11);
    pause(100).await;
    assert_eq!(w.unanswered.lock().expect("안 한 답").len(), 1, "판정 불가 — 뒤의 것은 앞의 답 뒤에 나간다");
    w.down.lock().expect("먹통").insert(Op::SubscribeLayer.as_u16());
    w.free();
    w.answer_late();
    let lost = Err("transport:SFU_ERROR".to_string());
    assert_eq!((within(3_000, "앞", a).await.expect("일꾼"), within(3_000, "뒤", b).await.expect("일꾼")), (lost.clone(), lost));
    back(&w, &mut ev, &[]).await;
    let sent: Vec<Value> = last_sock(&w, Op::SubscribeLayer).iter().map(|b| b["targets"][0]["priority"].clone()).collect();
    assert_eq!(sent, vec![json!(9)]);
}

async fn half_in_r1() -> (Arc<World>, Client, Events, Arc<crate::LocalTrack>, (Media, Frames)) {
    let (w, c, ev, t, k) = talking().await;
    enter(&c, "r2").await;
    within(3_000, "발언 방", c.set_speaking_room("r1")).await.expect("발언 방");
    within(3_000, "전환", t.set_duplex(Duplex::Half)).await.expect("무전으로");
    (w, c, ev, t, k)
}

#[tokio::test]
async fn setfail_losing_the_speaking_room_ends_a_half_track_too() {
    for how in ["kick", "leave"] {
        let (w, c, mut ev, _t, _k) = half_in_r1().await;
        if how == "kick" { w.kick("r1") } else { within(3_000, "퇴장", c.leave("r1")).await.expect("퇴장") }
        assert_eq!(until(&mut ev, 3, "연:RULE-AFF-NO-ROOM 무전도 끝난다", ended).await, "no_speaking_room", "{how}");
        assert_eq!(published(&c).await, 0, "PUB.C.any.room_gone {how}");
    }
}

#[tokio::test]
async fn setfail_a_half_track_moved_to_another_room_outlives_the_old_one() {
    let (w, c, mut ev, _t, _k) = half_in_r1().await;
    within(3_000, "발언 방", c.set_speaking_room("r2")).await.expect("발언 방");
    w.kick("r1");
    pause(300).await;
    assert_eq!(published(&c).await, 1, "RULE-AFF-SWITCH-TRACKS 옮겨 간 발행은 옛 방과 상관없다");
    w.kick("r2");
    assert_eq!(until(&mut ev, 3, "옮긴 방을 잃으면 끝난다", ended).await, "no_speaking_room");
}

async fn in_rooms(rooms: &[&str]) -> (Arc<World>, Client, Events, (Media, Frames)) {
    let (base, w) = hub().await;
    let ((c, ev, m, f), _calls) = opened(&base).await;
    for r in rooms {
        enter(&c, r).await;
    }
    within(3_000, "발언 방", c.set_speaking_room("r1")).await.expect("발언 방");
    (w, c, ev, (m, f))
}

fn busy<T>(r: Result<T, crate::Error>) -> Option<(String, String)> {
    r.err().map(|e| (named(e.clone()), e.details.as_ref().and_then(|d| d["room"].as_str()).unwrap_or("").to_string()))
}

fn busy_in(room: &str) -> Option<(String, String)> {
    Some(("state:STATE_SPEAKING_ROOM_BUSY".into(), room.into()))
}

async fn speaking(c: &Client) -> Option<String> {
    c.snapshot().await.expect("지금 값").speaking_room
}

async fn phase(c: &Client, room: &str) -> String {
    c.snapshot().await.expect("지금 값").rooms.into_iter().find(|r| r.room == room).map(|r| r.ptt.state).unwrap_or_default()
}

#[tokio::test]
async fn press1_a_turn_under_way_keeps_the_speaking_room_until_it_is_released() {
    for to in ["r2", "far"] {
        let (w, c, _ev, _k) = in_rooms(&["r1", "r2", "far"]).await;
        c.ptt_press("r1", 0).await.expect("누름");
        let asked = w.sent(Op::Affiliation).len();
        assert_eq!(busy(within(1_000, "그 자리에서 답한다", c.set_speaking_room(to)).await), busy_in("r1"), "SDK:RULE-FLR-ROOM-SWITCH 고르기 · {to}");
        assert_eq!(busy(c.ptt_press(to, 0).await), busy_in("r1"), "SDK:RULE-FLR-ROOM-SWITCH 누름 · {to}");
        assert_eq!((speaking(&c).await.as_deref(), phase(&c, "r1").await.as_str(), phase(&c, to).await.as_str(), w.sent(Op::Affiliation).len()), (Some("r1"), "PREQ", "NOPERM", asked), "진행 중이던 방은 그대로다 · {to}");
        c.ptt_press("r1", 0).await.expect("같은 방은 막지 않는다");
        c.ptt_release("r1").await.expect("놓음");
        within(3_000, "놓은 뒤", c.set_speaking_room(to)).await.expect("놓은 뒤에는 옮긴다");
        assert_eq!(speaking(&c).await.as_deref(), Some(to));
    }
}

#[tokio::test]
async fn press2_of_many_rooms_chosen_at_once_the_first_one_wins() {
    let (w, c, _ev, _k) = in_rooms(&["r1", "r2", "r3", "far"]).await;
    let before = w.sent(Op::Affiliation).len();
    w.hold(Op::Affiliation);
    let go = |to: &'static str| {
        let a = c.clone();
        tokio::spawn(async move { a.set_speaking_room(to).await })
    };
    let first = go("r2");
    pause(100).await;
    let again = go("r2");
    for to in ["far", "r3"] {
        assert_eq!(busy(within(1_000, "그 자리에서 답한다", c.set_speaking_room(to)).await), busy_in("r2"), "갈 방이 아니면 거절 · {to}");
    }
    assert_eq!(busy(c.ptt_press("r1", 0).await), busy_in("r2"), "떠나는 방의 누름도 거절");
    assert!(!again.is_finished(), "갈 방이면 그 전환을 이어 쓴다");
    w.free();
    *w.speaking.lock().expect("발언 방") = Some("r2".into());
    w.answer_late();
    assert!(within(3_000, "첫 고르기", first).await.expect("일").is_ok());
    assert!(within(3_000, "같은 방 고르기", again).await.expect("일").is_ok());
    assert_eq!((speaking(&c).await.as_deref(), w.sent(Op::Affiliation).len() - before), (Some("r2"), 1), "전환 요청은 하나");
}

#[tokio::test]
async fn press3_a_choice_made_while_the_old_room_is_taken_back_is_carried_out() {
    let (w, c, _ev, _k) = in_rooms(&["r1", "r2", "far"]).await;
    w.refuse_far.store(true, Ordering::SeqCst);
    w.hold(Op::Affiliation);
    let go = |to: &'static str| {
        let a = c.clone();
        tokio::spawn(async move { a.set_speaking_room(to).await })
    };
    let reply = |pub_room: Option<&str>| {
        *w.speaking.lock().expect("발언 방") = pub_room.map(str::to_string);
        w.answer_late();
    };
    let lost = go("far");
    pause(100).await;
    reply(None);
    pause(100).await;
    reply(None);
    assert!(within(1_000, "연:AFF.C.PUB.switch_back 거절을 알린다", lost).await.expect("일").is_err());
    let next = go("r2");
    pause(100).await;
    reply(Some("r1"));
    pause(100).await;
    assert!(!next.is_finished(), "옮기지 않았는데 됐다고 하지 않는다");
    assert_eq!(w.sent(Op::Affiliation).last().map(|b| b["pub_select"].clone()), Some(json!("r2")), "되돌림이 끝나면 낸다");
    reply(Some("r2"));
    assert!(within(1_000, "옮김", next).await.expect("일").is_ok());
    assert_eq!(speaking(&c).await.as_deref(), Some("r2"));
}

#[tokio::test]
async fn press4_entering_to_talk_while_another_room_talks_enters_and_says_why_it_does_not_speak() {
    let (w, c, mut ev, _k) = in_rooms(&["r1"]).await;
    c.ptt_press("r1", 0).await.expect("누름");
    within(3_000, "입장은 된다", c.join_speaking("far")).await.expect("입장");
    let told = until(&mut ev, 2, "전환만 실패했다고 알린다", |e| if let Event::Error { room: Some(r), error } = e { Some((r.clone(), busy(Err::<(), _>(error.clone())))) } else { None }).await;
    assert_eq!((told, speaking(&c).await.as_deref()), (("far".to_string(), busy_in("r1")), Some("r1")));
    assert_eq!(w.sent(Op::RoomJoin).last().map(|b| b["select"].as_bool().unwrap_or(false)), Some(false));
}

#[tokio::test]
async fn press5_an_entry_to_talk_asked_before_the_session_stands_does_not_lock_the_speaking_room() {
    for how in ["beside another entry", "two to talk", "refused offline"] {
        let (base, w) = hub().await;
        let calls = Calls::default();
        let (c, _ev, _m, _f) = Client::create(Config::new(&base, numbered(&calls, always))).expect("만듦");
        if how == "refused offline" {
            assert!(within(1_000, "접속 전", c.join_speaking("r1")).await.is_err(), "접속 전에는 거절한다");
            within(3_000, "접속", c.connect()).await.expect("접속");
            let _ = within(3_000, "입장", c.join_speaking("r1")).await;
        } else {
            w.hold(Op::Bind);
            let a = c.clone();
            let on = tokio::spawn(async move { a.connect().await });
            pause(200).await;
            let (b, d) = (c.clone(), c.clone());
            let other = tokio::spawn(async move { if how == "two to talk" { b.join_speaking("r2").await } else { b.join("r2").await } });
            pause(50).await;
            let talk = tokio::spawn(async move { d.join_speaking("r1").await });
            pause(50).await;
            w.free();
            w.answer_late();
            within(3_000, "접속", on).await.expect("일").expect("접속");
            within(3_000, "다른 입장", other).await.expect("일").expect("다른 입장");
            within(3_000, "말하려는 입장", talk).await.expect("일").expect("말하려는 입장");
        }
        pause(200).await;
        let asks: Vec<(String, bool)> = w.sent(Op::RoomJoin).iter().map(|b| (b["room_id"].as_str().unwrap_or("").to_string(), b["select"].as_bool().unwrap_or(false))).collect();
        assert_eq!(asks.iter().filter(|(_, s)| *s).map(|(r, _)| r.as_str()).collect::<Vec<_>>(), vec![if how == "two to talk" { "r2" } else { "r1" }], "연:RULE-ROOM-JOIN-START 2 먼저 말하려던 방이 select:true 로 든다 · {how} · {asks:?}");
        enter(&c, "r3").await;
        assert_eq!(busy(within(3_000, "고르기가 끝난다", c.set_speaking_room("r3")).await), None, "{how}");
        assert_eq!(speaking(&c).await.as_deref(), Some("r3"), "{how}");
    }
}
