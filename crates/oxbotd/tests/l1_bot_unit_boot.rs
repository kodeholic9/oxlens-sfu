// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-BOT-UNIT · 운영:RULE-BOOT-ARGS · 운영:RULE-LOG-TRANSITION · 운영:RULE-LOG-SENDER · 운영:LOG.log.LINE · 운영:RULE-CTL-LOG-LEVEL · model: claude-opus-5-5
//! 1층 봇 유닛 기동 · 운영 표면 — 동작으로 잰다: 기동 줄은 기동 줄 꼴(`kind=ev spec=SV-STATE-UNIT-STATE build=…`)에 인자 · 정책 로깅 값 전량 · ★줄의 `proc` 는 `bot`(녹음 유닛 `peer` 와 갈라 spool 파일 이름이 겹치지 않는다) · 로그 수준 덮기(`LogLevel`)를 받는다.

#[path = "../../oxtapd/tests/boot_support/mod.rs"]
mod boot_support;

use common::envelope::{CallKind, Envelope, Reply};

#[test]
fn the_bot_unit_boot_line_is_a_boot_line_under_its_own_proc() {
    let lines = boot_support::boot_lines(env!("CARGO_BIN_EXE_oxbotd"), "bot", "bot");
    let boot: Vec<&String> = lines.iter().filter(|l| l.contains(" spec=SV-STATE-UNIT-STATE ") && l.contains("bot unit boot")).collect();
    let first = boot.iter().find(|l| l.contains(" part=1 ")).copied().unwrap_or_else(|| panic!("운영:RULE-LOG-TRANSITION — 봇 유닛 기동 줄: {lines:#?}"));
    assert!(first.contains(" proc=bot kind=ev ") && first.contains(" build=") && !first.contains(" build=\"\""), "운영:LOG.log.LINE proc — 봇 유닛은 bot(녹음 유닛 peer 와 spool `{{node}}.{{proc}}` 이 갈린다) · 기동 줄 꼴: {first}");
    let all = boot.iter().map(|l| l.as_str()).collect::<Vec<_>>().join(" ");
    for want in ["policy=", "bot_keep_days=", "kinds=echo", "logging.level=warn"] {
        assert!(all.contains(want), "운영:RULE-BOOT-ARGS 기동 배너 전량 — {want}: {all}");
    }
}

#[test]
fn the_bot_unit_takes_the_log_level_override() {
    let policy = common::policy::Policy::parse("").expect("policy");
    let sender = common::log::init(common::log::Setup { node: "n1".into(), proc_name: oxbotd::unit::PROC, epoch: Some("e1".into()), sink: common::log::Sink::Stdout, log_dir: None }, &policy);
    let mut env = Envelope::new(CallKind::LogLevel);
    env.body = serde_json::json!({ "level": "error", "until": null });
    match oxbotd::admin_answer(&env, None, &[]) {
        Reply::Ok { body } => assert_eq!(body["to"], "error", "운영:RULE-CTL-LOG-LEVEL — 봇 유닛도 받는다"),
        other => panic!("운영:RULE-CTL-LOG-LEVEL — 봇 유닛이 수준 덮기를 받아야 한다: {other:?}"),
    }
    assert_eq!((sender.level(common::clock::steady_ms()), sender.level_override()), (common::policy::LoggingLevel::Error, None), "until 이 없으면 재기동까지");
}
