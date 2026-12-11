// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-REC-UNIT · 정:IMPL-SES-TOKEN-ISSUE · 정:IMPL-CFG-SYSTEM-FILE · 운영:RULE-BOOT-ARGS · model: claude-opus-5-5
//! 1층 녹음 유닛은 넘겨받는 토큰 없이 뜬다 — 인자는 시스템 파일 경로(`--system`)이고 `--token` 은 모르는 인자다(게이트웨이가 토큰을 지어 넘기는 길이 없다 · 유닛이 녹음 계정으로 `/auth/token` 을 스스로 부른다).

fn base() -> Vec<String> {
    ["--id", "n1", "--bus-namespace", "t", "--bus-connect", "tcp/1", "--data-root", "/d", "--hub-base", "http://h:1/m", "--grpc-listen", "127.0.0.1:1", "--policy", "/etc/ox/policy.toml"].iter().map(|s| s.to_string()).collect()
}

#[test]
fn the_rec_unit_starts_with_the_system_file_and_without_a_handed_token() {
    let mut with_system = base();
    with_system.extend(["--system".to_string(), "/etc/ox/system.toml".to_string()]);
    assert!(oxtapd::unit::parse(with_system).is_ok(), "정:IMPL-CFG-SYSTEM-FILE rec 유닛 인자 — --system 하나로 뜬다(토큰 인자 없이)");
    assert!(oxtapd::unit::parse(base()).is_err(), "--system 이 없으면 기동 실패(녹음 계정을 못 읽는다)");
    let mut handed = base();
    handed.extend(["--system".to_string(), "/etc/ox/system.toml".to_string(), "--token".to_string(), "t".to_string()]);
    assert!(oxtapd::unit::parse(handed).is_err(), "정:IMPL-SES-TOKEN-ISSUE 발급 경로는 하나 — --token 은 모르는 인자(운영:RULE-BOOT-ARGS)");
}
