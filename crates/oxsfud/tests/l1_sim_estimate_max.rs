// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-SIM-TICK · model: claude-opus-5-5
//! 1층 — 대역 추정의 위 한도 = 바라는 양 추세 × 처리량 증가 한도 배(1.5) · 바닥 = 시작 속도 · 추세 0 이면 시작 속도 · 추세는 오르면 곧바로 · 줄면 정점에서 초마다 5% · 바라는 양 0(발행 멎음)이면 얼림 · 한도는 늘면 곧바로 오르고 배분 이력 배 넘게 줄었을 때만 내린다(S-sym-RULE-SIM-TICK-26①②③⑤⑥⑦ · context 202612/20261217b).

use oxsfud::sim::alloc::HYSTERESIS;
use oxsfud::sim::bwe::{CONGESTION_START_BPS, Congestion, Trend, desired_trend, estimate_max, limit_moves};
use oxsfud::sim::core::{AIMD_INCREASE_BY_THROUGHPUT, INF};

#[test]
fn the_limit_is_the_trend_times_the_factor_with_the_start_rate_as_floor() {
    assert_eq!(estimate_max(1_540_000), (1_540_000_f64 * AIMD_INCREASE_BY_THROUGHPUT).round() as i64, "S-sym-RULE-SIM-TICK-26① desired × 1.5");
    assert_eq!(estimate_max(100_000), CONGESTION_START_BPS, "S-sym-RULE-SIM-TICK-26① a thumbnail-sized desired keeps the start rate as the floor");
    assert_eq!(estimate_max(0), CONGESTION_START_BPS, "S-sym-RULE-SIM-TICK-26⑤ no desired keeps the start rate, never unbounded");
}

#[test]
fn the_trend_rises_at_once_and_falls_five_percent_of_its_peak_a_second() {
    let t = desired_trend(Trend::default(), 3_000_000, 0);
    assert_eq!(t.value, 3_000_000, "S-sym-RULE-SIM-TICK-26⑦ the first desired is the trend");
    assert_eq!(desired_trend(t, 3_100_000, 1_000).value, 3_100_000, "S-sym-RULE-SIM-TICK-26⑦ a rise is taken at once");
    assert_eq!(desired_trend(t, 800_000, 4_000_000).value, 2_400_000, "S-sym-RULE-SIM-TICK-26⑦ after 4s the trend is the peak less 4 × 5%");
    assert_eq!(desired_trend(t, 800_000, 30_000_000).value, 800_000, "S-sym-RULE-SIM-TICK-26⑦ it never falls below the desired now");
    let paused = desired_trend(desired_trend(t, 2_000_000, 4_000_000), 0, 30_000_000);
    assert_eq!(paused.value, 2_400_000, "S-sym-RULE-SIM-TICK-26⑤ a stopped publisher freezes the trend where it was");
    assert_eq!(desired_trend(paused, 300_000, 30_100_000).value, 2_400_000 - (2_400_000_f64 * 0.05 * 0.1) as i64, "S-sym-RULE-SIM-TICK-26⑤ resuming decays from the frozen value, not from the old peak");
    assert_eq!(desired_trend(Trend::default(), 0, 1_000).value, 0, "S-sym-RULE-SIM-TICK-26⑤ no desired yet stays unknown");
}

#[test]
fn the_limit_rises_at_once_and_falls_only_past_the_hysteresis() {
    assert!(limit_moves(INF, 2_310_000), "S-sym-RULE-SIM-TICK-26① the first desired sets a limit");
    assert!(limit_moves(2_310_000, 2_310_001), "S-sym-RULE-SIM-TICK-26② any rise moves the limit");
    let now = 4_500_000;
    let hold = (now as f64 / HYSTERESIS).ceil() as i64;
    assert!(!limit_moves(now, hold), "S-sym-RULE-SIM-TICK-26⑥ a drop within the hysteresis keeps the limit");
    assert!(limit_moves(now, hold - 2), "S-sym-RULE-SIM-TICK-26③ a drop past the hysteresis lowers it");
}

#[test]
fn desired_sets_the_limit_the_estimate_sees() {
    let mut c = Congestion::new(600_000, 0);
    assert_eq!(c.estimate_limit(), INF, "S-sym-RULE-SIM-TICK-26⑤ before the first desired there is no limit yet");
    c.set_desired(1_540_000, 1_000);
    assert_eq!(c.estimate_limit(), estimate_max(1_540_000), "S-sym-RULE-SIM-TICK-26① the limit follows desired");
    c.set_desired(3_000_000, 2_000);
    assert_eq!(c.estimate_limit(), estimate_max(3_000_000), "S-sym-RULE-SIM-TICK-26② a larger desired raises the limit");
    c.set_desired(2_700_000, 1_002_000);
    assert_eq!(c.estimate_limit(), estimate_max(3_000_000), "S-sym-RULE-SIM-TICK-26⑥ a few percent less keeps it");
    c.set_desired(800_000, 2_002_000);
    assert_eq!(c.estimate_limit(), estimate_max(3_000_000), "S-sym-RULE-SIM-TICK-26⑦ a sudden valley does not pull the limit down at once");
    c.set_desired(800_000, 25_000_000);
    assert_eq!(c.estimate_limit(), estimate_max(800_000), "S-sym-RULE-SIM-TICK-26③ once the trend has come down the limit follows");
}
