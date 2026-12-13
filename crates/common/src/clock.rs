// author: kodeholic (powered by Claude)
// spec: v1.6 · 운영:RULE-LOG-KEYS · model: claude-opus-5-5
//! 한 프로세스의 단조 시계 길목 — 시한 · 간격 · 순서는 `steady_ms`(기동 때 벽시계에 고정한 단조 시계 · 0 은 「없음」으로 읽는 칸 그대로) · 패킷 시각은 `mono_us` · 밖으로 내는 시각은 `wall_of` 로 벽시계로 · 밖에서 받은 벽시계 시각은 `steady_of` 로 안쪽 시계로(운영:RULE-LOG-KEYS 「한 프로세스 안의 순서 · 간격은 mono」).

use std::sync::OnceLock;
use std::time::Instant;

static START: OnceLock<Instant> = OnceLock::new();
static ANCHOR_MS: OnceLock<u64> = OnceLock::new();

pub fn mono_us() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_micros() as u64
}

pub fn steady_ms() -> u64 {
    let mono = mono_us() / 1000;
    ANCHOR_MS.get_or_init(|| crate::now_ms().saturating_sub(mono)).saturating_add(mono)
}

pub fn wall_of(steady: u64) -> u64 {
    if steady == 0 {
        return 0;
    }
    crate::now_ms().saturating_sub(steady_ms().saturating_sub(steady))
}

pub fn steady_of(wall: u64) -> u64 {
    steady_ms().saturating_add(wall.saturating_sub(crate::now_ms()))
}
