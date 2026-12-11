// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-LINK-TRANSPORT · 정:CAND-LINK-DTLS-VALUES · 정:RULE-FWD-MEDIA-WORKERS · model: claude-opus-5-5
//! 1층 전송 객체 — TCP 로 온 Binding 의 성공 응답 `XOR-MAPPED-ADDRESS` 는 그 요청의 출발 주소다(RFC 5389 §7.3.1 · UDP 와 같다) · DTLS 핸드셰이크 시한은 경로가 처음 선 때부터 센다(늦은 TCP 폴백 · ICE 재시작으로 경로가 늦게 서도 핸드셰이크가 산다) · 산 TCP 쌍은 워커 tick 이 길이 0 프레임으로 keepalive 하고 주기 안에 둘째는 없다 · DTLS 인증서 CN 은 `ox` 로 시작한다. 이 파일만 미디어 층을 TCP 와 함께 세운다.

mod support;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::OnceLock;
use std::time::Duration;

use oxsfud::fwd::rt::{self, StartCfg};
use oxsfud::link::{PathKey, Role, Transport, stun};

static TCP_PORT: OnceLock<u16> = OnceLock::new();

fn media() -> u16 {
    *TCP_PORT.get_or_init(|| {
        let port = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map(|a| a.port()).expect("a free tcp port");
        let at: SocketAddr = "127.0.0.1:0".parse().expect("addr");
        rt::start(StartCfg { bind: at, advertised: at, tcp_port: Some(port), workers: 1, queue_limit: rt::DEFAULT_QUEUE_PACKETS }).expect("media");
        port
    })
}

fn mapped(resp: &[u8]) -> Option<SocketAddr> {
    let mut i = 20;
    while i + 4 <= resp.len() {
        let (t, l) = (u16::from_be_bytes([resp[i], resp[i + 1]]), u16::from_be_bytes([resp[i + 2], resp[i + 3]]) as usize);
        if t == 0x0020 && l >= 8 && resp[i + 5] == 1 {
            let port = u16::from_be_bytes([resp[i + 6], resp[i + 7]]) ^ 0x2112;
            let ip = u32::from_be_bytes([resp[i + 8], resp[i + 9], resp[i + 10], resp[i + 11]]) ^ 0x2112_a442;
            return Some(SocketAddr::from((std::net::Ipv4Addr::from(ip), port)));
        }
        i += 4 + l.div_ceil(4) * 4;
    }
    None
}

#[test]
fn a_tcp_binding_answer_carries_the_requests_source_address() {
    let port = media();
    let m = rt::media().expect("stand check — the media layer is up");
    let tr = Transport::new(9_001, "tcp-u", "tcp-s", Role::Both, 0, false);
    let cred = tr.cred();
    m.register(&cred.ufrag, &tr);
    let mut c = TcpStream::connect(("127.0.0.1", port)).expect("stand check — connect to the ICE-TCP listener");
    c.set_read_timeout(Some(Duration::from_secs(3))).expect("timeout");
    let me = c.local_addr().expect("local");
    std::thread::sleep(Duration::from_millis(150));
    let req = stun::request(&cred.ufrag, "cli1", &cred.pwd, [3; 12], true);
    let mut framed = (req.len() as u16).to_be_bytes().to_vec();
    framed.extend_from_slice(&req);
    c.write_all(&framed).expect("send");
    let mut len = [0u8; 2];
    c.read_exact(&mut len).expect("stand check — a framed STUN answer comes back");
    let mut resp = vec![0u8; u16::from_be_bytes(len) as usize];
    c.read_exact(&mut resp).expect("answer body");
    assert_eq!(u16::from_be_bytes([resp[0], resp[1]]), 0x0101, "stand check — a Binding success");
    assert_eq!(mapped(&resp), Some(me), "정:RULE-LINK-TRANSPORT RFC 5389 §7.3.1 — XOR-MAPPED-ADDRESS 는 TCP 요청의 출발 주소(클라 쪽 소켓)다, 서버 자기 주소가 아니다");
    m.workers[0].transports.lock().expect("transports").push(std::sync::Arc::downgrade(&tr));
    c.read_exact(&mut len).expect("S-sym-RULE-FWD-MEDIA-WORKERS-11③ the worker tick sends a keepalive frame on the live TCP pair");
    assert_eq!(len, [0, 0], "S-sym-RULE-FWD-MEDIA-WORKERS-11③ the keepalive is an RFC 4571 frame of length 0");
    c.set_read_timeout(Some(Duration::from_millis(1_500))).expect("timeout");
    let mut more = [0u8; 2];
    assert!(c.read_exact(&mut more).is_err(), "S-sym-RULE-FWD-MEDIA-WORKERS-11③ no second keepalive inside the 20,000ms period");
    tr.closed.store(true, std::sync::atomic::Ordering::Release);
}

#[tokio::test(start_paused = true)]
async fn the_dtls_handshake_deadline_counts_from_the_first_path() {
    let tr = Transport::new(9_002, "dtls-u", "dtls-s", Role::Both, 0, false);
    let (cert, _) = oxsfud::link::dtls::certificate().expect("certificate");
    let local: SocketAddr = "127.0.0.1:9".parse().expect("addr");
    let h = tokio::spawn(oxsfud::link::dtls::run(tr.clone(), cert, local));
    tokio::time::sleep(Duration::from_secs(oxsfud::link::DTLS_HANDSHAKE_SECS * 2)).await;
    assert!(!h.is_finished(), "정:RULE-LINK-TRANSPORT 핸드셰이크 시한은 경로가 선 때부터 — 경로 없이 시한의 두 배가 지나도 DTLS 는 기다린다(늦은 TCP 폴백 · ICE 재시작)");
    assert!(tr.set_path(PathKey::Udp("127.0.0.1:40000".parse().expect("addr"))), "stand check — the first path");
    tokio::time::sleep(Duration::from_secs(oxsfud::link::DTLS_HANDSHAKE_SECS - 5)).await;
    assert!(!h.is_finished(), "정:RULE-LINK-TRANSPORT 경로가 선 뒤 시한 안");
    tokio::time::sleep(Duration::from_secs(10)).await;
    assert!(h.is_finished(), "정:CAND-LINK-DTLS-VALUES 경로가 선 뒤 30s 에 ClientHello 가 없으면 끝난다(다시 시도하지 않는다)");
    let _ = tr.stop.send(true);
}

#[test]
fn the_dtls_certificate_common_name_starts_with_ox() {
    let (c, _) = oxsfud::link::dtls::certificate().expect("certificate");
    let der = c.certificate.first().map(|d| d.as_ref().to_vec()).unwrap_or_default();
    let at = der.windows(3).position(|w| w == [0x55, 0x04, 0x03]).expect("a CN attribute");
    let len = der[at + 4] as usize;
    let cn = String::from_utf8_lossy(&der[at + 5..at + 5 + len]).into_owned();
    assert!(cn.starts_with("ox"), "정:RULE-LINK-TRANSPORT 서버가 싣는 자기 이름(DTLS 인증서 CN)은 ox 로 시작한다: {cn}");
}
