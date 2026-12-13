// author: kodeholic (powered by Claude)
// spec: v1.6 · 정:RULE-CFG-THREE-PLACES · 정:RULE-BUS-KEYSPACE · 운영:RULE-BOOT-ARGS · 운영:RULE-LOG-SENDER · 정:IMPL-FLR-TALK-REPORT · 정:IMPL-OPS-BOT-UNIT · model: claude-opus-5-5
//! hub · sfud 가 함께 쓰는 것 — 유닛의 버스 client · 값의 자리 셋(정책 · 시스템 파일 · 인자) · 빌드 신원 · 로그 줄 · 버스 키 · 발언 알림 형 · 채팅 3rd 구독 매칭 · 봇 방 진단 파일의 자리.

pub mod args;
pub mod botdiag;
pub mod bus;
pub mod clock;
pub mod envelope;
pub mod extsub;
pub mod ident;
pub mod keyspace;
pub mod log;
pub mod policy;
pub mod system;
pub mod talk;

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn os_random_bytes(n: usize) -> Option<Vec<u8>> {
    let mut buf = vec![0u8; n];
    getrandom::fill(&mut buf).ok().map(|_| buf)
}

pub fn random_bytes(n: usize) -> Vec<u8> {
    if let Some(buf) = os_random_bytes(n) {
        return buf;
    }
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    (0..n).map(|i| ((t >> ((i % 16) * 8)) as u8) ^ (i as u8).wrapping_mul(131)).collect()
}

pub fn random_hex(bytes: usize) -> String {
    random_bytes(bytes).iter().map(|b| format!("{b:02x}")).collect()
}
