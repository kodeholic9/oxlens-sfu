// author: kodeholic (powered by Claude)
// spec: v1.14 · 운영:RULE-BOOT-ARGS · 운영:RULE-LOG-TRANSITION · model: claude-opus-5-5
//! 1층 받침 — 녹음 · 봇 유닛 실행 파일을 닿지 않는 버스로 띄워 stdout 의 기동 배너 줄(`part` 전부)을 모은다(녹음 · 봇 시험이 같이 쓴다).

use std::io::BufRead;
use std::time::Duration;

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").expect("bind").local_addr().expect("addr").port()
}

pub fn boot_lines(exe: &str, account_unit: &str, tag: &str) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("ox-l1-unit-boot-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let sys = dir.join("system.toml");
    std::fs::write(&sys, format!("[hub]\nlisten = \"127.0.0.1:1\"\n[[hub.auth.api_keys]]\nkey = \"ox_k_u\"\nsecret = \"s\"\nparticipant_types = [1]\nhidden_allowed = true\n[[unit]]\nid = \"u1\"\nkind = \"process\"\norder = 3\nrole = \"{account_unit}\"\ncmd = [\"x\"]\napi_key = \"ox_k_u\"\n[bus]\nnamespace = \"ub\"\n")).expect("system");
    let pol = dir.join("policy.toml");
    std::fs::write(&pol, "[logging]\nlevel = \"warn\"\n").expect("policy");
    let argv: Vec<String> = [
        "--id", "n1", "--build", "l1", "--bus-namespace", "ub", "--bus-connect", &format!("tcp/127.0.0.1:{}", free_port()), "--data-root", &dir.join("data").display().to_string(),
        "--system", &sys.display().to_string(), "--policy", &pol.display().to_string(), "--hub-base", "http://127.0.0.1:1/media", "--grpc-listen", &format!("127.0.0.1:{}", free_port()),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let mut child = std::process::Command::new(exe).args(&argv).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().expect("spawn");
    let out = child.stdout.take().expect("stdout");
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for l in std::io::BufReader::new(out).lines().map_while(Result::ok) {
            if tx.send(l).is_err() {
                return;
            }
        }
    });
    let mut lines = Vec::new();
    let until = std::time::Instant::now() + Duration::from_secs(10);
    while std::time::Instant::now() < until {
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(l) => {
                let done = l.contains("part=") && l.contains("parts=") && lines.iter().filter(|x: &&String| x.contains("part=")).count() + 1 >= l.split(" parts=").nth(1).and_then(|r| r.split(' ').next()).and_then(|n| n.parse::<usize>().ok()).unwrap_or(1);
                lines.push(l);
                if done {
                    break;
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => break,
        }
    }
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&dir);
    lines
}
