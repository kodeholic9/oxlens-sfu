// author: kodeholic (powered by Claude)
// spec: v1.6 · 정:RULE-MESH-SHAPE · 정:RULE-MESH-SESSION · 정:RULE-MESH-DECL · 정:RULE-MESH-REQUEST · 정:PROP-MESH-CONVERGE · 정:PROP-MESH-NO-STALE-REPLY · model: claude-opus-5-5
//! 1층 — 한 프로세스 안 router 셋 + client 로 그물을 세운다(127.0.0.1 · lease 1 s · 202610/20261031e 단계 B · C).

use std::time::Duration;

use oxmesh::{Config, Mesh, TokenEvent};
use tokio::time::{Instant, sleep, timeout};

const LEASE: Duration = Duration::from_secs(1);

async fn router(node: &str, seeds: &[&Mesh]) -> Mesh {
    let mut c = Config::router(node);
    c.listen = vec!["127.0.0.1:0".into()];
    c.connect = seeds.iter().map(|m| m.bound()[0].to_string()).collect();
    c.lease = LEASE;
    Mesh::open(c).await.expect("open router")
}

async fn router_at(node: &str, port: u16, seeds: &[String]) -> Mesh {
    let mut c = Config::router(node);
    c.listen = vec![format!("127.0.0.1:{port}")];
    c.connect = seeds.to_vec();
    c.lease = LEASE;
    Mesh::open(c).await.expect("open router")
}

async fn client(node: &str, r: &Mesh) -> Mesh {
    let mut c = Config::client(node, &r.bound()[0].to_string());
    c.lease = LEASE;
    Mesh::open(c).await.expect("open client")
}

async fn eventually<F, Fut>(what: &str, f: F)
where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let until = Instant::now() + Duration::from_secs(5);
    while Instant::now() < until {
        if f().await {
            return;
        }
        sleep(Duration::from_millis(20)).await;
    }
    panic!("not reached in 5 s: {what}");
}

async fn router_peers(m: &Mesh) -> Vec<(String, String)> {
    m.info().await.map(|i| i.sessions.into_iter().filter(|s| s.router).map(|s| (s.peer, s.dialer)).collect()).unwrap_or_default()
}

async fn mesh3() -> (Mesh, Mesh, Mesh) {
    let a = router("a", &[]).await;
    let b = router("b", &[&a]).await;
    let c = router("c", &[&a]).await;
    for m in [&a, &b, &c] {
        eventually("full mesh", || async { router_peers(m).await.len() == 2 }).await;
    }
    (a, b, c)
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map(|a| a.port()).unwrap_or(0)
}

#[tokio::test]
async fn full_mesh_forms_from_one_seed_and_smaller_node_dials() {
    let (a, b, c) = mesh3().await;
    for (m, me) in [(&a, "a"), (&b, "b"), (&c, "c")] {
        for (peer, dialer) in router_peers(m).await {
            let want = if me < peer.as_str() { me.to_string() } else { peer.clone() };
            assert!(dialer == want || me == "a" || peer == "a", "{me}–{peer} dialed by {dialer}");
        }
    }
    let bc = router_peers(&b).await.into_iter().find(|(p, _)| p == "c").map(|(_, d)| d);
    assert_eq!(bc.as_deref(), Some("b"));
}

#[tokio::test]
async fn tokens_reach_every_router_with_history_and_leave_on_drop() {
    let (a, b, c) = mesh3().await;
    let s = client("sfud-b", &b).await;
    let tok = s.declare_token("ox/t/int/room/r1/b/i1").await.expect("token");
    for m in [&a, &b, &c] {
        eventually("token seen", || async { m.tokens("ox/t/int/room/**", Duration::from_secs(1)).await.unwrap_or_default() == vec!["ox/t/int/room/r1/b/i1".to_string()] })
            .await;
    }
    let mut hist = c.token_sub("ox/t/int/room/*/*/*", true).await.expect("sub");
    assert_eq!(timeout(LEASE, hist.recv()).await.ok().flatten(), Some(TokenEvent::Put("ox/t/int/room/r1/b/i1".into())));
    assert_eq!(timeout(LEASE, hist.recv()).await.ok().flatten(), Some(TokenEvent::BatchEnd));
    drop(tok);
    assert_eq!(timeout(LEASE, hist.recv()).await.ok().flatten(), Some(TokenEvent::Delete("ox/t/int/room/r1/b/i1".into())));
}

#[tokio::test]
async fn client_sees_deletes_and_batch_end_when_its_router_is_lost() {
    let (a, b, _c) = mesh3().await;
    let _node = a.declare_token("ox/t/int/node/a/h1").await.expect("token");
    let s = client("sfud-b", &b).await;
    let mut sub = s.token_sub("ox/t/int/node/*/*", true).await.expect("sub");
    eventually("client history", || async { s.tokens("ox/t/int/node/**", Duration::from_secs(1)).await.unwrap_or_default().len() == 1 }).await;
    let mut got = Vec::new();
    while let Ok(Some(e)) = timeout(Duration::from_millis(200), sub.recv()).await {
        got.push(e);
    }
    assert!(got.contains(&TokenEvent::Put("ox/t/int/node/a/h1".into())));
    b.close().await;
    let mut after = Vec::new();
    while let Ok(Some(e)) = timeout(Duration::from_millis(500), sub.recv()).await {
        after.push(e);
        if after.last() == Some(&TokenEvent::BatchEnd) {
            break;
        }
    }
    assert_eq!(after, vec![TokenEvent::Delete("ox/t/int/node/a/h1".into()), TokenEvent::BatchEnd], "S-sym-RULE-MESH-DECL-3 every token the client saw gets its Delete then one batch end");
}

#[tokio::test]
async fn put_reaches_each_subscribing_node_once_in_one_hop() {
    let (a, b, c) = mesh3().await;
    let mut sa = a.subscribe("ox/t/int/ev/room/r1").await.expect("sub");
    let mut sb = b.subscribe("ox/t/int/ev/room/r1").await.expect("sub");
    let mut sb2 = b.subscribe("ox/t/int/ev/room/*").await.expect("sub");
    let s = client("sfud-c", &c).await;
    sleep(Duration::from_millis(300)).await;
    for i in 0..50u8 {
        s.put("ox/t/int/ev/room/r1", vec![i]).expect("put");
    }
    for sub in [&mut sa, &mut sb, &mut sb2] {
        for i in 0..50u8 {
            let got = timeout(LEASE, sub.recv()).await.ok().flatten().map(|x| x.payload);
            assert_eq!(got, Some(vec![i]), "order and count");
        }
        assert!(timeout(Duration::from_millis(200), sub.recv()).await.is_err(), "no duplicate");
    }
}

#[tokio::test]
async fn get_fans_out_and_answers_carry_the_node_key() {
    let (a, b, c) = mesh3().await;
    let s = client("sfud-a", &a).await;
    let mut qs = Vec::new();
    for m in [&a, &b, &c] {
        let mut q = m.queryable(&format!("ox/t/int/q/node/{}/**", m.node())).await.expect("qabl");
        let n = m.node().to_string();
        qs.push(tokio::spawn(async move {
            while let Some(query) = q.recv().await {
                query.reply(&format!("ox/t/int/q/node/{n}/call"), query.payload().to_vec());
            }
        }));
    }
    sleep(Duration::from_millis(300)).await;
    for asker in [&a, &s] {
        let mut r = asker.get("ox/t/int/q/node/*/call", b"hi".to_vec(), Duration::from_secs(3)).expect("get");
        let mut keys = Vec::new();
        let t0 = Instant::now();
        while let Some(rep) = timeout(Duration::from_secs(4), r.recv()).await.ok().flatten() {
            assert_eq!(rep.result, Ok(b"hi".to_vec()));
            keys.push(rep.key);
        }
        keys.sort();
        assert_eq!(keys, vec!["ox/t/int/q/node/a/call", "ox/t/int/q/node/b/call", "ox/t/int/q/node/c/call"]);
        assert!(t0.elapsed() < Duration::from_secs(1), "ends on Final, not on timeout");
    }
}

#[tokio::test]
async fn pending_query_ends_at_once_when_the_target_session_closes() {
    let (a, b, _c) = mesh3().await;
    let mut q = b.queryable("ox/t/int/q/node/b/**").await.expect("qabl");
    sleep(Duration::from_millis(300)).await;
    let mut r = a.get("ox/t/int/q/node/b/call", vec![], Duration::from_secs(10)).expect("get");
    let held = timeout(LEASE, q.recv()).await.ok().flatten().expect("query arrived");
    let t0 = Instant::now();
    b.close().await;
    assert_eq!(timeout(Duration::from_secs(3), r.recv()).await.ok().flatten(), None, "S-sym-RULE-MESH-REQUEST-2 the pending query ends with the target session");
    assert!(t0.elapsed() < Duration::from_secs(2), "S-sym-RULE-MESH-REQUEST-2 not the 10 s timeout");
    drop(held);
}

#[tokio::test]
async fn restart_with_same_node_id_resyncs_and_old_cleanup_keeps_new_tokens() {
    let a = router("a", &[]).await;
    let port = free_port();
    let seed = vec![a.bound()[0].to_string()];
    let b1 = router_at("b", port, &seed).await;
    let t1 = b1.declare_token("ox/t/int/node/b/boot1").await.expect("token");
    eventually("first boot seen", || async { a.tokens("ox/t/int/node/b/*", LEASE).await.unwrap_or_default() == vec!["ox/t/int/node/b/boot1".to_string()] }).await;
    drop(t1);
    b1.close().await;
    let b2 = router_at("b", port, &seed).await;
    let _t2 = b2.declare_token("ox/t/int/node/b/boot2").await.expect("token");
    eventually("second boot seen", || async { a.tokens("ox/t/int/node/b/*", LEASE).await.unwrap_or_default() == vec!["ox/t/int/node/b/boot2".to_string()] }).await;
    sleep(LEASE * 2).await;
    assert_eq!(a.tokens("ox/t/int/node/b/*", LEASE).await.unwrap_or_default(), vec!["ox/t/int/node/b/boot2".to_string()]);
}

#[tokio::test]
async fn a_token_key_with_a_wildcard_is_refused_like_a_put() {
    let r = router("rw", &[]).await;
    let t = r.declare_token("ox/t/int/sess/*/n1/s1").await;
    assert!(matches!(t, Err(oxmesh::MeshError::Invalid(_))), "정:RULE-MESH-DECL token keys take no wildcard — the declaration answers an error");
    assert!(r.put("ox/t/int/ev/room/*", vec![]).is_err(), "the put side of the same check");
    let _held = r.declare_token("ox/t/int/sess/u1/n1/s1").await.expect("positive control — a concrete token key");
    assert_eq!(sorted(&r, "ox/t/int/sess/**").await, vec!["ox/t/int/sess/u1/n1/s1".to_string()], "no wildcard token stands in the table");
    r.close().await;
}

async fn sorted(m: &Mesh, expr: &str) -> Vec<String> {
    let mut v = m.tokens(expr, LEASE).await.unwrap_or_default();
    v.sort();
    v
}

#[tokio::test]
async fn restarted_router_sees_tokens_changed_while_it_was_down_as_soon_as_its_session_stands() {
    let a = router("a", &[]).await;
    let sa = client("sfud-a", &a).await;
    let port = free_port();
    let seed = vec![a.bound()[0].to_string()];
    let b1 = router_at("b", port, &seed).await;
    eventually("b1 joined a", || async { router_peers(&a).await.len() == 1 }).await;
    let old_local = a.declare_token("ox/t/int/node/a/old").await.expect("token");
    let old_client = sa.declare_token("ox/t/int/room/r1/a/old").await.expect("token");
    let old = vec!["ox/t/int/node/a/old".to_string(), "ox/t/int/room/r1/a/old".to_string()];
    eventually("positive control — b1 sees a's local and client tokens", || async { sorted(&b1, "ox/t/int/**").await == old }).await;
    b1.close().await;
    eventually("b1 gone from a", || async { router_peers(&a).await.is_empty() }).await;
    drop(old_local);
    drop(old_client);
    let _new_local = a.declare_token("ox/t/int/node/a/new").await.expect("token");
    let _new_client = sa.declare_token("ox/t/int/room/r1/a/new").await.expect("token");
    let new = vec!["ox/t/int/node/a/new".to_string(), "ox/t/int/room/r1/a/new".to_string()];
    eventually("positive control — a holds the changed tokens before b restarts", || async { sorted(&a, "ox/t/int/**").await == new }).await;
    let b2 = router_at("b", port, &seed).await;
    eventually("S-sym-RULE-MESH-SESSION-3 the restarted router sees the tokens that changed while it was down as soon as its session stands — no later change needed", || async {
        sorted(&b2, "ox/t/int/**").await == new
    })
    .await;
    sleep(LEASE * 2).await;
    assert_eq!(sorted(&b2, "ox/t/int/**").await, new, "S-sym-RULE-MESH-SESSION-3 none of the tokens dropped while it was down comes back");
}

#[tokio::test]
async fn both_seeding_each_other_keeps_one_session_dialed_by_the_smaller() {
    let (px, py) = (free_port(), free_port());
    let x = router_at("x", px, &[format!("127.0.0.1:{py}")]).await;
    let y = router_at("y", py, &[format!("127.0.0.1:{px}")]).await;
    eventually("one session each", || async { router_peers(&x).await.len() == 1 && router_peers(&y).await.len() == 1 }).await;
    sleep(LEASE).await;
    let sx = x.info().await.expect("info").sessions;
    let sy = y.info().await.expect("info").sessions;
    assert_eq!(sx.len(), 1, "S-sym-RULE-MESH-SHAPE-2① one session on x");
    assert_eq!(sy.len(), 1, "S-sym-RULE-MESH-SHAPE-2① one session on y");
    assert_eq!(sx[0].dialer, "x", "S-sym-RULE-MESH-SHAPE-2① dialed by the smaller node_id");
    assert_eq!(sy[0].dialer, "x", "S-sym-RULE-MESH-SHAPE-2① dialed by the smaller node_id");
    sleep(LEASE).await;
    let again = x.info().await.expect("info").sessions;
    assert_eq!((again.len(), again[0].sno), (1, sx[0].sno), "S-sym-RULE-MESH-SHAPE-2① stable — no churn");
}

#[tokio::test]
async fn advertised_address_is_the_one_others_dial() {
    let real = free_port();
    let front = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("front");
    let front_addr = front.local_addr().expect("addr");
    let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let h2 = hits.clone();
    tokio::spawn(async move {
        while let Ok((mut inbound, _)) = front.accept().await {
            h2.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            tokio::spawn(async move {
                if let Ok(mut out) = tokio::net::TcpStream::connect(("127.0.0.1", real)).await {
                    let _ = tokio::io::copy_bidirectional(&mut inbound, &mut out).await;
                }
            });
        }
    });
    let a = router("a", &[]).await;
    let mut c = Config::router("z");
    c.listen = vec![format!("127.0.0.1:{real}")];
    c.advertise = vec![front_addr.to_string()];
    c.connect = vec![a.bound()[0].to_string()];
    c.lease = LEASE;
    let z = Mesh::open(c).await.expect("open z");
    let b = router("b", &[&a]).await;
    eventually("b links z", || async { router_peers(&b).await.iter().any(|(p, _)| p == "z") }).await;
    let bz = b.info().await.expect("info").sessions.into_iter().find(|s| s.peer == "z").map(|s| (s.dialer, s.addr));
    assert_eq!(bz, Some(("b".to_string(), front_addr.to_string())), "S-sym-RULE-MESH-SHAPE-4① b dials z at the advertised address");
    assert!(hits.load(std::sync::atomic::Ordering::Relaxed) >= 1, "S-sym-RULE-MESH-SHAPE-4① the dial went through the advertised front");
    drop(z);
}

async fn raw_send(s: &mut tokio::net::TcpStream, m: &oxmesh::wire::Msg) {
    use tokio::io::AsyncWriteExt;
    s.write_all(&m.frames().1.concat()).await.expect("raw send");
}

async fn raw_recv(s: &mut tokio::net::TcpStream) -> Option<oxmesh::wire::Msg> {
    use tokio::io::AsyncReadExt;
    let mut acc = Vec::new();
    loop {
        let mut head = [0u8; 4];
        s.read_exact(&mut head).await.ok()?;
        let mut body = vec![0u8; u32::from_be_bytes(head) as usize];
        s.read_exact(&mut body).await.ok()?;
        acc.extend_from_slice(&body[2..]);
        if body[1] & 1 == 0 {
            return oxmesh::wire::Msg::decode(&acc);
        }
    }
}

fn raw_hello(node: &str) -> oxmesh::wire::Msg {
    oxmesh::wire::Msg::Hello(oxmesh::wire::Hello { proto: oxmesh::wire::PROTO, role: oxmesh::wire::Role::Router, node: node.into(), boot: 1, sno: 1, lease_ms: 400, listen: Vec::new(), peers: Vec::new() })
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_dial_gets_close_and_no_hello() {
    let a = router("ra", &[]).await;
    let mut s = tokio::net::TcpStream::connect(a.bound()[0]).await.expect("tcp");
    raw_send(&mut s, &raw_hello("ra")).await;
    let first = timeout(Duration::from_secs(3), raw_recv(&mut s)).await.ok().flatten();
    assert_eq!(first, Some(oxmesh::wire::Msg::Close(oxmesh::wire::CloseReason::Protocol)), "정:RULE-MESH-WIRE 핸드셰이크 — 받은 쪽이 판정하고 Hello 로 답하거나 Close 로 닫는다 · 거절이면 Hello 를 먼저 보내지 않는다");
    a.close().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_expired_session_tells_the_peer_why() {
    let mut c = Config::router("rx");
    c.listen = vec!["127.0.0.1:0".into()];
    c.lease = Duration::from_millis(400);
    let a = Mesh::open(c).await.expect("open router");
    let mut s = tokio::net::TcpStream::connect(a.bound()[0]).await.expect("tcp");
    raw_send(&mut s, &raw_hello("rz")).await;
    assert!(matches!(timeout(Duration::from_secs(3), raw_recv(&mut s)).await.ok().flatten(), Some(oxmesh::wire::Msg::Hello(_))), "stand check — the session is accepted");
    let until = Instant::now() + Duration::from_secs(3);
    let mut why = None;
    while Instant::now() < until {
        match timeout(Duration::from_secs(3), raw_recv(&mut s)).await.ok().flatten() {
            Some(oxmesh::wire::Msg::Close(r)) => {
                why = Some(r);
                break;
            }
            Some(_) => continue,
            None => break,
        }
    }
    assert_eq!(why, Some(oxmesh::wire::CloseReason::Expired), "정:RULE-MESH-SESSION 닫는 까닭 — 닫는 쪽이 Close 에 까닭(expired)을 실어 보낸다");
    a.close().await;
}
