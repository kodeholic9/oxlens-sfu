// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-SIM-TICK · model: claude-opus-5-5
//! 1층 — 회복 패딩 상한 = max(시작 속도, 바라는 양 추세 × 처리량 증가 한도 배(1.5)) · 추세 0 이면 상한 없음 · 추세는 오르면 곧바로 · 줄면 정점에서 초마다 5% · 바라는 양 0(발행 멎음)이면 얼림 · 목표 · 탐색에는 걸지 않는다(S-sym-RULE-SIM-TICK-26①④⑤ · context 202612/20261217b D1c). 패딩 몫 · 손실 기반 가지(②③)는 vectors.rs 자취 「회복 패딩 상한」.

use oxsfud::sim::bwe::{CONGESTION_START_BPS, Congestion, Trend, desired_trend, padding_cap};
use oxsfud::sim::core::{AIMD_INCREASE_BY_THROUGHPUT, INF};

#[test]
fn the_cap_is_the_trend_times_the_factor_with_the_start_rate_as_floor() {
    assert_eq!(padding_cap(1_540_000), (1_540_000_f64 * AIMD_INCREASE_BY_THROUGHPUT).round() as i64, "S-sym-RULE-SIM-TICK-26① desired × 1.5");
    assert_eq!(padding_cap(100_000), CONGESTION_START_BPS, "S-sym-RULE-SIM-TICK-26① a thumbnail-sized desired keeps the start rate as the floor");
    assert_eq!(padding_cap(0), INF, "S-sym-RULE-SIM-TICK-26① no desired yet means no cap");
}

#[test]
fn the_trend_rises_at_once_and_falls_five_percent_of_its_peak_a_second() {
    let t = desired_trend(Trend::default(), 3_000_000, 0);
    assert_eq!(t.value, 3_000_000, "S-sym-RULE-SIM-TICK-26⑤ the first desired is the trend");
    assert_eq!(desired_trend(t, 3_100_000, 1_000).value, 3_100_000, "S-sym-RULE-SIM-TICK-26⑤ a rise is taken at once");
    assert_eq!(desired_trend(t, 800_000, 4_000_000).value, 2_400_000, "S-sym-RULE-SIM-TICK-26⑤ after 4s the trend is the peak less 4 × 5%");
    assert_eq!(desired_trend(t, 800_000, 30_000_000).value, 800_000, "S-sym-RULE-SIM-TICK-26⑤ it never falls below the desired now");
    let paused = desired_trend(desired_trend(t, 2_000_000, 4_000_000), 0, 30_000_000);
    assert_eq!(paused.value, 2_400_000, "S-sym-RULE-SIM-TICK-26⑤ a stopped publisher freezes the trend where it was");
    assert_eq!(desired_trend(paused, 300_000, 30_100_000).value, 2_400_000 - (2_400_000_f64 * 0.05 * 0.1) as i64, "S-sym-RULE-SIM-TICK-26⑤ resuming decays from the frozen value, not from the old peak");
    assert_eq!(desired_trend(Trend::default(), 0, 1_000).value, 0, "S-sym-RULE-SIM-TICK-26⑤ no desired yet stays unknown");
}

#[test]
fn desired_sets_the_cap_and_leaves_the_target_alone() {
    let mut c = Congestion::new(3_000_000, 0);
    assert_eq!(c.pad_cap(), INF, "S-sym-RULE-SIM-TICK-26① before the first desired there is no cap");
    c.set_desired(1_000_000, 1_000);
    assert_eq!(c.pad_cap(), padding_cap(1_000_000), "S-sym-RULE-SIM-TICK-26① the cap follows desired");
    assert_eq!(c.available(), 3_000_000, "S-sym-RULE-SIM-TICK-26④ the cap does not clamp the target");
    c.set_desired(400_000, 2_001_000);
    assert_eq!(c.pad_cap(), padding_cap(1_000_000 - 100_000), "S-sym-RULE-SIM-TICK-26⑤ a sudden valley pulls the cap down only 5% of the peak a second");
}
