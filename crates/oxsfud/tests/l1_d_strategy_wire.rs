// author: kodeholic (powered by Claude)
// spec: v1.12 · 정:RULE-SIM-TICK · 정:IMPL-SIM-SWITCH · 정책 media.layer_strategy · model: claude-opus-5-5
//! 1층 정책 배선 · 동작 — `media.layer_strategy` 를 기본과 다른 값(`all_points`)으로 둔 서버를 세우고 두 판단 자리를 실제로 돌린다: 공간 층 키프레임을 기다리는 줄의 시간 층 판단(`temporal_keep`)이 기다리는 동안 위 시간 층을 그대로 올리고, v2 배분(`drive`)이 매긴 점이 층마다 시간 층 점을 다 든다 — 기본값(`lowest_temporal`)이면 둘 다 다르게 나온다(context 202611/20261124b 넷째 갈래 · 202612/20261210c E1 (다)). 정책은 프로세스에 한 번 서므로 이 파일은 시험 하나다.

mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use common::clock::{mono_us, steady_ms};
use common::policy::{MediaAutolayer, MediaLayerStrategy, Policy};
use oxsfud::fwd::{DownRow, LAYER_PAUSE, LAYER_TOP, send_down};
use oxsfud::link::{Role, Transport};
use oxsfud::sim::strategy::{TL_SLOTS, layer_points, wait_temporal};
use oxsfud::sim::temporal::{TL_TOP, TemporalSel, Tl};
use oxsfud::sim::{LayerState, temporal_keep};
use oxsig::msg::Kind;

use support::*;

#[test]
fn the_layer_strategy_key_reaches_both_decisions() {
    let _g = serial();
    let mut p = Policy::default();
    assert_eq!(p.media.layer_strategy, MediaLayerStrategy::LowestTemporal, "stand check — the default is lowest_temporal, so all_points is a different value");
    p.media.layer_strategy = MediaLayerStrategy::AllPoints;
    p.media.auto_layer = MediaAutolayer::V2;
    sfu_with(p);
    assert_eq!(oxsfud::sim::layer_strategy(), MediaLayerStrategy::AllPoints, "PL-KEY-MEDIA-LAYER-STRATEGY② the media server's strategy is the policy key's value");
    let now = steady_ms();
    let conn = Transport::new(sfu().next_id(), "lsw-wait", "ses-lsw-wait", Role::Subscribe, 0, false);
    let row = DownRow::create(conn, "1".into(), Kind::Video, false, 5_151, None, Arc::new(AtomicU64::new(1)));
    row.lstate.store(LayerState { layer: 0, target: LAYER_TOP, since: now, start: oxsfud::sim::Start::Aim }.pack(), Ordering::Release);
    row.tsel.store(TemporalSel { current: 0, pid: Some(100), keep: true }.pack(), Ordering::Release);
    let up = Tl { tid: TL_TOP, sync: 1 << TL_TOP, pid: 101 };
    let held = wait_temporal(MediaLayerStrategy::LowestTemporal, 0, LAYER_TOP, LAYER_PAUSE, 0, 1_000, 0, TL_TOP);
    assert_eq!(held.0, 0, "stand check — under the default strategy a row waiting for its spatial key frame holds the temporal layer it has");
    assert!(temporal_keep(&row, up, false, now), "PL-KEY-MEDIA-LAYER-STRATEGY② the temporal layer while waiting takes the policy strategy — all_points lets the waiting row climb to the top temporal layer");
    assert_eq!(TemporalSel::unpack(row.tsel.load(Ordering::Acquire)).current, TL_TOP, "PL-KEY-MEDIA-LAYER-STRATEGY② the waiting row's temporal layer is the top one");
    let r = room(&tag("lsw"));
    let sp = sim_publisher(&r, "lsw-pub");
    for rid in 0..=LAYER_TOP {
        ingest(&sp, rid, 0, true, 600);
        for tid in 0..=TL_TOP {
            for _ in 0..3 {
                ingest(&sp, rid, tid, false, 600);
            }
        }
    }
    let (v, vrow) = sim_viewer(&r, &sp.st, "lsw-v");
    sending(&v.p.subscribe);
    let h = &sp.layers[LAYER_TOP as usize];
    let w = media_up().workers[0].clone();
    send_down(&w, &vrow, &pkt_of(h, &ingest(&sp, LAYER_TOP, 0, true, 600)));
    assert_eq!(vrow.sent.load(Ordering::Acquire), 1, "stand check — the viewer row received its first packet");
    let at = steady_ms();
    let raw: Vec<[i64; TL_SLOTS]> = sp.layers.iter().map(|t| t.rate_tl.lock().map(|mut x| std::array::from_fn(|i| x[i].bitrate(at))).expect("rate")).collect();
    assert!(raw.iter().flatten().all(|b| *b > 0), "stand check — every spatial × temporal layer has a measured rate: {raw:?}");
    let all = layer_points(MediaLayerStrategy::AllPoints, &raw, LAYER_TOP, TL_TOP).len();
    let lowest = layer_points(MediaLayerStrategy::LowestTemporal, &raw, LAYER_TOP, TL_TOP).len();
    assert_ne!(all, lowest, "stand check — the two strategies give a different number of points for these rates");
    oxsfud::sim::drive(&w, &v.p.subscribe, steady_ms(), mono_us());
    let priced = v.p.subscribe.rtc.sim.lock().map(|s| s.priced.clone()).expect("sim");
    assert_eq!(priced.len(), all, "PL-KEY-MEDIA-LAYER-STRATEGY② the allocation points take the policy strategy — all_points prices every temporal point of every spatial layer ({all}, not {lowest}): {priced:?}");
}
