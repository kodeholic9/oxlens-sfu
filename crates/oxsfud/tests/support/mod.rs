// author: kodeholic (powered by Claude)
// spec: v1.12 · 정:IMPL-SUB-PIPELINE · 정:IMPL-SUB-TABLE · 정:IMPL-GC-PEER-REAP · model: claude-opus-5-5
//! 1층 제어 층 받침 — `ops::install` 로 미디어 없이 서버 상태 하나를 세우고, 공개 입구로 방 · Peer · 배정표 · 발행 스트림을 짓는다. 줄 목록과 표가 같은지 보는 불변식(`breaks`) · 제품 소스를 줄로 읽는 감시 도우미를 함께 둔다. 시험 파일마다 따로 짓는 바이너리라 설치는 파일마다 한 번이다. 미디어 층을 띄우는 파일은 시뮬캐스트 받침(`media_up` · `sim_publisher` · `sim_viewer` · `ingest` · `pkt_of`)으로 발행 수신(`on_rtp`) · 내려 보내기(`send_down`)를 실제로 돌린다 — 미디어 층은 프로세스에 하나라 띄우는 시험은 그것을 쓰는 시험만 모은 파일에 둔다.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use common::envelope::{CallKind, Claims, Envelope, Home};
use oxsfud::flr::core::Floor;
use oxsfud::fwd::DownRow;
use oxsfud::link::{Peer, Role, Transport};
use oxsfud::ops::handle::Ctx;
use oxsfud::ops::{self, Sfu};
use oxsfud::r#pub::{PubStream, PubTrack, StreamInit};
use oxsfud::room::{Member, PERMANENT, Room, RoomInit};
use oxsfud::sub::{SyncOut, Table};
use oxsig::msg::{Duplex, Kind, MediaCodecs, PcMode, Permission};

pub const WAIT: Duration = Duration::from_millis(1_500);

static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
static SERIAL: Mutex<()> = Mutex::new(());
static NEXT: AtomicU64 = AtomicU64::new(1);

pub fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn sfu() -> &'static Arc<Sfu> {
    sfu_with(common::policy::Policy::default())
}

pub fn sfu_with(policy: common::policy::Policy) -> &'static Arc<Sfu> {
    if let Some(s) = ops::sfu() {
        return s;
    }
    let rt = RT.get_or_init(|| tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime"));
    let (cert, fingerprint) = oxsfud::link::dtls::certificate().expect("certificate");
    ops::install(Sfu {
        node: "l1".into(),
        epoch: "l1-epoch".into(),
        build: "l1".into(),
        policy,
        ip: "127.0.0.1".parse().expect("ip"),
        udp_port: 0,
        tcp_port: None,
        cert,
        fingerprint,
        node_grace_ms: 0,
        peers: Default::default(),
        rooms: Default::default(),
        pubs: Default::default(),
        tables: Default::default(),
        tracks: Default::default(),
        next_id: AtomicU64::new(1),
        drops: ops::DROP_NAMES.iter().map(|_| AtomicU64::new(0)).collect(),
        codes: Default::default(),
        rt: rt.handle().clone(),
    });
    ops::sfu().expect("installed")
}

pub fn drive<F: std::future::Future>(f: F) -> F::Output {
    sfu();
    RT.get().expect("runtime").block_on(f)
}

pub fn tag(name: &str) -> String {
    format!("{name}-{}", NEXT.fetch_add(1, Ordering::Relaxed))
}

pub fn room(id: &str) -> Arc<Room> {
    room_with(id, 1_000)
}

pub fn room_with(id: &str, capacity: u32) -> Arc<Room> {
    let s = sfu();
    let (r, fresh) = s.rooms.insert(Room::new(RoomInit {
        id: id.into(),
        name: id.into(),
        capacity,
        unused_ttl: PERMANENT,
        departure_ttl: PERMANENT,
        idle_ttl: oxsfud::room::PERMANENT,
        media_codecs: MediaCodecs::default(),
        epoch: s.epoch.clone(),
        floor: Floor::new(10, 30),
        record: Vec::new(),
        purpose: oxsfud::room::Purpose::Common,
    }));
    assert!(fresh, "stand check — room {id} is new in the room set");
    r
}

pub struct Sub {
    pub p: Arc<Peer>,
    pub t: Arc<Table>,
}

pub fn subscriber(user: &str) -> Sub {
    subscriber_as(user, &format!("sid-{user}"))
}

pub fn subscriber_as(user: &str, sid: &str) -> Sub {
    subscriber_slots(user, sid, sfu().policy.media.slot_mid_reserve as usize)
}

pub fn subscriber_slots(user: &str, sid: &str, slot_budget: usize) -> Sub {
    let s = sfu();
    let session = format!("ses-{user}");
    let publish = Transport::new(s.next_id(), user, &session, Role::Publish, 0, false);
    let subscribe = Transport::new(s.next_id(), user, &session, Role::Subscribe, 0, false);
    let t = Table::new(subscribe.clone(), PcMode::Two, slot_budget);
    t.mark_seeded(false);
    s.tables.insert(t.clone());
    let p = Arc::new(Peer {
        user: user.into(),
        sid: sid.into(),
        session,
        home: Mutex::new(Home { node: s.node.clone(), inst: String::new() }),
        pc_mode: PcMode::Two,
        claims: Claims::default(),
        publish,
        subscribe,
        rooms: Mutex::new(BTreeMap::new()),
        created_at: common::now_ms(),
        ever_sent_join: AtomicBool::new(false),
    });
    s.peers.lock().expect("peers").insert(user.into(), p.clone());
    Sub { p, t }
}

pub fn member(user: &str) -> Member {
    Member { user: user.into(), role: Some(255), select: true, participant_type: 0, hidden: false, metadata: None, permission: Permission::default() }
}

pub fn enter(p: &Arc<Peer>, room: &Room) -> SyncOut {
    p.rooms.lock().expect("rooms").insert(room.id.clone(), format!("j-{}", room.id));
    let out = ops::media::resync_peer(p, false);
    room.join(member(&p.user), None).expect("registered");
    out
}

pub fn ctx_of(p: &Peer) -> Ctx {
    Ctx { user: p.user.clone(), sid: p.sid.clone(), session: p.session.clone(), pc_mode: p.pc_mode, source_tag: false, home: None, claims: None, over: None }
}

pub fn envelope(kind: CallKind, user: Option<&str>, sid: Option<&str>) -> Envelope {
    let mut e = Envelope::new(kind);
    e.user_id = user.map(|x| x.to_string());
    e.sid = sid.map(|x| x.to_string());
    e
}

pub fn stream(user: &str, room: &str, kind: Kind) -> Arc<PubStream> {
    stream_as(user, room, kind, Duplex::Full)
}

pub fn stream_as(user: &str, room: &str, kind: Kind, duplex: Duplex) -> Arc<PubStream> {
    let s = sfu();
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let audio = kind == Kind::Audio;
    let st = PubStream::new(StreamInit {
        track_id: format!("t-{user}-{n}"),
        user: user.into(),
        session: format!("ses-{user}"),
        kind,
        mid: n.to_string(),
        pt: if audio { 111 } else { 102 },
        rtx_pt: if audio { None } else { Some(103) },
        red_pt: None,
        codec: Some(if audio { "opus" } else { "H264" }.into()),
        fmtp: if audio { None } else { Some("level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f".into()) },
        source: None,
        simulcast: false,
        duplex,
        room: room.into(),
        ssrc: 0x1000_0000 + n as u32 * 2,
        rtx_ssrc: if audio { None } else { Some(0x1000_0001 + n as u32 * 2) },
    });
    s.tracks.lock().expect("tracks").insert(st.track_id.clone(), st.clone());
    st
}

pub fn published(p: &Peer, room: &str, kind: Kind, duplex: Duplex) -> (Arc<PubStream>, Arc<PubTrack>) {
    let s = sfu();
    let st = stream_as(&p.user, room, kind, duplex);
    if let Ok(mut g) = s.pubs.ctx(&p.user).streams.lock() {
        g.insert(st.track_id.clone(), st.clone());
    }
    let t = PubTrack::new(st.clone(), st.ssrc, st.rtx_ssrc, None, &p.publish);
    st.tracks.lock().expect("tracks").push(t.clone());
    (st, t)
}

pub fn voiced(st: &Arc<PubStream>, at: u64) {
    let s = sfu();
    let have = st.physical();
    let t = match have.first() {
        Some(t) => t.clone(),
        None => {
            let tr = Transport::new(s.next_id(), &st.user, &st.session, Role::Publish, 0, false);
            let t = PubTrack::new(st.clone(), st.ssrc, None, None, &tr);
            st.tracks.lock().expect("tracks").push(t.clone());
            t
        }
    };
    t.last_voice_ms.store(at, Ordering::Release);
}

pub fn list(st: &PubStream, on: bool) {
    st.listed.store(on, Ordering::Release);
}

pub fn row_of(t: &Table, kind: Kind, track: &str) -> Arc<DownRow> {
    t.loaded().into_iter().find(|(tid, _, d)| tid == track && d.kind == kind).map(|(_, _, d)| d).expect("row loaded with the track")
}

pub fn loads(o: &SyncOut, track: &str, room: &str) -> bool {
    o.changes.iter().any(|c| c.new.as_ref().is_some_and(|n| n.0 == track && n.1 == room))
}

pub fn unloads(o: &SyncOut, track: &str, room: &str) -> bool {
    o.changes.iter().any(|c| c.old.as_ref().is_some_and(|n| n.0 == track && n.1 == room) && c.new.is_none())
}

pub fn has(t: &Table, track: &str, room: &str, row: &Arc<DownRow>) -> bool {
    t.loaded().iter().any(|(tid, rid, d)| tid == track && rid == room && Arc::ptr_eq(d, row))
}

pub fn holds(t: &Table, track: &str, room: &str) -> bool {
    t.loaded().iter().any(|(tid, rid, _)| tid == track && rid == room)
}

pub fn remembers_unplaced(t: &Table, track: &str) -> bool {
    t.st.lock().map(|s| s.unplaced.contains(track)).unwrap_or(false)
}

pub fn wait_until(mut f: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    loop {
        if f() {
            return true;
        }
        if start.elapsed() > WAIT {
            return false;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

pub fn finished_within<T>(h: &JoinHandle<T>) -> bool {
    wait_until(|| h.is_finished())
}

pub fn resync_in_thread(p: &Arc<Peer>) -> JoinHandle<SyncOut> {
    let p = p.clone();
    std::thread::spawn(move || ops::media::resync_peer(&p, true))
}

pub fn breaks(sub: &Sub) -> Vec<String> {
    let s = sfu();
    let conn = sub.p.subscribe.id;
    let registered = s.tables.get(conn).is_some_and(|x| Arc::ptr_eq(&x, &sub.t));
    let loaded = if registered { sub.t.loaded() } else { Vec::new() };
    let streams: Vec<Arc<PubStream>> = s.tracks.lock().map(|g| g.values().cloned().collect()).unwrap_or_default();
    let mut lists: Vec<(String, String, Arc<DownRow>)> = Vec::new();
    for st in &streams {
        let rid = st.room.load().as_str().to_string();
        for r in st.rows.load().iter().filter(|r| r.conn.id == conn) {
            lists.push((st.track_id.clone(), rid.clone(), r.clone()));
        }
    }
    for rm in s.rooms.all() {
        for k in [Kind::Audio, Kind::Video] {
            for r in rm.slot(k).rows.load().iter().filter(|r| r.conn.id == conn) {
                lists.push((oxsfud::trk::slot_track_id(&rm.id, k), rm.id.clone(), r.clone()));
            }
        }
    }
    let mut out = Vec::new();
    for (tid, rid, r) in &lists {
        if !registered {
            out.push(format!("I3 row mid {} of a retired table is in the list of {tid}@{rid}", r.mid));
        } else if !loaded.iter().any(|(t, m, d)| t == tid && m == rid && Arc::ptr_eq(d, r)) {
            out.push(format!("I1 row mid {} is in the list of {tid}@{rid} but the table does not load it there", r.mid));
        }
    }
    for (tid, rid, r) in &loaded {
        let n = lists.iter().filter(|(t, m, d)| t == tid && m == rid && Arc::ptr_eq(d, r)).count();
        if n != 1 {
            out.push(format!("I2 table loads {tid}@{rid} on row mid {} but the list holds it {n} times", r.mid));
        }
        if !sub.p.in_room(rid) {
            out.push(format!("I4 table loads {tid}@{rid} on row mid {} but the peer is not in {rid}", r.mid));
        }
    }
    for st in &streams {
        let marked = st.unplaced_by.lock().map(|g| g.contains(&sub.p.user)).unwrap_or(false);
        let remembered = registered && remembers_unplaced(&sub.t, &st.track_id);
        if marked != remembered {
            out.push(format!("I5 unplaced mark of {} is {marked} but the table remembers {remembered}", st.track_id));
        }
    }
    out
}

pub struct Src {
    pub file: String,
    pub func: String,
    pub line: usize,
    pub text: String,
}

pub fn product_lines() -> Vec<Src> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut out = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
                continue;
            }
            if p.extension().and_then(|x| x.to_str()) != Some("rs") {
                continue;
            }
            let rel = p.strip_prefix(&root).map(|x| x.display().to_string()).unwrap_or_default();
            let text = std::fs::read_to_string(&p).unwrap_or_default();
            let mut func = String::new();
            for (n, line) in text.lines().enumerate() {
                if line.trim_start().starts_with("#[cfg(test)]") {
                    break;
                }
                let t = line.trim_start();
                let indent = line.len() - t.len();
                if indent <= 4 {
                    for head in ["pub fn ", "pub(crate) fn ", "fn ", "pub async fn ", "pub(crate) async fn ", "async fn "] {
                        if let Some(rest) = t.strip_prefix(head) {
                            func = rest.split(['(', '<']).next().unwrap_or("").to_string();
                            break;
                        }
                    }
                }
                out.push(Src { file: rel.clone(), func: func.clone(), line: n + 1, text: line.to_string() });
            }
        }
    }
    out
}

pub fn at(l: &Src) -> String {
    format!("{}:{} ({})", l.file, l.line, l.func)
}

pub const PUB_TWCC: u16 = 0xabcd;
pub const PUB_PAYLOAD: &[u8] = b"publisher-payload";

pub fn publisher_rtp() -> oxsfud::fwd::Pkt {
    let mut d = vec![0x90, 96, 0x00, 0x01, 0, 0, 0, 10, 0x11, 0x22, 0x33, 0x44, 0xbe, 0xde, 0x00, 0x02, 0x51, (PUB_TWCC >> 8) as u8, PUB_TWCC as u8, 0x10, b'9', 0, 0, 0];
    let hlen = d.len();
    d.extend_from_slice(PUB_PAYLOAD);
    oxsfud::fwd::Pkt {
        data: bytes::Bytes::from(d),
        hlen,
        seq: 1,
        ts: 10,
        marker: false,
        audio_level: None,
        src_key: 1,
        covers: 0,
        at_us: 0,
        keyframe: false,
        transit: false,
        track: None,
        ep: 0,
        pic: None,
        tl: None,
        body: oxsfud::fwd::red::Body::Plain,
        lane: oxsfud::fwd::red::Lane::All,
    }
}

pub fn egress_of(row: &DownRow) -> (u16, Vec<u8>) {
    egress_from(row, None)
}

pub fn egress_from(row: &DownRow, track: Option<Arc<PubTrack>>) -> (u16, Vec<u8>) {
    let mapped = oxsfud::fwd::core::Mapped { seq: 500, ts: 9_000, switched: false, pid: None, tl0: None };
    let mut out = Vec::new();
    let pkt = oxsfud::fwd::Pkt { track, ..publisher_rtp() };
    let twcc = oxsfud::fwd::egress_rtp(row, &pkt, &mapped, 0, &mut out);
    (twcc, out)
}

pub fn rtp_ext(out: &[u8], id: u8) -> Option<Vec<u8>> {
    if out.len() < 16 || out[0] & 0x10 == 0 {
        return None;
    }
    let at = 12 + 4 * (out[0] & 0x0f) as usize;
    if out.get(at..at + 2) != Some(&[0xbe, 0xde][..]) {
        return None;
    }
    let words = u16::from_be_bytes([out[at + 2], out[at + 3]]) as usize;
    let (mut i, end) = (at + 4, at + 4 + words * 4);
    while i < end && i < out.len() {
        let b = out[i];
        if b == 0 {
            i += 1;
            continue;
        }
        let (eid, len) = (b >> 4, (b & 0x0f) as usize + 1);
        if eid == id {
            return out.get(i + 1..i + 1 + len).map(|x| x.to_vec());
        }
        i += 1 + len;
    }
    None
}

pub fn rtp_body(out: &[u8]) -> &[u8] {
    let mut at = 12 + 4 * (out[0] & 0x0f) as usize;
    if out[0] & 0x10 != 0 {
        at += 4 + 4 * u16::from_be_bytes([out[at + 2], out[at + 3]]) as usize;
    }
    &out[at..]
}

static MEDIA_UP: std::sync::Once = std::sync::Once::new();

pub fn media_up() -> &'static Arc<oxsfud::fwd::rt::Media> {
    MEDIA_UP.call_once(|| {
        let at = "127.0.0.1:0".parse().expect("addr");
        oxsfud::fwd::rt::start(oxsfud::fwd::rt::StartCfg { bind: at, advertised: at, tcp_port: None, workers: 1, queue_limit: oxsfud::fwd::rt::DEFAULT_QUEUE_PACKETS }).expect("media");
    });
    oxsfud::fwd::rt::media().expect("stand check — the media layer is up")
}

pub fn srtp_ctx() -> webrtc_srtp::context::Context {
    let profile = webrtc_srtp::protection_profile::ProtectionProfile::Aes128CmHmacSha1_80;
    webrtc_srtp::context::Context::new(&[7u8; 16], &[9u8; 14], profile, None, None).expect("srtp context")
}

pub fn sending_to(tr: &Transport, to: std::net::SocketAddr) {
    let key = oxsfud::link::PathKey::Udp(to);
    tr.touch_pair(key, common::clock::steady_ms());
    tr.set_path(key);
    tr.srtp_tx.lock().expect("srtp").replace(srtp_ctx());
    tr.ready.store(true, Ordering::Release);
}

pub fn sending(tr: &Transport) {
    sending_to(tr, "127.0.0.1:9".parse().expect("addr"));
}

pub struct SimPub {
    pub p: Sub,
    pub st: Arc<PubStream>,
    pub layers: Vec<Arc<PubTrack>>,
    seq: AtomicU64,
}

pub fn sim_publisher(r: &Room, name: &str) -> SimPub {
    let s = sfu();
    let p = subscriber(&tag(name));
    enter(&p.p, r);
    oxsfud::aff::set_pub_room(&p.p, Some(&r.id));
    let n = NEXT.fetch_add(1, Ordering::Relaxed) as u32;
    let st = PubStream::new(StreamInit {
        track_id: tag(&format!("{name}-v")),
        user: p.p.user.clone(),
        session: p.p.session.clone(),
        kind: Kind::Video,
        mid: n.to_string(),
        pt: 96,
        rtx_pt: Some(97),
        red_pt: None,
        codec: Some("VP8".into()),
        fmtp: None,
        source: None,
        simulcast: true,
        duplex: Duplex::Full,
        room: r.id.clone(),
        ssrc: 0,
        rtx_ssrc: None,
    });
    s.tracks.lock().expect("tracks").insert(st.track_id.clone(), st.clone());
    s.pubs.ctx(&p.p.user).streams.lock().expect("streams").insert(st.track_id.clone(), st.clone());
    let layers: Vec<Arc<PubTrack>> = (0..=oxsfud::fwd::LAYER_TOP)
        .map(|rid| {
            let t = PubTrack::new(st.clone(), 0x0c00_0000 + n * 4 + rid as u32, None, Some(rid), &p.p.publish);
            oxsfud::r#pub::index_add(&p.p.publish, &t);
            t
        })
        .collect();
    st.tracks.lock().expect("tracks").extend(layers.iter().cloned());
    list(&st, true);
    SimPub { p, st, layers, seq: AtomicU64::new(1) }
}

pub fn vp8_rtp(ssrc: u32, seq: u16, tid: u8, key: bool, len: usize) -> bytes::Bytes {
    let ts = seq as u32 * 3_000;
    let mut d = vec![0x80, 96, (seq >> 8) as u8, seq as u8];
    d.extend_from_slice(&ts.to_be_bytes());
    d.extend_from_slice(&ssrc.to_be_bytes());
    d.extend_from_slice(&[0x90, 0xe0, 0x80 | ((seq >> 8) as u8 & 0x7f), seq as u8, 0, (tid << 6) | 0x20, if key { 0x00 } else { 0x01 }]);
    d.resize(len.max(d.len()), 0);
    bytes::Bytes::from(d)
}

pub fn ingest(sp: &SimPub, rid: u8, tid: u8, key: bool, len: usize) -> bytes::Bytes {
    let w = media_up().workers[0].clone();
    let seq = sp.seq.fetch_add(1, Ordering::Relaxed) as u16;
    let plain = vp8_rtp(sp.layers[rid as usize].ssrc, seq, tid, key, len);
    oxsfud::fwd::on_rtp(&w, &sp.p.p.publish, plain.clone(), common::clock::mono_us());
    plain
}

pub fn pkt_of(t: &Arc<PubTrack>, plain: &bytes::Bytes) -> oxsfud::fwd::Pkt {
    let rtp = oxsfud::fwd::parse_rtp(plain).expect("rtp");
    let (hlen, seq, ts, marker) = (rtp.hlen, rtp.seq, rtp.ts, rtp.marker);
    let payload = &plain[hlen..];
    oxsfud::fwd::Pkt {
        data: plain.clone(),
        hlen,
        seq,
        ts,
        marker,
        audio_level: None,
        src_key: t.src_key,
        covers: 1,
        at_us: common::clock::mono_us(),
        keyframe: oxsfud::trk::is_keyframe("VP8", payload),
        transit: false,
        track: Some(t.clone()),
        ep: 0,
        pic: oxsfud::fwd::core::vp8_pic(payload),
        tl: oxsfud::sim::temporal::vp8_tl(payload),
        body: oxsfud::fwd::red::Body::Plain,
        lane: oxsfud::fwd::red::Lane::All,
    }
}

pub fn sim_viewer(r: &Room, st: &PubStream, name: &str) -> (Sub, Arc<DownRow>) {
    media_up();
    let v = subscriber(&tag(name));
    enter(&v.p, r);
    ops::media::resync_peer(&v.p, false);
    let row = row_of(&v.t, Kind::Video, &st.track_id);
    assert!(
        wait_until(|| row.rev() > 0 && row.applied.load(Ordering::Acquire) == row.rev()),
        "stand check — the media worker applied the row command (since {} · applied {})",
        row.rev(),
        row.applied.load(Ordering::Acquire)
    );
    (v, row)
}
