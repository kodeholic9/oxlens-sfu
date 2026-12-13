// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-REC-UNIT · 운영:RULE-BOOT-ARGS · 운영:RULE-LOG-TRANSITION · 운영:RULE-READ-HISTORY · 운영:RULE-CTL-LOG-LEVEL · 정:RULE-OPS-SUPERVISOR · model: claude-opus-5-5
//! 1층 녹음 유닛 기동 · 운영 표면 — 동작으로 잰다: 실행 파일의 기동 줄은 기동 줄 꼴(`kind=ev spec=SV-STATE-UNIT-STATE build=… part`)에 인자 · 정책 로깅 값 전량을 싣는다(정책은 `--policy` 의 파일) · `--policy` 없으면 기동 실패 · 로그 수준 덮기(`LogLevel`)를 받아 제 수준을 바꾼다 · 끝난 방 작업은 맵에서 빠진다 · 정지 예산은 hub 의 정지 유예 안이다.

use std::collections::HashMap;
use std::time::Duration;

use common::envelope::{CallKind, Envelope, Reply};

#[path = "boot_support/mod.rs"]
mod boot_support;
use boot_support::boot_lines;

#[test]
fn the_rec_unit_boot_line_is_a_boot_line_with_args_and_policy_values() {
    let lines = boot_lines(env!("CARGO_BIN_EXE_oxtapd"), "rec", "rec");
    let boot: Vec<&String> = lines.iter().filter(|l| l.contains(" spec=SV-STATE-UNIT-STATE ") && l.contains("rec unit boot")).collect();
    assert!(!boot.is_empty(), "운영:RULE-LOG-TRANSITION — 녹음 유닛 기동 줄이 나온다: {lines:#?}");
    let first = boot.iter().find(|l| l.contains(" part=1 ")).copied().unwrap_or_else(|| panic!("part=1 줄: {boot:#?}"));
    assert!(first.contains(" proc=peer kind=ev ") && first.contains(" build=") && !first.contains(" build=\"\""), "운영:RULE-LOG-TRANSITION 기동 줄 — kind=ev · spec=SV-STATE-UNIT-STATE · build = 빌드 신원(빈 값 아님) · proc=peer: {first}");
    assert!(first.contains(" epoch="), "기동 신원(epoch)을 싣는다: {first}");
    let all = boot.iter().map(|l| l.as_str()).collect::<Vec<_>>().join(" ");
    for want in ["policy=", "rec_keep_days=30", "restart.intensity_max=", "kinds=raw,talk,tracks", "logging.level=warn"] {
        assert!(all.contains(want), "운영:RULE-BOOT-ARGS 기동 배너 = 해석된 최종값 전량 — {want} (정책은 --policy 의 파일 값): {all}");
    }
}

#[test]
fn the_rec_unit_does_not_start_without_its_policy_file() {
    let base: Vec<String> = ["--id", "n1", "--bus-namespace", "t", "--bus-connect", "tcp/1", "--data-root", "/d", "--system", "/s.toml", "--hub-base", "http://h:1/m", "--grpc-listen", "127.0.0.1:1"].iter().map(|s| s.to_string()).collect();
    assert!(oxtapd::unit::parse(base.clone()).is_err(), "정:IMPL-CFG-SYSTEM-FILE — hub 가 넘기는 --policy 가 없으면 기동 실패(Policy::default 로 말없이 뜨지 않는다)");
    let mut with = base;
    with.extend(["--policy".to_string(), "/p.toml".to_string()]);
    assert!(oxtapd::unit::parse(with).is_ok());
}

#[test]
fn the_rec_unit_takes_the_log_level_override() {
    let policy = common::policy::Policy::parse("").expect("policy");
    let sender = common::log::init(common::log::Setup { node: "n1".into(), proc_name: "peer", epoch: Some("e1".into()), sink: common::log::Sink::Stdout, log_dir: None }, &policy);
    let mut env = Envelope::new(CallKind::LogLevel);
    env.body = serde_json::json!({ "level": "debug", "until": 4_102_444_800_000u64 });
    match oxtapd::admin_answer(&env, 0, None, &[]) {
        Reply::Ok { body } => assert_eq!((body["to"].as_str(), body["until"].as_u64()), (Some("debug"), Some(4_102_444_800_000)), "운영:RULE-CTL-LOG-LEVEL — 유닛이 LogLevel 을 받아 답한다(UNKNOWN_OP 가 아니다)"),
        other => panic!("운영:RULE-CTL-LOG-LEVEL — 녹음 유닛이 수준 덮기를 받아야 한다: {other:?}"),
    }
    assert_eq!(
        sender.level_override().map(|(l, until)| (l, until.abs_diff(common::clock::steady_of(4_102_444_800_000)) <= 1_000)),
        Some((common::policy::LoggingLevel::Debug, true)),
        "제 보내는 쪽 수준이 바뀐다(until 까지 — 받은 벽시계 시각을 제 단조 시계로 옮겨 잰다)"
    );
}

#[tokio::test]
async fn finished_room_jobs_leave_the_room_map() {
    let mut rooms: HashMap<String, ((), tokio::task::JoinHandle<()>)> = HashMap::new();
    rooms.insert("gone".into(), ((), tokio::spawn(async {})));
    rooms.insert("live".into(), ((), tokio::spawn(async { tokio::time::sleep(Duration::from_secs(30)).await })));
    tokio::time::sleep(Duration::from_millis(50)).await;
    oxtapd::unit::prune_finished(&mut rooms);
    assert_eq!(rooms.keys().cloned().collect::<Vec<_>>(), vec!["live".to_string()], "정:IMPL-OPS-REC-UNIT · 정:IMPL-OPS-BOT-UNIT — 끝난 방 작업(태스크 · 통로)은 맵에서 빠진다(방 id 가 매번 새로 지어지는 봇 방에서 쌓이지 않게)");
}

#[test]
fn the_unit_stop_budget_fits_inside_the_hub_stop_grace() {
    let now = tokio::time::Instant::now();
    let budget = oxtapd::unit::stop_deadline(now) - now;
    assert!(
        budget + Duration::from_millis(200) < common::system::UNIT_STOP_GRACE,
        "S-sym-RULE-OPS-SUPERVISOR-8 정:RULE-OPS-SUPERVISOR 정지 유예 하나 — 방 작업 닫기 · 알림 · 로그 비우기가 hub 의 SIGTERM→SIGKILL 유예({:?}) 안에 끝난다(예산 {budget:?})",
        common::system::UNIT_STOP_GRACE
    );
}
