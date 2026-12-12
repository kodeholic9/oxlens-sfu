// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-BUS-FATE · 운영:RULE-BOOT-ARGS · model: claude-opus-5-5
//! 1층 동작 — 부모 생존 채널 없이(`--no-parent`) 뜬 sfud 가 기동 10s 안에 버스 세션을 한 번도 못 세우면 끝난다(`in.why=bus_never_up` · 종료 코드 69) — 닿지 않는 버스로 실행 파일을 띄운다(context 202612/20261210c 「15개 묶음」 E2 · 수리 M2 U6-6 ② 실증을 1층으로).

use std::io::BufRead;
use std::time::{Duration, Instant};

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").expect("bind").local_addr().expect("addr").port()
}

#[test]
fn a_parentless_sfud_whose_bus_never_comes_up_exits_69() {
    let dir = std::env::temp_dir().join(format!("ox-l1-bus-never-up-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let pol = dir.join("policy.toml");
    std::fs::write(&pol, "[logging]\nlevel = \"info\"\n").expect("policy");
    let udp = free_port().to_string();
    let argv = [
        "--id", "n9", "--build", "l1", "--grpc-listen", &format!("127.0.0.1:{}", free_port()), "--udp-port", &udp, "--public-ip", "127.0.0.1", "--bus-namespace", "l1nu",
        "--bus-connect", &format!("tcp/127.0.0.1:{}", free_port()), "--node-grace-secs", "30", "--media-workers", "1", "--policy", &pol.display().to_string(), "--no-parent",
    ];
    let started = Instant::now();
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_oxsfud")).args(argv).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().expect("spawn");
    let out = child.stdout.take().expect("stdout");
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for l in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            if tx.send(l).is_err() {
                return;
            }
        }
    });
    let mut status = None;
    while started.elapsed() < Duration::from_secs(20) {
        if let Ok(Some(s)) = child.try_wait() {
            status = Some(s);
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let took = started.elapsed();
    if status.is_none() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let lines: Vec<String> = rx.try_iter().collect();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        status.and_then(|s| s.code()),
        Some(69),
        "정:RULE-BUS-FATE remote 유닛 — a sfud with no parent channel that never got a bus session ends within the boot window (took {took:?})"
    );
    assert!(
        lines.iter().any(|l| l.contains("in.why=bus_never_up")),
        "운영:RULE-LOG-KIND the exit says why: {:?}",
        lines.iter().filter(|l| l.contains("BUS-FATE")).collect::<Vec<_>>()
    );
}
