// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-SUB-READY-GATE · 연:RULE-SUB-TGATE · 운영:RULE-LOG-KEYS · model: claude-opus-5-5
//! 1층 동작 — `READY` 없는 줄의 T-gate 는 제어 런타임의 주기 작업이 시한 뒤 한 주기 안에 스스로 푼다 · 시한은 단조 시계로 잰다(벽시계가 뒤로 가거나 멈춰도 늦지 않는다 — context 202612/20261210c 「15개 묶음」 C4).

mod support;

use std::time::{Duration, Instant};

use oxsfud::fwd::row_gate;
use oxsfud::ops;
use oxsfud::ops::timers::LIVENESS_MS;
use oxsfud::sub::T_GATE_MS;
use oxsig::msg::{Duplex, Kind};

use support::*;

#[test]
fn the_control_runtime_releases_a_t_gate_on_its_own_within_one_tick() {
    let r = room(&tag("tgt"));
    let v = subscriber(&tag("tgt-v"));
    enter(&v.p, &r);
    let p = subscriber(&tag("tgt-p"));
    enter(&p.p, &r);
    let (sv, _) = published(&p.p, &r.id, Kind::Video, Duplex::Full);
    list(&sv, true);
    ops::media::resync_peer(&v.p, false);
    let rv = row_of(&v.t, Kind::Video, &sv.track_id);
    assert_eq!(row_gate(&sv, &rv), Some("row_gate"), "stand check — before READY the video row is shut");
    let opened = Instant::now();
    let limit = Duration::from_millis(T_GATE_MS + LIVENESS_MS + 500);
    let took = drive(async {
        ops::timers::start();
        while row_gate(&sv, &rv).is_some() && opened.elapsed() < limit * 2 {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        opened.elapsed()
    });
    assert!(
        row_gate(&sv, &rv).is_none() && took <= limit,
        "정:IMPL-SUB-READY-GATE 연:RULE-SUB-TGATE — the T-gate is released by the timer within T-gate + one tick, whatever the wall clock does: took {took:?} · limit {limit:?}"
    );
}
