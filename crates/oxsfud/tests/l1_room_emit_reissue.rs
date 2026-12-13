// author: kodeholic (powered by Claude)
// spec: v1.12 · 정:IMPL-ROOM-EMIT · 정:IMPL-SUB-TABLE · 연:RULE-ROOM-NOTIFY-VERSION-FOUR · model: claude-opus-5-5
//! 1층 제어 층 · 동작 — mid 고갈이 풀려 그 사람의 줄이 새로 서면 그것은 그 연결의 배정표 변화일 뿐이다: 그 사람의 표만 `arev` 가 한 번 오르고(그 표 하나가 `MLINE_EVENT` 로 간다) 방 `seq` 는 그대로이며 다른 사람의 표는 안 바뀐다 — 방 통지(`TRACK_EVENT`)를 내지 않는다(context 202611/20261124b 서버 규칙 갈래). 통지는 프로세스 안 라우터(듣는 주소 127.0.0.1:0)의 `ev/room` · `ev/user` 구독으로 받아 본다(202612/20261210c E1 (다)) — 버스는 프로세스에 하나라 이 파일은 시험 하나다.

mod support;

use std::sync::{Arc, OnceLock};
use std::time::Duration;

use common::envelope::Notice;
use common::keyspace::Keys;
use oxmesh::{Mesh, Subscriber};
use oxsfud::ops;
use oxsfud::r#pub::PubStream;
use oxsig::Op;
use oxsig::msg::{Duplex, Kind};
use serde_json::json;

use support::*;

const NS: &str = "l1rei";

static ROUTER: OnceLock<Mesh> = OnceLock::new();

fn router() -> &'static Mesh {
    ROUTER.get_or_init(|| {
        let s = sfu();
        drive(async {
            let mut cfg = oxmesh::Config::router("l1rei-router");
            cfg.listen = vec!["127.0.0.1:0".into()];
            let mesh = Mesh::open(cfg).await.expect("in-process router");
            let at = mesh.bound().first().expect("router bound address").to_string();
            oxsfud::bus::Bus::open(&s.node, &s.epoch, NS, &at).await.expect("sfud bus on the in-process router");
            mesh
        })
    })
}

fn notices_within(sub: &mut Subscriber, wait: Duration) -> Vec<Notice> {
    drive(async {
        let mut out = Vec::new();
        while let Ok(Some(s)) = tokio::time::timeout(wait, sub.recv()).await {
            let n: Notice = serde_json::from_slice(&s.payload).expect("notice JSON");
            if n.op != 0 && n.op != common::envelope::OP_FACT_MATERIAL {
                out.push(n);
            }
        }
        out
    })
}

fn listening(key: String, send: impl Fn()) -> Subscriber {
    let mut sub = drive(router().subscribe(&key)).expect("subscription");
    let ok = drive(async {
        for _ in 0..20 {
            send();
            if let Ok(Some(_)) = tokio::time::timeout(Duration::from_millis(200), sub.recv()).await {
                return true;
            }
        }
        false
    });
    assert!(ok, "stand check — the router-side subscription {key} stands before the stimulus");
    let _ = notices_within(&mut sub, Duration::from_millis(300));
    sub
}

fn probe() -> Notice {
    Notice { op: 0, body: json!({ "probe": true }), exclude: Vec::new(), room_id: None, sfu_id: None }
}

fn listen_user(user: &str) -> Subscriber {
    listening(Keys::new(NS).ev_user(user), || oxsfud::bus::user_notice(user, probe()))
}

fn listen_room(id: &str) -> Subscriber {
    listening(Keys::new(NS).ev_room(id), || oxsfud::bus::room_notice(id, probe()))
}

#[test]
fn a_mid_freed_from_exhaustion_moves_only_that_connections_table() {
    let _g = serial();
    router();
    let r = room(&tag("rei"));
    let (b, c, u) = (subscriber(&tag("rei-b")), subscriber(&tag("rei-c")), subscriber(&tag("rei-u")));
    for p in [&b.p, &c.p, &u.p] {
        enter(p, &r);
    }
    let limit = b.t.limit();
    let mut streams: Vec<Arc<PubStream>> = Vec::new();
    for _ in 0..limit + 2 {
        let (st, _) = published(&u.p, &r.id, Kind::Audio, Duplex::Full);
        list(&st, true);
        ops::media::announce_add(&st);
        streams.push(st);
    }
    let held: Vec<&Arc<PubStream>> = streams.iter().filter(|s| holds(&b.t, &s.track_id, &r.id)).collect();
    let waiting: Vec<&Arc<PubStream>> = streams.iter().filter(|s| remembers_unplaced(&b.t, &s.track_id)).collect();
    assert!(!held.is_empty() && !waiting.is_empty(), "stand check — b's table is exhausted: {} held · {} waiting (limit {limit})", held.len(), waiting.len());
    let (freed, next) = (held[held.len() - 1].track_id.clone(), waiting.clone());
    let (mut to_b, mut to_c, mut to_room) = (listen_user(&b.p.user), listen_user(&c.p.user), listen_room(&r.id));
    let (arev0, seq0, c_arev0) = (b.t.arev(), r.version().seq, c.t.arev());
    let c_rows0: Vec<String> = c.t.loaded().into_iter().map(|(t, _, _)| t).collect();
    let body = json!({ "room_id": r.id, "join_id": format!("j-{}", r.id), "targets": [{ "track_id": freed, "paused": true }] });
    assert!(ops::media::subscribe_layer(&ctx_of(&b.p), &body).is_ok(), "stand check — b pauses one held track");
    assert!(!holds(&b.t, &freed, &r.id), "stand check — the paused track left b's table");
    let placed: Vec<&&Arc<PubStream>> = next.iter().filter(|s| holds(&b.t, &s.track_id, &r.id)).collect();
    assert_eq!(placed.len(), 1, "S-sym-IMPL-ROOM-EMIT-2③ the freed mid is re-issued to exactly one waiting track");
    assert_eq!(b.t.arev(), arev0 + 1, "S-sym-IMPL-ROOM-EMIT-2③ C-cond-RULE-DOC-COND-INDEX-21③ that person's table moves one revision — one MLINE_EVENT (arev+1)");
    assert_eq!(r.version().seq, seq0, "S-sym-IMPL-ROOM-EMIT-2③ C-cond-RULE-DOC-COND-INDEX-21③ the room seq does not move — a re-issue is not a room delta");
    let c_rows1: Vec<String> = c.t.loaded().into_iter().map(|(t, _, _)| t).collect();
    assert_eq!((c.t.arev(), c_rows1), (c_arev0, c_rows0), "S-sym-IMPL-ROOM-EMIT-2③ nobody else's table changes");
    let got_b = notices_within(&mut to_b, WAIT);
    let ops_b: Vec<u16> = got_b.iter().map(|n| n.op).collect();
    assert_eq!(ops_b, vec![Op::MlineEvent.as_u16()], "S-sym-IMPL-ROOM-EMIT-2③ the pause resyncs that one connection — its changed table goes to that person as one MLINE_EVENT: {ops_b:?}");
    assert_eq!(
        got_b[0].body["table"]["arev"].as_u64(),
        Some(arev0 + 1),
        "S-sym-IMPL-ROOM-EMIT-2③ C-cond-RULE-DOC-COND-INDEX-21③ the MLINE_EVENT carries that person's table at arev+1: {}",
        got_b[0].body
    );
    let got_c: Vec<u16> = notices_within(&mut to_c, Duration::from_millis(300)).iter().map(|n| n.op).collect();
    assert!(got_c.is_empty(), "S-sym-IMPL-ROOM-EMIT-2③ nobody else gets a table notice: {got_c:?}");
    let got_room: Vec<u16> = notices_within(&mut to_room, Duration::from_millis(300)).iter().map(|n| n.op).collect();
    assert!(
        !got_room.contains(&Op::TrackEvent.as_u16()),
        "S-sym-IMPL-ROOM-EMIT-2③ C-cond-RULE-DOC-COND-INDEX-21③ the pause path sends no room TRACK_EVENT to the others: {got_room:?}"
    );
}
