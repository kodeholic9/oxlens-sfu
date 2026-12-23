// author: kodeholic (powered by Claude)
// spec: v1.6 · 정:RULE-DOC-OWNERSHIP · 정:RULE-OPS-DROPS · 정:RULE-OPS-OBSERVE · 정:RULE-CONC-HOT-PATH · 정:IMPL-ERR-ISSUERS · 정:CAND-OPS-SERVER-TRANSITION-SPEC · 정:CAND-DOC-ORCHESTRATION-ASPECT · 운영:RULE-LOG-TRANSITION · 운영:RULE-LOG-KEYS · 정:IMPL-FWD-ROOM · model: claude-opus-5-5
//! 가로지르는 것 — 프로세스 상태 하나(Peer · 방 · 발행 · 배정표) · 버림 계수(닫힌 목록) · 코드별 계수 · 영역 사이 조율(입장 · 발행 · 구독 · 발언권 집행 · 운영).

pub mod admin;
pub mod floor;
pub mod handle;
pub mod matrix;
pub mod media;
pub mod permission;
pub mod rooms;
pub mod timers;

use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use common::envelope::Notice;
use common::policy::Policy;
use oxsig::Op;
use oxsig::msg::Kind;

use crate::fwd::{DownRow, SlotFan};
use crate::link::{Peer, PeerState, Transport};
use crate::r#pub::{PubStream, PubTrack, Pubs};
use crate::room::Rooms;
use crate::sub::{Table, Tables};

pub const DROP_NAMES: &[&str] = &[
    "demux_unknown",
    "stun_unverified",
    "tcp_unidentified",
    "send_fail",
    "ingress_queue_full",
    "egress_queue_full",
    "voice_event_drop",
    "recv_cmd_full",
    "transport_gone",
    "egress_unready",
    "oversize",
    "rtp_unknown_path",
    "srtp_not_ready",
    "srtp_fail",
    "srtcp_fail",
    "srtp_protect_fail",
    "rtp_malformed",
    "rtp_unknown_ssrc",
    "rtx_padding",
    "rtx_seen",
    "rid_unknown",
    "no_pub_room",
    "off_pub_room",
    "prefan_gate",
    "pre_release_tail",
    "ready_gate",
    "row_gate",
    "await_keyframe",
    "pre_boundary",
    "skipped_seq",
    "slot_stale",
    "row_stale",
    "exec_order",
    "rtcp_unresolved",
    "rtcp_malformed",
    "pli_throttled",
    "pli_unbound",
    "pli_no_source",
    "red_invalid",
    "red_padding",
    "nack_audio",
    "nack_no_rtx",
    "rtx_gate",
    "rtx_cache_miss",
    "rtx_wait_key",
    "rtx_old",
    "rtx_repeat",
    "dc_bad_frame",
    "dc_unknown_svc",
    "dc_no_room",
    "dc_floor_type",
    "dc_backlog_full",
    "dc_out_full",
    "dc_send_fail",
    "dtls_in_full",
    "dtls_in_closed",
    "bus_ev_drop",
    "talk_drop",
];

pub struct Sfu {
    pub node: String,
    pub epoch: String,
    pub build: String,
    pub policy: Policy,
    pub ip: IpAddr,
    pub udp_port: u16,
    pub tcp_port: Option<u16>,
    pub cert: dtls::crypto::Certificate,
    pub fingerprint: String,
    pub node_grace_ms: u64,
    pub peers: Mutex<HashMap<String, Arc<Peer>>>,
    pub rooms: Rooms,
    pub pubs: Pubs,
    pub tables: Tables,
    pub tracks: Mutex<HashMap<String, Arc<PubStream>>>,
    pub next_id: AtomicU64,
    pub drops: Vec<AtomicU64>,
    pub codes: Mutex<BTreeMap<u16, u64>>,
    pub rt: tokio::runtime::Handle,
}

static SFU: OnceLock<Arc<Sfu>> = OnceLock::new();
static DEFAULT_POLICY: OnceLock<Policy> = OnceLock::new();
static FALLBACK_PUBS: OnceLock<Pubs> = OnceLock::new();

pub fn install(s: Sfu) -> Arc<Sfu> {
    let a = Arc::new(s);
    let _ = SFU.set(a.clone());
    a
}

pub fn sfu() -> Option<&'static Arc<Sfu>> {
    SFU.get()
}

pub fn policy() -> &'static Policy {
    match SFU.get() {
        Some(s) => &s.policy,
        None => DEFAULT_POLICY.get_or_init(Policy::default),
    }
}

pub fn red_policy() -> bool {
    policy().media.audio_red == common::policy::MediaAudiored::On
}

pub fn pubs() -> &'static Pubs {
    match SFU.get() {
        Some(s) => &s.pubs,
        None => FALLBACK_PUBS.get_or_init(Pubs::default),
    }
}

pub fn auto_layer_on() -> bool {
    crate::sim::mode() != crate::sim::Mode::Off
}

static DROP_INDEX: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();

pub fn drop_count(name: &str) {
    let index = DROP_INDEX.get_or_init(|| DROP_NAMES.iter().enumerate().map(|(i, n)| (*n, i)).collect());
    let at = index.get(name).copied();
    debug_assert!(at.is_some(), "drop name {name} is not in DROP_NAMES");
    if let (Some(s), Some(i)) = (SFU.get(), at) {
        s.drops[i].fetch_add(1, Ordering::Relaxed);
    }
}

pub fn code_count(code: u16) {
    if let Some(s) = SFU.get()
        && let Ok(mut g) = s.codes.lock()
    {
        g.entry(code).and_modify(|x| *x += 1).or_insert(1);
    }
}

pub fn spawn<F>(f: F)
where
    F: std::future::Future<Output = ()> + Send + 'static,
{
    if let Some(s) = SFU.get() {
        s.rt.spawn(f);
    }
}

impl Sfu {
    pub fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    pub fn peer(&self, user: &str) -> Option<Arc<Peer>> {
        self.peers.lock().ok().and_then(|g| g.get(user).cloned())
    }

    pub fn peers(&self) -> Vec<Arc<Peer>> {
        self.peers.lock().map(|g| g.values().cloned().collect()).unwrap_or_default()
    }

    pub fn table(&self, p: &Peer) -> Option<Arc<Table>> {
        self.tables.get(p.subscribe.id)
    }

    pub fn stream(&self, track_id: &str) -> Option<Arc<PubStream>> {
        self.tracks.lock().ok().and_then(|g| g.get(track_id).cloned())
    }
}

pub fn slot_of(room: &str, kind: Kind) -> Option<Arc<SlotFan>> {
    let s = SFU.get()?;
    let g = s.rooms.slots.load();
    let pair = g.get(room)?;
    Some(if kind == Kind::Audio { pair[0].clone() } else { pair[1].clone() })
}

pub fn table_of(conn: u64) -> Option<Arc<Table>> {
    SFU.get()?.tables.get(conn)
}

pub fn rows_of_source(t: &PubTrack) -> Vec<Arc<DownRow>> {
    if t.stream.is_half() {
        let Some(tr) = t.transport.upgrade() else { return Vec::new() };
        return crate::fwd::half_slot(&tr, t.stream.kind).ok().map(|(_, f)| f.rows.load().iter().cloned().collect()).unwrap_or_default();
    }
    t.stream.rows.load().iter().cloned().collect()
}

pub fn user_notice<T: serde::Serialize>(user: &str, op: Op, body: &T, room: Option<&str>) {
    let n = Notice {
        op: op.as_u16(),
        body: serde_json::to_value(body).unwrap_or_default(),
        exclude: Vec::new(),
        room_id: room.map(|r| r.to_string()),
        sfu_id: SFU.get().map(|s| s.epoch.clone()),
    };
    common::log::emit(crate::bus::notice_line(&n).key("session", session_of(user)).key("user", user));
    crate::bus::user_notice(user, n);
}

pub fn session_of(user: &str) -> String {
    sfu().and_then(|s| s.peer(user)).map(|p| p.session.clone()).unwrap_or_default()
}

pub fn transition(area: &str, key: &str, spec: &str, from: &str, to: &str, cause: &str, keys: &[(&str, &str)]) {
    let t = common::log::Transition { area, key, spec: Some(spec), from, to: Some(to), cause, inputs: &[] };
    let mut l = t.line();
    for (k, v) in keys {
        l = l.key(k, v);
    }
    if !keys.iter().any(|(k, _)| *k == "session")
        && let Some((_, u)) = keys.iter().find(|(k, _)| *k == "user")
    {
        l = l.key("session", session_of(u));
    }
    common::log::emit(l);
}

pub fn transport_ready(tr: &Arc<Transport>) {
    tracing::info!(kind = "diag", spec = "SV-RULE-LINK-TRANSPORT", session = %tr.session, user = %tr.user, "transport ready (dtls+srtp) {}", tr.role.name());
}

pub fn dc_opened(tr: &Arc<Transport>) {
    tr.dc_open.store(true, Ordering::Release);
    crate::aux::flush(tr);
}

pub fn dc_in(tr: &Arc<Transport>, buf: &[u8]) {
    floor::dc_in(tr, buf);
}

pub fn ufrag_promoted(tr: &Arc<Transport>, ufrag: &str) {
    tracing::info!(kind = "diag", spec = "SV-IMPL-LINK-ICE-RESTART", session = %tr.session, user = %tr.user, "ufrag promoted {ufrag}");
}

pub fn peer_state_changed(tr: &Arc<Transport>, from: PeerState, to: PeerState, cause: &str, dwell_ms: u64) {
    transition("LINK", tr.role.name(), "SV-STATE-PEER-STATE", from.as_str(), to.as_str(), cause, &[("session", &tr.session), ("user", &tr.user)]);
    tracing::info!(kind = "diag", spec = "SV-IMPL-LINK-PEER-STATE", session = %tr.session, user = %tr.user, "in.dwell_ms" = dwell_ms, "peer state {} after {dwell_ms}ms ({})", to.as_str(), tr.role.name());
}

pub fn floor_blocked_rtp(room: &Arc<String>, tr: &Arc<Transport>) {
    let (room, tr) = (room.clone(), tr.clone());
    spawn(async move { floor::on_rtp(&room, &tr.user, false, floor::RtpSeen::Blocked) });
}

pub fn floor_rtp(room: &Arc<String>, tr: &Arc<Transport>, first: bool, grant: Option<u64>) {
    let (room, tr) = (room.clone(), tr.clone());
    let seen = grant.map_or(floor::RtpSeen::Blocked, floor::RtpSeen::Passed);
    spawn(async move { floor::on_rtp(&room, &tr.user, first, seen) });
}

pub fn first_rtp(stream: &Arc<PubStream>) {
    let s = stream.clone();
    spawn(async move { media::activate(&s) });
}

pub fn drops_json() -> serde_json::Value {
    let mut o = serde_json::Map::new();
    if let Some(s) = SFU.get() {
        for (i, n) in DROP_NAMES.iter().enumerate() {
            o.insert(n.to_string(), serde_json::json!(s.drops[i].load(Ordering::Relaxed)));
        }
        if let Ok(g) = s.codes.lock() {
            for (k, v) in g.iter() {
                o.insert(format!("code_{k}"), serde_json::json!(v));
            }
        }
        if let Some(b) = crate::bus::get()
            && let Some(i) = DROP_NAMES.iter().position(|n| *n == "bus_ev_drop")
        {
            o.insert("bus_ev_drop".into(), serde_json::json!(b.ev_dropped() + s.drops[i].load(Ordering::Relaxed)));
        }
        if let Some(l) = common::log::global() {
            o.insert("log_queue_full".into(), serde_json::json!(l.counters.queue_full.load(Ordering::Relaxed)));
            o.insert("log_spool_full".into(), serde_json::json!(l.counters.spool_full.load(Ordering::Relaxed)));
        }
    }
    serde_json::Value::Object(o)
}

pub fn ufrag_of(tr: &Transport) -> String {
    tr.ufrag()
}
