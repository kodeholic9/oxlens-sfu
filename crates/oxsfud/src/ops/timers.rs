// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-GC-FOUR · 정:IMPL-ROOM-LIFE · 정:IMPL-ROOM-STALL · 정:IMPL-LINK-PEER-STATE · 정:RULE-LINK-PAIR-LIVENESS · 정:IMPL-BUS-HOME-LOST · 정:IMPL-SUB-READY-GATE · 운영:RULE-LOG-KIND · 정:CAND-BUS-HOME-INST · 정:CAND-ROOM-STALL-COOL-UNIT · 정:IMPL-FWD-ROOM · 정:IMPL-FLR-LOCK · model: claude-opus-5-5
//! 제어 런타임의 주기 작업 — room sweep 5s(TTL) · 정체 판정 5s(창은 시작점 뒤에서만 · 반이중은 화자 RTP 가 창 안에 있을 때만 · 발행자가 `muted` 로 알린 트랙은 판정 밖 · 쿨다운 (방, 사람) 30s) · 쌍별 생존 1s(경로 쌍이 죽으면 `Suspect` 와 `LINK_EVENT` 한 번) · 홈 잃음 · 게이트 시한 latch · stat 줄.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use oxsig::Op;
use oxsig::msg::*;

use crate::fwd::{Episode, LAYER_PAUSE};
use crate::gc::Why;
use crate::link::PeerState;
use crate::room::Room;

pub const SWEEP_MS: u64 = 5_000;
pub const STALL_MS: u64 = 5_000;
pub const STALL_COOL_MS: u64 = 30_000;
pub const LIVENESS_MS: u64 = 1_000;

pub fn start() {
    super::spawn(async {
        let mut t = tokio::time::interval(Duration::from_millis(SWEEP_MS));
        loop {
            t.tick().await;
            sweep().await;
        }
    });
    super::spawn(async {
        let mut t = tokio::time::interval(Duration::from_millis(STALL_MS));
        let mut win: HashMap<usize, (u64, u64)> = HashMap::new();
        loop {
            t.tick().await;
            stall(&mut win);
        }
    });
    super::spawn(async {
        let mut t = tokio::time::interval(Duration::from_millis(LIVENESS_MS));
        loop {
            t.tick().await;
            liveness();
            home_lost();
            gates();
        }
    });
    super::spawn(async {
        let ms = super::policy().logging.stat_interval_ms as u64;
        let mut t = tokio::time::interval(Duration::from_millis(ms));
        loop {
            t.tick().await;
            stat();
        }
    });
}

async fn sweep() {
    let Some(s) = super::sfu() else { return };
    let now = common::now_ms();
    for r in s.rooms.all() {
        if let Some(x) = r.expiry(now, SWEEP_MS) {
            super::rooms::expire_room(&r, x).await;
        }
    }
}

fn liveness() {
    let Some(s) = super::sfu() else { return };
    let Some(m) = crate::fwd::rt::media() else { return };
    let now = common::now_ms();
    for p in s.peers() {
        for tr in p.transports() {
            if tr.path.load().is_none() || tr.peer_state() == PeerState::Suspect {
                continue;
            }
            if tr.path_alive(now, |id| m.tcp_open(id)) {
                continue;
            }
            let dwell = now.saturating_sub(tr.state_since.load(std::sync::atomic::Ordering::Acquire));
            if tr.set_state(PeerState::Suspect, now) == Some(PeerState::Alive) {
                super::peer_state_changed(&tr, PeerState::Alive, PeerState::Suspect, "pair_expired", dwell);
                let body = LinkEventBody { type_: LinkEventType::Suspect, sfu_id: s.epoch.clone(), ufrag: tr.ufrag() };
                super::user_notice(&p.user, Op::LinkEvent, &body, None);
            }
        }
    }
}

fn home_lost() {
    let Some(s) = super::sfu() else { return };
    let Some(b) = crate::bus::get() else { return };
    if b.isolated() {
        return;
    }
    let now = common::now_ms();
    for p in s.peers() {
        let h = p.home();
        if h.node.is_empty() {
            continue;
        }
        if let Some((false, at)) = b.home_alive(&h.node, &h.inst)
            && now.saturating_sub(at) >= s.node_grace_ms
        {
            tracing::info!(kind = "diag", spec = "SV-IMPL-BUS-HOME-LOST", session = %p.session, user = %p.user, "home {}/{} lost — reaping peer", h.node, h.inst);
            crate::gc::evict(&p, None, Why::HomeLost);
            s.tables.forget(&p.sid);
        }
    }
}

fn gates() {
    let Some(s) = super::sfu() else { return };
    let now = common::now_ms();
    let tables: Vec<Arc<crate::sub::Table>> = s.tables.map.lock().map(|g| g.values().cloned().collect()).unwrap_or_default();
    for t in tables {
        let crate::sub::GateRelease { released, became } = t.gate_timeouts(now);
        for (tid, _) in became {
            super::transition("SUB", &tid, "SV-STATE-SUBSCRIBE-STATE", "Created", "Active", "t_gate", &[("user", &t.conn.user)]);
        }
        for (room, held) in released {
            tracing::warn!(
                kind = "diag",
                spec = "CP-TIMER-T-GATE",
                session = %t.conn.session,
                user = %t.conn.user,
                room = %room,
                "in.held_ms" = held,
                "READY gate released by timeout — READY 미수신 의심 (no keyframe request on this path)"
            );
        }
    }
}

fn mono_to_wall(mono_ms: u64) -> u64 {
    let off = common::now_ms().saturating_sub(super::floor::now_ms());
    mono_ms + off
}

fn stall(win: &mut HashMap<usize, (u64, u64)>) {
    let Some(s) = super::sfu() else { return };
    let now = common::now_ms();
    let mut seen = std::collections::HashSet::new();
    for room in s.rooms.all() {
        for u in room.users() {
            let Some(p) = s.peer(&u) else { continue };
            if p.subscribe.peer_state() != PeerState::Alive {
                continue;
            }
            let Some(t) = s.table(&p) else { continue };
            let Some(ready) = t.ready_at(&room.id) else { continue };
            for (tid, rid, row) in t.loaded() {
                if rid != room.id {
                    continue;
                }
                let key = Arc::as_ptr(&row) as usize;
                seen.insert(key);
                let Some((start, ep)) = eligible_from(&room, &tid, &row, &u, ready) else {
                    win.remove(&key);
                    continue;
                };
                let sent = row.sent.load(Ordering::Relaxed);
                let (s0, ws) = *win.entry(key).or_insert((sent, now));
                if ws < start {
                    win.insert(key, (sent, now));
                    continue;
                }
                if now.saturating_sub(ws) < STALL_MS / 2 {
                    continue;
                }
                let speaker_spoke = ep.as_ref().is_none_or(|ep| {
                    let lr = ep.last_rtp_us.load(Ordering::Acquire) / 1000;
                    lr > 0 && mono_to_wall(lr) > ws
                });
                if sent == s0 && speaker_spoke {
                    sync_required(&room, &u, now, &tid, start, ws);
                }
                win.insert(key, (sent, now));
            }
        }
    }
    win.retain(|k, _| seen.contains(k));
}

pub fn slot_start(ep_grant: Option<u64>, clock: Option<(Option<u64>, u64)>, ready: u64) -> Option<u64> {
    let (grant_no, granted_wall) = clock?;
    (ep_grant.is_some() && grant_no == ep_grant).then(|| ready.max(granted_wall))
}

pub fn eligible_from(room: &Room, tid: &str, row: &crate::fwd::DownRow, user: &str, ready: u64) -> Option<(u64, Option<Arc<Episode>>)> {
    let s = super::sfu()?;
    if !row.open() || row.paused.load(Ordering::Acquire) {
        return None;
    }
    if row.slot {
        let ep = room.slot(row.kind).ep.load_full();
        let sp = ep.speaker.clone()?;
        if sp.as_str() == user {
            return None;
        }
        let ctx = s.pubs.get(&sp)?;
        if !ctx.streams().iter().any(|st| st.kind == row.kind && st.is_half()) {
            return None;
        }
        let p = s.peer(sp.as_str())?;
        let (_, fan) = crate::fwd::half_slot(&p.publish, row.kind).ok()?;
        if !Arc::ptr_eq(&fan, room.slot(row.kind)) {
            return None;
        }
        let rf = &room.exec;
        let clock = rf.running().then(|| rf.clock.lock().ok().map(|c| (c.grant_no, mono_to_wall(c.granted_at)))).flatten();
        return slot_start(ep.grant, clock, ready).map(|start| (start, Some(ep)));
    }
    let st = s.stream(tid)?;
    if st.is_half() || st.muted.load(Ordering::Acquire) {
        return None;
    }
    let pub_room = s.peer(&st.user).and_then(|p| crate::aff::pub_room(&p))?;
    if !crate::fwd::on_pub_room(&st, &pub_room) || crate::fwd::row_gate(&st, row).is_some() {
        return None;
    }
    if row.kind == Kind::Video {
        let ls = crate::sim::layer_state(row);
        if st.simulcast && ls.layer == LAYER_PAUSE && ls.target == LAYER_PAUSE {
            return None;
        }
        let first = st.first_rtp_ms.load(Ordering::Acquire);
        if first == 0 {
            return None;
        }
        return Some((ready.max(first), None));
    }
    Some((ready, None))
}

fn sync_required(room: &Room, user: &str, now: u64, track: &str, start: u64, window_from: u64) {
    let fire = match room.stall_cool.lock() {
        Ok(mut g) => {
            let last = g.get(user).copied().unwrap_or(0);
            if last != 0 && now.saturating_sub(last) < STALL_COOL_MS {
                false
            } else {
                g.insert(user.to_string(), now);
                true
            }
        }
        Err(_) => false,
    };
    if !fire {
        return;
    }
    tracing::info!(
        kind = "diag",
        spec = "SV-IMPL-ROOM-STALL",
        session = %super::session_of(user),
        room = %room.id,
        user = %user,
        track = %track,
        "in.start" = start,
        "in.window_ms" = now.saturating_sub(window_from),
        "stall detected — sync_required"
    );
    let body = RoomEventBody::SyncRequired { room_id: room.id.clone(), reason: "stall".into() };
    super::user_notice(user, Op::RoomEvent, &body, Some(&room.id));
}

fn stat() {
    let Some(s) = super::sfu() else { return };
    let streams: Vec<_> = s.tracks.lock().map(|g| g.values().cloned().collect()).unwrap_or_default();
    for st in streams {
        let room = st.room.load_full();
        for t in st.physical() {
            let Ok((packets, bytes, lost, jitter)) = t.recv.lock().map(|r| (r.packets, r.bytes, r.lost(), r.jitter_secs())) else { continue };
            let nack = t.nack.lock().map(|n| n.pkts).unwrap_or(0);
            let pli = t.pli.lock().map(|p| p.sent).unwrap_or(0);
            let mut l = common::log::Line::new(common::log::Kind::Stat)
                .key("session", &st.session)
                .key("room", room.as_str())
                .key("user", &st.user)
                .key("track", &st.track_id)
                .key("ssrc", t.ssrc)
                .rec("packets_received", packets)
                .rec("packets_lost", lost)
                .rec("jitter", format!("{jitter:.6}"))
                .rec("bytes_received", bytes)
                .rec("nack_count", nack)
                .rec("pli_count", pli);
            if let Some(r) = t.rid {
                l = l.rec("rid", crate::sim::layer_name(r));
            }
            common::log::emit(l);
        }
    }
    for p in s.peers() {
        let tx = &p.subscribe.tx;
        let mut l = common::log::Line::new(common::log::Kind::Stat)
            .key("session", &p.session)
            .key("user", &p.user)
            .rec("packets_sent", tx.packets.load(Ordering::Relaxed))
            .rec("bytes_sent", tx.bytes.load(Ordering::Relaxed))
            .rec("retransmitted_packets_sent", tx.retransmitted.load(Ordering::Relaxed))
            .rec("nack_count", tx.nack_in.load(Ordering::Relaxed))
            .rec("pli_count", tx.pli_in.load(Ordering::Relaxed));
        if crate::sim::mode() == crate::sim::Mode::V2
            && let Ok(sim) = p.subscribe.rtc.sim.lock()
        {
            l = l
                .rec("bwe_estimate_bps", sim.congestion.as_ref().map(|c| c.available()).unwrap_or(0) as u64)
                .rec("bwe_measured", sim.congestion.as_ref().map(|c| c.delay.aimd.valid).unwrap_or(false))
                .rec("bwe_normal", sim.usage_seen.normal)
                .rec("bwe_overuse", sim.usage_seen.overuse)
                .rec("bwe_underuse", sim.usage_seen.underuse);
        }
        common::log::emit(l);
    }
    let peers = s.peers();
    common::log::emit(
        common::log::Line::new(common::log::Kind::Stat)
            .rec("max_rss_bytes", max_rss_bytes())
            .rec("open_fds", open_fds())
            .rec("peers", peers.len())
            .rec("links", peers.iter().map(|p| p.transports().len()).sum::<usize>())
            .rec("rooms", s.rooms.map.lock().map(|g| g.len()).unwrap_or(0))
            .rec("tracks", s.tracks.lock().map(|g| g.len()).unwrap_or(0))
            .rec("tables", s.tables.map.lock().map(|g| g.len()).unwrap_or(0))
            .rec("floor_rooms", super::floor::count())
            .rec("dc_pending", crate::aux::pending_users()),
    );
}

fn max_rss_bytes() -> u64 {
    use nix::sys::resource::{UsageWho, getrusage};
    let Ok(u) = getrusage(UsageWho::RUSAGE_SELF) else { return 0 };
    let rss = u.max_rss().max(0) as u64;
    if cfg!(target_os = "macos") { rss } else { rss * 1_024 }
}

fn open_fds() -> usize {
    std::fs::read_dir("/dev/fd").map(|d| d.count()).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::room::RoomInit;

    fn room() -> Arc<Room> {
        Room::new(RoomInit {
            id: "tstall".into(),
            name: "tstall".into(),
            capacity: 10,
            unused_ttl: 0,
            departure_ttl: 0,
            idle_ttl: crate::room::PERMANENT,
            media_codecs: MediaCodecs::default(),
            epoch: "e".into(),
            floor: crate::flr::core::Floor::new(10, 30),
            record: Vec::new(),
            purpose: crate::room::Purpose::Common,
        })
    }

    fn told(r: &Room, user: &str) -> Option<u64> {
        r.stall_cool.lock().ok().and_then(|g| g.get(user).copied())
    }

    #[test]
    fn sync_required_stays_quiet_inside_the_cooldown_and_tells_again_after() {
        assert_eq!(STALL_COOL_MS, 30_000, "CP-TIMER-T-STALL 30 seconds per (room, person)");
        let r = room();
        let t0 = 1_000_000;
        sync_required(&r, "a", t0, "t1", t0 - 5_000, t0 - 5_000);
        assert_eq!(told(&r, "a"), Some(t0), "positive control — the first stall tells");
        sync_required(&r, "a", t0 + STALL_COOL_MS - 1, "t1", t0, t0);
        assert_eq!(told(&r, "a"), Some(t0), "CP-TIMER-T-STALL inside the cooldown the same (room, person) is not told again");
        sync_required(&r, "b", t0 + 1, "t1", t0, t0);
        assert_eq!(told(&r, "b"), Some(t0 + 1), "CP-TIMER-T-STALL the cooldown is per person — another person in the room is told");
        sync_required(&r, "a", t0 + STALL_COOL_MS, "t1", t0, t0);
        assert_eq!(told(&r, "a"), Some(t0 + STALL_COOL_MS), "CP-TIMER-T-STALL once the cooldown has passed it can tell again");
    }
}
