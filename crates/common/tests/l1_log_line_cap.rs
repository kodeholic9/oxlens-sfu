// author: kodeholic (powered by Claude)
// spec: v1.14 · 운영:RULE-LOG-SENDER · 운영:RULE-LOG-LEVEL · 정:RULE-OPS-LOGGER · model: claude-opus-5-5
//! 1층 로그 줄 — 줄 상한은 줄 전체에 선다(`msg` 를 다 잘라도 넘으면 뒤 칸부터 뺀다 · `msg` 없는 줄도) · 넘은 줄은 `truncated=1` · 머리 · 상관 키는 남는다 · `OX_LOG_LEVEL` 이 수준 꼴이 아니면 정책값으로 뜨고 그 값을 알린다(말없이 버리지 않는다).

use common::log::line::{Head, Line};
use common::policy::{LoggingLevel, Policy};

fn head() -> Head {
    Head { node: "n1".into(), proc_name: "sfu" }
}

#[test]
fn a_line_without_msg_is_held_under_the_cap_too() {
    let mut l = Line::new(common::log::Kind::Stat).key("room", "r1");
    for i in 0..80 {
        l = l.rec(&format!("counter_{i:02}"), 1_000_000 + i);
    }
    let s = l.render(&head(), "T", 1, 512);
    assert!(s.len() <= 512, "운영:RULE-LOG-SENDER 줄 상한 — msg 없는 줄도 상한 안(넘으면 EMSGSIZE 로 spool 에 새어 로거 부재로 보인다): {}", s.len());
    assert!(s.ends_with(" truncated=1") && s.contains(" room=r1 ") && s.contains(" counter_00="), "앞 칸 · 상관 키는 남고 표시가 붙는다: {s}");
}

#[test]
fn a_line_whose_fields_alone_overflow_keeps_the_head_and_a_cut_msg() {
    let mut l = Line::diag("SV-X").key("user", "u1").msg("m".repeat(50));
    for i in 0..40 {
        l = l.rec(&format!("f{i:02}"), "v".repeat(20));
    }
    let s = l.render(&head(), "T", 1, 400);
    assert!(s.len() <= 400 && s.contains(" truncated=1 msg=") && s.contains(" user=u1 "), "{} {s}", s.len());
}

#[test]
fn a_line_that_only_the_msg_overflows_is_cut_as_before() {
    let l = Line::ev("CP-X").key("session", "abcd1234").rec("from", "-").msg("x".repeat(2000));
    let s = l.render(&head(), "T", 1, 300);
    assert!(s.len() <= 300 && s.contains(" from=- truncated=1 msg=xxx"), "대조 — 칸은 다 남고 msg 만 잘린다: {s}");
    let short = Line::ev("CP-X").rec("from", "-").msg("ok").render(&head(), "T", 1, 300);
    assert!(!short.contains("truncated"), "상한 안이면 그대로: {short}");
}

#[test]
fn a_bad_ox_log_level_keeps_the_policy_level_and_is_reported() {
    let p = Policy::parse("[logging]\nlevel = \"warn\"\n").expect("policy");
    assert_eq!(common::log::env_level(Some("debug"), &p), (LoggingLevel::Debug, None), "운영:RULE-LOG-LEVEL — OX_LOG_LEVEL 이 기동 때 덮는다");
    assert_eq!(common::log::env_level(None, &p), (LoggingLevel::Warn, None));
    assert_eq!(common::log::env_level(Some(" "), &p), (LoggingLevel::Warn, None), "빈 값은 없는 것");
    assert_eq!(common::log::env_level(Some("verbose"), &p), (LoggingLevel::Warn, Some("verbose".to_string())), "꼴 밖이면 정책값 · 그 값을 알린다(진단 줄 — 말없이 무시하지 않는다)");
}
