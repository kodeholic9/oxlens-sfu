// author: kodeholic (powered by Claude)
// spec: v1.12 · 정:RULE-FWD-STEPS · 정:IMPL-SUB-READY-GATE · 정:IMPL-SIM-SWITCH · model: claude-opus-5-5
//! 1층 동작 — 층 맞추기(채택 · 키프레임 확정 · 재요청 PLI)는 보낼 경로를 확인한 뒤에만 돈다: `READY` 가 그 전송로 지명보다 먼저 와 경로가 아직 없는 시뮬캐스트 구독 줄에 패킷이 닿아도 층 상태 · 재요청 시각 · 키프레임 요청이 그대로이고, 경로가 서면 같은 패킷이 층을 채택한다(202611/20261115a t57 · 202612/20261210c E1 (다) — 옛 소스 줄 차례 시험을 동작으로). 미디어 층을 띄우므로 `l1_ops_small_fixes` 에서 이 파일로 옮겼다.

mod support;

use std::sync::atomic::Ordering;

use oxsfud::fwd::{LAYER_TOP, send_down};
use oxsfud::rtcp::PLI_ADOPT;
use oxsfud::sim::layer_state;

use support::*;

#[test]
fn t57_layer_matching_sees_only_packets_with_a_send_path() {
    let _g = serial();
    let r = room(&tag("aap"));
    let sp = sim_publisher(&r, "aap-pub");
    ingest(&sp, 0, 0, true, 600);
    let (v, row) = sim_viewer(&r, &sp.st, "aap-v");
    let conn = &v.p.subscribe;
    conn.srtp_tx.lock().expect("srtp").replace(srtp_ctx());
    conn.ready.store(true, Ordering::Release);
    let l = &sp.layers[0];
    let w = media_up().workers[0].clone();
    let before = layer_state(&row);
    assert_eq!(before.target, LAYER_TOP, "stand check — the fresh row wants the top layer before any layer matching");
    l.pli_want.store(0, Ordering::Release);
    send_down(&w, &row, &pkt_of(l, &ingest(&sp, 0, 0, false, 600)));
    let after = layer_state(&row);
    assert!(
        after == before && row.pending_pli_at.load(Ordering::Acquire) == 0 && l.pli_want.load(Ordering::Acquire) & PLI_ADOPT == 0,
        "정:RULE-FWD-STEPS S-sym-RULE-FWD-STEPS-4① FWD.model.AdmitAfterPath layer matching (adopt · keyframe commit · retry PLI) runs after the send path check — before it, a joiner whose READY beats the nomination spends the PLI window and loses the keyframe: layer state {before:?} → {after:?} · retry at {} · keyframe asked {}",
        row.pending_pli_at.load(Ordering::Acquire),
        l.pli_want.load(Ordering::Acquire) & PLI_ADOPT != 0
    );
    sending(conn);
    send_down(&w, &row, &pkt_of(l, &ingest(&sp, 0, 0, false, 600)));
    assert!(
        layer_state(&row).target == 0 && row.pending_pli_at.load(Ordering::Acquire) > 0 && l.pli_want.load(Ordering::Acquire) & PLI_ADOPT != 0,
        "stand check — once the path stands the same packet runs layer matching: only l is live, so the row adopts l and asks it for a keyframe ({:?})",
        layer_state(&row)
    );
}
