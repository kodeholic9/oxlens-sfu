// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-RTCP-NACK-DOWN · 정:RULE-CONC-PERF-AXES · model: claude-opus-5-5
//! 1층 할당 — 줄의 NACK 장부는 처음 재전송을 판정할 때 칸(1,024)을 잡는다 · 판정이 없는 줄(음성 줄 · 손실 없는 줄)은 칸을 들지 않는다(구독자 줄 넷마다 24KB 면 구독자 하나에 약 0.1MB · context 202612/20261216c C3).

use allocgate::{Counting, measure};
use oxsfud::rtcp::nack::{Hold, Ledger, SLOTS};

#[global_allocator]
static A: Counting = Counting;

#[test]
fn a_ledger_holds_no_cells_until_it_judges_a_nack() {
    let (mut l, _, idle) = measure(Ledger::default);
    assert_eq!(idle, 0, "S-sym-RULE-RTCP-NACK-DOWN-6① a row that never judged a NACK holds no ledger cells — {idle} bytes");
    let (st, _, first) = measure(|| l.step(7, 0, 50, Hold::NotAsked));
    assert!(st.send, "stand check — the first NACK of a seq is resent");
    assert!(first as usize >= SLOTS * 8, "S-sym-RULE-RTCP-NACK-DOWN-6② the first judgment takes the cells — {first} bytes");
    let (_, _, again) = measure(|| l.step(8, 10, 50, Hold::NotAsked));
    assert_eq!(again, 0, "S-sym-RULE-RTCP-NACK-DOWN-6② the cells are taken once — {again} bytes");
}
