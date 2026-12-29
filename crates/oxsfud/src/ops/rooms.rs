// author: kodeholic (powered by Claude)
// spec: v1.6 · 정:IMPL-ROOM-JOIN · 정:IMPL-ROOM-LIFE · 정:IMPL-ROOM-SERVER-CONFIG · 정:IMPL-ROOM-RESYNC · 정:IMPL-ROOM-DERIVED · 정:IMPL-SES-RESUME · 정:IMPL-FLR-MEMBER-JOIN · 정:CAND-ROOM-JOIN-AGAIN-EDGE · 정:CAND-ROOM-TTL-PERMANENT-MARK · 연:RULE-ROOM-LEAVE-PROC · 연:RULE-ROOM-LEAVE-FAIL · 연:RULE-ROOM-SELECT · 연:RULE-ROOM-JOIN-NO-TYPE-CHECK · 연:RULE-ROOM-DETAIL-PROC · 연:RULE-ROOM-DETAIL-TWO-USES · 연:RULE-ROOM-DETAIL-FAIL · 연:RULE-ROOM-LIST-PROC · 연:RULE-ROOM-LIST-FORM · 연:RULE-ROOM-CREATE-FAIL · 연:RULE-ROOM-JOIN-ID · 연:RULE-ROOM-JOIN-REPLACE · 연:RULE-ROOM-LEAVE-FORM · 연:RULE-TRN-IDEMPOTENT · 정:IMPL-GC-PEER-REAP · 정:IMPL-FLR-LOCK · 정:RULE-BUS-PRESENCE · 정:RULE-BUS-PUBLIC · model: claude-opus-5-5
//! 방 op 조율 — 입장 차례 ②재입장 축출 ③정원 ④방 수 ⑤배정표(원자 — 모자라면 되돌림) ⑥명단 · `pub_room` · 통지 · 퇴장 · 재개 스냅샷 · 방 생성(멱등 — 방 집합에 새로 넣은 쪽만 집행자를 띄우고 토큰을 선언한 뒤 사실 재료) · 상세 · 목록 · 방 지우기(그 방일 때만 · 토큰 철회 앞 사실 재료) · `room` 토큰 재선언(방 집합에서) · 세션 폐기.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use common::envelope::{Envelope, Material, RoomDetail};
use oxsig::msg::*;
use oxsig::{Code, Failure};
use serde_json::{Value, json};

use super::handle::Ctx;
use crate::gc::Why;
use crate::link::{Peer, Role, Transport};
use crate::room::{Expiry, Member, PERMANENT, Purpose, Refusal, Room, RoomInit, Seat};
use crate::sub::Table;

pub const MAX_ROOMS: usize = 20;

fn sfu() -> Result<&'static Arc<super::Sfu>, Failure> {
    super::sfu().ok_or_else(|| Code::InternalError.failure())
}

fn parse<T: serde::de::DeserializeOwned>(v: &Value) -> Result<T, Failure> {
    oxsig::code::body(v)
}

fn ok<T: serde::Serialize>(v: &T) -> Result<Value, Failure> {
    serde_json::to_value(v).map_err(|_| Code::InternalError.failure())
}

fn codecs_policy() -> Vec<CodecPolicy> {
    let v = |n: &str| CodecPolicy { kind: Kind::Video, name: n.to_string(), rtcp_fb: ["nack", "nack pli", "ccm fir", "transport-cc"].iter().map(|x| x.to_string()).collect(), red: None };
    let mut out = vec![CodecPolicy { kind: Kind::Audio, name: "opus".into(), rtcp_fb: vec!["transport-cc".into()], red: super::red_policy().then_some(true) }];
    out.extend(crate::trk::SUPPORTED_VIDEO.iter().map(|n| v(n)));
    out
}

pub fn server_config(s: &super::Sfu, p: &Peer) -> ServerConfig {
    let pc = p.publish.cred();
    let sc = p.subscribe.cred();
    ServerConfig {
        sfu_id: s.epoch.clone(),
        pc_mode: p.pc_mode,
        ice: ServerConfigIce {
            ip: s.ip.to_string(),
            port: s.udp_port,
            publish_ufrag: pc.ufrag,
            publish_pwd: pc.pwd,
            subscribe_ufrag: sc.ufrag,
            subscribe_pwd: sc.pwd,
            tcp_port: s.tcp_port,
            stun_interval_ms: Some(s.policy.media.stun_interval_ms),
            stun_idle_interval_ms: Some(s.policy.media.stun_idle_interval_ms),
        },
        dtls: ServerConfigDtls { fingerprint: s.fingerprint.clone(), setup: DtlsSetup::Passive },
        codecs: codecs_policy(),
        codecs_sub: None,
        extmap: crate::sub::server_extmap(),
        max_bitrate_bps: s.policy.media.max_bitrate_bps as u64,
    }
}

fn new_transport(s: &super::Sfu, c: &Ctx, role: Role) -> Result<Arc<Transport>, Failure> {
    let m = crate::fwd::rt::media().ok_or_else(|| Code::InternalError.failure())?;
    let w = m.pick_worker(role != Role::Subscribe);
    let tr = Transport::new(s.next_id(), &c.user, &c.session, role, w, c.source_tag);
    m.register(tr.cred().ufrag.as_str(), &tr);
    if let Some(wk) = m.workers.get(w)
        && let Ok(mut g) = wk.transports.lock()
    {
        g.push(Arc::downgrade(&tr));
    }
    let local = SocketAddr::new(s.ip, s.udp_port);
    let cert = s.cert.clone();
    let t2 = tr.clone();
    super::spawn(async move { crate::link::dtls::run(t2, cert, local).await });
    Ok(tr)
}

fn new_peer(c: &Ctx) -> Result<Arc<Peer>, Failure> {
    let s = sfu()?;
    let (publish, subscribe) = match c.pc_mode {
        PcMode::One => {
            let t = new_transport(s, c, Role::Both)?;
            (t.clone(), t)
        }
        PcMode::Two => (new_transport(s, c, Role::Publish)?, new_transport(s, c, Role::Subscribe)?),
    };
    let table = Table::new(subscribe.clone(), c.pc_mode, s.policy.media.slot_mid_reserve as usize);
    let floor = s.tables.floor(&c.sid);
    if floor > 0 {
        table.carry(floor + 1);
    }
    s.tables.insert(table);
    let p = Arc::new(Peer {
        user: c.user.clone(),
        sid: c.sid.clone(),
        session: c.session.clone(),
        home: Mutex::new(c.home.clone().unwrap_or(common::envelope::Home { node: String::new(), inst: String::new() })),
        pc_mode: c.pc_mode,
        claims: c.claims.clone().unwrap_or_default(),
        publish,
        subscribe,
        rooms: Mutex::new(BTreeMap::new()),
        created_at: common::now_ms(),
        ever_sent_join: AtomicBool::new(false),
    });
    if let Ok(mut g) = s.peers.lock() {
        g.insert(c.user.clone(), p.clone());
    }
    for tr in p.transports() {
        super::transition("LINK", tr.role.name(), "SV-STATE-PEER-STATE", "-", "Alive", "peer_created", &[("session", &c.session), ("user", &c.user)]);
    }
    Ok(p)
}

pub fn snapshot_of(room: &Room, user: &str) -> Option<RoomSnapshot> {
    let v = room.view(Some(user), || tracks_of(room))?;
    Some(RoomSnapshot { participants: v.participants, me: v.me?, tracks: v.tracks, version: v.version })
}

pub fn tracks_of(room: &Room) -> Vec<TrackEntry> {
    crate::trk::room_entries(&room.id, &room.media_codecs, &super::media::room_streams(&room.id))
}

pub fn join(c: &Ctx, body: &Value) -> Result<Value, Failure> {
    let req: RoomJoinReq = parse(body)?;
    let s = sfu()?;
    let room = s.rooms.get(&req.room_id).filter(|r| !r.closed()).ok_or_else(|| Code::RoomNotFound.failure())?;
    if let Some(ms) = c.over
        && !room.has(&c.user)
    {
        return Err(Code::Overloaded.failure().with_details(serde_json::json!({ "retry_after_ms": ms })));
    }
    let mut rejoin = false;
    let mut other = None;
    if let Some(old) = s.peer(&c.user) {
        if old.in_room(&req.room_id) && old.sid == c.sid && req.join_id != old.join_id(&req.room_id) {
            return join_same(s, &old, &room);
        }
        if old.in_room(&req.room_id) {
            crate::gc::evict(&old, Some(&req.room_id), Why::Evict);
            rejoin = room.has(&c.user);
        } else if old.sid != c.sid {
            other = Some(old);
        }
    }
    let hidden = c.hidden();
    let participant_type = c.claims.as_ref().map(|k| k.participant_type).unwrap_or_default();
    if !rejoin && let Seat::Full { capacity, why } = room.seat_for(hidden, participant_type) {
        tracing::info!(kind = "diag", spec = "SV-IMPL-ROOM-JOIN", room = %room.id, user = %c.user, "in.why" = why, capacity, "join refused — room full");
        return Err(Code::RoomFull.failure().with_details(serde_json::json!({ "capacity": capacity })));
    }
    if let Some(old) = other {
        crate::gc::evict(&old, None, Why::Evict);
    }
    let existing = s.peer(&c.user);
    if let Some(p) = &existing
        && p.rooms().len() >= MAX_ROOMS
    {
        return Err(Code::ListenLimit.failure().with_details(serde_json::json!({ "limit": MAX_ROOMS, "current": p.rooms().len() })));
    }
    let peer = match existing {
        Some(p) => p,
        None => new_peer(c)?,
    };
    let table = s.table(&peer).ok_or_else(|| Code::InternalError.failure())?;
    if peer.pc_mode == PcMode::One {
        let codecs = req.codecs.clone().unwrap_or_default();
        let extmap = req.extmap.clone().unwrap_or_default();
        let differs = table.seed(&codecs, &extmap, req.audio_red.unwrap_or(false));
        if !differs.is_empty() {
            tracing::info!(kind = "diag", spec = "SV-IMPL-SUB-SUBSCRIBER-TABLE", session = %c.session, user = %c.user, "in.differs" = %differs.join(","), "1pc join number tags differ from the table, ignored");
        }
    } else if let Some(d) = table.mark_seeded(req.audio_red.unwrap_or(false)) {
        tracing::info!(kind = "diag", spec = "SV-IMPL-SUB-SUBSCRIBER-TABLE", session = %c.session, user = %c.user, "in.differs" = %d, "2pc join audio_red differs from the table, ignored");
    }
    if let Ok(mut g) = peer.rooms.lock() {
        g.insert(req.room_id.clone(), common::random_hex(8));
    }
    let out = super::media::resync_peer(&peer, false);
    if out.mid_limit {
        back_out(&peer, &req.room_id);
        if rejoin && room.remove(&c.user).is_some() {
            room.announce_left(&c.user);
        }
        let (limit, current) = out.budget.unwrap_or((table.limit(), table.limit()));
        return Err(Code::MidLimit.failure().with_details(serde_json::json!({ "limit": limit, "current": current })));
    }
    let claims = c.claims.clone().unwrap_or_default();
    let select = req.select.unwrap_or(true);
    let member = Member {
        user: c.user.clone(),
        role: Some(req.role.unwrap_or(255)),
        select,
        participant_type: claims.participant_type,
        hidden,
        metadata: claims.metadata.clone(),
        permission: Permission::default(),
    };
    if let Err(refused) = room.join(member, claims.permission) {
        back_out(&peer, &req.room_id);
        let f = refused.code().failure();
        return Err(match refused {
            Refusal::Full { capacity, why } => {
                tracing::info!(kind = "diag", spec = "SV-IMPL-ROOM-JOIN", room = %room.id, user = %c.user, "in.why" = why, capacity, "join refused at registration — room full");
                f.with_details(serde_json::json!({ "capacity": capacity }))
            }
            Refusal::Closed | Refusal::Internal => f,
        });
    }
    super::media::resync_peer(&peer, false);
    let me = room.member(&c.user).ok_or_else(|| Code::InternalError.failure())?;
    let u = c.user.clone();
    let (fr, why) = super::permission::floor_perm(&me.permission, &super::permission::half_kinds(&room.id, &u));
    if !fr {
        common::log::emit(common::log::Line::diag("SV-IMPL-ROOM-PERMISSION").key("room", &room.id).key("user", &u).key("session", &c.session).rec("floor_why", why).msg("join without the right to ask for the floor"));
    }
    super::floor::run(&room, super::floor::Entry::of("ws_join", &u).with("perm", fr.to_string()), |f, _| Some(f.ws_join(&u, fr)));
    let old_pub = crate::aff::pub_room(&peer);
    if select {
        match super::media::move_pub(&peer, Some(&room), claims.permission) {
            Ok(()) => {
                let label = if old_pub.is_some() && old_pub.as_deref() != Some(room.id.as_str()) { "AFF.S.join_select_moved" } else { "AFF.S.join_select" };
                super::media::aff_line(&c.user, label, old_pub.as_deref(), Some(&room.id), "ROOM_JOIN");
            }
            Err(f) => {
                super::media::aff_line(&c.user, "AFF.S.join_listen", old_pub.as_deref(), old_pub.as_deref(), "ROOM_JOIN");
                tracing::info!(kind = "diag", spec = "SV-IMPL-AFF-PUB-MOVE", session = %c.session, user = %c.user, room = %room.id, "implicit pub_select refused ({})", f.name);
            }
        }
    } else {
        super::media::aff_line(&c.user, "AFF.S.join_listen", old_pub.as_deref(), old_pub.as_deref(), "ROOM_JOIN");
        if old_pub.as_deref() == Some(room.id.as_str()) {
            let u = c.user.clone();
            super::floor::run(&room, super::floor::Entry::of("ws_pub_select", &u), |f, _| Some(f.ws_pub_select(&u)));
        }
    }
    peer.ever_sent_join.store(true, Ordering::Release);
    join_res(s, &peer, &room, &me)
}

fn back_out(peer: &Arc<Peer>, room_id: &str) {
    if let Ok(mut g) = peer.rooms.lock() {
        g.remove(room_id);
    }
    super::media::resync_peer(peer, false);
    if peer.rooms().is_empty() {
        crate::gc::reap(peer, Why::Leave);
    }
}

fn join_same(s: &super::Sfu, peer: &Arc<Peer>, room: &Arc<Room>) -> Result<Value, Failure> {
    let me = room.member(&peer.user).ok_or_else(|| Code::InternalError.failure())?;
    join_res(s, peer, room, &me)
}

fn join_res(s: &super::Sfu, peer: &Arc<Peer>, room: &Arc<Room>, me: &Member) -> Result<Value, Failure> {
    let table = s.table(peer).ok_or_else(|| Code::InternalError.failure())?;
    let join_id = peer.join_id(&room.id).ok_or_else(|| Code::InternalError.failure())?;
    let snap = snapshot_of(room, &me.user).ok_or_else(|| Code::InternalError.failure())?;
    let res = RoomJoinRes {
        room_id: room.id.clone(),
        join_id,
        participants: snap.participants,
        me: snap.me,
        affiliation: crate::aff::affiliation(peer),
        server_config: server_config(s, peer),
        tracks: snap.tracks,
        version: snap.version,
        media_codecs: room.media_codecs.clone(),
        mline_table: table.snapshot(&s.epoch),
    };
    ok(&res)
}

pub fn leave(c: &Ctx, body: &Value) -> Result<Value, Failure> {
    let req: RoomLeaveReq = parse(body)?;
    let (peer, _room) = match req.join_id.as_deref() {
        Some(j) => super::media::joined_as(c, &req.room_id, j)?,
        None => super::media::joined(c, &req.room_id)?,
    };
    if !crate::gc::leave(&peer, &req.room_id, Why::Leave, false) {
        return Err(Code::NotInRoom.failure());
    }
    ok(&RoomLeaveRes { room_id: req.room_id, affiliation: crate::aff::affiliation(&peer) })
}

pub fn session_gone(env: &Envelope) -> Result<Value, Failure> {
    let s = sfu()?;
    let user = env.user_id.clone().unwrap_or_default();
    let sid = env.sid.clone().unwrap_or_default();
    let hit = s.peer(&user).filter(|p| sid.is_empty() || p.sid == sid);
    if let Some(p) = &hit {
        crate::gc::evict(p, None, Why::SessionGone);
    }
    let key = hit.map(|p| p.sid.clone()).unwrap_or(sid);
    if !key.is_empty() {
        s.tables.forget(&key);
    }
    Ok(json!({}))
}

pub fn resume(env: &Envelope) -> Result<Value, Failure> {
    let s = sfu()?;
    let user = env.user_id.clone().unwrap_or_default();
    let Some(p) = s.peer(&user) else {
        return Ok(json!({ "snapshot": {}, "publications": [] }));
    };
    let mut snap = BTreeMap::new();
    for rid in p.rooms() {
        if let Some(room) = s.rooms.get(&rid)
            && let Some(v) = snapshot_of(&room, &user)
        {
            snap.insert(rid.clone(), v);
        }
    }
    let pubs: Vec<Publication> = s
        .pubs
        .get(&user)
        .map(|c| c.streams())
        .unwrap_or_default()
        .iter()
        .map(|st| Publication {
            track_id: st.track_id.clone(),
            room_id: st.home.load().as_str().to_string(),
            mid: st.mid.clone(),
            kind: st.kind,
            duplex: st.duplex(),
            codec: Some(st.codec_name().to_string()),
            fmtp: st.fmtp.clone(),
            simulcast: st.simulcast,
        })
        .collect();
    let table = s.table(&p).map(|t| t.snapshot(&s.epoch));
    Ok(json!({ "snapshot": snap, "publications": pubs, "mline_table": table, "pub_room": crate::aff::pub_room(&p) }))
}

pub async fn create(env: &Envelope) -> Result<Value, Failure> {
    let s = sfu()?;
    let req: CreateRoomReq = parse(&env.body)?;
    let id = req.room_id.clone().filter(|x| !x.is_empty()).ok_or_else(|| Code::MissingField.failure().with_message("room_id"))?;
    if let Some(r) = s.rooms.get(&id) {
        r.created_again(common::clock::steady_ms());
        return ok(&created(&r));
    }
    let codecs = crate::trk::resolve_room_codecs(req.media_codecs.as_ref()).map_err(crate::trk::codec_required)?;
    let cap = req.capacity.unwrap_or(s.policy.hub.room_default_capacity);
    let pol_ttl = |v: u32| if v == 0 { PERMANENT } else { v };
    let purpose = Purpose::of(req.bot.as_deref());
    let idle_ttl = match purpose {
        Purpose::Bot(_) => pol_ttl(s.policy.hub.room_bot_idle_ttl_secs),
        Purpose::Common => PERMANENT,
    };
    let room = Room::new(RoomInit {
        id: id.clone(),
        name: req.name.clone(),
        capacity: cap,
        unused_ttl: req.unused_ttl_secs.unwrap_or(pol_ttl(s.policy.hub.room_unused_ttl_secs)),
        departure_ttl: req.departure_ttl_secs.unwrap_or(pol_ttl(s.policy.hub.room_departure_ttl_secs)),
        idle_ttl,
        media_codecs: codecs,
        epoch: s.epoch.clone(),
        floor: crate::flr::core::Floor::new(s.policy.floor.queue_max as usize, s.policy.floor.t2_stop_talking_secs as u32),
        record: req.record.clone().unwrap_or_default(),
        purpose,
    });
    let (room, fresh) = s.rooms.insert(room);
    if fresh {
        super::floor::start(&room);
        if let Some(b) = crate::bus::get() {
            match b.declare_room(&room.id).await {
                Some(t) => room.hold_token(t),
                None => {
                    withdraw(&room).await;
                    return Err(Code::InternalError.failure());
                }
            }
        }
        crate::bus::room_material(&room.id, &Material::RoomCreated(room.summary()));
        match room.purpose.bot() {
            Some(bot) => tracing::info!(kind = "diag", spec = "SV-IMPL-ROOM-LIFE", room = %room.id, "in.unused_ttl" = room.unused_ttl, "in.departure_ttl" = room.departure_ttl, "in.idle_ttl" = room.idle_ttl, "in.bot" = %bot, "room created"),
            None => tracing::info!(kind = "diag", spec = "SV-IMPL-ROOM-LIFE", room = %room.id, "in.unused_ttl" = room.unused_ttl, "in.departure_ttl" = room.departure_ttl, "room created"),
        }
    }
    ok(&created(&room))
}

async fn withdraw(room: &Arc<Room>) {
    room.close();
    if take_down(room).await {
        tracing::warn!(kind = "diag", spec = "SV-IMPL-ROOM-LIFE", room = %room.id, "in.why" = "token", "room withdrawn — room token not declared");
    }
}

fn created(r: &Room) -> CreateRoomRes {
    CreateRoomRes { room_id: r.id.clone(), name: r.name.clone(), capacity: r.capacity, created_at: r.created_at, record: r.record.clone(), bot: r.purpose.bot(), media_codecs: r.media_codecs.clone() }
}

pub fn get(env: &Envelope) -> Result<Value, Failure> {
    let s = sfu()?;
    let rid = env.body.get("room_id").and_then(|v| v.as_str()).ok_or_else(|| Code::MissingField.failure().with_message("room_id"))?;
    let tracks = env.body.get("tracks").and_then(|v| v.as_bool().or_else(|| v.as_u64().map(|x| x != 0))).unwrap_or(false);
    let me_ok = env.body.get("me").and_then(|v| v.as_bool()).unwrap_or(false);
    let room = s.rooms.get(rid).ok_or_else(|| Code::RoomNotFound.failure())?;
    let me = if me_ok { env.user_id.as_deref() } else { None };
    let v = room.view(me, || if tracks { tracks_of(&room) } else { Vec::new() }).ok_or_else(|| Code::InternalError.failure())?;
    let res = GetRoomRes {
        room_id: room.id.clone(),
        name: room.name.clone(),
        capacity: room.capacity,
        user_count: v.participants.len() as u32,
        participants: v.participants,
        me: v.me,
        created_at: room.created_at,
        record: room.record.clone(),
        bot: room.purpose.bot(),
        media_codecs: room.media_codecs.clone(),
        version: v.version,
        tracks: if tracks { Some(v.tracks) } else { None },
    };
    if env.floor {
        return ok(&RoomDetail { room: res, floor: super::floor::detail(&room) });
    }
    ok(&res)
}

pub fn list() -> Result<Value, Failure> {
    let s = sfu()?;
    let mut rooms: Vec<RoomSummary> = s.rooms.all().iter().map(|r| r.summary()).collect();
    rooms.sort_by(|a, b| a.room_id.cmp(&b.room_id));
    let total = rooms.len() as u32;
    ok(&ListRoomsRes { rooms, total })
}

pub fn send_out(room: &Arc<Room>) -> u32 {
    let Some(s) = super::sfu() else { return 0 };
    let mut notified = 0u32;
    for u in room.users() {
        if let Some(p) = s.peer(&u) {
            crate::gc::leave(&p, &room.id, Why::Destroy, false);
            super::admin::forced(&p, &room.id, AffiliationEventCause::RoomClosed);
            notified += 1;
        } else {
            room.remove(&u);
        }
    }
    notified
}

pub async fn expire_room(room: &Arc<Room>, why: Expiry) {
    let ever = room.st.lock().map(|s| s.ever_joined).unwrap_or(false);
    let spec = match (why, ever) {
        (Expiry::Idle, _) => "PL-KEY-HUB-ROOM-BOT-IDLE-TTL-SECS",
        (Expiry::Ttl, true) => "PL-KEY-HUB-ROOM-DEPARTURE-TTL-SECS",
        (Expiry::Ttl, false) => "PL-KEY-HUB-ROOM-UNUSED-TTL-SECS",
    };
    let left = room.users().len();
    if left > 0 {
        let sent = send_out(room);
        tracing::info!(kind = "diag", spec = spec, room = %room.id, left, sent, "in.why" = why.why(), "room expired with members left — sent out");
    }
    destroy_room(room, spec, why.why()).await;
}

async fn take_down(room: &Arc<Room>) -> bool {
    let Some(s) = super::sfu() else { return false };
    if !s.rooms.remove(room) {
        return false;
    }
    if super::floor::stop(room) {
        super::floor::drained(room).await;
    }
    true
}

pub async fn destroy_room(room: &Arc<Room>, spec: &str, why: &str) {
    let Some(s) = super::sfu() else { return };
    if !take_down(room).await {
        return;
    }
    for t in s.tables.map.lock().map(|g| g.values().cloned().collect::<Vec<_>>()).unwrap_or_default() {
        t.forget_room(&room.id);
    }
    crate::bus::room_material(&room.id, &Material::RoomClosed(room.summary()));
    room.drop_token();
    tracing::info!(kind = "diag", spec = spec, room = %room.id, "in.why" = why, "room removed");
}

pub async fn redeclare() {
    let (Some(s), Some(b)) = (super::sfu(), crate::bus::get()) else { return };
    let rooms = s.rooms.all();
    let n = rooms.len();
    if n == 0 {
        return;
    }
    for r in rooms {
        r.drop_token();
        if let Some(t) = b.declare_room(&r.id).await {
            r.hold_token(t);
        }
    }
    tracing::info!(kind = "diag", spec = "SV-RULE-BUS-PRESENCE", "local hub token back — room tokens redeclared ({n})");
}
