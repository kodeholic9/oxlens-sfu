// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-FWD-MEDIA-WORKERS · model: claude-opus-5-5
//! 1층 동작 — 워커는 한 바퀴에 링마다 정해진 만큼만 꺼낸다: 수신 링이 비지 않는 포화에도 줄 명령이 한 바퀴 안에 적용된다(링 하나를 빌 때까지 꺼내면 포화가 이어지는 동안 줄 명령 · 다른 링 · tick 이 멈춘다). 미디어는 프로세스에 하나라 이 파일에는 이 시험만 둔다(context 202612/20261210c 수리 M8 — U5-3).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use oxsfud::fwd::rt::{self, Item, StartCfg};
use oxsfud::fwd::{DownRow, post_row};
use oxsfud::link::{Role, Transport};
use oxsig::msg::Kind;

fn applied_within(row: &DownRow, rev: u64, limit: Duration) -> Option<Duration> {
    let t0 = Instant::now();
    while t0.elapsed() < limit {
        if row.applied.load(Ordering::Acquire) == rev {
            return Some(t0.elapsed());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    None
}

#[test]
fn a_row_command_is_applied_while_the_receive_ring_never_empties() {
    let at = "127.0.0.1:0".parse().expect("addr");
    let m = rt::start(StartCfg { bind: at, advertised: at, tcp_port: None, workers: 1, queue_limit: rt::DEFAULT_QUEUE_PACKETS }).expect("media");
    let w = m.workers[0].clone();
    let tr = Transport::new(1, "wrb-pub", "s1", Role::Publish, 0, false);
    let sub = Transport::new(2, "wrb-sub", "s2", Role::Subscribe, 0, false);
    let row = Arc::new(DownRow::create(sub, "0".into(), Kind::Audio, false, 1_234, None, Arc::new(AtomicU64::new(0))));
    post_row(row.clone(), 1, false);
    assert!(applied_within(&row, 1, Duration::from_secs(2)).is_some(), "stand check — an idle worker applies the row command");
    let stop = Arc::new(AtomicBool::new(false));
    let refused = Arc::new(AtomicU64::new(0));
    let producers: Vec<_> = (0..4)
        .map(|_| {
            let (w, tr, stop, refused) = (w.clone(), tr.clone(), stop.clone(), refused.clone());
            std::thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    if !w.push(0, Item::In { tr: tr.clone(), data: vec![0x80; 12], at_us: common::clock::mono_us() }) {
                        refused.fetch_add(1, Ordering::Relaxed);
                    }
                }
            })
        })
        .collect();
    std::thread::sleep(Duration::from_millis(300));
    let refused_before = refused.load(Ordering::Relaxed);
    post_row(row.clone(), 2, false);
    let took = applied_within(&row, 2, Duration::from_secs(1));
    let saturated = refused.load(Ordering::Relaxed) > refused_before;
    stop.store(true, Ordering::Relaxed);
    for p in producers {
        let _ = p.join();
    }
    assert!(saturated, "stand check — the receive ring stayed full while the command waited (producers were refused)");
    assert!(
        took.is_some(),
        "정:RULE-FWD-MEDIA-WORKERS 「한 바퀴에 링마다 64 항목까지」 — the row command must be applied within a round while ring 0 never empties"
    );
}
