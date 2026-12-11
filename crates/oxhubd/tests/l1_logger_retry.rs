// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-OPS-LOGGER · 정:RULE-OPS-SUPERVISOR · model: claude-opus-5-5
//! 1층 로거 유닛 — bind 가 실패하면 `Down` 에 머물지 않는다: 감독자 하나의 backoff 로 다시 묶고(되면 `Running`) · 창 안 시도가 상한을 넘으면 `Blocked` · 묶는 일은 `Starting` 동안에 하고 `Running` 은 묶은 뒤에만.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use common::system::{Unit, UnitKind};
use oxhubd::ops::supervisor::{Role, SupCfg, Supervisor, UnitState};

fn sup(max: u32) -> Arc<Supervisor> {
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let cfg = SupCfg {
        node: "n1".into(),
        hub_inst: "i1".into(),
        build_label: None,
        backoff_ms: vec![10, 20],
        intensity_max: max,
        intensity_window: Duration::from_secs(60),
        hello_timeout: Duration::from_secs(1),
        extra_args: Vec::new(),
        sfu_args: Vec::new(),
        launch: Vec::new(),
    };
    let log = Unit { id: "log".into(), kind: UnitKind::Inproc, order: 0, role: "log".into(), addr: None, cmd: Vec::new(), enabled: true, api_key: None };
    let s = Supervisor::new(&[log], cfg, tx);
    s.mark_state(Role::Bus, UnitState::Running, "l1");
    s
}

async fn settle(s: &Supervisor, want: UnitState) -> UnitState {
    let u = s.unit("log").expect("log unit");
    for _ in 0..200 {
        if u.state() == want {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    u.state()
}

#[tokio::test]
async fn a_logger_that_cannot_bind_backs_off_and_blocks_past_the_intensity() {
    let s = sup(2);
    let tries = Arc::new(AtomicUsize::new(0));
    let t = tries.clone();
    let first = s.start_logger(move || {
        t.fetch_add(1, Ordering::SeqCst);
        Err("log socket /dev/null/x.sock: Not a directory".into())
    });
    assert!(!first, "stand check — the first bind failed");
    assert_eq!(settle(&s, UnitState::Blocked).await, UnitState::Blocked, "S-sym-RULE-OPS-LOGGER-4② 정:RULE-OPS-LOGGER 증상 — EADDRINUSE 등으로 Down 을 돌다 Blocked 에 이른다(영구 Down 이 아니다)");
    assert_eq!(tries.load(Ordering::SeqCst), 2, "S-sym-RULE-OPS-LOGGER-4② 정:RULE-OPS-SUPERVISOR — 창 안 시도가 상한(2)을 넘는 셋째 시도는 하지 않고 Blocked");
    let u = s.unit("log").expect("log");
    assert_eq!(u.rec.lock().map(|r| r.restarts).unwrap_or(0), 2, "실패마다 Down 으로 세어 backoff");
    assert_eq!(s.down_units(), vec!["log".to_string()], "Blocked 로거는 준비 판정을 거짓으로 둔다");
}

#[tokio::test]
async fn a_logger_that_binds_on_a_later_try_is_running_and_bound_only_while_starting() {
    let s = sup(5);
    let tries = Arc::new(AtomicUsize::new(0));
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let (t, w, s2) = (tries.clone(), seen.clone(), s.clone());
    let first = s.start_logger(move || {
        let n = t.fetch_add(1, Ordering::SeqCst);
        if let Some(u) = s2.unit("log") {
            w.lock().expect("seen").push(u.state());
        }
        if n < 2 { Err("busy".into()) } else { Ok(()) }
    });
    assert!(!first);
    assert_eq!(settle(&s, UnitState::Running).await, UnitState::Running, "S-sym-RULE-OPS-LOGGER-4① 정:RULE-OPS-LOGGER — 다시 묶이면 Running(hub 를 다시 띄울 필요 없음)");
    assert_eq!(tries.load(Ordering::SeqCst), 3);
    assert_eq!(*seen.lock().expect("seen"), vec![UnitState::Starting; 3], "S-sym-RULE-OPS-LOGGER-4③ 정:RULE-OPS-SUPERVISOR · 정:RULE-OPS-LOGGER 준비 — 묶는 일은 늘 Starting 에서 · Running 은 묶은 뒤에만");
    assert!(s.down_units().is_empty());
}
