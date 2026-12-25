// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:RULE-SES-RES-BIND-RES · 연:DEV-SES-RESUMING-BIND-FAIL · 연:DEV-SES-FRESH-REJOIN · model: claude-opus-5-6
//! 재접속이 끝나는 길 — 가짜 hub(진짜 WebSocket) 위의 진짜 클라이언트가 다시 붙지 않고 옛 방에 들어가지 않는가.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;

use crate::generated::ws_wire::Op;
use crate::wire::frame::{self, Kind};
use crate::{Client, Config, Event, Events, SessionState};

type Seen = Arc<Mutex<Vec<Vec<u16>>>>;

async fn hub(binds: Vec<(Kind, Value)>) -> (String, Seen) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("포트");
    let base = format!("http://{}/media", l.local_addr().expect("주소"));
    let seen: Seen = Arc::default();
    let log = seen.clone();
    tokio::spawn(async move {
        while let Ok((s, _)) = l.accept().await {
            let Ok(mut ws) = tokio_tungstenite::accept_async(s).await else { continue };
            let n = {
                let mut g = log.lock().expect("기록");
                g.push(Vec::new());
                g.len() - 1
            };
            let bind = binds.get(n).cloned();
            let log = log.clone();
            tokio::spawn(async move {
                while let Some(Ok(Message::Binary(b))) = ws.next().await {
                    let f = frame::decode(&b).expect("프레임");
                    log.lock().expect("기록")[n].push(f.op);
                    if f.op == Op::Bind.as_u16()
                        && let Some((kind, body)) = &bind
                    {
                        let _ = ws.send(Message::Binary(frame::encode(*kind, f.op, f.pid, body))).await;
                    }
                    if f.op == Op::RoomJoin.as_u16() && n == 0 {
                        return;
                    }
                }
            });
        }
    });
    (base, seen)
}

fn bound(sid: &str) -> (Kind, Value) {
    (Kind::Ok, json!({ "user_id": "u1", "server_ver": 1, "heartbeat_interval": 10_000, "session_id": sid, "resume_window_ms": 60_000, "pc_mode": "1pc" }))
}

fn refused(code: u16, name: &str) -> (Kind, Value) {
    (Kind::Fail, json!({ "code": code, "name": name, "permanent": false }))
}

async fn until(ev: &mut Events, what: &str, mut hit: impl FnMut(&Event) -> bool) {
    let r = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(e) = ev.next().await {
            if hit(&e) {
                return true;
            }
        }
        false
    });
    assert!(r.await.unwrap_or(false), "{what}");
}

fn joining(c: &Client) {
    let c = c.clone();
    tokio::spawn(async move {
        let _ = c.join("r1").await;
    });
}

#[tokio::test]
async fn resuming_bind_1xxx_ends_the_session_without_backoff() {
    let (base, seen) = hub(vec![bound("S-1"), refused(1004, "VERSION_MISMATCH"), refused(1004, "VERSION_MISMATCH")]).await;
    let (c, mut ev, _media, _frames) = Client::open(Config::new(base, || std::future::ready(Ok::<_, std::io::Error>(Some("tok".to_string()))))).await.expect("접속");
    joining(&c);
    until(&mut ev, "C-proc-RULE-SES-RES-BIND-RES⑤ 1xxx 는 앱에 버그로 알린다(closed · retryable 거짓)", |e| matches!(e, Event::Closed { code: 1004, retryable: false, .. })).await;
    tokio::time::sleep(Duration::from_millis(700)).await;
    let snap = c.snapshot().await.expect("지금 값");
    assert_eq!((seen.lock().expect("기록").len(), snap.session.map(|s| s.state), snap.rooms.len()), (2, Some(SessionState::Disconnected), 0), "C-proc-RULE-SES-RES-BIND-RES⑤ 다시 붙는 소켓 0 · disconnected · 방 0");
}

#[tokio::test]
async fn app_close_while_waiting_for_a_token_forgets_the_rooms() {
    let (base, seen) = hub(vec![bound("S-1"), refused(2003, "TOKEN_EXPIRED"), bound("S-2")]).await;
    let asked = Arc::new(AtomicUsize::new(0));
    let n = asked.clone();
    let (c, _ev, _media, _frames) = Client::open(Config::new(base, move || {
        let k = n.fetch_add(1, Ordering::SeqCst) + 1;
        async move {
            if k == 2 {
                tokio::time::sleep(Duration::from_millis(300)).await;
            }
            Ok::<_, std::io::Error>(Some(format!("tok-{k}")))
        }
    }))
    .await
    .expect("접속");
    joining(&c);
    let waiting = async {
        while asked.load(Ordering::SeqCst) < 2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), waiting).await.expect("2003 이라 토큰을 다시 구한다");
    c.close().await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(seen.lock().expect("기록").len(), 2, "C-proc-RULE-SES-RES-BIND-RES⑥ 앱이 끊은 뒤에 온 토큰으로는 붙지 않는다");
    c.connect().await.expect("다시 접속");
    tokio::time::sleep(Duration::from_millis(700)).await;
    let joins = seen.lock().expect("기록")[2].iter().filter(|o| **o == Op::RoomJoin.as_u16()).count();
    assert_eq!((joins, c.snapshot().await.expect("지금 값").rooms.len()), (0, 0), "C-proc-RULE-SES-RES-BIND-RES⑥ 새 세션은 옛 방에 들어가지 않는다");
}
