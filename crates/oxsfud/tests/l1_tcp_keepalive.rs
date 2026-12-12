// author: kodeholic (powered by Claude)
// spec: v1.12 · 정:RULE-FWD-MEDIA-WORKERS · 정:RULE-LINK-TRANSPORT · model: claude-opus-5-5
//! 1층 상수 대조 — TCP 전송로의 keepalive 는 20,000ms 마다 RFC 4571 길이 0 프레임이다: 주기 상수 · 빈 본문의 프레임 꼴. 워커 tick 이 산 TCP 쌍에 그 프레임을 보내고 주기 안에 둘째가 없다는 것은 실제 TCP 로 `l1_link_tcp_dtls` 가 잰다(context 202611/20261124b 서버 규칙 갈래 · 202612/20261210c 「15개 묶음」 E1 — 소스 글자 대조를 그 동작 시험에 넘김).

#[test]
fn tcp_keepalive_is_a_zero_length_frame_every_twenty_seconds() {
    assert_eq!(oxsfud::link::tcp::KEEPALIVE_MS, 20_000, "S-sym-RULE-FWD-MEDIA-WORKERS-11③ the TCP keepalive period is 20,000ms");
    assert_eq!(oxsfud::link::tcp::frame(&[]), Some(vec![0, 0]), "S-sym-RULE-FWD-MEDIA-WORKERS-11③ the keepalive is an RFC 4571 frame of length 0");
}
