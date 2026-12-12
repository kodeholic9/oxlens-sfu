// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-CONC-PERF-AXES · 정:RULE-SIM-TICK · model: claude-opus-5-5
//! 1층 동작 — v2 의 보낸 패킷 이력은 많아야 2¹⁵ 칸이다: 칸이 차면 빼고 넣어 그릇이 두 배로 자라지 않는다(넣고 빼면 32,768 → 65,536 칸 · 1.57MB) · 피드백 하나가 이력을 통째로 복사하지 않는다(정책이 프로세스에 하나라 v2 판은 이 파일 하나 — context 202612/20261210c 「15개 묶음」 E8 · 수리 M8 U5-4 측정을 1층으로).

mod support;

use std::sync::Arc;

use oxsfud::link::{Role, Transport};
use oxsfud::rtcp::SENT_KEEP;

use support::*;

#[test]
fn with_v2_the_sent_history_holds_at_most_two_to_the_fifteen_slots() {
    let mut p = common::policy::Policy::default();
    p.media.auto_layer = common::policy::MediaAutolayer::V2;
    p.media.bwe_mode = common::policy::MediaBwemode::Twcc;
    sfu_with(p);
    assert_eq!(oxsfud::sim::mode(), oxsfud::sim::Mode::V2, "stand check — v2");
    assert_eq!(SENT_KEEP, 1 << 15, "정:RULE-SIM-TICK 보낸 패킷 이력 — 많아야 2¹⁵ 칸");
    let tr: Arc<Transport> = Transport::new(sfu().next_id(), "v2h", "ses-v2h", Role::Subscribe, 0, false);
    for i in 0..40_000u32 {
        oxsfud::rtcp::sent_twcc(&tr, i as u16, 1_200, i as u64 * 1_000, 0);
    }
    let g = tr.rtc.sent.lock().expect("sent");
    assert_eq!(g.len(), SENT_KEEP, "stand check — 40,000 sends fill the history");
    assert!(
        g.capacity() <= SENT_KEEP,
        "정:RULE-SIM-TICK · 정:RULE-CONC-PERF-AXES — a full history drops the oldest before it pushes, so the slots stay at 2¹⁵ (capacity {} · {} B)",
        g.capacity(),
        g.capacity() * std::mem::size_of::<oxsfud::rtcp::Sent>()
    );
    assert_eq!(g.front().map(|x| x.seq), Some((40_000 - SENT_KEEP) as u16), "정:RULE-SIM-TICK the oldest slot goes first");
}
