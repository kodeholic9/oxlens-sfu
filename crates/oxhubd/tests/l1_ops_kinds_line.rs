// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-REC-UNIT · 운영:RULE-LOG-SPEC · model: claude-opus-5-5
//! 1층 감독자 진단 줄 — 「지원 종류 읽음」 줄은 읽은 종류를 레코드 칸 `kinds` 로 싣는다(상관 키가 아니라 말없이 빠지지 않는다) · 빈 값은 찍지 않는다.

const REC: &str = "rec-n1";

#[test]
fn the_kinds_read_line_carries_the_kinds() {
    let l = oxhubd::ops::supervisor::kinds_line("SV-IMPL-OPS-REC-UNIT", REC, &["talk".to_string(), "raw".to_string()], "rec unit record kinds read");
    let s = l.render(&common::log::line::Head { node: "n1".into(), proc_name: "hub" }, "T", 1, 1024);
    assert!(s.contains(" unit=rec-n1 ") && s.contains(" kinds=talk,raw "), "정:IMPL-OPS-REC-UNIT 결과물 소비자 — 「지원 종류 읽음」 진단 줄에 그 종류가 실린다: {s}");
    let empty = oxhubd::ops::supervisor::kinds_line("SV-IMPL-OPS-REC-UNIT", REC, &[], "m").render(&common::log::line::Head { node: "n1".into(), proc_name: "hub" }, "T", 1, 1024);
    assert!(!empty.contains("kinds="), "운영:RULE-LOG-SPEC 빈 값은 찍지 않는다: {empty}");
}
