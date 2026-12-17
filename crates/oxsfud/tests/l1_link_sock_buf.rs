// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-LINK-TRANSPORT · model: claude-opus-5-5
//! 1층 동작 — 미디어 UDP 소켓은 버퍼를 청한 뒤 받은 크기를 다시 읽는다: OS 한도보다 크게 청하면 모자람이 드러나고(기동 로그 경고 갈래) · 한도 안 크기면 모자람이 없다(S-sym-RULE-LINK-TRANSPORT-7 · context 202612/20261217b).

use oxsfud::fwd::rt::bind_udp_sized;

#[test]
fn a_buffer_above_the_os_limit_shows_up_short() {
    let want = 1usize << 30;
    let (_s, b) = bind_udp_sized("127.0.0.1:0".parse().expect("addr"), false, want).expect("bind");
    assert_eq!(b.want, want, "S-sym-RULE-LINK-TRANSPORT-7 asked size kept");
    assert!(b.recv < want, "S-sym-RULE-LINK-TRANSPORT-7 recv buffer read back below the ask: {b:?}");
    assert!(b.short(), "S-sym-RULE-LINK-TRANSPORT-7 shortfall seen: {b:?}");
}

#[test]
fn a_buffer_within_the_os_limit_is_not_short() {
    let want = 64 * 1024;
    let (_s, b) = bind_udp_sized("127.0.0.1:0".parse().expect("addr"), false, want).expect("bind");
    assert!(b.recv >= want && b.send >= want, "S-sym-RULE-LINK-TRANSPORT-7 granted at least the ask: {b:?}");
    assert!(!b.short(), "S-sym-RULE-LINK-TRANSPORT-7 no shortfall: {b:?}");
}
