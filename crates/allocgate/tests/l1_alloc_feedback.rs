// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-SIM-TICK · 정:RULE-CONC-PERF-AXES · model: claude-opus-5-5
//! 1층 할당 — v2 에서 TWCC 피드백 하나를 처리할 때 보낸 패킷 이력을 통째로 복사하지 않는다(맹검 U5-4 · 수리 M8 측정 41,988 B — 이력 32,768 칸 복사면 수백 KB · 정책이 프로세스에 하나라 v2 판은 이 파일 하나 · context 202612/20261210c E8).

#[path = "../../oxsfud/tests/support/mod.rs"]
mod support;

use std::sync::Arc;

use allocgate::{Counting, measure};
use oxsfud::link::{Role, Transport};
use oxsfud::rtcp::core::TwccRecv;
use oxsfud::sub::Table;
use oxsig::msg::PcMode;

use support::*;

#[global_allocator]
static A: Counting = Counting;

#[test]
fn one_v2_feedback_does_not_copy_the_sent_history() {
    let _g = serial();
    let mut p = common::policy::Policy::default();
    p.media.auto_layer = common::policy::MediaAutolayer::V2;
    p.media.bwe_mode = common::policy::MediaBwemode::Twcc;
    sfu_with(p);
    assert_eq!(oxsfud::sim::mode(), oxsfud::sim::Mode::V2, "stand check — v2");
    let tr: Arc<Transport> = Transport::new(sfu().next_id(), "v2", "ses-v2", Role::Subscribe, 0, false);
    for i in 0..40_000u32 {
        oxsfud::rtcp::sent_twcc(&tr, i as u16, 1_200, i as u64 * 1_000, 0);
    }
    tr.rtc.sim.lock().expect("sim").congestion = Some(oxsfud::sim::bwe::Congestion::new(1_000_000, 40_000_000));
    let t = Table::new(tr.clone(), PcMode::Two, 40);
    let mut rx = TwccRecv::default();
    for s in 39_900u32..40_000 {
        rx.record(s as u16, s as i64 * 1_000 + 30_000);
    }
    let fb = rx.build().expect("feedback");
    let pkt = oxsfud::rtcp::build_twcc(1, &fb);
    let body = oxsfud::rtcp::split(&pkt)[0].body.to_vec();
    let (_, _, bytes) = measure(|| oxsfud::sim::on_twcc(&tr, &t, &body));
    assert!(bytes < 64 * 1024, "정:RULE-CONC-PERF-AXES one feedback does not copy the history — {bytes} bytes allocated");
}
