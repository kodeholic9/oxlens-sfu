// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-BUS-FATE · 정:RULE-OPS-SURFACE · 정:RULE-OPS-LOGGER · 운영:RULE-BOOT-ARGS · 정:IMPL-CHAT-FILE-STORE · 연:RULE-CHAT-FILE-SWITCH · model: claude-opus-5-5
//! oxhubd — 기동(로거 → 버스 → sfu · 로거 bind 실패는 감독자 backoff · intensity 로 다시 — 넘으면 `Blocked`) · 정지(클라 `LEAVE 5004` → 유닛 → 버스 → hub).

use std::sync::Arc;
use std::time::Duration;

use common::log::{Setup, Sink};
use oxhubd::bus::{Bus, BusCfg};
use oxhubd::cfg::HubCfg;
use oxhubd::ops::supervisor::{Role, SupCfg, Supervisor, UnitState};
use oxhubd::ops::{self, Hub};
use oxhubd::ses::{self, token::Accounts};

const FILE_FIRST_LOOK: Duration = Duration::from_secs(2);

fn main() {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    if argv.iter().any(|a| a == "--version") {
        let label = argv.iter().position(|a| a == "--build").and_then(|i| argv.get(i + 1)).map(|s| s.as_str());
        println!("{}", common::ident::build_id(oxhubd::cfg::compiled_build(), label));
        return;
    }
    let cfg = match HubCfg::load(argv) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("oxhubd: {e}");
            std::process::exit(2);
        }
    };
    let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("oxhubd: runtime {e}");
            std::process::exit(2);
        }
    };
    let code = rt.block_on(run(cfg));
    rt.shutdown_timeout(Duration::from_millis(500));
    std::process::exit(code);
}

async fn run(cfg: HubCfg) -> i32 {
    let inst = common::ident::new_epoch();
    let build = cfg.build_id();
    let sink = if cfg.log_socket.is_some() { Sink::Inproc } else { Sink::Stdout };
    let sender = common::log::init(
        Setup { node: cfg.node.clone(), proc_name: "hub", epoch: None, sink, log_dir: cfg.log_dir.clone() },
        &cfg.policy,
    );
    let fields = cfg.banner_fields();
    let banner = common::log::banner::Banner {
        head: &sender.head,
        epoch: None,
        build: &build,
        unit: None,
        msg: "hub boot",
        fields: &fields,
        line_max: cfg.policy.logging.line_max_bytes as usize,
    };
    match banner.lines() {
        Ok(ls) => ls.into_iter().for_each(common::log::emit),
        Err(e) => {
            eprintln!("oxhubd: {e}");
            return 2;
        }
    }
    let (fatal_tx, mut fatal_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let sup = Supervisor::new(
        &cfg.system.unit,
        SupCfg {
            node: cfg.node.clone(),
            hub_inst: inst.clone(),
            build_label: cfg.build_label.clone(),
            backoff_ms: cfg.system.supervisor.backoff_ms.clone(),
            intensity_max: cfg.system.supervisor.intensity_max,
            intensity_window: Duration::from_secs(cfg.system.supervisor.intensity_window_secs),
            hello_timeout: Duration::from_millis(cfg.system.supervisor.hello_timeout_ms),
            extra_args: cfg.child_args(),
            sfu_args: cfg.sfu_args(),
            launch: cfg.launches(),
        },
        fatal_tx.clone(),
    );
    let log_files = match (&cfg.log_socket, &cfg.log_dir) {
        (Some(sock), dir) => {
            let dir = dir.clone().unwrap_or_else(|| std::path::PathBuf::from("."));
            let lc = ops::logger::LoggerCfg { socket: sock.clone(), dir: dir.clone(), policy: cfg.policy.logging.clone() };
            let s2 = sender.clone();
            let sup2 = sup.clone();
            sup.start_logger(move || {
                let s = sup2.clone();
                ops::logger::start(lc.clone(), &s2, move |why| s.mark_state(Role::Log, UnitState::Down, &why))
            });
            Some(dir)
        }
        (None, _) => {
            sup.mark_state(Role::Log, UnitState::Disabled, "no log_socket");
            None
        }
    };
    sup.mark_state(Role::Bus, UnitState::Starting, "start");
    let z = &cfg.system.bus;
    let mut tries = 0u32;
    let (bus, bus_rx) = loop {
        let zc = BusCfg { listen: z.listen.clone(), advertise: z.advertise.clone(), connect: z.connect.clone(), namespace: z.namespace.clone() };
        match Bus::open(&cfg.node, &inst, cfg.system.supervisor.node_grace_secs * 1000, zc).await {
            Ok(b) => break b,
            Err(e) => {
                tries += 1;
                tracing::warn!(
                    kind = "diag",
                    spec = "SV-IMPL-BUS-FAULTS",
                    unit = "bus",
                    "in.tries" = tries,
                    "in.intensity_max" = cfg.system.supervisor.intensity_max,
                    "bus open failed: {e}"
                );
                sup.mark_state(Role::Bus, UnitState::Down, "open failed");
                if tries > cfg.system.supervisor.intensity_max {
                    sup.mark_state(Role::Bus, UnitState::Blocked, "intensity");
                    return 1;
                }
                let b = cfg.system.supervisor.backoff_ms.get(tries as usize - 1).copied().unwrap_or(1000);
                tokio::time::sleep(Duration::from_millis(b)).await;
                sup.mark_state(Role::Bus, UnitState::Starting, "backoff");
            }
        }
    };
    sup.mark_state(Role::Bus, UnitState::Running, "open");
    let accounts = Accounts { keys: cfg.system.hub.auth.api_keys.clone(), jwt_secret: cfg.system.hub.auth.jwt_secret.clone() };
    let ctx = ses::Ctx::new(cfg.policy.clone(), accounts, bus.clone(), cfg.system.hub.send_queue_max_bytes);
    if cfg.system.bus.follow_sessions
        && cfg.system.chat.is_some()
        && let Err(e) = bus.follow_sessions().await
    {
        eprintln!("oxhubd: {e}");
        return 2;
    }
    if let Err(e) = bus.follow_facts().await {
        eprintln!("oxhubd: {e}");
        return 2;
    }
    let hook = Arc::new(oxhubd::hook::Hook::new(&inst, oxhubd::hook::Hook::accounts_of(&cfg.system), cfg.policy.hook.queue_max));
    if let Some(hk) = &cfg.system.hook
        && !hk.webhooks.is_empty()
    {
        let tls = oxhubd::hook::webhook::tls();
        let knobs = oxhubd::hook::webhook::Knobs::of(&cfg.policy.hook, hk.facts_bundle_max_bytes());
        for w in &hk.webhooks {
            match oxhubd::hook::webhook::Webhook::of(w) {
                Ok(wh) => {
                    tokio::spawn(oxhubd::hook::webhook::run(hook.clone(), wh, knobs.clone(), tls.clone()));
                }
                Err(e) => {
                    eprintln!("oxhubd: {e}");
                    return 2;
                }
            }
        }
    }
    let chat_ext: std::sync::OnceLock<Arc<oxhubd::chat::ext::ChatExt>> = std::sync::OnceLock::new();
    if let Some(f) = &cfg.system.file {
        let k = oxhubd::chat::file::plane::Knobs { uploads: f.max_uploads(), downloads: f.max_downloads(), ..Default::default() };
        match oxhubd::chat::file::plane::Plane::start(k) {
            Ok(p) => {
                let _ = ctx.plane.set(p);
            }
            Err(e) => {
                eprintln!("oxhubd: {e}");
                return 2;
            }
        }
    }
    if let Some(c) = &cfg.system.chat {
        match oxhubd::chat::store::Store::open_pool(&c.db, c.pool(), c.history_visibility) {
            Ok(st) => {
                let st = st.subscribed(cfg.system.ext_subs());
                let limits = oxhubd::chat::Limits {
                    undelivered_ttl_days: c.undelivered_ttl_days,
                    bundle_msgs: c.catchup_bundle_max_msgs,
                    bundle_bytes: c.catchup_bundle_max_bytes,
                    live_bundle_bytes: c.live_bundle_max_bytes,
                };
                let chat = Arc::new(oxhubd::chat::Chat::new(st, limits));
                tokio::spawn(chat.clone().purge_loop());
                if !chat.store.subs().is_empty()
                    && let Err(e) = bus.follow_ext().await
                {
                    eprintln!("oxhubd: {e}");
                    return 2;
                }
                if cfg.system.zenoh_listen().is_some() {
                    let knobs = oxhubd::chat::ext::ChatKnobs::of(&cfg.policy.hook, c.live_bundle_max_bytes, c.catchup_bundle_max_msgs, c.catchup_bundle_max_bytes);
                    let keys = chat.store.subs().keys().map(str::to_string).collect();
                    let _ = chat_ext.set(Arc::new(oxhubd::chat::ext::ChatExt::new(chat.store.clone(), chat.acks(), keys, knobs)));
                }
                if let Some(fc) = &cfg.system.file {
                    let plane = match ctx.plane() {
                        Ok(p) => p,
                        Err(e) => {
                            eprintln!("oxhubd: {e}");
                            return 2;
                        }
                    };
                    match oxhubd::chat::file::Files::open(fc, chat.store.clone(), plane.clone()) {
                        Ok(f) => {
                            let f = Arc::new(f);
                            let first = f.clone();
                            let _ = tokio::time::timeout(FILE_FIRST_LOOK, plane.on(async move { first.watch_once().await })).await;
                            plane.rt.spawn(f.clone().watch_loop());
                            plane.rt.spawn(f.clone().sweep_loop());
                            let _ = ctx.files.set(f);
                        }
                        Err(e) => {
                            eprintln!("oxhubd: {e}");
                            return 2;
                        }
                    }
                }
                let _ = ctx.chat.set(chat);
            }
            Err(e) => {
                eprintln!("oxhubd: {e}");
                return 2;
            }
        }
    }
    let bundle_max = cfg.system.hook.as_ref().map_or(common::system::FACTS_BUNDLE_MAX_BYTES_DEFAULT, |h| h.facts_bundle_max_bytes());
    if let Some(listen) = cfg.system.zenoh_listen() {
        let hk = cfg.system.hook.clone().unwrap_or_default();
        let gc = oxhubd::hook::zgate::GateCfg {
            listen: listen.to_string(),
            cert: hk.zenoh_cert.unwrap_or_default(),
            key: hk.zenoh_key.unwrap_or_default(),
            ca: hk.zenoh_ca.unwrap_or_default(),
        };
        let chat = chat_ext.get().cloned();
        let deps = oxhubd::hook::zgate::send::GateDeps {
            accounts: oxhubd::hook::zgate::judge::Accounts::of(&cfg.system),
            bus: bus.clone(),
            chat: chat.clone(),
            knobs: oxhubd::hook::zgate::send::GateKnobs::of(&cfg.policy.hook, bundle_max),
        };
        match oxhubd::hook::zgate::Gate::bind(&gc, deps).await {
            Ok(g) => {
                tokio::spawn(g.clone().serve());
                if let Some(c) = chat {
                    tokio::spawn(c.drains(g.clone(), bus.clone()));
                }
                if let Some(ch) = ctx.chat.get() {
                    let _ = ch.zgate.set(g.clone());
                }
                let _ = hook.zgate.set(g);
            }
            Err(e) => {
                eprintln!("oxhubd: {e}");
                return 2;
            }
        }
    }
    let carry = oxhubd::hook::carry::Knobs::of(&cfg.policy.hook, bundle_max);
    for key in hook.zenoh_accounts(&cfg.system) {
        tokio::spawn(oxhubd::hook::carry::run(hook.clone(), bus.clone(), key, carry.clone()));
    }
    let (shut_tx, mut shut_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let hub = Arc::new(Hub {
        node: cfg.node.clone(),
        inst: inst.clone(),
        build: build.clone(),
        base_path: cfg.system.hub.base_path.clone(),
        policy: cfg.policy.clone(),
        ses: ctx.clone(),
        bus: bus.clone(),
        sup: sup.clone(),
        sender: sender.clone(),
        namespace: z.namespace.clone(),
        shutdown: shut_tx,
        log_files,
        data_root: cfg.system.data_root().map(std::path::PathBuf::from),
        bot_account: cfg.system.unit_account(common::system::RoomUnit::Bot).cloned(),
        hook,
    });
    tokio::spawn(ops::dispatch(hub.clone(), bus_rx));
    tokio::spawn(ops::sweeper(hub.clone()));
    let tls = cfg.system.hub.tls.as_ref().map(|t| (t.cert.clone(), t.key.clone()));
    if let Some(at) = cfg.system.file.as_ref().and_then(|f| f.listen.as_deref())
        && let Err(e) = ops::http::serve_files(hub.clone(), at, tls.clone()).await
    {
        eprintln!("oxhubd: {e}");
        return 2;
    }
    if let Err(e) = ops::http::serve(hub.clone(), &cfg.listen, tls).await {
        tracing::warn!(kind = "diag", spec = "SV-IMPL-CFG-SYSTEM-FILE", "{e}");
        return 2;
    }
    sup.start_sfu(bus.clone());
    let mut term = match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        Ok(s) => s,
        Err(_) => return 2,
    };
    let reason = tokio::select! {
        _ = term.recv() => "SIGTERM".to_string(),
        _ = tokio::signal::ctrl_c() => "SIGINT".to_string(),
        r = shut_rx.recv() => r.unwrap_or_default(),
        r = fatal_rx.recv() => r.unwrap_or_default(),
    };
    common::log::emit(common::log::Line::ev("CP-CODE-SERVER-SHUTDOWN").msg(format!("hub shutdown — {reason}")));
    let n = ses::shutdown_all(&ctx);
    if n > 0 {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    sup.stop_all().await;
    sup.mark_state(Role::Bus, UnitState::Stopping, "shutdown");
    bus.close().await;
    sup.mark_state(Role::Bus, UnitState::Stopped, "shutdown");
    sup.mark_state(Role::Log, UnitState::Stopped, "shutdown");
    tokio::time::sleep(Duration::from_millis(50)).await;
    sender.detach_inproc();
    if reason.starts_with("bus") { 1 } else { 0 }
}
