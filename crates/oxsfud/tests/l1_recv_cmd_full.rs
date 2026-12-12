// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-OPS-DROPS · 정:RULE-FWD-MEDIA-WORKERS · model: claude-opus-5-5
//! 1층 동작 — 제어 런타임이 수신 스레드로 넘기는 ufrag 등록 · 회수 명령 링(4,096)이 차면 넣지 못한 명령을 `recv_cmd_full` 로 센다(조용한 drop 금지). 동작(크기 · 블록)은 그대로다. 수신 스레드를 띄우지 않은 미디어 층(링을 아무도 비우지 않는다)으로 창을 만든다 — 파일 하나에 따로 짓는다(context 202612/20261210c 「빠른 조치 묶음」 C5).

mod support;

use std::collections::HashMap;
use std::net::UdpSocket;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use crossbeam_queue::ArrayQueue;
use mio::{Poll, Token, Waker};
use oxsfud::fwd::rt::{CTL_RING, Media};
use oxsfud::link::{Role, Transport};

use support::*;

fn n(name: &str) -> u64 {
    oxsfud::ops::DROP_NAMES.iter().position(|x| *x == name).map(|i| sfu().drops[i].load(Ordering::Relaxed)).unwrap_or(0)
}

#[test]
fn a_full_receive_command_ring_counts_each_lost_command() {
    let _g = serial();
    sfu();
    assert!(oxsfud::ops::DROP_NAMES.contains(&"recv_cmd_full"), "정:RULE-OPS-DROPS the name is in the closed list — an unknown name is not counted");
    let poll = Poll::new().expect("poll");
    let sock = UdpSocket::bind("127.0.0.1:0").expect("udp");
    let local = sock.local_addr().expect("addr");
    let m = Media {
        workers: Vec::new(),
        recv_cmds: ArrayQueue::new(CTL_RING),
        waker: Waker::new(poll.registry(), Token(1)).expect("waker"),
        recv_sock: Arc::new(sock),
        local,
        tcp_port: None,
        queue_limit: 1,
        tcp: arc_swap::ArcSwap::from_pointee(HashMap::new()),
    };
    let tr = Transport::new(sfu().next_id(), "rcf", "ses-rcf", Role::Both, 0, false);
    let f0 = n("recv_cmd_full");
    for i in 0..CTL_RING {
        m.register(&format!("u{i}"), &tr);
    }
    assert_eq!((m.recv_cmds.len(), n("recv_cmd_full")), (CTL_RING, f0), "stand check — the ring takes 4,096 and nothing is counted");
    m.register("over", &tr);
    m.unregister(&tr);
    m.drop_ufrag("over");
    assert_eq!(n("recv_cmd_full"), f0 + 3, "정:RULE-OPS-DROPS 조용한 drop 금지 — a register · unregister · ufrag drop that did not fit is counted, one each");
    assert_eq!(m.recv_cmds.len(), CTL_RING, "정:RULE-FWD-MEDIA-WORKERS the ring keeps its size — the lost command is not queued elsewhere");
}
