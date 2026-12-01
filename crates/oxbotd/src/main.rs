// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-BOT-UNIT · model: claude-opus-5-5
//! 봇 유닛 실행 파일 — 기본 등록부(`echo`)로 `oxbotd::unit` 을 띄운다.

#[tokio::main]
async fn main() {
    oxbotd::unit::main_with(oxbotd::Registry::defaults()).await
}
