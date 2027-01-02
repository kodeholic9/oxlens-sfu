// author: kodeholic (powered by Claude)
// spec: v1.14 · SDK:IMPL-ROOM-API · SDK:IMPL-TRK-RECEIVE · SDK:IMPL-FLR-EXPOSE · 연:DEV-ROOM-LEAVE-OFFLINE · model: claude-opus-5-6
//! 방 하나 — 방(ROOM) · 받는 트랙(TRK) · 구독(SUB) · 발언권 듣기(FLR) 상태기를 방마다 하나씩 쥔다(SDK:IMPL-ROOM-API · SDK:IMPL-TRK-RECEIVE · SDK:IMPL-FLR-EXPOSE).
//! 절차는 위 상태기 · 이벤트는 결합이 정한다 — 여기는 입구 표 · 효과 표 · 이음매 · 보낼 것 집행만.
//! ★발행 · 소속 영역은 첫 단계에 짓지 않았다(20261106c A3 — 녹음은 받기만 · 듣기로 들어간다) — 그 영역으로 가는 이음매는 받을 상태가 없어 할 일이 없다.

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::{Core, Tk};
use crate::api::{Event, Layer};
use crate::error::{Category, Error};
use crate::generated::ws_wire::{MemberInfo, Op, ReadyReq, RoomJoinReq, RoomLeaveReq, SubscribeLayerReq, SubscribeLayerReqTargets, TrackEntry, TrackEntryType};
use crate::generated::{floor_client as fc, ptt_binding as pb, room_binding as rb, room_client as rc, session_client as sc, sub_binding as ub, sub_client as uc, trk_binding as tb, trk_client as tc};
use crate::sig::{Outcome, Purpose};
use crate::wire::dc;

pub(crate) struct Carried {
    participants: Vec<MemberInfo>,
    me: Option<MemberInfo>,
    tracks: Option<Vec<TrackEntry>>,
    sub_rooms: Option<Vec<String>>,
}

pub(crate) struct Room {
    pub(crate) id: String,
    pub(crate) st: rc::St,
    pub(crate) trk: tc::St,
    pub(crate) sub: uc::St,
    pub(crate) flr: fc::Cl,
    pub(crate) sfu: Option<String>,
    pub(crate) entries: BTreeMap<String, TrackEntry>,
    pub(crate) participants: Vec<MemberInfo>,
    pub(crate) me: Option<MemberInfo>,
    pub(crate) req_epoch: u64,
    pub(crate) sync_epoch: u64,
    retries: usize,
    retry_after_ms: u64,
    resend_jid: i64,
    resync_tries: usize,
    join_waiters: Vec<oneshot::Sender<Result<(), Error>>>,
    leave_waiters: Vec<oneshot::Sender<Result<(), Error>>>,
    pub(crate) join_pending: bool,
    last_fault: Option<Error>,
    carried: Option<Carried>,
    notice: Option<(Op, Value)>,
    join_table: Option<Value>,
    pub(crate) media: Option<crate::generated::ws_wire::MediaCodecs>,
    pub(crate) select: bool,
    join_sel: bool,
    pub(crate) select_after: bool,
    aff_pub: Option<Option<String>>,
    pub(crate) rebuilding: bool,
    forced_cause: String,
    pub(crate) closed: bool,
    layers: BTreeMap<String, SubscribeLayerReqTargets>,
    layer_next: Option<LayerAsk>,
    layer_waiters: BTreeMap<u64, LayerAsk>,
    layer_doubt: bool,
    layer_seq: u64,
    pub(crate) ptt_rx: Option<(bool, crate::api::FloorCause)>,
    pub(crate) last_deny: Option<crate::api::FloorCause>,
    pub(crate) last_revoke: Option<crate::api::FloorCause>,
    pub(crate) queue_position: Option<u8>,
}

struct LayerAsk {
    was: SubscribeLayerReqTargets,
    wrote: SubscribeLayerReqTargets,
    given: Layer,
    tx: oneshot::Sender<Result<(), Error>>,
}

fn layer_undo(now: &mut SubscribeLayerReqTargets, a: &LayerAsk) {
    if a.given.spatial.is_some() && now.spatial == a.wrote.spatial {
        now.spatial = a.was.spatial;
    }
    if a.given.temporal.is_some() && now.temporal == a.wrote.temporal {
        now.temporal = a.was.temporal;
    }
    if a.given.paused.is_some() && now.paused == a.wrote.paused {
        now.paused = a.was.paused;
    }
    if a.given.priority.is_some() && now.priority == a.wrote.priority {
        now.priority = a.was.priority;
    }
}

impl Room {
    fn layer_failed(&mut self, a: &LayerAsk) {
        self.layer_doubt = true;
        if let Some(now) = self.layers.get_mut(&a.wrote.track_id) {
            layer_undo(now, a);
        }
        for b in self.layer_waiters.values_mut().chain(self.layer_next.as_mut()).filter(|b| b.wrote.track_id == a.wrote.track_id) {
            layer_undo(&mut b.was, a);
        }
    }

    fn join_select(&self) -> bool {
        self.select && !self.rebuilding
    }

    fn new(id: &str) -> Room {
        Room {
            id: id.to_string(),
            st: rc::initial(),
            trk: tc::St { lay: Default::default(), muted: Default::default() },
            sub: uc::initial(),
            flr: fc::initial(),
            sfu: None,
            entries: BTreeMap::new(),
            participants: Vec::new(),
            me: None,
            req_epoch: 0,
            sync_epoch: 0,
            retries: 0,
            retry_after_ms: 1_000,
            resend_jid: 0,
            resync_tries: 0,
            join_waiters: Vec::new(),
            leave_waiters: Vec::new(),
            join_pending: false,
            last_fault: None,
            carried: None,
            notice: None,
            join_table: None,
            media: None,
            select: false,
            join_sel: false,
            select_after: false,
            aff_pub: None,
            rebuilding: false,
            forced_cause: "kick".into(),
            closed: false,
            layers: BTreeMap::new(),
            ptt_rx: None,
            last_deny: None,
            last_revoke: None,
            queue_position: None,
            layer_next: None,
            layer_waiters: BTreeMap::new(),
            layer_doubt: false,
            layer_seq: 0,
        }
    }

    pub(super) fn own(&self, t: &TrackEntry, me: Option<&str>) -> bool {
        t.type_ == TrackEntryType::Individual && t.user_id.as_deref() == me && me.is_some()
    }
}

fn retry_wait(i: usize) -> u64 {
    let w = sc::LADDER.waits;
    w[(i + 1).min(w.len() - 1)] as u64
}

pub(crate) fn pc_mode_fault(res: crate::generated::ws_wire::PcMode) -> Option<Error> {
    (res != crate::generated::ws_wire::PcMode::V1pc).then(|| Error::sdk("PC_MODE", Category::Negotiation))
}

const LAYER_PRIORITY: u8 = 128;
const REQ_EXPIRED: &str = "REQ_EXPIRED";
const NO_RETRY: &[u16] = &[3001, 4001, 4004, 4005];

impl Core {

    pub(super) fn join(&mut self, room: String, tx: oneshot::Sender<Result<(), Error>>) {
        if self.ses.cs != sc::Conn::ACTIVE {
            if self.ses.cs == sc::Conn::DISCONNECTED {
                let _ = tx.send(Err(Error::closed("CLOSED")));
            } else {
                self.parked.push((room, tx));
            }
            return;
        }
        if let Some(r) = self.rooms.get_mut(&room) {
            if r.st.rs == rc::RoomSt::JOINED && !r.join_pending {
                let _ = tx.send(Ok(()));
            } else {
                r.join_waiters.push(tx);
            }
            return;
        }
        let mut r = Room::new(&room);
        r.req_epoch = self.next_gen();
        r.sync_epoch = r.req_epoch;
        r.join_waiters.push(tx);
        if let Some(sel) = self.join_mode.remove(&room) {
            if sel {
                r.select = true;
            } else {
                r.select_after = true;
            }
        }
        self.rooms.insert(room.clone(), r);
        let s = rc::join(&self.rooms[&room].st);
        self.room_step(&room, "join", s, "app");
    }

    fn next_gen(&mut self) -> u64 {
        self.handle_gen += 1;
        self.handle_gen
    }

    fn unpark(&mut self, room: &str) {
        let (gone, keep): (Vec<_>, Vec<_>) = std::mem::take(&mut self.parked).into_iter().partition(|(r, _)| r == room);
        self.parked = keep;
        if gone.is_empty() {
            return;
        }
        for (_, tx) in gone {
            let _ = tx.send(Err(Error::closed("LEFT")));
        }
        if self.join_mode.remove(room) == Some(true) {
            self.aff_enter("joinFailed", |s| Some(crate::generated::aff_client::join_failed(s, &room.to_string())), "app.leave");
        }
    }

    pub(super) fn leave(&mut self, room: String, tx: oneshot::Sender<Result<(), Error>>) {
        self.unpark(&room);
        let off = self.offline();
        let Some(r) = self.rooms.get_mut(&room) else {
            let _ = tx.send(Ok(()));
            return;
        };
        if r.st.rs == rc::RoomSt::NONE && !r.st.want {
            r.closed = true;
            let _ = tx.send(Ok(()));
            self.finish_rooms();
            return;
        }
        r.leave_waiters.push(tx);
        r.join_pending = false;
        let s = rc::leave(&r.st, off);
        self.room_step(&room, "leave", s, "app");
    }


    pub(super) fn room_step(&mut self, id: &str, entry: &'static str, step: Option<rc::Step>, cause: &str) -> bool {
        let Some(step) = step else {
            if let Some(r) = self.rooms.get(id) {
                self.impossible("ROOM", id, r.st.rs.as_str(), entry);
            }
            return false;
        };
        let Some(r) = self.rooms.get_mut(id) else { return false };
        let prev = r.st.clone();
        let fx = step.fx.clone();
        let plan = rb::plan(step);
        r.st = plan.state.clone();
        let label = plan.label;
        self.record("ROOM", id, prev.rs.as_str(), plan.state.rs.as_str(), label, cause);
        for a in &plan.actions {
            match a {
                rb::RoomAction::ResyncAbandon => {
                    let g = self.next_gen();
                    if let Some(r) = self.rooms.get_mut(id) {
                        r.sync_epoch = g;
                    }
                }
                rb::RoomAction::RequestAbandon => {
                    let g = self.next_gen();
                    if let Some(r) = self.rooms.get_mut(id) {
                        r.req_epoch = g;
                    }
                    let rid = id.to_string();
                    self.sig.forget(|p| matches!(p, Purpose::RoomJoin { room, .. } | Purpose::RoomLeave { room, .. } | Purpose::Ready { room, .. } | Purpose::Layer { room, .. } if *room == rid));
                    if let Some(r) = self.rooms.get_mut(id) {
                        for (_, a) in std::mem::take(&mut r.layer_waiters).into_iter().rev() {
                            r.layer_failed(&a);
                            let _ = a.tx.send(Err(Error::closed("ABANDONED")));
                        }
                    }
                }
            }
        }
        for tx in &plan.send {
            self.room_send(id, tx);
        }
        for sm in &plan.seams {
            self.room_seam(id, sm.fx, label);
        }
        for f in &fx {
            self.room_effect(id, *f);
        }
        if prev.rs != rc::RoomSt::JOINED && self.rooms.get(id).is_some_and(|r| r.st.rs == rc::RoomSt::JOINED) {
            self.pub_room_joined(id);
        }
        if let Some(r) = self.rooms.get_mut(id) {
            if r.st.retry && !prev.retry {
                let ms = r.retry_after_ms;
                self.timers.start(Tk::RoomRetry(id.to_string()), Duration::from_millis(ms));
            }
            if !self.rooms[id].st.retry {
                self.timers.stop(&Tk::RoomRetry(id.to_string()));
            }
        }
        self.finish_rooms();
        self.surface();
        true
    }

    pub(super) fn finish_rooms(&mut self) {
        let gone: Vec<String> = self.rooms.iter().filter(|(_, r)| r.closed).map(|(k, _)| k.clone()).collect();
        for id in gone {
            if let Some(mut r) = self.rooms.remove(&id) {
                for tx in r.join_waiters.drain(..) {
                    let _ = tx.send(Err(r.last_fault.clone().unwrap_or_else(|| Error::closed("CLOSED"))));
                }
                for tx in r.leave_waiters.drain(..) {
                    let _ = tx.send(Ok(()));
                }
                let rid = id.clone();
                self.timers.stop_where(|t| matches!(t, Tk::RoomRetry(x) | Tk::RoomResend(x) | Tk::Resync(x) | Tk::Floor(x, _) if *x == rid));
            }
            self.jitter_rooms.retain(|x| *x != id);
            self.rebuild_routes();
        }
    }

    fn room_send(&mut self, id: &str, tx: &rc::Tx) {
        match tx {
            rc::Tx::RoomJoin { join_id } => self.send_join(id, *join_id),
            rc::Tx::RoomLeave { join_id } => {
                let req = RoomLeaveReq { room_id: id.to_string(), join_id: self.jids.str(*join_id).map(str::to_string) };
                let epoch = self.rooms[id].req_epoch;
                self.request(Op::RoomLeave, super::to_body(&req), Purpose::RoomLeave { room: id.to_string(), epoch });
            }
            rc::Tx::GetRoom { .. } => self.resync(id),
        }
    }

    fn send_join(&mut self, id: &str, jid: i64) {
        let sel = self.rooms.get(id).is_some_and(Room::join_select);
        if let Some(r) = self.rooms.get_mut(id) {
            r.join_sel = sel;
        }
        let (extmap, codecs) = super::pcmode::join_tags();
        let req = RoomJoinReq { room_id: id.to_string(), role: None, select: Some(sel), extmap: Some(extmap), codecs: Some(codecs), join_id: self.jids.str(jid).map(str::to_string), audio_red: None };
        let epoch = self.rooms[id].req_epoch;
        self.request(Op::RoomJoin, super::to_body(&req), Purpose::RoomJoin { room: id.to_string(), epoch, jid });
    }

    pub(super) fn room_resend(&mut self, id: &str) {
        let Some(r) = self.rooms.get(id) else { return };
        if r.st.rs == rc::RoomSt::JOINING && !r.st.quit {
            let jid = r.resend_jid;
            self.send_join(id, jid);
        }
    }

    pub(super) fn room_retry_due(&mut self, id: &str) {
        let Some(r) = self.rooms.get(id) else { return };
        let s = rc::retry_due(&r.st);
        self.room_step(id, "retryDue", s, "clock");
    }

    fn pcm(&self) -> rc::PcMode {
        rc::PcMode::V1pc
    }

    fn fail_msg(&self, code: i64) -> rc::JoinResMsg {
        rc::JoinResMsg {
            code,
            join_id: 0,
            part: rc::Part::fail,
            server_config: rc::JoinResMsgServerConfig { pc_mode: self.pcm(), sfu_id: 0 },
            version: rc::JoinResMsgVersion { epoch: 0, seq: 0 },
        }
    }

    pub(super) fn join_reply(&mut self, id: &str, epoch: u64, jid: i64, o: Outcome) {
        let Some(r) = self.rooms.get(id) else { return };
        if r.req_epoch != epoch {
            return;
        }
        let pcm = self.pcm();
        match o {
            Outcome::Ok(b) => {
                let parsed: Result<crate::generated::ws_wire::RoomJoinRes, _> = serde_json::from_value(b.clone());
                let Ok(res) = parsed else {
                    let e = Error { message: parsed.err().map(|e| e.to_string()), ..Error::coded(1002, "INVALID_PAYLOAD", Category::Bug, true) };
                    if let Some(r) = self.rooms.get_mut(id) {
                        r.last_fault = Some(e);
                    }
                    let m = self.fail_msg(1002);
                    let s = rc::join_res(&self.rooms[id].st, &m, pcm);
                    self.room_step(id, "joinRes", s, "ROOM_JOIN.bad");
                    return;
                };
                let sc_ = &res.server_config;
                let m = rc::JoinResMsg {
                    code: 0,
                    join_id: self.jids.id(&res.join_id),
                    part: rc::Part::res,
                    server_config: rc::JoinResMsgServerConfig {
                        pc_mode: if sc_.pc_mode == crate::generated::ws_wire::PcMode::V1pc { rc::PcMode::V1pc } else { rc::PcMode::V2pc },
                        sfu_id: self.epochs.id(&sc_.sfu_id),
                    },
                    version: rc::JoinResMsgVersion { epoch: self.epochs.id(&res.version.epoch), seq: res.version.seq as i64 },
                };
                if let Some(f) = pc_mode_fault(sc_.pc_mode)
                    && let Some(r) = self.rooms.get_mut(id) {
                        r.last_fault = Some(f);
                    }
                let joins = rc::join_res(&self.rooms[id].st, &m, pcm).is_some_and(|s| s.s.rs == rc::RoomSt::JOINED);
                if joins {
                    let was = self.rooms.get_mut(id).and_then(|r| {
                        r.retries = 0;
                        r.sfu.replace(sc_.sfu_id.clone())
                    });
                    if let Some(was) = was.filter(|s| *s != sc_.sfu_id) {
                        if !self.rooms[id].st.by_app {
                            self.link_carry_lost(&was, sc_);
                        }
                        self.link_drop_lost(&was);
                    }
                    self.link_adopt(sc_.clone());
                }
                if let Some(r) = self.rooms.get_mut(id) {
                    r.carried = Some(Carried { participants: res.participants.clone(), me: Some(res.me.clone()), tracks: Some(res.tracks.clone()), sub_rooms: Some(res.affiliation.sub_rooms.clone()) });
                    r.join_table = serde_json::to_value(&res.mline_table).ok();
                    r.media = Some(res.media_codecs.clone());
                    r.aff_pub = Some(res.affiliation.pub_room.clone());
                }
                let s = rc::join_res(&self.rooms[id].st, &m, pcm);
                self.room_step(id, "joinRes", s, "ROOM_JOIN.res");
                if let Some(r) = self.rooms.get_mut(id) {
                    r.carried = None;
                    r.join_table = None;
                }
            }
            Outcome::Fail(b) => {
                let f = Error::from_failure(&b);
                let retry = !f.permanent && !NO_RETRY.contains(&f.code) && f.code != 4009 && f.code >= 2000;
                let Some(r) = self.rooms.get_mut(id) else { return };
                r.last_fault = Some(f.clone());
                if retry && r.retries < 3 {
                    let wait = retry_wait(r.retries);
                    r.retries += 1;
                    r.resend_jid = jid;
                    self.timers.start(Tk::RoomResend(id.to_string()), Duration::from_millis(wait));
                    return;
                }
                if f.code == 4009 {
                    r.retry_after_ms = b.get("details").and_then(|d| d.get("retry_after_ms")).and_then(Value::as_u64).unwrap_or(1_000);
                }
                let m = self.fail_msg(i64::from(f.code));
                let s = rc::join_res(&self.rooms[id].st, &m, pcm);
                self.room_step(id, "joinRes", s, "ROOM_JOIN.fail");
            }
            Outcome::Expired => {
                if let Some(r) = self.rooms.get_mut(id) {
                    r.last_fault = Some(Error::closed("REQ_EXPIRED"));
                }
                let s = rc::req_expired(&self.rooms[id].st);
                self.room_step(id, "reqExpired", s, "ROOM_JOIN.expired");
            }
            Outcome::Transport | Outcome::Closed => {}
        }
    }

    pub(super) fn leave_reply(&mut self, id: &str, epoch: u64, o: Outcome) {
        let Some(r) = self.rooms.get(id) else { return };
        if r.req_epoch != epoch {
            return;
        }
        let ok = match o {
            Outcome::Ok(_) => true,
            Outcome::Expired => {
                let s = rc::req_expired(&r.st);
                self.room_step(id, "reqExpired", s, "ROOM_LEAVE.expired");
                return;
            }
            Outcome::Fail(_) | Outcome::Transport | Outcome::Closed => false,
        };
        let s = rc::leave_res(&self.rooms[id].st, &rc::LeaveResMsg { part: if ok { rc::Part::res } else { rc::Part::fail } });
        self.room_step(id, "leaveRes", Some(s), if ok { "ROOM_LEAVE.res" } else { "ROOM_LEAVE.fail" });
    }


    pub(super) fn room_delta(&mut self, id: &str, op: Op, body: Value) {
        let v = body.get("version");
        let bare = op == Op::ParticipantState && v.is_none();
        let cepoch = self.rooms[id].st.cepoch;
        let epoch = v.and_then(|v| v.get("epoch")).and_then(Value::as_str).map(|e| self.epochs.id(e)).unwrap_or(cepoch);
        let seq = v.and_then(|v| v.get("seq")).and_then(Value::as_i64).unwrap_or(0);
        let Some(t) = rc::DeltaMsgT::parse(super::op_name(op)) else { return };
        let m = rc::DeltaMsg { t, version: rc::DeltaMsgVersion { epoch, seq } };
        if let Some(r) = self.rooms.get_mut(id) {
            r.notice = Some((op, body));
        }
        let s = rc::delta(&self.rooms[id].st, &m, bare);
        self.room_step(id, "delta", Some(s), super::op_name(op));
        if let Some(r) = self.rooms.get_mut(id) {
            r.notice = None;
        }
    }

    pub(super) fn room_event(&mut self, id: &str, body: &Value) {
        let affiliation = body.get("type").and_then(Value::as_str) == Some("affiliation");
        if affiliation
            && let Some(r) = self.rooms.get_mut(id) {
                r.forced_cause = body.get("cause").and_then(Value::as_str).unwrap_or("kick").to_string();
            }
        let m = rc::RoomEventMsg { r#type: if affiliation { rc::RoomEv::affiliation } else { rc::RoomEv::sync_required } };
        let s = rc::room_event(&self.rooms[id].st, &m);
        self.room_step(id, "roomEvent", Some(s), "ROOM_EVENT");
    }

    pub(super) fn room_down_all(&mut self, id: &str) {
        let Some(r) = self.rooms.get(id) else { return };
        let s = rc::down_all(&r.st);
        self.room_step(id, "downAll", Some(s), "rebuild");
        if let Some(r) = self.rooms.get_mut(id) {
            r.rebuilding = r.st.want;
        }
    }

    pub(super) fn room_close_all(&mut self, id: &str) {
        let Some(r) = self.rooms.get(id) else { return };
        let s = rc::close_all(&r.st);
        self.room_step(id, "closeAll", Some(s), "session");
        if let Some(r) = self.rooms.get_mut(id) {
            r.closed = true;
        }
        self.finish_rooms();
    }

    pub(super) fn rejoin_all(&mut self, rooms: Vec<String>) {
        let marked: Vec<String> = rooms.into_iter().filter(|r| self.to_rejoin(r)).collect();
        if marked.is_empty() {
            return;
        }
        for r in marked {
            if !self.jitter_rooms.contains(&r) {
                self.jitter_rooms.push(r);
            }
        }
        if !self.timers.armed(&Tk::Jitter) {
            let ms = super::ses::rand_below(crate::generated::sdk_defaults::MASS_JITTER_MS as u64);
            self.timers.start(Tk::Jitter, Duration::from_millis(ms));
        }
    }

    pub(super) fn jitter_due(&mut self) {
        for id in std::mem::take(&mut self.jitter_rooms) {
            if !self.to_rejoin(&id) {
                continue;
            }
            let Some(r) = self.rooms.get_mut(&id) else { continue };
            r.rebuilding = true;
            let s = rc::rejoin(&r.st);
            self.room_step(&id, "rejoin", s, "rebuild");
        }
    }

    pub(super) fn room_resume_snap(&mut self, id: &str, snap: Option<Value>) {
        let parsed: Option<crate::generated::ws_wire::RoomSnapshot> = snap.and_then(|v| serde_json::from_value(v).ok());
        let Some(r) = self.rooms.get_mut(id) else { return };
        if parsed.is_none() {
            r.forced_cause = "missing".into();
        }
        r.carried = parsed.as_ref().map(|s| Carried { participants: s.participants.clone(), me: Some(s.me.clone()), tracks: Some(s.tracks.clone()), sub_rooms: None });
        let (seq, epoch) = match &parsed {
            Some(s) => (s.version.seq as i64, self.epochs.id(&s.version.epoch)),
            None => (0, 0),
        };
        let s = rc::resume_snap(&self.rooms[id].st, parsed.is_some(), seq, epoch);
        if s.is_some() {
            self.room_step(id, "resumeSnap", s, "RESUME.snapshot");
        }
        if let Some(r) = self.rooms.get_mut(id) {
            r.carried = None;
        }
        if self.rooms.get(id).is_some_and(|r| r.layer_doubt && r.st.rs == rc::RoomSt::JOINED) {
            self.sub_enter(id, "layer", |s| Some(uc::layer(s)), "RESUME");
        }
    }

    pub(super) fn room_orphan(&mut self, id: &str) {
        let Some(step) = rc::resume_snap(&rc::initial(), true, 0, 0) else { return };
        self.record("ROOM", id, step.s.rs.as_str(), step.s.rs.as_str(), step.label, "RESUME.snapshot");
        for tx in &step.out {
            if let rc::Tx::RoomLeave { .. } = tx {
                let epoch = self.next_gen();
                self.request(Op::RoomLeave, super::to_body(&RoomLeaveReq { room_id: id.to_string(), join_id: None }), Purpose::RoomLeave { room: id.to_string(), epoch });
            }
        }
    }


    pub(super) fn resync(&mut self, id: &str) {
        let Some(r) = self.rooms.get(id) else { return };
        let epoch = r.sync_epoch;
        self.spawn_resync(id, epoch);
    }

    pub(super) fn resync_done(&mut self, id: String, epoch: u64, result: Result<crate::http::Reply, Error>) {
        let Some(r) = self.rooms.get_mut(&id) else { return };
        if r.sync_epoch != epoch {
            return;
        }
        let res = result.and_then(|rep| {
            if rep.status >= 400 {
                return Err(Error::from_failure(&rep.body));
            }
            serde_json::from_value::<crate::generated::ws_wire::GetRoomRes>(rep.body).map_err(|e| Error::transport(format!("재동기 응답: {e}")))
        });
        match res {
            Ok(g) => {
                r.resync_tries = 0;
                r.carried = Some(Carried { participants: g.participants.clone(), me: g.me.clone(), tracks: g.tracks.clone(), sub_rooms: None });
                let m = rc::SnapshotMsg { version: rc::SnapshotMsgVersion { epoch: self.epochs.id(&g.version.epoch), seq: g.version.seq as i64 } };
                let s = rc::snapshot(&self.rooms[&id].st, &m);
                let took = self.room_step(&id, "snapshot", Some(s), "GET_ROOM.res");
                if let Some(r) = self.rooms.get_mut(&id) {
                    r.carried = None;
                }
                if took {
                    self.emit(Event::Resync { room: id });
                }
            }
            Err(e) => {
                let n = r.resync_tries;
                r.resync_tries += 1;
                if n == 2 {
                    self.emit(Event::Error { room: Some(id.clone()), error: e });
                }
                self.timers.start(Tk::Resync(id), Duration::from_millis(retry_wait(n.min(2))));
            }
        }
    }


    fn room_seam(&mut self, id: &str, fx: rc::SeamFx, label: &str) {
        let server = self.rooms.get(id).and_then(|r| r.sfu.clone());
        match fx {
            rc::SeamFx::trk_snapshot => {
                if let Some(r) = self.rooms.get_mut(id)
                    && let Some(c) = r.carried.take() {
                        r.participants = c.participants.clone();
                        r.me = c.me.clone();
                        if let Some(ts) = &c.tracks {
                            r.entries = ts.iter().map(|t| (t.track_id.clone(), t.clone())).collect();
                        }
                        r.carried = Some(c);
                        let p = r.participants.clone();
                        self.emit(Event::Participants { room: id.to_string(), participants: p });
                    }
                self.trk_snapshot(id, label);
            }
            rc::SeamFx::trk_delta => self.trk_delta(id),
            rc::SeamFx::store_drop => self.trk_store_drop(id, label),
            rc::SeamFx::ready_tracks => self.sub_enter(id, "ready", |s| Some(uc::ready(s)), label),
            rc::SeamFx::sub_drop => self.sub_enter(id, "dropRoom", |s| Some(uc::drop_room(s)), label),
            rc::SeamFx::floor_join => {
                self.floor_enter(id, "join", |s| Some(fc::join(s)), label);
            }
            rc::SeamFx::floor_leave => {
                self.floor_enter(id, "leave", |s| Some(fc::leave(s)), label);
            }
            rc::SeamFx::link_table => {
                let t = self.rooms.get(id).and_then(|r| r.join_table.clone());
                if let Some(s) = server {
                    match t {
                        Some(t) => self.link_table_carried(&s, t),
                        None => self.link_flush_pending(&s),
                    }
                }
            }
            rc::SeamFx::link_server_ice => {
                if let Some(s) = server {
                    self.link_server_ice(&s);
                }
            }
            rc::SeamFx::link_epoch_changed => {
                if let Some(s) = server {
                    self.link_epoch_changed(&s);
                }
            }
            rc::SeamFx::sdp_rebuild => {
                if let Some(s) = server {
                    self.link_renego(&s);
                }
            }
            rc::SeamFx::link_room_left => {
                if let Some(s) = server {
                    let last = self.rooms.values().filter(|r| r.sfu.as_deref() == Some(s.as_str())).all(|r| r.id == id || r.st.rs == rc::RoomSt::NONE);
                    self.link_room_left(&s, last);
                }
            }
            rc::SeamFx::link_revive => {
                if let Some(s) = server {
                    self.link_revive(&s);
                }
            }
            rc::SeamFx::room_sub_rooms => {
                let listed = self.rooms.get(id).and_then(|r| r.carried.as_ref()).and_then(|c| c.sub_rooms.clone());
                if let (Some(s), Some(listed)) = (server, listed) {
                    let others: Vec<String> = self.rooms.values().filter(|r| r.id != id && r.sfu.as_deref() == Some(s.as_str())).map(|r| r.id.clone()).collect();
                    for o in others {
                        let s = rc::sub_rooms(&self.rooms[&o].st, listed.contains(&o));
                        self.room_step(&o, "subRooms", Some(s), "ROOM_JOIN.sub_rooms");
                    }
                }
            }
            rc::SeamFx::aff_implicit => {
                let (sel, p) = self.rooms.get_mut(id).map(|r| (r.join_sel, r.aff_pub.take().flatten())).unwrap_or((false, None));
                self.aff_implicit(id, sel, p);
            }
            rc::SeamFx::aff_leave => {
                let r = id.to_string();
                self.aff_enter("left", |s| Some(crate::generated::aff_client::left(s, &r)), label);
            }
            rc::SeamFx::aff_down => {
                let r = id.to_string();
                self.aff_enter("down", |s| Some(crate::generated::aff_client::down(s, &r)), label);
            }
            rc::SeamFx::aff_join_failed => {
                let r = id.to_string();
                self.aff_enter("joinFailed", |s| Some(crate::generated::aff_client::join_failed(s, &r)), label);
            }
            rc::SeamFx::pub_room_down => self.pub_room_gone(id, true, "room_down"),
            rc::SeamFx::pub_room_gone => self.pub_room_gone(id, false, "room_gone"),
            rc::SeamFx::pub_room_left => self.pub_room_gone(id, false, "leave"),
        }
    }


    fn room_effect(&mut self, id: &str, f: rc::Fx) {
        let e = rb::effect(f).event;
        match e {
            Some(rb::RoomEvent::Joined) => {
                if self.rooms.get(id).is_none_or(|r| r.st.rs != rc::RoomSt::JOINED) {
                    return;
                }
                if let Some(r) = self.rooms.get_mut(id) {
                    r.rebuilding = false;
                    r.join_pending = true;
                }
                self.emit(Event::Joined { room: id.to_string() });
                if self.rooms.get_mut(id).is_some_and(|r| std::mem::take(&mut r.select_after)) {
                    if let Some(error) = self.speaking_busy(id) {
                        self.emit(Event::Error { room: Some(id.to_string()), error });
                    } else {
                        let (tx, _rx) = oneshot::channel();
                        self.set_speaking_room(id.to_string(), tx);
                    }
                }
                if self.rooms.get(id).is_some_and(|r| !r.layers.is_empty()) {
                    self.sub_enter(id, "layer", |s| Some(uc::layer(s)), "joined");
                }

            }
            Some(rb::RoomEvent::JoinFailed) => {
                let Some(r) = self.rooms.get_mut(id) else { return };
                let err = r.last_fault.clone().unwrap_or_else(|| if f == rc::Fx::app_bug { Error::sdk("BUG", Category::Bug) } else { Error::sdk("JOIN_FAILED", Category::State) });
                for tx in r.join_waiters.drain(..) {
                    let _ = tx.send(Err(err.clone()));
                }
                if r.st.rs == rc::RoomSt::NONE && !r.st.want {
                    r.closed = true;
                }
                self.emit(Event::JoinFailed { room: id.to_string(), error: err });
            }
            Some(rb::RoomEvent::Left) => {
                let Some(r) = self.rooms.get_mut(id) else { return };
                r.closed = true;
                self.emit(Event::Left { room: id.to_string() });
            }
            Some(rb::RoomEvent::Forced) => {
                let Some(r) = self.rooms.get_mut(id) else { return };
                r.closed = true;
                let cause = r.forced_cause.clone();
                self.emit(Event::Forced { room: id.to_string(), cause });
            }
            Some(rb::RoomEvent::Participants) => self.apply_members(id),
            None => {}
        }
    }

    fn apply_members(&mut self, id: &str) {
        let me = self.user_id.clone();
        let mut mine: Option<Option<crate::generated::ws_wire::Permission>> = None;
        let Some(r) = self.rooms.get_mut(id) else { return };
        if let Some((op, b)) = r.notice.clone() {
            let uid = b.get("user_id").and_then(Value::as_str).unwrap_or("").to_string();
            match op {
                Op::ParticipantEvent => {
                    if b.get("type").and_then(Value::as_str) == Some("left") {
                        r.participants.retain(|p| p.user_id != uid);
                    } else if let Ok(m) = serde_json::from_value::<MemberInfo>(json!({
                        "user_id": uid, "role": b.get("role"), "select": b.get("select").and_then(Value::as_bool).unwrap_or(false),
                        "participant_type": b.get("participant_type").and_then(Value::as_u64).unwrap_or(0), "metadata": b.get("metadata"), "permission": b.get("permission"),
                    })) {
                        r.participants.retain(|p| p.user_id != uid);
                        r.participants.push(m);
                    }
                }
                Op::ParticipantState => {
                    let perm: Option<crate::generated::ws_wire::Permission> = b.get("permission").cloned().and_then(|p| serde_json::from_value(p).ok());
                    if Some(&uid) == me.as_ref()
                        && let Some(m) = r.me.as_mut() {
                            m.permission = perm.clone();
                            mine = Some(perm.clone());
                        }
                    for p in r.participants.iter_mut().filter(|p| p.user_id == uid) {
                        p.permission = perm.clone();
                    }
                }
                _ => {}
            }
        }
        let p = r.participants.clone();
        self.emit(Event::Participants { room: id.to_string(), participants: p });
        if let Some(permission) = mine {
            self.emit(Event::Permission { room: id.to_string(), permission });
        }
    }

    pub(super) fn settle_joins(&mut self) {
        let ids: Vec<String> = self.rooms.iter().filter(|(_, r)| r.join_pending).map(|(k, _)| k.clone()).collect();
        for id in ids {
            let nego = self.rooms[&id].sfu.as_ref().and_then(|s| self.links.get(s)).is_some_and(|l| l.st.nego);
            if nego {
                continue;
            }
            if let Some(r) = self.rooms.get_mut(&id) {
                r.join_pending = false;
                for tx in r.join_waiters.drain(..) {
                    let _ = tx.send(Ok(()));
                }
            }
        }
    }


    fn trk_step(&mut self, id: &str, entry: &'static str, step: Option<tc::Step>, cause: &str, item: Option<(String, Option<TrackEntry>)>) {
        let Some(step) = step else {
            self.impossible("TRK", id, "-", entry);
            return;
        };
        let Some(r) = self.rooms.get_mut(id) else { return };
        let plan = tb::plan(step);
        r.trk = plan.state;
        self.record("TRK", id, "-", "-", plan.label, cause);
        if plan.seams.iter().any(|s| s.fx == tc::SeamFx::pub_revoked)
            && let Some((key, _)) = &item
        {
            self.pub_revoked(std::slice::from_ref(key));
        }
        for e in &plan.events {
            match e {
                tb::TrkEvent::Track => {
                    let Some(r) = self.rooms.get_mut(id) else { return };
                    if let Some((key, entry)) = &item {
                        let gone = r.trk.lay.get(key).is_none_or(|l| *l == tc::Layer::NONE);
                        if gone {
                            r.entries.remove(key);
                        } else if let Some(t) = entry {
                            r.entries.insert(key.clone(), t.clone());
                        }
                    }
                    self.tracks_changed(id);
                }
                tb::TrkEvent::Muted => {
                    let Some(r) = self.rooms.get_mut(id) else { return };
                    if let Some((key, _)) = &item {
                        let m = r.trk.muted.get(key).copied().unwrap_or(false);
                        if let Some(t) = r.entries.get_mut(key) {
                            t.muted = Some(m);
                        }
                        self.emit(Event::Muted { room: id.to_string(), track_id: key.clone(), muted: m });
                    }
                }
            }
        }
    }

    fn tracks_changed(&mut self, id: &str) {
        let me = self.user_id.clone();
        let Some(r) = self.rooms.get(id) else { return };
        let tracks: Vec<TrackEntry> = r.entries.values().filter(|t| !r.own(t, me.as_deref())).cloned().collect();
        self.emit(Event::Tracks { room: id.to_string(), tracks });
        self.rebuild_routes();
    }

    fn trk_delta(&mut self, id: &str) {
        let me = self.user_id.clone();
        let Some((op, b)) = self.rooms.get(id).and_then(|r| r.notice.clone()) else { return };
        match op {
            Op::TrackEvent => {
                let action = if b.get("action").and_then(Value::as_str) == Some("remove") { tc::TrackAction::remove } else { tc::TrackAction::add };
                let list: Vec<TrackEntry> = b.get("tracks").cloned().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
                for t in list {
                    let mine = self.rooms[id].own(&t, me.as_deref());
                    let m = tc::TrackEventMsg { action, t: tc::TrackEventMsgT::TRACK_EVENT, tracks: tc::TrackEventMsgTracks { active: t.active.unwrap_or(true), muted: t.muted.unwrap_or(false), track_id: t.track_id.clone() } };
                    let s = tc::track_event(&self.rooms[id].trk, &m, mine, self.aff.r#pub == id, self.aff.wait != crate::generated::aff_client::AffWait::NONE);
                    self.trk_step(id, "trackEvent", s, "TRACK_EVENT", Some((t.track_id.clone(), Some(t))));
                }
            }
            Op::TrackState => {
                let Some(tid) = b.get("track_id").and_then(Value::as_str).map(str::to_string) else { return };
                let muted = b.get("muted").and_then(Value::as_bool).unwrap_or(false);
                let m = tc::TrackStateMsg { muted, t: tc::TrackEventMsgT::TRACK_STATE, track_id: tid.clone() };
                let s = tc::track_state(&self.rooms[id].trk, &m);
                self.trk_step(id, "trackState", s, "TRACK_STATE", Some((tid, None)));
            }
            _ => {}
        }
    }

    fn trk_snapshot(&mut self, id: &str, cause: &str) {
        let me = self.user_id.clone();
        let Some(r) = self.rooms.get(id) else { return };
        let mut lay = tc::Rec::new();
        let mut muted = tc::Rec::new();
        for t in r.entries.values().filter(|t| !r.own(t, me.as_deref())) {
            lay.insert(t.track_id.clone(), if t.active == Some(false) { tc::Layer::RESTING } else { tc::Layer::ACTIVE });
            muted.insert(t.track_id.clone(), t.muted.unwrap_or(false));
        }
        let s = tc::snapshot(&r.trk, &lay, &muted);
        self.trk_step(id, "snapshot", Some(s), cause, None);
    }

    fn trk_store_drop(&mut self, id: &str, cause: &str) {
        let Some(r) = self.rooms.get_mut(id) else { return };
        r.entries.clear();
        let s = tc::store_drop(&r.trk);
        self.trk_step(id, "storeDrop", Some(s), cause, None);
        self.tracks_changed(id);
    }


    pub(super) fn sub_enter(&mut self, id: &str, entry: &'static str, f: impl Fn(&uc::St) -> Option<uc::Step>, cause: &str) {
        let Some(r) = self.rooms.get(id) else { return };
        let Some(step) = f(&r.sub) else {
            self.impossible("SUB", id, r.sub.ready.as_str(), entry);
            return;
        };
        let prev = r.sub.ready;
        let plan = ub::plan(step);
        let Some(r) = self.rooms.get_mut(id) else { return };
        r.sub = plan.state.clone();
        self.record("SUB", id, prev.as_str(), plan.state.ready.as_str(), plan.label, cause);
        for tx in &plan.send {
            match tx {
                uc::Tx::Ready => self.send_ready(id),
                uc::Tx::SubscribeLayer => self.send_layer(id),
            }
        }
        for sm in &plan.seams {
            match sm.fx {
                uc::SeamFx::sdp_rebuild => {
                    if let Some(s) = self.rooms.get(id).and_then(|r| r.sfu.clone()) {
                        self.link_renego(&s);
                    }
                }
            }
        }
        for e in &plan.events {
            match e {
                ub::SubEvent::Error => self.emit(Event::Error { room: Some(id.to_string()), error: Error::sdk("READY_FAILED", Category::Transport) }),
            }
        }
    }

    pub(super) fn send_ready(&mut self, id: &str) {
        let Some(r) = self.rooms.get(id) else { return };
        let arev = r.sfu.as_ref().and_then(|s| self.links.get(s)).map(|l| l.sdp_arev).unwrap_or(0);
        let Some(join_id) = self.jids.str(r.st.jid).map(str::to_string) else { return };
        let req = ReadyReq { room_id: id.to_string(), join_id, arev };
        let epoch = r.req_epoch;
        self.request(Op::Ready, super::to_body(&req), Purpose::Ready { room: id.to_string(), epoch });
    }

    pub(super) fn set_layer(&mut self, track: String, layer: Layer, tx: oneshot::Sender<Result<(), Error>>) {
        let id = self.rooms.values().find(|r| !r.closed && r.st.rs == rc::RoomSt::JOINED && r.entries.contains_key(&track)).map(|r| r.id.clone());
        let Some(id) = id else {
            let _ = tx.send(Err(Error::sdk("NO_TRACK", Category::State)));
            return;
        };
        let Some(r) = self.rooms.get_mut(&id) else { return };
        let top = r.entries.get(&track).and_then(|t| t.scalability.as_deref()).and_then(scalability);
        let (smax, tmax) = top.unwrap_or((u8::MAX, u8::MAX));
        let base = SubscribeLayerReqTargets { track_id: track.clone(), spatial: top.map(|t| t.0), temporal: top.map(|t| t.1), paused: Some(false), priority: Some(LAYER_PRIORITY) };
        let t = r.layers.entry(track.clone()).or_insert_with(|| SubscribeLayerReqTargets { track_id: track.clone(), spatial: None, temporal: None, paused: None, priority: None });
        let was = SubscribeLayerReqTargets { track_id: track.clone(), spatial: t.spatial.or(base.spatial), temporal: t.temporal.or(base.temporal), paused: t.paused.or(base.paused), priority: t.priority.or(base.priority) };
        if let Some(v) = layer.spatial {
            t.spatial = Some(v.min(smax));
        }
        if let Some(v) = layer.temporal {
            t.temporal = Some(v.min(tmax));
        }
        if let Some(v) = layer.paused {
            t.paused = Some(v);
        }
        if let Some(v) = layer.priority {
            t.priority = Some(v);
        }
        let wrote = t.clone();
        r.layer_next = Some(LayerAsk { was, wrote, given: layer, tx });
        *self.layer_gen.entry(track).or_default() += 1;
        self.rebuild_routes();
        self.sub_enter(&id, "layer", |s| Some(uc::layer(s)), "setLayer");
    }

    fn send_layer(&mut self, id: &str) {
        let Some(r) = self.rooms.get_mut(id) else { return };
        let ask = r.layer_next.take();
        if r.layers.is_empty() {
            if let Some(a) = ask {
                let _ = a.tx.send(Ok(()));
            }
            return;
        }
        r.layer_doubt = false;
        r.layer_seq += 1;
        let wid = r.layer_seq;
        if let Some(a) = ask {
            r.layer_waiters.insert(wid, a);
        }
        let targets: Vec<SubscribeLayerReqTargets> = r.layers.values().cloned().collect();
        let epoch = r.req_epoch;
        let Some(join_id) = self.jids.str(r.st.jid).map(str::to_string) else { return };
        let req = SubscribeLayerReq { room_id: id.to_string(), join_id, targets };
        self.request(Op::SubscribeLayer, super::to_body(&req), Purpose::Layer { room: id.to_string(), epoch, id: wid });
    }

    pub(super) fn layer_reply(&mut self, id: &str, epoch: u64, wid: u64, o: Outcome) {
        let Some(r) = self.rooms.get_mut(id) else { return };
        let ask = r.layer_waiters.remove(&wid);
        let res = match o {
            _ if r.req_epoch != epoch => Err(Error::closed("ABANDONED")),
            Outcome::Ok(_) => Ok(()),
            Outcome::Fail(b) => Err(Error::from_failure(&b)),
            Outcome::Expired => Err(Error::closed(REQ_EXPIRED)),
            Outcome::Transport | Outcome::Closed => Err(Error::closed("CLOSED")),
        };
        let ok = res.is_ok();
        r.layer_doubt |= !ok;
        if let Some(a) = ask {
            if !ok {
                r.layer_failed(&a);
            }
            let _ = a.tx.send(res);
        }
        if ok {
            self.sub_enter(id, "layerRes", |s| Some(uc::layer_res(s)), "SUBSCRIBE_LAYER.res");
        }
    }

    pub(super) fn ready_reply(&mut self, id: &str, epoch: u64, o: Outcome) {
        let Some(r) = self.rooms.get(id) else { return };
        if r.req_epoch != epoch {
            return;
        }
        let ok = match o {
            Outcome::Ok(_) => true,
            Outcome::Fail(_) => false,
            Outcome::Expired => {
                self.send_ready(id);
                return;
            }
            Outcome::Transport | Outcome::Closed => return,
        };
        let m = uc::ReadyResMsg { part: if ok { uc::Part::res } else { uc::Part::fail } };
        self.sub_enter(id, "readyRes", |s| Some(uc::ready_res(s, &m)), if ok { "READY.res" } else { "READY.fail" });
    }


    pub(super) fn floor_enter(&mut self, id: &str, entry: &'static str, f: impl Fn(&fc::Cl) -> Option<fc::Step>, cause: &str) -> Vec<fc::Fx> {
        let Some(r) = self.rooms.get(id) else { return vec![] };
        let Some(step) = f(&r.flr) else {
            self.impossible("FLR", id, r.flr.cs.as_str(), entry);
            return vec![];
        };
        let prev = r.flr.cs;
        let fx = step.fx.clone();
        let plan = pb::plan(step);
        let Some(r) = self.rooms.get_mut(id) else { return fx };
        r.flr = plan.state.clone();
        let shown = r.flr.shown.clone();
        let server = r.sfu.clone();
        self.record("FLR", id, prev.as_str(), plan.state.cs.as_str(), plan.label, cause);
        for f in &plan.routed {
            match f {
                fc::Fx::mic_open => self.floor_to_pub(id, true),
                fc::Fx::mic_close => self.floor_to_pub(id, false),
                _ => {}
            }
        }
        let mut out: Vec<Vec<u8>> = plan.send.iter().filter_map(|t| dc::tx(t, id)).collect();
        out.extend(plan.ack.iter().filter_map(|a| dc::ack(a, id)));
        if let Some(l) = server.as_ref().and_then(|s| self.links.get(s)) {
            for b in out {
                l.send_dc(b);
            }
        }
        let armed = fc::armed(&self.rooms[id].flr);
        for t in fc::TimerName::ALL {
            let tk = Tk::Floor(id.to_string(), *t);
            if !armed.contains(t) {
                self.timers.stop(&tk);
            } else if plan.timers.contains(t) || !self.timers.armed(&tk) {
                self.timers.start(tk, Duration::from_millis(fc::timer_ms(*t) as u64));
            }
        }
        if let Some(r) = self.rooms.get_mut(id) {
            ptt_settle(r, &plan.events);
        }
        for e in &plan.events {
            let what = match e {
                pb::PttEvent::Granted => "granted",
                pb::PttEvent::Denied => "denied",
                pb::PttEvent::Queued => "queued",
                pb::PttEvent::Revoked => "revoked",
                pb::PttEvent::State => "state",
                _ => continue,
            };
            let Some(ptt) = self.rooms.get(id).map(ptt_info) else { continue };
            self.emit(Event::Ptt { room: id.to_string(), event: what.to_string(), ptt });
        }
        if self.rooms.get(id).is_some_and(|r| super::press::takes_turn(&r.flr, &fx, self.moving_away(id))) {
            self.floor_enter(id, "intent", fc::intent, "hold");
        }
        for f in &fx {
            match f {
                fc::Fx::app_speaker => self.emit(Event::Speaker { room: id.to_string(), user_id: shown.clone() }),
                fc::Fx::app_speaker_none => self.emit(Event::Speaker { room: id.to_string(), user_id: None }),
                fc::Fx::app_floor_unreliable => self.emit(Event::FloorTrusted { room: id.to_string(), trusted: false }),
                fc::Fx::app_floor_reliable => self.emit(Event::FloorTrusted { room: id.to_string(), trusted: true }),
                _ => {}
            }
        }
        fx
    }

    pub(super) fn floor_expire(&mut self, id: &str, t: fc::TimerName) {
        self.floor_enter(id, "expire", |s| fc::expire(s, t), "timer");
    }

    pub(super) fn floor_down(&mut self, id: &str) {
        self.floor_enter(id, "down", |s| Some(fc::down(s)), "rebuild");
    }

    pub(super) fn floor_receive(&mut self, server: &str, bytes: &[u8]) {
        let Some((room, rx)) = dc::parse(bytes) else { return };
        if self.rooms.get(&room).and_then(|r| r.sfu.as_deref()) != Some(server) {
            return;
        }
        if let fc::Rx::Taken(m) = &rx {
            let fresh: Vec<u32> = m.sources.iter().flatten().filter_map(|c| u32::try_from(*c).ok()).filter(|c| self.talk_sources.get(c) != Some(&m.speaker)).collect();
            if !fresh.is_empty() {
                for c in fresh {
                    self.talk_sources.insert(c, m.speaker.clone());
                }
                self.rebuild_routes();
            }
        }
        if let Some(r) = self.rooms.get_mut(&room) {
            ptt_rx(r, &rx);
        }
        let fx = self.floor_enter(&room, "receive", |s| Some(fc::receive(s, &rx)), "DC");
        #[cfg(feature = "record")]
        if let Some(rec) = &self.sink.recorder
            && let Some(b) = floor_record(&room, self.user_id.as_deref(), &rx, &fx)
        {
            rec.push(crate::record::Channel::Floor, b.to_string().into_bytes());
        }
        #[cfg(not(feature = "record"))]
        let _ = fx;
    }
}

#[cfg(feature = "record")]
pub(crate) fn floor_record(room: &str, me: Option<&str>, rx: &fc::Rx, fx: &[fc::Fx]) -> Option<Value> {
    match rx {
        fc::Rx::Taken(m) => Some(json!({ "room": room, "event": "taken", "user_id": m.speaker, "sources": m.sources, "seq": m.seq, "talk": m.talk })),
        fc::Rx::Idle(m) => Some(json!({ "room": room, "event": "idle", "user_id": Value::Null, "prev": m.prev, "seq": m.seq })),
        fc::Rx::Granted(_) if fx.contains(&fc::Fx::app_speaker_none) => Some(json!({ "room": room, "event": "granted", "user_id": me, "seq": Value::Null })),
        _ => None,
    }
}

pub(crate) fn ptt_rx(r: &mut Room, rx: &fc::Rx) {
    let cause = |c: i64, t: &Option<String>| crate::api::FloorCause { cause: u16::try_from(c).unwrap_or(u16::MAX), text: t.clone() };
    r.ptt_rx = match rx {
        fc::Rx::Revoke(m) => Some((true, cause(m.cause, &m.reason))),
        fc::Rx::Deny(m) => Some((false, cause(m.cause, &m.reason))),
        _ => None,
    };
    if let fc::Rx::Qinfo(m) = rx {
        r.queue_position = u8::try_from(m.info.position).ok();
    }
}

pub(crate) fn ptt_settle(r: &mut Room, events: &[pb::PttEvent]) {
    let rx = r.ptt_rx.take();
    for e in events {
        match (e, &rx) {
            (pb::PttEvent::Denied, Some((false, c))) => r.last_deny = Some(c.clone()),
            (pb::PttEvent::Revoked, Some((true, c))) => r.last_revoke = Some(c.clone()),
            _ => {}
        }
    }
    if r.flr.cs != fc::CState::QUEUED {
        r.queue_position = None;
    }
}

pub(crate) fn ptt_info(r: &Room) -> crate::api::PttInfo {
    let held = r.flr.cs == fc::CState::PERM || (r.flr.cs == fc::CState::QUEUED && r.flr.sub == fc::CSub::GRANTED);
    let waiting = r.flr.cs == fc::CState::QUEUED || r.flr.cs == fc::CState::PREQ;
    crate::api::PttInfo {
        state: r.flr.cs.as_str().to_string(),
        trusted: r.flr.sub.as_str() != "WAIT",
        remaining_sec: (held && r.flr.grant > 0).then(|| u32::try_from(r.flr.grant).unwrap_or(u32::MAX)),
        priority: if held { Some(u8::try_from(r.flr.gprio).unwrap_or(u8::MAX)) } else if waiting { Some(u8::try_from(r.flr.prio).unwrap_or(u8::MAX)) } else { None },
        queue_position: if r.flr.cs == fc::CState::QUEUED { r.queue_position } else { None },
        last_deny: r.last_deny.clone(),
        last_revoke: r.last_revoke.clone(),
    }
}

fn scalability(v: &str) -> Option<(u8, u8)> {
    let rest = v.strip_prefix('L')?;
    let (s, t) = rest.split_once('T')?;
    let s: u8 = s.parse().ok()?;
    let t: u8 = t.trim_end_matches(|c: char| !c.is_ascii_digit()).parse().ok()?;
    Some((s.checked_sub(1)?, t.checked_sub(1)?))
}

#[cfg(test)]
mod ptt_surface_test {
    use super::*;

    fn step(r: &mut Room, rx: fc::Rx) -> crate::api::PttInfo {
        ptt_rx(r, &rx);
        let plan = pb::plan(fc::receive(&r.flr, &rx));
        r.flr = plan.state.clone();
        ptt_settle(r, &plan.events);
        ptt_info(r)
    }

    fn held(prio: i64) -> Room {
        let mut r = Room::new("r1");
        r.flr = fc::Cl { cs: fc::CState::PERM, prio, gprio: prio, grant: 25, is_pub: true, ..fc::initial() };
        r
    }

    #[cfg(feature = "record")]
    #[test]
    fn own_grant_is_written_where_the_machine_clears_the_speaker() {
        let g = || fc::Rx::Granted(fc::RxGranted { ack: true, priority: 0, duration: 30, talk: None });
        let rec = |cl: fc::Cl, rx: &fc::Rx| floor_record("r1", Some("me"), rx, &fc::receive(&cl, rx).fx);
        let want = Some(json!({ "room": "r1", "event": "granted", "user_id": "me", "seq": Value::Null }));
        let base = fc::Cl { want: true, is_pub: true, ..fc::initial() };
        assert_eq!(rec(fc::Cl { cs: fc::CState::PREQ, ..base.clone() }, &g()), want, "요청 뒤 허가");
        let prel = fc::Cl { cs: fc::CState::PREL, ..base.clone() };
        assert_eq!(rec(prel.clone(), &g()), want, "놓는 중 승계 허가");
        assert_eq!(rec(fc::receive(&prel, &g()).s, &g()), want, "놓는 중 허가의 재전송은 PREL 에 머물러 다시 적힌다 — 파이프라인에서 해가 없다(지울 발언이 없다)");
        let queued = fc::Cl { cs: fc::CState::QUEUED, sub: fc::CSub::WAIT, ..base.clone() };
        assert_eq!(rec(queued.clone(), &g()), want, "큐 승계 허가");
        let again = fc::receive(&queued, &g()).s;
        assert_eq!(rec(again, &g()), None, "같은 허가 재전송(A 비트)은 두 번째 줄을 내지 않는다");
        assert_eq!(rec(fc::Cl { cs: fc::CState::PERM, ..base.clone() }, &g()), None, "쥔 동안 온 허가");
        let taken = fc::Rx::Taken(fc::RxTaken { ack: false, speaker: "A".into(), sources: Some(vec![7]), seq: 3, talk: None });
        assert_eq!(rec(base.clone(), &taken).map(|v| v["event"].clone()), Some(json!("taken")));
    }

    #[test]
    fn granted_carries_remaining_and_priority() {
        let p = ptt_info(&held(3));
        assert_eq!((p.state.as_str(), p.remaining_sec, p.priority, p.queue_position), ("PERM", Some(25), Some(3), None));
    }

    #[test]
    fn regrant_updates_remaining_and_priority_to_the_received_values() {
        let mut r = Room::new("r1");
        r.flr = fc::Cl { cs: fc::CState::PREQ, want: true, is_pub: true, prio: 0, ..fc::initial() };
        let p = step(&mut r, fc::Rx::Granted(fc::RxGranted { ack: true, priority: 0, duration: 30, talk: None }));
        assert_eq!((p.state.as_str(), p.remaining_sec, p.priority), ("PERM", Some(30), Some(0)), "C-proc-RULE-FLR-PROC-GRANTED③ 처음 허가 — 받은 시간 · 우선순위");
        let p = step(&mut r, fc::Rx::Granted(fc::RxGranted { ack: true, priority: 7, duration: 60, talk: None }));
        assert_eq!((p.state.as_str(), p.remaining_sec, p.priority), ("PERM", Some(60), Some(7)), "C-proc-RULE-FLR-PROC-PERM-GRANTED② 재허가의 시간 · 우선순위로 갱신(요청에 실은 값이 아니다)");
    }

    #[test]
    fn revoke_causes_are_kept_apart() {
        for (cause, text) in [(i64::from(crate::api::floor::revoke::PREEMPTED), "preempted"), (i64::from(crate::api::floor::revoke::TOO_LONG), "too long"), (i64::from(crate::api::floor::revoke::NO_PERMISSION), "no permission")] {
            let mut r = held(0);
            let p = step(&mut r, fc::Rx::Revoke(fc::RxRevoke { ack: false, cause, reason: Some(text.into()) }));
            assert_eq!(p.last_revoke, Some(crate::api::FloorCause { cause: cause as u16, text: Some(text.into()) }), "회수 사유 {cause}");
            assert_eq!(p.state, "PREL");
            assert_eq!(p.remaining_sec, None, "허가를 놓으면 허가 시간은 없다");
        }
    }

    #[test]
    fn deny_cause_and_queue_position() {
        let mut r = Room::new("r1");
        r.flr = fc::Cl { cs: fc::CState::PREQ, want: true, is_pub: true, ..fc::initial() };
        let p = step(&mut r, fc::Rx::Deny(fc::RxDeny { ack: false, cause: i64::from(crate::api::floor::deny::RETRY_AFTER), reason: None }));
        assert_eq!(p.last_deny.map(|c| c.cause), Some(u16::from(crate::api::floor::deny::RETRY_AFTER)));
        assert_eq!(p.last_revoke, None, "거절은 회수 사유를 건드리지 않는다");
        let mut r = Room::new("r1");
        r.flr = fc::Cl { cs: fc::CState::PREQ, want: true, is_pub: true, prio: 1, ..fc::initial() };
        let p = step(&mut r, fc::Rx::Qinfo(fc::RxQinfo { ack: false, info: fc::RxQinfoInfo { position: 2, priority: 1 } }));
        assert_eq!((p.state.as_str(), p.queue_position, p.priority), ("QUEUED", Some(2), Some(1)));
        let p = step(&mut r, fc::Rx::Granted(fc::RxGranted { ack: false, priority: 1, duration: 20, talk: None }));
        assert_eq!((p.state.as_str(), p.remaining_sec), ("QUEUED", Some(20)), "큐 승계 허가 — 의지 표시 전에도 허가 시간이 보인다");
        assert!(crate::core::press::takes_turn(&r.flr, &[fc::Fx::app_granted_queued], false), "누른 채 승계 허가 — hold 면 의지 표시가 곧 들어가야 한다");
        let plan = pb::plan(fc::intent(&r.flr).expect("승계 허가 창의 의지 표시"));
        assert_eq!(plan.state.cs, fc::CState::PERM);
        assert!(plan.routed.contains(&fc::Fx::mic_open), "의지 표시가 마이크 게이트를 연다");
        let mut gone = Room::new("r1");
        gone.flr = fc::Cl { want: false, ..r.flr.clone() };
        assert!(!crate::core::press::takes_turn(&gone.flr, &[fc::Fx::app_granted_queued], false), "놓은 뒤 온 승계 허가는 의지 표시하지 않는다(승계 시한이 처리)");
    }
}

#[cfg(test)]
mod own_track_test {
    use super::*;

    fn entry(v: Value) -> TrackEntry {
        serde_json::from_value(v).expect("트랙 항목")
    }

    #[test]
    fn own_is_only_my_individual_track() {
        let r = Room::new("r1");
        let mine = entry(json!({ "type": "individual", "room_id": "r1", "track_id": "t1", "kind": "video", "user_id": "me" }));
        let other = entry(json!({ "type": "individual", "room_id": "r1", "track_id": "t2", "kind": "video", "user_id": "you" }));
        let slot = entry(json!({ "type": "slot", "room_id": "r1", "track_id": "ptt-r1-video", "kind": "video" }));
        assert!(r.own(&mine, Some("me")), "내 개인 트랙은 받을 트랙이 아니다");
        assert!(!r.own(&other, Some("me")), "남의 트랙은 받는다");
        assert!(!r.own(&slot, Some("me")), "방 슬롯은 내가 말해도 받을 트랙이다");
        assert!(!r.own(&mine, None), "내 신원을 모르면 거르지 않는다");
    }
}

#[cfg(test)]
mod rejoin_select_test {
    use super::*;

    #[test]
    fn rebuild_rejoin_never_selects() {
        let mut r = Room::new("r1");
        assert!(!r.join_select(), "듣기 입장은 select:false");
        r.select = true;
        assert!(r.join_select(), "발행 방 없이 말하려는 앱 입장은 select:true(연:RULE-ROOM-JOIN-START 2)");
        r.rebuilding = true;
        assert!(!r.join_select(), "재구축의 다시 들어감은 처음 입장이 select:true 였어도 select:false");
        r.rebuilding = false;
        assert!(r.join_select(), "재구축이 끝난 뒤 그 방의 앱 입장 값은 그대로");
    }
}

#[cfg(test)]
mod pc_mode_guard_test {
    use super::pc_mode_fault;
    use crate::error::Category;
    use crate::generated::ws_wire::PcMode;

    #[test]
    fn join_response_mode_must_be_1pc() {
        assert!(pc_mode_fault(PcMode::V1pc).is_none(), "SDK:RULE-PLAT-SERVER oxpeer 는 늘 1pc — 1pc 응답은 정상");
        let f = pc_mode_fault(PcMode::V2pc).expect("2pc 응답은 규격 위반");
        assert_eq!((f.name.as_str(), f.category), ("PC_MODE", Category::Negotiation), "ROOM.C.JOINING.join_pc_mismatch 는 negotiation");
    }
}
