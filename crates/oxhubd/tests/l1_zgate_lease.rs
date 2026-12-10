// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-CHAT-EXT-SUB · model: claude-opus-5-5
//! 1층 — zenoh 입구는 3rd 가 OpenSyn 에 실은 lease 를 시각 산수에 넣기 전에 판정한다: 0 · 1 h 초과는 핸드셰이크 거절(연결 태스크가 넘침으로 죽어 연결표에 유령이 남지 않게) · 그 안은 그대로 쓴다.

use std::time::Duration;

use oxhubd::hook::zgate::judge::{LEASE_MAX, Refuse, judge_lease};

#[test]
fn an_open_syn_lease_outside_the_bound_is_refused_before_any_time_arithmetic() {
    for ok in [Duration::from_millis(1), Duration::from_secs(10), LEASE_MAX] {
        assert_eq!(judge_lease(ok).ok(), Some(ok), "정:RULE-CHAT-EXT-SUB 3 — a lease within the bound is taken as is ({ok:?})");
    }
    for bad in [Duration::ZERO, LEASE_MAX + Duration::from_millis(1), Duration::from_secs(u64::MAX)] {
        let r = judge_lease(bad);
        assert!(matches!(r, Err(Refuse::Lease(_))), "정:RULE-CHAT-EXT-SUB 3 — lease {bad:?} is refused at the handshake");
        assert_eq!(r.err().map(|e| e.reason()), Some("lease out of range"));
    }
    assert!(tokio::time::Instant::now().checked_add(LEASE_MAX).is_some(), "the bound itself never overflows the connection deadline");
}
