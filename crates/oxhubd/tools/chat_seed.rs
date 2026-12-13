// author: kodeholic (powered by Claude)
// spec: v1.6 · 정:IMPL-CHAT-MEMBERSHIP · 정:IMPL-CHAT-STORE-FORMS · 연:RULE-CHAT-MEMBER-NOTICE · 연:RULE-CHAT-SPACE-ADMIN · model: claude-opus-5-5
//! 개발 · 시험 도구 — 채팅 저장소에 공간을 만들고 멤버를 넣고 뺀다(행위자는 사용자가 아니라 `$sys` — 멤버 변경 메시지는 추가 · 뺌). ★제품 입구는 게이트웨이 HTTP 셋이다(연:RULE-CHAT-SPACE-ADMIN) — 이 도구는 저장소에 직접 써서 멤버 변경을 뿌리지 않는다 · 시험은 입구로 준비하고 이 도구는 대량 준비(용량 측정 oxcap)만 쓴다. 쓰기는 게이트웨이와 같은 저장소 코드를 지난다. `<db>` 는 `[chat] db` 와 같은 꼴(`sqlite:<경로>` · `postgres://…`) · `memory:` 는 그 프로세스 안에만 있어 이 도구가 닿지 않는다.
//!
//! chat_seed <db> space <space_id> [shared|joined]
//! chat_seed <db> join <space_id> <user_id>...
//! chat_seed <db> leave <space_id> <user_id>...

use common::system::{ChatDb, Visibility};
use oxhubd::chat::store::Store;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let usage = || -> ! {
        eprintln!("chat_seed <sqlite:<path>|postgres://…> space <space_id> [shared|joined] | join <space_id> <user_id>... | leave <space_id> <user_id>...");
        std::process::exit(2)
    };
    if a.len() < 3 {
        usage();
    }
    if ChatDb::parse(&a[0]) == Ok(ChatDb::Memory) {
        eprintln!("chat_seed: memory: is inside the gateway process only — seed it through the op or the space admin entry");
        std::process::exit(2)
    }
    let st = match Store::open_pool(&a[0], 1, Visibility::Shared) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("chat_seed: {e}");
            std::process::exit(2)
        }
    };
    let by = Some(oxhubd::chat::store::SYS);
    let r = match a[1].as_str() {
        "space" => {
            let vis = match a.get(3).map(|s| s.as_str()) {
                None => None,
                Some("shared") => Some(Visibility::Shared),
                Some("joined") => Some(Visibility::Joined),
                Some(_) => usage(),
            };
            st.create_space(&a[2], vis).map(|_| ())
        }
        "join" if a.len() > 3 => a[3..].iter().try_for_each(|u| st.join(&a[2], u, by, None).map(|_| ())),
        "leave" if a.len() > 3 => a[3..].iter().try_for_each(|u| st.leave(&a[2], u, by, None).map(|_| ())),
        _ => usage(),
    };
    if let Err(c) = r {
        eprintln!("chat_seed: {} {}", c.num(), c.name());
        std::process::exit(1);
    }
}
