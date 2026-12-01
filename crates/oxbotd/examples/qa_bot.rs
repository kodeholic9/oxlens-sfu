// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-BOT-UNIT · model: claude-opus-5-5
//! 시험 전용 봇 유닛 실행 파일 — 기본 등록부에 독 종류 하나를 `Registry::register` 로 더해(같은 이름이면 바꿔) `oxbotd::unit` 을 띄운다. 제품 실행 파일에는 시험 손잡이가 없다(녹음 유닛 `qa_unit` 과 같은 꼴). 독 종류의 방 일은 방이 열리자마자 패닉한다 — 방 작업 실패 → 되살림 창의 상한을 넘으면 그 방만 격리. 상한 뒤엔 사건을 받으며 머문다. 환경변수: `QA_POISON_KIND`(등록 이름 · 기본 `qa_poison`) · `QA_POISON_TIMES`(패닉 횟수 상한 · 기본 끝없음) · `QA_POISON_STATE`(횟수를 프로세스 되살림 너머로 세는 파일 · 없으면 프로세스 안에서만).

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use oxbotd::{BotKind, Method, Registry, RoomRun, RoomSession};

static FIRED: AtomicU64 = AtomicU64::new(0);

fn env(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

fn fired() -> u64 {
    match env("QA_POISON_STATE") {
        Some(p) => std::fs::read_to_string(p).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0),
        None => FIRED.load(Ordering::SeqCst),
    }
}

fn armed() -> bool {
    fired() < env("QA_POISON_TIMES").and_then(|v| v.parse().ok()).unwrap_or(u64::MAX)
}

fn fire(room: &str) -> ! {
    let n = fired() + 1;
    match env("QA_POISON_STATE") {
        Some(p) => {
            let _ = std::fs::write(p, n.to_string());
        }
        None => FIRED.store(n, Ordering::SeqCst),
    }
    tracing::warn!(kind = "diag", spec = "SV-IMPL-OPS-BOT-UNIT", room = %room, bot_kind = "qa_poison", fired = n, "qa poison fired");
    panic!("qa poison #{n} in {room}");
}

struct Poison;

impl BotKind for Poison {
    fn run(&self, mut s: RoomSession) -> RoomRun {
        Box::pin(async move {
            if armed() {
                fire(&s.room);
            }
            while s.events.recv().await.is_some() {}
            Ok(())
        })
    }

    fn methods(&self) -> &'static [Method] {
        &[]
    }
}

#[tokio::main]
async fn main() {
    let mut r = Registry::defaults();
    r.register(&env("QA_POISON_KIND").unwrap_or_else(|| "qa_poison".into()), Arc::new(Poison));
    oxbotd::unit::main_with(r).await
}
