// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-OPS-DROPS · 정:RULE-FWD-MEDIA-WORKERS · 정:RULE-SIM-TICK · model: claude-opus-5-5
//! 1층 동작 — 다른 워커로 가는 묶음을 못 넣으면 `egress_queue_full` 은 묶음 하나가 아니라 줄 수만큼 오르고 · 그 줄마다 v1 강등 사유 「버림」의 입력(줄 `drops`)이 오른다(context 202612/20261210c 수리 M2 — U5-10 · U5-7). 워커 둘 · 큐 한도 1 판이라 파일 하나에 따로 짓는다.

mod support;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Once};

use oxsfud::fwd::rt::{self, StartCfg};
use oxsfud::fwd::{DownRow, apply_row_cmd, on_rtp};
use oxsfud::link::{Role, Transport};
use oxsfud::r#pub::PubTrack;
use oxsig::msg::Kind;

use support::*;

static MEDIA: Once = Once::new();

fn media() -> &'static Arc<rt::Media> {
    MEDIA.call_once(|| {
        let at = "127.0.0.1:0".parse().expect("addr");
        rt::start(StartCfg { bind: at, advertised: at, tcp_port: None, workers: 2, queue_limit: 1 }).expect("media");
    });
    rt::media().expect("stand check — the media layer is up")
}

fn n(name: &str) -> u64 {
    oxsfud::ops::DROP_NAMES.iter().position(|x| *x == name).map(|i| sfu().drops[i].load(Ordering::Relaxed)).unwrap_or(0)
}

fn row_on_worker_one(user: &str, ssrc: u32) -> Arc<DownRow> {
    let conn = Transport::new(sfu().next_id(), user, &format!("ses-{user}"), Role::Subscribe, 1, false);
    let row = DownRow::create(conn, "0".into(), Kind::Audio, false, ssrc, None, Arc::new(AtomicU64::new(1)));
    row.since.store(1, Ordering::Release);
    apply_row_cmd(&row, 1, Some(oxsfud::sim::Start::Aim));
    Arc::new(row)
}

#[test]
fn a_refused_batch_counts_each_row_and_feeds_each_rows_drop_input() {
    let _g = serial();
    sfu();
    let m = media();
    assert_eq!(m.workers.len(), 2, "stand check — two workers");
    let w0 = m.workers[0].clone();
    let tr = Transport::new(sfu().next_id(), "ebd-pub", "ses-ebd-pub", Role::Publish, 0, false);
    let st = stream("ebd-pub", "ebd-room", Kind::Audio);
    tr.pub_room.store(Some(Arc::new("ebd-room".to_string())));
    let t = PubTrack::new(st.clone(), st.ssrc, None, None, &tr);
    tr.ingress.store(Arc::new(HashMap::from([(st.ssrc, t.clone())])));
    let rows = vec![row_on_worker_one("ebd-a", 7_001), row_on_worker_one("ebd-b", 7_002)];
    st.rows.store(Arc::new(rows.clone()));
    let s = st.ssrc.to_be_bytes();
    let mut pkt = vec![0x80, 111, 0, 1, 0, 0, 0, 10, s[0], s[1], s[2], s[3]];
    pkt.extend_from_slice(&[0x78, 1, 2, 3, 4, 5]);
    let q0 = n("egress_queue_full");
    on_rtp(&w0, &tr, bytes::Bytes::from(pkt), common::clock::mono_us());
    assert_eq!(n("egress_queue_full"), q0 + 2, "정:RULE-OPS-DROPS 「묶음은 줄 수만큼 센다」 — one refused batch of two rows is two drops");
    assert_eq!(
        rows.iter().map(|r| r.drops.load(Ordering::Acquire)).collect::<Vec<_>>(),
        vec![1, 1],
        "정:RULE-SIM-TICK v1 「버림」 — each row whose packet was dropped on the egress queue carries it into its drop input"
    );
}
