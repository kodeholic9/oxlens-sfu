// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-BOT-UNIT · 정:RULE-OPS-OBSERVE · 연:ROOM.http.BOT_PROBE · 정:IMPL-CFG-SYSTEM-FILE · model: claude-opus-5-5
//! 1층 봇 방 진단 — 주기 판단(사건 · 끝난 뒤 1초 · 활동 1초 · 유휴 5초 · 무거운 칸 5초) · 명단 · 화자 사건 · 무거운 칸 빼기 · 못 물은 사람 · 동작 이력 seq 거름 · 하드웨어 처음 · 바뀐 때만 · 파일 하나에 덧붙여 씀 · 쓰기 실패가 방 일을 멈추지 않음 · 한 번에 하나만 묻는다 · 보관 지우기 · 에코 봇 쪽 칸(VP8 키프레임 크기 · 되울림) · 인자 `--data-root` · `--bot-keep-days`.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

use oxbotd::diag::{self, Clock, Ctl, Runner, Shot, Why, next};
use oxbotd::echo;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

fn tmp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("oxbotd-l1-{name}-{}-{}", std::process::id(), common::now_ms()));
    let _ = std::fs::remove_dir_all(&d);
    d
}

#[test]
fn the_sheet_comes_on_an_event_after_the_end_and_by_one_or_five_seconds() {
    let c = Clock::default();
    assert_eq!(next(&c, 0, false, true, false), Some(Shot { why: Why::Event, heavy: true }), "S-sym-IMPL-OPS-BOT-UNIT-17 — 사건이면 사람이 없어도 한 장 · 무거운 칸");
    assert_eq!(next(&c, 0, false, false, false), None, "사람이 없고 사건도 없으면 묻지 않는다");
    let mut c = Clock::default();
    diag::fired(&mut c, Shot { why: Why::Event, heavy: true }, 1_000, Some(diag::AFTER_END_MS));
    assert_eq!(next(&c, 1_500, true, false, true), None, "활동 1초 안");
    assert_eq!(next(&c, 2_000, true, false, true), Some(Shot { why: Why::After, heavy: true }), "정:IMPL-OPS-BOT-UNIT 진단 ③ 끝난 뒤 1초");
    diag::fired(&mut c, Shot { why: Why::After, heavy: true }, 2_000, None);
    assert_eq!(c.follow_at, None);
    assert_eq!(next(&c, 3_000, true, false, true), Some(Shot { why: Why::Active, heavy: false }), "활동 중 1초 · 무거운 칸은 5초마다");
    diag::fired(&mut c, Shot { why: Why::Active, heavy: false }, 3_000, None);
    assert_eq!(next(&c, 7_000, true, false, true), Some(Shot { why: Why::Active, heavy: true }), "지난 무거운 장 뒤 5초");
    diag::fired(&mut c, Shot { why: Why::Active, heavy: true }, 7_000, None);
    assert_eq!(next(&c, 8_000, false, false, true), None, "유휴는 5초");
    assert_eq!(next(&c, 12_000, false, false, true), Some(Shot { why: Why::Idle, heavy: true }), "유휴 5초 · 무거운 칸");
}

#[test]
fn roster_and_speaker_become_events_and_the_bot_itself_is_not_a_speaker() {
    let n = diag::roster_notes(&["a".into()], &["b".into()], 5);
    assert_eq!(n.iter().map(|x| x.what.as_str()).collect::<Vec<_>>(), vec!["person_joined", "person_left"]);
    let me = "bot-echo-n-r";
    assert_eq!(diag::speaker_note(None, Some("u1"), me, 1).map(|n| n.what), Some("floor_taken".into()));
    assert_eq!(diag::speaker_note(Some("u1"), None, me, 1).map(|n| n.what), Some("floor_released".into()));
    assert_eq!(diag::speaker_note(None, Some(me), me, 1), None, "봇의 되울림은 echo_start 가 말한다");
    assert_eq!(diag::speaker_note(Some("u1"), Some(me), me, 1).map(|n| n.what), Some("floor_released".into()));
}

#[test]
fn heavy_fields_are_left_out_between_heavy_sheets_and_a_refused_person_keeps_the_code() {
    let body = json!({ "user_id": "u", "sessions": [{ "session": "s", "result": { "devices": [1], "permissions": {}, "env": {}, "state": {} } }] });
    let light = diag::probe_entry(diag::Asked { user: "u".into(), status: Some(200), body: Some(body.clone()), t0: 0, t1: 0 }, false);
    let r = &light["sessions"][0]["result"];
    assert!(r.get("devices").is_none() && r.get("permissions").is_none() && r.get("env").is_none() && r.get("state").is_some(), "정:IMPL-OPS-BOT-UNIT 진단 ③ 무거운 칸");
    let heavy = diag::probe_entry(diag::Asked { user: "u".into(), status: Some(200), body: Some(body), t0: 0, t1: 0 }, true);
    assert!(heavy["sessions"][0]["result"].get("devices").is_some());
    let refused = diag::probe_entry(diag::Asked { user: "u".into(), status: Some(404), body: Some(json!({ "code": 3002 })), t0: 0, t1: 0 }, true);
    assert_eq!(refused["error"], json!({ "status": 404, "code": 3002 }));
    let unreached = diag::probe_entry(diag::Asked { user: "u".into(), status: None, body: None, t0: 0, t1: 0 }, true);
    assert_eq!(unreached["error"]["status"], json!(0));
}

#[test]
fn actions_are_written_once_by_seq_and_hardware_only_when_first_seen_or_changed() {
    let sheet = |acts: &[u64], hw: Value| json!({ "user_id": "u", "sessions": [
        { "session": "s1", "result": { "actions": acts.iter().map(|q| json!({ "seq": q, "method": "m" })).collect::<Vec<_>>(), "hardware": hw } },
        { "session": "s2", "result": { "actions": [{ "seq": 1, "method": "m" }] } }
    ] });
    let mut seen = std::collections::BTreeMap::new();
    let mut a = sheet(&[1, 2, 3], json!({ "cores": 8 }));
    diag::thin(&mut a, &mut seen);
    let seqs = |v: &Value, i: usize| v["sessions"][i]["result"]["actions"].as_array().map(|l| l.iter().map(|x| x["seq"].as_u64().unwrap()).collect::<Vec<_>>());
    assert_eq!((seqs(&a, 0), a["sessions"][0]["result"]["hardware"].clone()), (Some(vec![1, 2, 3]), json!({ "cores": 8 })), "S-sym-IMPL-OPS-BOT-UNIT-21 처음 본 것은 그대로");
    let mut b = sheet(&[2, 3, 4, 5], json!({ "cores": 8 }));
    diag::thin(&mut b, &mut seen);
    assert_eq!(seqs(&b, 0), Some(vec![4, 5]), "S-sym-IMPL-OPS-BOT-UNIT-21 적은 seq 는 거른다(클라는 15건 통째로)");
    assert!(b["sessions"][0]["result"].get("hardware").is_none(), "S-sym-IMPL-OPS-BOT-UNIT-21 같은 하드웨어는 다시 적지 않는다");
    assert_eq!(seqs(&b, 1), None, "세션마다 따로 — s2 의 seq 1 은 이미 적었다 · 남은 것이 없으면 칸을 뺀다");
    let mut c = sheet(&[5], json!({ "cores": 4 }));
    diag::thin(&mut c, &mut seen);
    assert_eq!((seqs(&c, 0), c["sessions"][0]["result"]["hardware"].clone()), (None, json!({ "cores": 4 })), "S-sym-IMPL-OPS-BOT-UNIT-21 바뀐 하드웨어는 적는다");
    let mut refused = json!({ "user_id": "u", "error": { "status": 404 } });
    diag::thin(&mut refused, &mut seen);
    assert_eq!(refused, json!({ "user_id": "u", "error": { "status": 404 } }));
}

#[test]
fn one_room_is_one_file_appended_across_job_runs() {
    let root = tmp("append");
    for run in 0..2 {
        let mut w = diag::Writer::open(Some(&root), "r1", "node-a");
        w.write(&json!({ "line": "open", "run": run }));
        w.write(&json!({ "line": "close", "run": run }));
    }
    let p = common::botdiag::file_of(&root, "r1", "node-a").unwrap();
    let text = std::fs::read_to_string(&p).unwrap();
    let lines: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.len(), 4, "S-sym-IMPL-OPS-BOT-UNIT-16 — 방 작업을 다시 열어도 같은 파일에 덧붙인다");
    assert_eq!(std::fs::read_dir(p.parent().unwrap()).unwrap().count(), 1, "S-sym-IMPL-OPS-BOT-UNIT-16 — 방 하나 = 파일 하나");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_write_failure_does_not_stop_anything() {
    let root = tmp("fail");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join(common::botdiag::DIR), b"not a dir").unwrap();
    let mut w = diag::Writer::open(Some(&root), "r1", "n");
    w.write(&json!({ "line": "open" }));
    w.write(&json!({ "line": "close" }));
    let mut none = diag::Writer::open(None, "r1", "n");
    none.write(&json!({ "line": "open" }));
    assert!(none.path().is_none(), "S-sym-IMPL-OPS-BOT-UNIT-19 — 자리가 없으면 쓰지 않고 지나간다(패닉 · 실패 전파 없음)");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn old_files_are_swept_by_keep_days() {
    let now = SystemTime::now();
    assert!(diag::stale(now - Duration::from_secs(31 * 86_400), now, 30));
    assert!(!diag::stale(now - Duration::from_secs(29 * 86_400), now, 30));
    let root = tmp("sweep");
    let mut w = diag::Writer::open(Some(&root), "r1", "n");
    w.write(&json!({ "line": "open" }));
    assert_eq!(diag::sweep(&root, 30, now), 0, "기한 안이면 남긴다");
    assert_eq!(diag::sweep(&root, 0, now + Duration::from_secs(10)), 1, "정:IMPL-OPS-BOT-UNIT 진단 ⑥ 기한 넘긴 파일을 지운다");
    assert!(!root.join("bot").join("r1").exists(), "빈 방 폴더도 지운다");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn vp8_key_size_reads_the_keyframe_header_and_nothing_else() {
    let mut k = vec![0x10, 0x02, 0x00, 0x9d, 0x01, 0x2a];
    k.extend_from_slice(&1280u16.to_le_bytes());
    k.extend_from_slice(&720u16.to_le_bytes());
    assert_eq!(echo::vp8_key_size(&k), Some((1280, 720)), "정:IMPL-OPS-BOT-UNIT 에코 — 진단 칸 키프레임 크기");
    let mut delta = k.clone();
    delta[0] |= 1;
    assert_eq!(echo::vp8_key_size(&delta), None);
    assert_eq!(echo::vp8_key_size(&[0x00, 0x00, 0x00, 0x00]), None, "H264 · 짧은 프레임은 칸을 뺀다");
    let v = echo::echo_view(&echo::VoiceView { state: "listening", speaker: None, holding: 0, returns: 2, last: Some(echo::Spoken { heard: 100, sent: 100, tail: 6, bytes: 4000 }) }, vec![], None);
    assert_eq!(v["voice"]["last"], json!({ "heard": 100, "sent": 100, "tail": 6, "bytes": 4000 }));
    let h = |n: usize| echo::Heard { ts: 0, payload: bytes::Bytes::from(vec![0u8; n]) };
    assert_eq!(echo::heard_bytes(&[h(3), h(80), h(1)]), (84, 80), "담은 바이트 · 가장 큰 프레임 — 무음 프레임(3)만이면 말소리가 아니다");
    assert!(v.get("cap").is_none() && v["voice"].get("speaker").is_none(), "모르는 칸은 뺀다");
}

#[test]
fn the_unit_needs_a_data_root_and_reads_keep_days() {
    let base = ["--id", "n", "--bus-namespace", "x", "--bus-connect", "tcp/1:1", "--system", "/s", "--hub-base", "http://127.0.0.1:1", "--grpc-listen", "127.0.0.1:1", "--policy", "/p.toml"];
    let argv = |extra: &[&str]| base.iter().chain(extra.iter()).map(|s| s.to_string()).collect::<Vec<_>>();
    assert!(oxbotd::unit::parse(argv(&[])).is_err(), "정:IMPL-CFG-SYSTEM-FILE — 봇 유닛은 --data-root 를 받는다");
    let a = oxbotd::unit::parse(argv(&["--data-root", "/d"])).unwrap();
    assert_eq!((a.root.display().to_string(), a.keep_days), ("/d".into(), common::system::BOT_KEEP_DAYS_DEFAULT));
    let b = oxbotd::unit::parse(argv(&["--data-root", "/d", "--bot-keep-days", "7"])).unwrap();
    assert_eq!(b.keep_days, 7);
}

async fn slow_hub(delay: Duration) -> (u16, Arc<AtomicUsize>, Arc<AtomicUsize>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = l.local_addr().unwrap().port();
    let (now, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    let (n2, m2) = (now.clone(), most.clone());
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = l.accept().await else { return };
            let (n, m) = (n2.clone(), m2.clone());
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let k = s.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..k]).to_string();
                let probe = head.contains("/probe/");
                if probe {
                    let c = n.fetch_add(1, Ordering::SeqCst) + 1;
                    m.fetch_max(c, Ordering::SeqCst);
                    tokio::time::sleep(delay).await;
                    n.fetch_sub(1, Ordering::SeqCst);
                }
                let body = if probe { r#"{"user_id":"u1","sessions":[]}"#.to_string() } else { r#"{"token":"t","expires_in":600}"#.to_string() };
                let resp = format!("HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
                let _ = s.write_all(resp.as_bytes()).await;
            });
        }
    });
    (port, now, most)
}

#[tokio::test]
async fn one_probe_at_a_time_and_events_wait_for_the_next_sheet() {
    let (port, _now, most) = slow_hub(Duration::from_millis(300)).await;
    let root = tmp("one");
    let hub = oxtapd::hub_of(&format!("http://127.0.0.1:{port}"), None).unwrap();
    let (d, ctl, task) = diag::start(Runner {
        hub,
        account: oxtapd::Account { key: "k".into(), secret: "s".into() },
        root: Some(root.clone()),
        node: "n".into(),
        room: "r1".into(),
        kind: "echo".into(),
        me: "bot-echo-n-r1".into(),
        build: "b".into(),
    });
    ctl.send(Ctl::Persons(vec!["u1".into()])).unwrap();
    for i in 0..10 {
        d.note("command", diag::one("i", json!(i)));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_millis(900)).await;
    ctl.send(Ctl::Stop("room_closed".into())).unwrap();
    drop(d);
    tokio::time::timeout(Duration::from_secs(5), task).await.unwrap().unwrap();
    assert_eq!(most.load(Ordering::SeqCst), 1, "S-sym-IMPL-OPS-BOT-UNIT-18 — 묻는 동안 다음 묻기를 겹쳐 내지 않는다");
    let text = std::fs::read_to_string(common::botdiag::file_of(&root, "r1", "n").unwrap()).unwrap();
    let lines: Vec<Value> = text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.first().map(|l| l["line"].clone()), Some(json!("open")));
    assert_eq!(lines.last().map(|l| (l["line"].clone(), l["why"].clone())), Some((json!("close"), json!("room_closed"))), "정:IMPL-OPS-BOT-UNIT 진단 ② 닫는 줄 · 까닭");
    let events: usize = lines.iter().map(|l| l["events"].as_array().map_or(0, |a| a.iter().filter(|e| e["what"] == "command").count())).sum();
    assert_eq!(events, 10, "S-sym-IMPL-OPS-BOT-UNIT-17 — 묻는 동안 든 사건은 다음 장에 실린다(빠짐 0)");
    let sheets = lines.iter().filter(|l| l["line"] == "probe" && l["why"] == "event").count();
    assert!(sheets < 10, "묻는 동안 든 사건은 한 장으로 묶인다 — 장 {sheets}");
    assert!(lines.iter().filter(|l| l["line"] == "probe").all(|l| l["probes"][0]["user_id"] == "u1"));
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_bot_keeps_its_own_cursor_per_person_and_drops_it_when_not_one_session() {
    let one = json!({ "user_id": "u", "sessions": [{ "session": "s1", "result": { "last_seq": 42, "clock": { "start": 1_000, "end": 1_004 } } }] });
    let c = diag::cursor_of(&one).expect("정:IMPL-OPS-BOT-UNIT 진단 ② 커서 — 세션 하나면 앞 답의 last_seq · clock.start");
    assert_eq!((c.session.as_str(), c.seq, c.at), ("s1", 42, 1_000), "정:IMPL-OPS-BOT-UNIT 진단 ② 커서 값 그대로");
    assert_eq!(diag::probe_path("r1", "u", Some(&c)), "/rooms/r1/probe/u?since_seq=42&since_at=1000", "연:RULE-AUX-PROBE-PARAMS 봇의 커서를 ?since_seq · ?since_at 으로");
    assert_eq!(diag::probe_path("r1", "u", None), "/rooms/r1/probe/u");
    let two = json!({ "user_id": "u", "sessions": [{ "session": "a", "result": { "last_seq": 1, "clock": { "start": 1, "end": 2 } } }, { "session": "b", "result": { "last_seq": 2, "clock": { "start": 1, "end": 2 } } }] });
    assert!(diag::cursor_of(&two).is_none(), "정:IMPL-OPS-BOT-UNIT 진단 ② 세션이 둘이면 커서 없이(커서는 세션마다다)");
    let old = json!({ "user_id": "u", "sessions": [{ "session": "s", "result": { "state": {} } }] });
    assert!(diag::cursor_of(&old).is_none(), "커서 칸이 없는 클라면 커서 없이");
    let timeout = json!({ "user_id": "u", "sessions": [{ "session": "s", "timeout": true }] });
    assert!(diag::cursor_of(&timeout).is_none());
    let keep = |prev: &diag::Cursor, st: Option<u16>, b: Option<&Value>| diag::next_cursor(Some(prev.clone()), st, b);
    let in_s1 = json!({ "user_id": "u", "sessions": [{ "session": "s1", "timeout": true }] });
    assert_eq!(keep(&c, Some(200), Some(&in_s1)), Some(c.clone()), "정:IMPL-OPS-BOT-UNIT 진단 ② 답이 없는 판(시한 넘김)은 커서를 그대로 — 커서 없이 물어 최근 것을 다시 싣지 않게");
    assert_eq!(keep(&c, None, None), Some(c.clone()), "못 물은 판도 그대로");
    assert_eq!(keep(&c, Some(200), Some(&timeout)), None, "다른 세션의 시한 넘김이면 버린다");
    assert_eq!(keep(&c, Some(200), Some(&two)), None, "세션이 둘이면 커서 없이");
    assert_eq!(keep(&c, Some(200), Some(&old)), None, "커서 칸이 없는 클라면 버린다");
    let next = json!({ "user_id": "u", "sessions": [{ "session": "s2", "result": { "last_seq": 3, "clock": { "start": 9, "end": 9 } } }] });
    assert_eq!(keep(&c, Some(200), Some(&next)).map(|x| (x.session, x.seq)), Some(("s2".to_string(), 3)), "세션이 바뀌면 이 답에서 다시 잡는다");
}

#[test]
fn clock_sync_is_the_ntp_midpoint_of_ask_and_answer() {
    assert_eq!(diag::clock_sync(1_000, 1_100, 5_040, 5_060), (80, 4_000), "정:IMPL-OPS-BOT-UNIT 진단 ② clock_sync — rtt = (t1 − t0) − (end − start) · offset = ((start − t0) + (end − t1)) / 2");
    assert_eq!(diag::clock_sync(1_000, 1_020, 990, 1_000), (10, -15), "클라 시계가 뒤면 음수");
    let body = json!({ "user_id": "u", "sessions": [{ "session": "s", "result": { "clock": { "start": 5_040, "end": 5_060 } } }, { "session": "t", "timeout": true }] });
    let e = diag::probe_entry(diag::Asked { user: "u".into(), status: Some(200), body: Some(body), t0: 1_000, t1: 1_100 }, true);
    assert_eq!(e["sessions"][0]["clock_sync"], json!({ "rtt_ms": 80, "offset_ms": 4_000 }), "정:IMPL-OPS-BOT-UNIT 진단 ② 세션마다 clock_sync");
    assert!(e["sessions"][1].get("clock_sync").is_none(), "결과에 clock 이 없으면 뺀다");
}
