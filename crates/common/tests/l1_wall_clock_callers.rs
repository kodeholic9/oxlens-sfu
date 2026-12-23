// author: kodeholic (powered by Claude)
// spec: v1.14 · 운영:RULE-LOG-KEYS · model: claude-opus-5-5
//! 1층 소스 가드 — 미디어 서버 · 게이트웨이 제품 소스에서 벽시계(`common::now_ms` · `SystemTime::now`)를 부르는 곳은 밖으로 내는 시각 자리뿐이다. 시한 · 간격 · 순서는 `common::clock` 단조 시계로 잰다 — 목록 밖에서 벽시계를 새로 부르면 빨강(벽시계가 뒤로 가거나 멈추면 시한이 늦고 앞으로 뛰면 이르다 · 되감기 자극은 게이트에 없어 동작 시험이 못 잡는다 · context 202612/20261210c hub 단조 시계).

use std::path::Path;

fn sites(krate: &str) -> Vec<String> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(krate).join("src");
    let mut out = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            if p.extension().and_then(|x| x.to_str()) != Some("rs") {
                continue;
            }
            let rel = p.strip_prefix(&root).map(|x| x.display().to_string()).unwrap_or_default();
            let text = std::fs::read_to_string(&p).unwrap_or_default();
            let mut func = String::new();
            for line in text.lines() {
                let t = line.trim_start();
                if t.starts_with("#[cfg(test)]") {
                    break;
                }
                if line.len() - t.len() <= 4 {
                    for head in ["pub fn ", "pub(crate) fn ", "fn ", "pub async fn ", "pub(crate) async fn ", "async fn "] {
                        if let Some(rest) = t.strip_prefix(head) {
                            func = rest.split(['(', '<']).next().unwrap_or("").to_string();
                            break;
                        }
                    }
                }
                let imported = t.starts_with("use ") && t.contains("common") && t.contains("now_ms");
                if line.contains("common::now_ms") || line.contains("SystemTime::now") || imported {
                    out.push(format!("{krate}/{rel} {func}"));
                }
            }
        }
    }
    out.sort();
    out
}

#[test]
fn the_wall_clock_is_read_only_where_a_time_goes_out() {
    let allowed: &[(&str, &str)] = &[
        ("oxsfud/room/mod.rs new", "방 created_at"),
        ("oxsfud/ops/rooms.rs new_peer", "Peer created_at"),
        ("oxsfud/ops/floor.rs wall", "발언권 단조 시각을 밖으로 낼 때의 벽시계"),
        ("oxsfud/ops/floor.rs talk_steps", "발언 재허가 deadline(발언 알림)"),
        ("oxsfud/ops/floor.rs talk_start", "발언 시작 시각 · 발언 id"),
        ("oxhubd/chat/store.rs now_or", "메시지 t"),
        ("oxhubd/chat/mod.rs purge_loop", "채팅 보존 기준"),
        ("oxhubd/ops/mod.rs room_notice", "사실 t · 사실 id"),
        ("oxhubd/ops/mod.rs room_notice", "재료 사실 t · 사실 id"),
        ("oxhubd/ops/http.rs a_history", "로그 이력 질의 창"),
        ("oxhubd/ops/admin.rs user_media", "응답 now"),
        ("oxhubd/ops/admin.rs bus_links", "응답 now"),
        ("oxhubd/ops/admin.rs log_level", "응답 · 유닛에 넘기는 until"),
        ("oxhubd/ses/token.rs secs_now", "JWT iat · exp"),
        ("oxhubd/ses/mod.rs bind", "세션 created_at"),
        ("oxhubd/ses/mod.rs resume_session", "넘겨받은 세션 created_at"),
        ("oxhubd/hook/webhook.rs deliver", "webhook id"),
        ("oxhubd/hook/webhook.rs deliver", "webhook 서명 ts"),
        ("oxhubd/hook/zgate/mod.rs conn", "3rd 연결 cid 열린 시각"),
        ("oxhubd/chat/file/http.rs create", "파일 created_t · expires_at(만들기 응답 — 연:RULE-CHAT-FILE-UPLOAD)"),
        ("oxhubd/chat/file/http.rs end", "파일 done_t(정리가 저장된 벽시계 시각과 견준다 — 정:IMPL-CHAT-FILE-SWEEP)"),
        ("oxhubd/chat/file/mod.rs sweep_loop", "파일 정리 기준(저장된 벽시계 시각과 견준다 — 정:IMPL-CHAT-FILE-SWEEP)"),
        ("oxhubd/chat/file/disk.rs sweep_parts", "남은 .part 의 나이(파일 시스템의 수정 시각은 벽시계다 — 정:IMPL-CHAT-FILE-SWEEP 3)"),
        ("oxhubd/chat/file/mod.rs upload", "s3 서명 PUT 수명 = 저장된 expires_at 까지"),
        ("oxhubd/chat/file/s3.rs creds", "인스턴스 역할 자격의 Expiration(밖의 벽시계 시각)"),
        ("oxhubd/chat/file/s3.rs url", "SigV4 X-Amz-Date(서명 주소에 실려 나간다)"),
    ];
    let mut want: Vec<String> = allowed.iter().map(|(s, _)| s.to_string()).collect();
    want.sort();
    let mut got = sites("oxsfud");
    got.extend(sites("oxhubd"));
    got.sort();
    assert!(got.len() >= 10, "stand check — the product sources were read ({got:?})");
    assert_eq!(got, want, "운영:RULE-LOG-KEYS 「한 프로세스 안의 순서 · 간격은 mono — 타이머 만료를 ts 로 재면 그 순간 틀린다」 — the wall clock is read only where a time goes out; a deadline · interval · order uses common::clock");
}
