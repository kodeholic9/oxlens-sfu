// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-SIM-TICK · model: claude-opus-5-5
//! 1층 판정 — 손실 회복 패딩의 채우는 속도: 배분이 모자라면 목표까지 · 다 올랐으면 목표와 「한 층 오르는 데 드는 양(바라는 양 × 배분 이력 배)」 가운데 작은 값 · 바라는 양을 아직 모르면 목표 · 패딩 상태 밖은 0(S-sym-RULE-SIM-TICK-26 · context 202612/20261217b).

use oxsfud::sim::alloc::HYSTERESIS;
use oxsfud::sim::bwe::padding_rate;

#[test]
fn recovery_padding_stops_at_one_layer_up_once_the_allocation_is_satisfied() {
    let cap = (1_540_000_f64 * HYSTERESIS).round() as i64;
    assert_eq!(padding_rate(true, false, 4_867_876, 1_540_000), cap, "S-sym-RULE-SIM-TICK-26① satisfied allocation cuts the target to desired × the allocation hysteresis");
    assert_eq!(padding_rate(true, false, 1_700_000, 1_540_000), 1_700_000, "S-sym-RULE-SIM-TICK-26① a target below the cap stays");
    assert_eq!(padding_rate(true, true, 4_867_876, 1_540_000), 4_867_876, "S-sym-RULE-SIM-TICK-26② a deficient allocation keeps padding to the target");
    assert_eq!(padding_rate(true, false, 2_000_000, 0), 2_000_000, "S-sym-RULE-SIM-TICK-26③ desired unknown keeps the target");
    assert_eq!(padding_rate(false, false, 4_867_876, 1_540_000), 0, "S-sym-RULE-SIM-TICK-26④ outside the padding state nothing is due");
}
