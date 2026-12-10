// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:RULE-SES-BIND-PROC · 연:RULE-SES-HEARTBEAT · model: claude-opus-5-5
//! 1층 — `BIND` 전 10초는 접속 시각에서 재는 기한이다(받은 프레임이 미루지 않는다 — ping · 응답 꼴만 보내는 미인증 소켓도 10초에 끊긴다) · 묶인 뒤는 받을 때마다 다시 재는 침묵 시한이다.

use std::time::Duration;

use oxhubd::ses::conn::{T_BIND, read_until};
use tokio::time::Instant;

#[tokio::test]
async fn the_bind_limit_is_a_deadline_from_connect_not_a_silence_timer() {
    let connected = Instant::now();
    let bind_by = connected + T_BIND;
    let hb = Duration::from_millis(20_000);
    for later in [0u64, 3_000, 6_000, 9_000, 9_999] {
        let now = connected + Duration::from_millis(later);
        assert_eq!(read_until(false, bind_by, now, hb), bind_by, "연:RULE-SES-BIND-PROC 「10초 안에 BIND 가 안 오면 끊는다」 — a frame read at +{later} ms does not push the unbound deadline");
    }
    let now = connected + Duration::from_millis(9_000);
    assert_eq!(read_until(true, bind_by, now, hb), now + hb, "연:RULE-SES-HEARTBEAT — once bound, every frame restarts the silence limit");
}
