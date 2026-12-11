// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-BOT-UNIT · 정:IMPL-CFG-SYSTEM-FILE · 정:RULE-OPS-SUPERVISOR · 정:RULE-BUS-FATE · 정:RULE-BUS-KEYSPACE · 정:RULE-BUS-SHAPE · 운영:RULE-BOOT-ARGS · model: claude-opus-5-5
//! 봇 유닛 본체 — 인자(`--id` · `--build` · `--bus-namespace` · `--bus-connect` · `--log-dir`? · `--log-socket`? · `--data-root` · `--bot-keep-days` · `--system` · `--policy` · `--backoff-ms` · `--intensity-max` · `--intensity-window-secs` · `--hub-base` · `--hub-ca`? · `--grpc-listen`) · 봇 계정(시스템 파일 bot 유닛 칸 `api_key` → 같은 파일 계정 목록의 `secret` — 못 읽으면 기동 실패) · 등록부를 받아 Handle 을 연다(등록은 그 전에 끝난다) · 진단 파일 보관 지우기(기동 때 · 하루 한 번) · 버스로 그 node 의 방 토큰을 보고 방마다 방 작업 하나 · 기동 줄은 배너(`SV-STATE-UNIT-STATE` · `build` · 인자 · 정책 로깅 칸 · `proc=bot`) · 정책 파일(`--policy`)의 로깅 값으로 로그를 세운다 · 끝난 방 작업은 맵에서 뺀다 · 부모 생존 채널(stdin) 닫힘 · 시그널 · 버스 끊김이면 방 작업마다 정지 유예(`UNIT_STOP_GRACE` − 여유) 안에 나가고 끝낸다.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use common::system::RoomUnit;
use oxtapd::job::Presence;
use oxtapd::unit::{Boot, RoomCmd, boot_log, discover, prune_finished, stop_deadline};
use tokio::sync::{mpsc, watch};

use crate::job::{Env, room_actor};
use crate::{Registry, SPEC};

pub struct Args {
    pub node: String,
    pub build: String,
    pub ns: String,
    pub connect: String,
    pub log_dir: Option<PathBuf>,
    pub log_socket: Option<PathBuf>,
    pub root: PathBuf,
    pub keep_days: u32,
    pub system: PathBuf,
    pub hub_base: String,
    pub hub_ca: Option<PathBuf>,
    pub grpc: std::net::SocketAddr,
    pub restart: oxtapd::Restart,
    pub policy: PathBuf,
    pub fields: Vec<(String, String)>,
}

pub const ARGS: [&str; 16] = ["id", "build", "bus-namespace", "bus-connect", "log-dir", "log-socket", "data-root", "bot-keep-days", "system", "policy", "hub-base", "hub-ca", "grpc-listen", "backoff-ms", "intensity-max", "intensity-window-secs"];

pub fn parse(argv: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let m = common::args::Args::parse(argv, &ARGS, &[]).map_err(|e| e.0)?;
    let need = |k: &str| m.get(k).map(str::to_string).ok_or_else(|| format!("--{k} missing"));
    Ok(Args {
        node: need("id")?,
        build: m.get("build").map(str::to_string).unwrap_or_default(),
        ns: need("bus-namespace")?,
        connect: need("bus-connect")?,
        log_dir: m.get("log-dir").map(PathBuf::from),
        log_socket: m.get("log-socket").map(PathBuf::from),
        root: PathBuf::from(need("data-root")?),
        keep_days: m.get("bot-keep-days").map(|v| v.parse().map_err(|_| "--bot-keep-days".to_string())).transpose()?.unwrap_or(common::system::BOT_KEEP_DAYS_DEFAULT),
        system: PathBuf::from(need("system")?),
        hub_base: need("hub-base")?,
        hub_ca: m.get("hub-ca").map(PathBuf::from),
        grpc: need("grpc-listen")?.parse().map_err(|e| format!("--grpc-listen: {e}"))?,
        restart: oxtapd::Restart::parse(m.get("backoff-ms"), m.get("intensity-max"), m.get("intensity-window-secs"))?,
        policy: PathBuf::from(need("policy")?),
        fields: m.banner_fields(),
    })
}

pub const PROC: &str = "bot";

pub async fn main_with(registry: Registry) -> ! {
    let a = match parse(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("oxbotd: {e}");
            std::process::exit(2);
        }
    };
    std::process::exit(run(a, registry).await);
}

pub async fn run(a: Args, registry: Registry) -> i32 {
    let policy = match common::policy::Policy::load(&a.policy) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("oxbotd: --policy {e}");
            return 2;
        }
    };
    let epoch = common::ident::new_epoch();
    let build_id = common::ident::build_id(common::ident::COMPILED, Some(&a.build));
    let kinds = registry.names();
    let mut fields = a.fields.clone();
    fields.push(("bot_keep_days".into(), a.keep_days.to_string()));
    fields.extend(oxtapd::unit::restart_fields(&a.restart));
    fields.push(("kinds".into(), kinds.join(",")));
    let boot = Boot { proc_name: PROC, node: &a.node, epoch: &epoch, build: &build_id, log_socket: a.log_socket.as_ref(), log_dir: a.log_dir.as_ref(), msg: "bot unit boot", fields };
    let _sender = match boot_log(boot, &policy) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("oxbotd: {e}");
            return 2;
        }
    };
    let ca = match &a.hub_ca {
        Some(p) => match std::fs::read(p) {
            Ok(b) => Some(b),
            Err(e) => {
                eprintln!("oxbotd: --hub-ca {}: {e}", p.display());
                return 2;
            }
        },
        None => None,
    };
    let account = match common::system::System::load(&a.system) {
        Ok(sys) => match sys.unit_account(RoomUnit::Bot) {
            Some(k) => oxtapd::Account { key: k.key.clone(), secret: k.secret.clone() },
            None => {
                eprintln!("oxbotd: --system {}: no enabled bot unit with an api_key in the account list", a.system.display());
                return 2;
            }
        },
        Err(e) => {
            eprintln!("oxbotd: --system {e}");
            return 2;
        }
    };
    let Some(hub) = oxtapd::hub_of(&a.hub_base, ca.as_deref()) else {
        eprintln!("oxbotd: --hub-base must be http(s)://host:port/base (https needs --hub-ca)");
        return 2;
    };
    let rooms = Arc::new(crate::Rooms::default());
    let svc = crate::Svc { epoch, build: build_id.clone(), kinds, rooms: rooms.clone() };
    let addr = a.grpc;
    tokio::spawn(async move {
        if let Err(e) = tonic::transport::Server::builder().add_service(common::envelope::handle::handle_server::HandleServer::new(svc)).serve(addr).await {
            eprintln!("oxbotd: --grpc-listen {addr}: {e}");
            common::log::drain(Duration::from_millis(200));
            std::process::exit(2);
        }
    });
    let bus = match oxtapd::bus::Bus::open_as(&a.node, RoomUnit::Bot.role(), &a.ns, &a.connect).await {
        Ok(b) => b,
        Err(e) => {
            eprintln!("oxbotd: bus: {e}");
            return 2;
        }
    };
    let (stop_tx, mut stop_rx) = mpsc::unbounded_channel::<(&'static str, i32)>();
    let st = stop_tx.clone();
    std::thread::spawn(move || {
        let mut sink = Vec::new();
        let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut sink);
        let _ = st.send(("parent channel closed", 0));
    });
    for (sig, what) in [(tokio::signal::unix::SignalKind::terminate(), "SIGTERM"), (tokio::signal::unix::SignalKind::interrupt(), "SIGINT")] {
        if let Ok(mut s) = tokio::signal::unix::signal(sig) {
            let st = stop_tx.clone();
            tokio::spawn(async move {
                s.recv().await;
                let _ = st.send((what, 0));
            });
        }
    }
    let (sweep_root, keep) = (a.root.clone(), a.keep_days);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(crate::diag::DAY);
        loop {
            tick.tick().await;
            let (r, k) = (sweep_root.clone(), keep);
            if let Ok(n) = tokio::task::spawn_blocking(move || crate::diag::sweep(&r, k, std::time::SystemTime::now())).await
                && n > 0
            {
                tracing::info!(kind = "diag", spec = SPEC, removed = n, "bot room diagnostics files past keep days removed");
            }
        }
    });
    let env = Arc::new(Env { hub, root: Some(a.root.clone()), build: build_id, hub_base: a.hub_base.clone(), ca, node: a.node.clone(), account, registry: Arc::new(registry), restart: a.restart.clone(), rooms });
    let (room_tx, mut room_rx) = mpsc::unbounded_channel::<RoomCmd>();
    if let Err(e) = discover(&bus, room_tx).await {
        eprintln!("oxbotd: bus watch: {e}");
        return 2;
    }
    let mut rooms: HashMap<String, (watch::Sender<Presence>, tokio::task::JoinHandle<()>)> = HashMap::new();
    let mut turn = 0u64;
    let code = loop {
        tokio::select! {
            why = stop_rx.recv() => {
                let (why, code) = why.unwrap_or(("-", 1));
                tracing::info!(kind = "diag", spec = SPEC, why = why, code, "bot unit stopping — leaving every room");
                break code;
            }
            c = room_rx.recv() => match c {
                Some(RoomCmd::Up(r)) => {
                    prune_finished(&mut rooms);
                    turn += 1;
                    let up = Presence { up: true, turn };
                    match rooms.get(&r) {
                        Some((tx, _)) => {
                            tx.send_replace(up);
                        }
                        None => {
                            let (tx, rx) = watch::channel(up);
                            let h = tokio::spawn(room_actor(env.clone(), r.clone(), rx));
                            rooms.insert(r, (tx, h));
                        }
                    }
                }
                Some(RoomCmd::Down(r)) => {
                    if let Some((tx, _)) = rooms.get(&r) {
                        tx.send_modify(|p| p.up = false);
                    }
                    prune_finished(&mut rooms);
                }
                Some(RoomCmd::BusGone) | None => {
                    tracing::error!(kind = "diag", spec = SPEC, "bot unit bus watch ended — leaving every room");
                    break 1;
                }
            },
        }
    };
    let mut handles = Vec::new();
    for (_, (tx, h)) in rooms {
        tx.send_modify(|p| p.up = false);
        drop(tx);
        handles.push(h);
    }
    if tokio::time::timeout_at(stop_deadline(tokio::time::Instant::now()), async {
        for h in handles {
            let _ = h.await;
        }
    })
    .await
    .is_err()
    {
        tracing::warn!(kind = "diag", spec = SPEC, grace_s = common::system::UNIT_STOP_GRACE.as_secs(), "bot unit stop grace passed");
    }
    common::log::drain(Duration::from_millis(200));
    code
}
