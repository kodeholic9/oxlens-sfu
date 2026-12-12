// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:AFF.S.select_moved · 연:AFF.S.left_other · 운영:RULE-LOG-SPEC · 운영:RULE-LOG-KIND · 정:IMPL-ROOM-LIFE · 정:RULE-GC-EDGES · model: claude-opus-5-5
//! 1층 동작 — 진단 줄 · 전이 줄의 꼴: 옛 발행 방에서 옮긴 선택은 `AFF.S.select_moved` · 발행 방이 아닌 방을 떠나면 `AFF.S.left_other` · 방 TTL 회수 줄은 사유를 `in.why` 로 싣고 `spec` 이 정책 키 카탈로그 ID 다 · 떠남 줄의 사유 · 상태도 `in.*` 다(context 202612/20261210c 수리 M2 — U2-17 · U2-20). 로그를 받아 보려고 이 파일 하나에서 로거를 띄운다.

mod support;

use std::sync::mpsc::{Receiver, sync_channel};
use std::sync::{Mutex, OnceLock};

use oxsfud::gc::Why;
use oxsfud::room::Expiry;
use serde_json::json;

use support::*;

static LOG: OnceLock<Mutex<(Receiver<String>, Vec<String>)>> = OnceLock::new();

fn log() -> &'static Mutex<(Receiver<String>, Vec<String>)> {
    LOG.get_or_init(|| {
        let s = common::log::init(
            common::log::Setup { node: "l1".into(), proc_name: "oxsfud", epoch: None, sink: common::log::Sink::Inproc, log_dir: None },
            &common::policy::Policy::default(),
        );
        let (tx, rx) = sync_channel(65_536);
        s.attach_inproc(tx);
        Mutex::new((rx, Vec::new()))
    })
}

fn seen(pred: impl Fn(&str) -> bool) -> Option<String> {
    let mut hit = None;
    wait_until(|| {
        let mut g = log().lock().expect("log");
        while let Ok(l) = g.0.try_recv() {
            g.1.push(l);
        }
        hit = g.1.iter().find(|l| pred(l)).cloned();
        hit.is_some()
    });
    hit
}

#[test]
fn affiliation_lines_name_the_moved_select_and_the_left_non_pub_room() {
    let _g = serial();
    log();
    let r1 = room(&tag("dl-r1"));
    let r2 = room(&tag("dl-r2"));
    let u = subscriber(&tag("dl-u"));
    enter(&u.p, &r1);
    enter(&u.p, &r2);
    oxsfud::aff::set_pub_room(&u.p, Some(&r1.id));
    let body = json!({ "pub_select": r2.id, "pub_select_join_id": format!("j-{}", r2.id) });
    oxsfud::ops::media::affiliation(&ctx_of(&u.p), &body).expect("stand check — the select is taken");
    let user = u.p.user.clone();
    let line = seen(|l| l.contains("AFF.S.select") && l.contains(&user));
    assert!(
        line.as_deref().is_some_and(|l| l.contains("spec=AFF.S.select_moved")),
        "연:AFF.S.select_moved — a pub_select away from an old pub room on this server is the moved case: {line:?}"
    );
    oxsfud::gc::leave(&u.p, &r1.id, Why::Leave, false);
    let left = seen(|l| l.contains("AFF.S.left") && l.contains(&user));
    assert!(
        left.as_deref().is_some_and(|l| l.contains("spec=AFF.S.left_other")),
        "연:AFF.S.left_other — leaving a room that is not the pub room has its own case line: {left:?}"
    );
    let gc = seen(|l| l.contains("SV-RULE-GC-EDGES") && l.contains(&user) && l.contains("gc: left"));
    assert!(
        gc.as_deref().is_some_and(|l| l.contains("in.why=leave") && !l.contains("left via")),
        "운영:RULE-LOG-SPEC 판단에 쓴 값은 in.<이름> — the reason of the leave is a field, not prose: {gc:?}"
    );
}

#[test]
fn a_ttl_reap_line_carries_its_reason_and_the_policy_key() {
    let _g = serial();
    log();
    let r = room(&tag("dl-ttl"));
    let id = r.id.clone();
    drive(oxsfud::ops::rooms::expire_room(&r, Expiry::Ttl));
    let line = seen(|l| l.contains("room removed") && l.contains(&id));
    assert!(
        line.as_deref().is_some_and(|l| l.contains("in.why=ttl") && l.contains("spec=PL-KEY-HUB-ROOM-UNUSED-TTL-SECS")),
        "정:IMPL-ROOM-LIFE 운영:RULE-LOG-SPEC — the reap line names its reason (in.why) and the TTL key it ran on (never joined = unused TTL): {line:?}"
    );
}
