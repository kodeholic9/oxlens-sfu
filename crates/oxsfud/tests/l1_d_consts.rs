// author: kodeholic (powered by Claude)
// spec: v1.12 · 정:IMPL-SIM-SWITCH · 정:RULE-FWD-MEDIA-WORKERS · 정:IMPL-RTCP-TERMINATE · 정:RULE-SIM-TICK · model: claude-opus-5-5
//! 1층 쓰는 곳 감사 — 시험 항목서의 판정 조건 가운데 「누가 쓰는가」를 제품 소스로 재는 것(context 202611/20261124b 넷째 갈래). 감사는 `support::product_lines`(파일 · 함수 · 줄)로 부르는 자리를 모아 원천이 정한 쓰는 곳과 맞댄다 · 미룬 요청의 답(`answered`)은 동작으로 잰다(판단 · 줄 · 버림 계수를 정하는 순수 함수 — 202612/20261210c U5-24). 배분 점의 값 · 탐색 묶음 표지는 v2 정책 서버에 미디어 층을 띄워 발행 수신(`on_rtp`) · 내려 보내기(`send_down`) · v2 판단(`drive`) · 재전송(`on_nack`)을 실제로 돌려 잰다(202612/20261210c E1 (다)) — 이 파일의 나머지 시험은 서버 상태를 쓰지 않는다.

mod support;

use oxsfud::fwd::rt::{mono_us, steady_ms};
use oxsfud::fwd::send_down;
use oxsfud::r#pub::PliState;
use oxsfud::rtcp::{PLI_INFRA, PliGo, Sent, pli_decide, pli_drop, pli_logged};
use oxsfud::sim::LayerRate;
use oxsfud::sim::bwe::{Cluster, Prober, Why};

use support::*;

fn v2() {
    let mut p = common::policy::Policy::default();
    p.media.auto_layer = common::policy::MediaAutolayer::V2;
    sfu_with(p);
    assert_eq!(oxsfud::sim::mode(), oxsfud::sim::Mode::V2, "stand check — the media server decides layers by v2");
}

fn sent_log(tr: &oxsfud::link::Transport) -> Vec<Sent> {
    tr.rtc.sent.lock().map(|g| g.iter().copied().collect()).expect("sent")
}

fn callers(src: &[Src], pat: &str, def: &str) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = src.iter().filter(|l| l.text.contains(pat) && !l.text.contains(def)).map(|l| (l.file.clone(), l.func.clone())).collect();
    v.sort();
    v.dedup();
    v
}

fn pair(f: &str, g: &str) -> (String, String) {
    (f.to_string(), g.to_string())
}

#[test]
fn the_layer_state_is_written_only_on_the_row_worker_paths() {
    let src = product_lines();
    assert!(src.len() > 1_000, "stand check — the product sources were read ({})", src.len());
    let stores = callers(&src, "lstate.store(", "fn put(");
    assert_eq!(stores, vec![pair("sim/mod.rs", "put")], "S-sym-IMPL-SIM-SWITCH-3 the layer state has one writer — put");
    assert_eq!(
        callers(&src, "put(row", "fn put("),
        vec![pair("sim/mod.rs", "adopt_state"), pair("sim/mod.rs", "judge"), pair("sim/mod.rs", "reset")],
        "S-sym-IMPL-SIM-SWITCH-3 put is reached only by adopting a target, the per-packet judgment and the row reset"
    );
    assert_eq!(callers(&src, "sim::reset(", "fn reset("), vec![pair("fwd/mod.rs", "apply_row_cmd")], "S-sym-IMPL-SIM-SWITCH-3 the reset comes only from the row command");
    assert_eq!(callers(&src, "sim::admit(", "fn admit("), vec![pair("fwd/mod.rs", "send_down")], "S-sym-IMPL-SIM-SWITCH-3 the per-packet judgment comes only from the send decision");
    assert_eq!(
        callers(&src, "adopt(", "fn adopt("),
        vec![pair("sim/mod.rs", "distribute"), pair("sim/mod.rs", "tick_v1")],
        "S-sym-IMPL-SIM-SWITCH-3 adopting a target comes only from the automatic judgment"
    );
    let control = callers(&src, "request(row", "fn request(");
    assert_eq!(control, vec![pair("sim/mod.rs", "subscribe_layer")], "stand check — the control's layer request is found");
    let req: Vec<&Src> = src.iter().filter(|l| l.file == "sim/mod.rs" && l.func == "request").collect();
    assert!(!req.is_empty() && req.iter().all(|l| !l.text.contains("put(") && !l.text.contains("reset(") && !l.text.contains("adopt")), "S-sym-IMPL-SIM-SWITCH-3 the control's request does not write the layer state");
}

#[test]
fn a_withdrawn_infra_request_is_logged_as_answered_and_never_counted_as_a_drop() {
    let mut p = PliState { last_ms: 1_000, held_since: None, sent: 1 };
    assert_eq!(pli_decide(&mut p, PLI_INFRA, true, 1_100, 500, 0, 0), PliGo::Hold, "stand check — an infra request inside the window is held");
    assert!(pli_logged(PliGo::Hold, true) && !pli_logged(PliGo::Hold, false), "stand check — a fresh hold writes the line once, a held one does not repeat it");
    let go = pli_decide(&mut p, 0, true, 1_200, 500, 1_150, 0);
    assert_eq!(go, PliGo::Answered, "S-sym-IMPL-RTCP-TERMINATE-10 a key frame after the hold answers the held request");
    assert_eq!((p.held_since, p.last_ms, p.sent), (None, 1_000, 1), "S-sym-IMPL-RTCP-TERMINATE-10 the answered request is withdrawn — nothing is sent and the throttle does not move");
    assert!(pli_logged(go, false) && go.name() == "answered", "S-sym-IMPL-RTCP-TERMINATE-10 a withdrawn request writes the pli decided line with in.go = answered");
    assert_eq!(pli_drop(go), None, "S-sym-IMPL-RTCP-TERMINATE-10 a withdrawn request is not a drop");
    assert_eq!((pli_drop(PliGo::Unbound), pli_drop(PliGo::Throttled)), (Some("pli_unbound"), Some("pli_throttled")), "S-sym-IMPL-RTCP-TERMINATE-10 only unbound and throttled requests count as drops");
    assert!([PliGo::Idle, PliGo::Send, PliGo::Hold].iter().all(|g| pli_drop(*g).is_none()), "S-sym-IMPL-RTCP-TERMINATE-10 sending, holding and idling count nothing");
}

#[test]
fn allocation_points_are_the_layer_rates_the_publisher_track_measured() {
    let _g = serial();
    v2();
    let r = room(&tag("ap"));
    let sp = sim_publisher(&r, "ap-pub");
    let mut bytes = [0u64; 3];
    for (rid, (n, len)) in [(20usize, 300usize), (30, 600), (30, 1_150)].into_iter().enumerate() {
        for i in 0..n {
            bytes[rid] += ingest(&sp, rid as u8, 0, i == 0, len).len() as u64;
        }
    }
    assert!(sp.st.rows.load().is_empty(), "stand check — nobody subscribed while the publisher sent");
    let h = &sp.layers[2];
    let w = media_up().workers[0].clone();
    let first_allocation = |name: &str, bytes: &mut [u64; 3]| -> (Vec<i64>, i64, Vec<u64>, u8) {
        let (v, row) = sim_viewer(&r, &sp.st, name);
        sending(&v.p.subscribe);
        let key = ingest(&sp, 2, 0, true, 1_150);
        bytes[2] += key.len() as u64;
        send_down(&w, &row, &pkt_of(h, &key));
        assert_eq!(row.sent.load(std::sync::atomic::Ordering::Acquire), 1, "stand check — the late subscriber's row received its first packet");
        let at = steady_ms();
        let measured: Vec<i64> = sp.layers.iter().map(|t| t.rate_tl.lock().map(|mut x| x[0].bitrate(at)).expect("rate")).collect();
        let ingress: Vec<i64> = bytes
            .iter()
            .map(|b| {
                let mut x = LayerRate::default();
                x.add(at, *b);
                x.bitrate(at)
            })
            .collect();
        assert_eq!(
            measured, ingress,
            "S-sym-RULE-SIM-TICK-16 the publisher track's own window holds exactly the bytes it received — those sent before anyone subscribed included, and the copy sent down to the subscriber not added"
        );
        oxsfud::sim::drive(&w, &v.p.subscribe, steady_ms(), mono_us());
        let (available, priced) = v.p.subscribe.rtc.sim.lock().map(|s| (s.congestion.as_ref().map(|c| c.available()), s.priced.clone())).expect("sim");
        (measured, available.expect("stand check — the first allocation made the connection's estimate"), priced, row.auto_cap.load(std::sync::atomic::Ordering::Acquire))
    };
    let (light, available, priced, grant) = first_allocation("ap-v1", &mut bytes);
    assert!(light[2] <= available, "stand check — h's measured rate fits the target: {light:?} target {available}");
    assert_eq!(priced.len(), 4, "S-sym-RULE-SIM-TICK-16 the late subscriber's first allocation prices every layer the publisher measured before it came (none · l · m · h): {priced:?}");
    assert_eq!(grant, 2, "S-sym-RULE-SIM-TICK-11 a point's value is the bitrate measured on that layer's publisher track — h measured {} fits the target {available}, so the grant is h", light[2]);
    for _ in 0..400 {
        bytes[2] += ingest(&sp, 2, 0, false, 1_150).len() as u64;
    }
    let (heavy, available, priced, grant) = first_allocation("ap-v2", &mut bytes);
    assert!(heavy[1] <= available && heavy[2] > available, "stand check — m's measured rate fits the target and h's no longer does: {heavy:?} target {available}");
    assert_eq!(priced.len(), 4, "S-sym-RULE-SIM-TICK-16 the next late subscriber's first allocation prices the same layers: {priced:?}");
    assert_eq!(
        grant, 1,
        "S-sym-RULE-SIM-TICK-11 S-sym-RULE-SIM-TICK-16 a point's value is the bitrate measured on that layer's publisher track — the same h now measures {} above the target {available}, so the grant stops at m",
        heavy[2]
    );
}

#[test]
fn every_downlink_send_reports_to_the_probe_cluster_of_its_connection() {
    let _g = serial();
    v2();
    let r = room(&tag("pc"));
    let sp = sim_publisher(&r, "pc-pub");
    for rid in 0..3u8 {
        ingest(&sp, rid, 0, true, 900);
    }
    let (v, row) = sim_viewer(&r, &sp.st, "pc-v");
    let conn = &v.p.subscribe;
    sending(conn);
    let w = media_up().workers[0].clone();
    let h = &sp.layers[2];
    send_down(&w, &row, &pkt_of(h, &ingest(&sp, 2, 0, true, 900)));
    let first = sent_log(conn);
    assert!(first.len() == 1 && first[0].cluster == 0, "stand check — the first media packet went out before the connection had an estimate: {first:?}");
    let out_seq = row.rw.lock().map(|rw| rw.last.map(|l| l.seq)).expect("rw").expect("stand check — the first packet was mapped");
    oxsfud::sim::drive(&w, conn, steady_ms(), mono_us());
    let pads = sent_log(conn)[1..].to_vec();
    assert!(!pads.is_empty() && pads.iter().all(|s| s.cluster != 0), "S-sym-RULE-SIM-TICK-10① the probe's padding reports its send with the probe cluster it was made for: {pads:?}");
    let cluster = 4_242u32;
    {
        let mut s = conn.rtc.sim.lock().expect("sim");
        let c = s.congestion.as_mut().expect("stand check — the first v2 judgment made the connection's estimate");
        c.prober = Prober::default();
        c.prober.create(&Cluster { id: cluster as i64, at_us: mono_us() as i64, bitrate: 10_000_000, duration_us: 1_000_000, delta_us: 2_000, min_probes: 1_000, why: Why::Alloc });
        c.prober.sent(mono_us() as i64, 1);
        assert!(c.prober.active, "stand check — one long probe cluster is running");
    }
    let n = sent_log(conn).len();
    send_down(&w, &row, &pkt_of(h, &ingest(&sp, 2, 0, false, 900)));
    let media = sent_log(conn)[n..].to_vec();
    assert!(
        media.len() == 1 && media[0].size > 0 && media[0].cluster == cluster,
        "S-sym-RULE-SIM-TICK-20 S-sym-RULE-SIM-TICK-10① a media packet sent while the probe runs adds its bytes to the connection's estimate and takes the running probe cluster's tag: {media:?}"
    );
    let n = sent_log(conn).len();
    oxsfud::rtcp::on_nack(&w, &row, &[out_seq]);
    let rtx = sent_log(conn)[n..].to_vec();
    assert_eq!(conn.tx.retransmitted.load(std::sync::atomic::Ordering::Acquire), 1, "stand check — the NACK was answered by one retransmission");
    assert!(
        rtx.len() == 1 && rtx[0].cluster == cluster,
        "S-sym-RULE-SIM-TICK-20 S-sym-RULE-SIM-TICK-10① a retransmission carries no cluster of its own, so it takes the running probe's tag like media: {rtx:?}"
    );
}

#[test]
fn rr_loss_and_repeat_nack_reach_only_the_v1_judgment() {
    let src = product_lines();
    assert_eq!(callers(&src, "rr_loss.load(", "fn tick_v1("), vec![pair("sim/mod.rs", "tick_v1")], "S-sym-RULE-SIM-TICK-9 the subscriber's RR loss is read only by the v1 judgment");
    assert_eq!(callers(&src, "l.repeats)", "fn tick_v1("), vec![pair("sim/mod.rs", "tick_v1")], "S-sym-RULE-SIM-TICK-9 the repeat-NACK count is read only by the v1 judgment");
    assert_eq!(callers(&src, "policy.tick(", "fn tick("), vec![pair("sim/mod.rs", "tick_v1")], "S-sym-RULE-SIM-TICK-9 the v1 layer policy runs only in tick_v1");
    assert_eq!(callers(&src, "tick_v1(tr", "fn tick_v1("), vec![pair("sim/mod.rs", "drive")], "S-sym-RULE-SIM-TICK-9 tick_v1 is driven only from drive");
    let drive: Vec<String> = src.iter().filter(|l| l.file == "sim/mod.rs" && l.func == "drive").map(|l| l.text.trim().to_string()).collect();
    let at = |p: &str| -> Vec<usize> { drive.iter().enumerate().filter(|(_, l)| l.contains(p)).map(|(i, _)| i).collect() };
    let (v1, v2, tw, calls) = (at("Mode::V1 =>"), at("Mode::V2 => {}"), at("if twccless {"), at("tick_v1(tr, now_ms);"));
    assert!(v1.len() == 1 && v2.len() == 1 && tw.len() == 1 && calls.len() == 2, "stand check — drive has one v1 arm, one v2 arm, one twccless branch and two tick_v1 calls: {v1:?} {v2:?} {tw:?} {calls:?}");
    assert!(calls[0] > v1[0] && calls[0] < v2[0], "S-sym-RULE-SIM-TICK-9 the first tick_v1 sits in the v1 mode arm");
    assert!(calls[1] > tw[0] && drive[calls[1] + 1..].iter().take(3).any(|l| l == "return None;"), "S-sym-RULE-SIM-TICK-9 the second tick_v1 sits in the TWCC-less branch, which returns before the v2 allocation");
    let v2_path: Vec<&String> = drive[v2[0]..].iter().filter(|l| l.contains("rr_loss") || l.contains("repeats") || l.contains("policy.tick")).collect();
    assert!(v2_path.is_empty(), "S-sym-RULE-SIM-TICK-9 the v2 path of drive reads no RR loss and no repeat NACK — its layer is set by the target rate alone: {v2_path:?}");
}
