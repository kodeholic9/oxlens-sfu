// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-CONC-SIX · 정:RULE-LINK-PAIR-LIVENESS · 정:RULE-FWD-MEDIA-WORKERS · model: claude-opus-5-5
//! 1층 동작 — 나가는 패킷마다 묻는 「보낼 경로가 살아 있나」는 락을 잡지 않는다: 수신 스레드가 STUN 마다 쓰는 쌍 목록을 다른 스레드가 쥐고 있어도 송신 판정이 곧바로 돌아온다 · 판정은 지금 경로 쌍의 마지막 확인 시각을 따른다(context 202612/20261210c 수리 M8 — U5-5).

use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use oxsfud::link::{PathKey, Role, Transport, UDP_PAIR_EXPIRE_MS};

#[test]
fn the_send_check_does_not_wait_for_the_pair_list() {
    let tr: Arc<Transport> = Transport::new(1, "spn", "", Role::Both, 0, false);
    let key = PathKey::Udp("127.0.0.1:9".parse().expect("addr"));
    let now = 1_000_000u64;
    tr.touch_pair(key, now);
    tr.set_path(key);
    assert_eq!(tr.send_ok(now, |_| false), Some(key), "stand check — the path is alive");
    let held = tr.pairs.lock().expect("pairs");
    let (tx, rx) = mpsc::channel();
    let t2 = tr.clone();
    std::thread::spawn(move || {
        let _ = tx.send(t2.send_ok(now, |_| false));
    });
    let got = rx.recv_timeout(Duration::from_millis(300));
    drop(held);
    assert_eq!(got, Ok(Some(key)), "정:RULE-CONC-SIX 1 「핫패스는 락을 잡지 않는다」 — the per-packet send check returns while the receive thread holds the pair list");
}

#[test]
fn the_path_lives_by_the_checks_on_the_path_pair_only() {
    let tr: Arc<Transport> = Transport::new(2, "spn2", "", Role::Both, 0, false);
    let a = PathKey::Udp("127.0.0.1:9".parse().expect("addr"));
    let b = PathKey::Udp("127.0.0.1:10".parse().expect("addr"));
    tr.touch_pair(a, 1_000);
    tr.touch_pair(b, 1_000);
    tr.set_path(a);
    tr.touch_pair(b, 40_000);
    assert_eq!(tr.send_ok(1_000 + UDP_PAIR_EXPIRE_MS + 1, |_| false), None, "정:RULE-LINK-PAIR-LIVENESS a check on another pair does not keep the path alive");
    tr.touch_pair(a, 40_000);
    assert_eq!(tr.send_ok(40_001, |_| false), Some(a), "정:RULE-LINK-PAIR-LIVENESS a check on the path pair revives it");
    tr.set_path(b);
    assert_eq!(tr.send_ok(40_000 + UDP_PAIR_EXPIRE_MS, |_| false), Some(b), "정:RULE-LINK-PAIR-LIVENESS a newly nominated path carries its pair's last check");
    assert_eq!(tr.send_ok(40_000 + UDP_PAIR_EXPIRE_MS + 1, |_| false), None, "정:RULE-LINK-PAIR-LIVENESS and expires 30s after it");
}
