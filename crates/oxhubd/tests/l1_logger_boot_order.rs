// author: kodeholic (powered by Claude)
// spec: v1.12 · 정:RULE-OPS-LOGGER · 정:RULE-OPS-SUPERVISOR · model: claude-opus-5-5
//! 1층 감독자 — 동작으로 잰다(hub 실행 파일을 띄워 로거 파일을 읽는다): 로거 유닛은 소켓을 묶고 파일을 연 뒤에야 `Running` 이고 버스는 그 뒤에 선다(그 전이 줄이 모두 로거 파일에 차례대로 든다 — bind 전 줄은 spool 로 간다) · 로거가 `Running` 이 되기 전에는 준비 판정이 거짓이다(`/healthz/ready` 503)(context 202611/20261124b 서버 규칙 갈래).

use std::time::Duration;

use common::system::{Unit, UnitKind};
use oxhubd::ops::supervisor::{Role, SupCfg, Supervisor, UnitState};

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").expect("bind").local_addr().expect("addr").port()
}

fn log_lines(dir: &std::path::Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out = Vec::new();
    for e in rd.flatten() {
        if e.file_name().to_string_lossy().starts_with("ox.log")
            && let Ok(t) = std::fs::read_to_string(e.path())
        {
            out.extend(t.lines().map(str::to_string));
        }
    }
    out
}

fn at(lines: &[String], want: &[&str]) -> Option<usize> {
    lines.iter().position(|l| want.iter().all(|w| l.contains(w)))
}

#[test]
fn the_logger_is_bound_and_running_before_the_bus_starts() {
    let dir = std::env::temp_dir().join(format!("oxhubd-l1-lb-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("dir");
    let logs = dir.join("log");
    let sys = dir.join("system.toml");
    let text = format!(
        "[hub]\nlisten = \"127.0.0.1:{}\"\nlog_socket = \"{}\"\nlog_dir = \"{}\"\n[bus]\nnamespace = \"lb{}\"\nlisten = [\"tcp/127.0.0.1:{}\"]\n[[unit]]\nid = \"log-lb1\"\nkind = \"inproc\"\norder = 1\nrole = \"log\"\n",
        free_port(),
        dir.join("ox.sock").display(),
        logs.display(),
        std::process::id(),
        free_port()
    );
    std::fs::write(&sys, text).expect("write");
    let policy = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../policy.toml");
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_oxhubd"))
        .args(["--system", &sys.display().to_string(), "--policy", &policy.display().to_string(), "--id", "lb1"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .expect("spawn oxhubd");
    let mut lines = Vec::new();
    for _ in 0..200 {
        lines = log_lines(&logs);
        if at(&lines, &["key=bus", "to=Running"]).is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = nix::sys::signal::kill(nix::unistd::Pid::from_raw(child.id() as i32), nix::sys::signal::Signal::SIGTERM);
    let _ = child.wait();
    let logger = at(&lines, &["spec=SV-STATE-UNIT-STATE", "key=log-lb1", "from=Starting", "to=Running", "cause=bound"]);
    let bus = at(&lines, &["spec=SV-STATE-UNIT-STATE", "key=bus", "from=Inactive", "to=Starting"]);
    assert!(
        logger.zip(bus).is_some_and(|(l, b)| l < b),
        "S-sym-RULE-OPS-LOGGER-2 — 로거가 묶이고 파일을 연 뒤 Running(그 줄이 로거 파일에 든다) · 버스는 그 뒤에 Starting(버스 기동 줄도 같은 파일 · 차례대로): logger {logger:?} · bus {bus:?}\n{}",
        lines.join("\n")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn ready_is_false_while_the_logger_is_starting() {
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let cfg = SupCfg {
        node: "n1".into(),
        hub_inst: "i1".into(),
        build_label: None,
        backoff_ms: vec![100],
        intensity_max: 5,
        intensity_window: Duration::from_secs(60),
        hello_timeout: Duration::from_secs(1),
        extra_args: Vec::new(),
        sfu_args: Vec::new(),
        launch: Vec::new(),
    };
    let log = Unit { id: "log".into(), kind: UnitKind::Inproc, order: 0, role: "log".into(), addr: None, cmd: Vec::new(), enabled: true, api_key: None };
    let s = Supervisor::new(&[log], cfg, tx);
    s.mark_state(Role::Bus, UnitState::Running, "l1");
    s.mark_state(Role::Log, UnitState::Starting, "start");
    assert_eq!(s.down_units(), vec!["log".to_string()], "S-sym-RULE-OPS-LOGGER-2 before the logger is bound the node is not ready (503)");
    s.mark_state(Role::Log, UnitState::Running, "bound");
    assert!(s.down_units().is_empty(), "S-sym-RULE-OPS-LOGGER-2 ready once the logger is bound (positive control)");
}
