// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-SIM-TICK · model: claude-opus-5-5
//! 1층 — 대역 추정의 위 한도 = 바라는 양 × 처리량 증가 한도 배(1.5) · 바라는 양을 모르면 한도 없음 · 늘면 곧바로 오르고 · 줄면 배분 이력 배 넘게 줄었을 때만 내린다(실측 출렁임에 한도가 따라 오르내리지 않는다 · S-sym-RULE-SIM-TICK-26①②③⑤⑥ · context 202612/20261217b).

use oxsfud::sim::alloc::HYSTERESIS;
use oxsfud::sim::bwe::{Congestion, estimate_max, limit_moves};
use oxsfud::sim::core::{AIMD_INCREASE_BY_THROUGHPUT, INF};

#[test]
fn the_limit_is_desired_times_the_throughput_increase_factor() {
    assert_eq!(estimate_max(1_540_000), (1_540_000_f64 * AIMD_INCREASE_BY_THROUGHPUT).round() as i64, "S-sym-RULE-SIM-TICK-26① desired × 1.5");
    assert_eq!(estimate_max(0), INF, "S-sym-RULE-SIM-TICK-26⑤ desired unknown keeps the estimate unbounded");
}

#[test]
fn the_limit_rises_at_once_and_falls_only_past_the_hysteresis() {
    assert!(limit_moves(INF, 2_310_000), "S-sym-RULE-SIM-TICK-26① the first desired sets a limit");
    assert!(limit_moves(2_310_000, 2_310_001), "S-sym-RULE-SIM-TICK-26② any rise moves the limit");
    let now = 4_500_000;
    let hold = (now as f64 / HYSTERESIS).ceil() as i64;
    assert!(!limit_moves(now, hold), "S-sym-RULE-SIM-TICK-26⑥ a drop within the hysteresis keeps the limit");
    assert!(limit_moves(now, hold - 2), "S-sym-RULE-SIM-TICK-26③ a drop past the hysteresis lowers it");
    assert!(limit_moves(now, INF), "S-sym-RULE-SIM-TICK-26⑤ desired unknown again lifts the limit");
    assert!(!limit_moves(INF, INF), "S-sym-RULE-SIM-TICK-26⑤ still unknown — nothing moves");
}

#[test]
fn desired_sets_the_limit_the_estimate_sees() {
    let mut c = Congestion::new(600_000, 0);
    assert_eq!(c.estimate_limit(), INF, "S-sym-RULE-SIM-TICK-26⑤ no desired yet — no limit");
    c.set_desired(1_540_000, 1_000);
    assert_eq!(c.estimate_limit(), estimate_max(1_540_000), "S-sym-RULE-SIM-TICK-26① the limit follows desired");
    c.set_desired(3_000_000, 2_000);
    assert_eq!(c.estimate_limit(), estimate_max(3_000_000), "S-sym-RULE-SIM-TICK-26② a larger desired raises the limit");
    c.set_desired(2_700_000, 3_000);
    assert_eq!(c.estimate_limit(), estimate_max(3_000_000), "S-sym-RULE-SIM-TICK-26⑥ a few percent less keeps it");
    c.set_desired(800_000, 4_000);
    assert_eq!(c.estimate_limit(), estimate_max(800_000), "S-sym-RULE-SIM-TICK-26③ a much smaller desired lowers it");
}
