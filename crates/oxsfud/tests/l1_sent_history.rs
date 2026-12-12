// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-CONC-PERF-AXES · 정:RULE-SIM-TICK · model: claude-opus-5-5
//! 1층 동작 — 구독 전송로의 보낸 이력(TWCC 일련번호 · 시각 · 크기)은 그것을 읽는 v2 대역 추정에서만 쌓는다: 기본 정책(`auto_layer = off`)에서는 몇 패킷을 보내도 이력이 비어 있다(context 202612/20261210c 수리 M8 — U5-4).

use std::sync::Arc;

use oxsfud::link::{Role, Transport};

#[test]
fn without_v2_the_sent_history_stays_empty() {
    assert_eq!(oxsfud::sim::mode(), oxsfud::sim::Mode::Off, "stand check — the default policy runs auto_layer = off");
    let tr: Arc<Transport> = Transport::new(2, "sh", "", Role::Subscribe, 0, false);
    for i in 0..40_000u32 {
        oxsfud::rtcp::sent_twcc(&tr, i as u16, 1_200, i as u64 * 1_000, 0);
    }
    let g = tr.rtc.sent.lock().expect("sent");
    assert_eq!(
        (g.len(), g.capacity()),
        (0, 0),
        "정:RULE-CONC-PERF-AXES the sent history has no reader outside v2 — 40,000 packets leave no per-transport history (it was 1.57MB)"
    );
}
