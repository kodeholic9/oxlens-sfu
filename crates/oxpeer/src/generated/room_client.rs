// ★생성 파일 — gen/axis_client.mts 가 원천(context/spec/protocol · areas/room/behavior)에서 짓는다. 손으로 고치지 않는다.
// IR sha256 2c39050d96962cc8 · 영역 ROOM 클라 상태기 Rust 판 — 같은 생성기의 TS 판과 한 뿌리(같은 입구 · 같은 경우 · 같은 라벨).
// 집행은 부르는 쪽 몫이다 — out(보낼 것) · fx(이 영역의 효과) · seams(다른 영역 입구로 — 받는 곳은 위가 정했다) · start(새로 걸 타이머). armed() 밖의 타이머는 멈춘다.
// 모형 자리(트랙 · 배정표 사본의 열쇠)는 문자열이다 — 실제 값을 넣는 법은 결합이 정한다(SDK:RULE-MOD-BINDING-VALUES).
#![allow(dead_code, unused_variables, unused_mut, unused_parens, non_camel_case_types, clippy::all)]

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Conn {
    DISCONNECTED,
    CONNECTING,
    ACTIVE,
    RESUMING,
}
impl Conn {
    pub const ALL: &'static [Conn] = &[Conn::DISCONNECTED, Conn::CONNECTING, Conn::ACTIVE, Conn::RESUMING];
    pub fn as_str(self) -> &'static str {
        match self { Conn::DISCONNECTED => "DISCONNECTED", Conn::CONNECTING => "CONNECTING", Conn::ACTIVE => "ACTIVE", Conn::RESUMING => "RESUMING", }
    }
    pub fn parse(s: &str) -> Option<Conn> {
        match s { "DISCONNECTED" => Some(Conn::DISCONNECTED), "CONNECTING" => Some(Conn::CONNECTING), "ACTIVE" => Some(Conn::ACTIVE), "RESUMING" => Some(Conn::RESUMING), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Part {
    req,
    res,
    fail,
    body,
}
impl Part {
    pub const ALL: &'static [Part] = &[Part::req, Part::res, Part::fail, Part::body];
    pub fn as_str(self) -> &'static str {
        match self { Part::req => "req", Part::res => "res", Part::fail => "fail", Part::body => "body", }
    }
    pub fn parse(s: &str) -> Option<Part> {
        match s { "req" => Some(Part::req), "res" => Some(Part::res), "fail" => Some(Part::fail), "body" => Some(Part::body), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PcMode {
    #[cfg_attr(feature = "serde", serde(rename = "1pc"))] V1pc,
    #[cfg_attr(feature = "serde", serde(rename = "2pc"))] V2pc,
}
impl PcMode {
    pub const ALL: &'static [PcMode] = &[PcMode::V1pc, PcMode::V2pc];
    pub fn as_str(self) -> &'static str {
        match self { PcMode::V1pc => "1pc", PcMode::V2pc => "2pc", }
    }
    pub fn parse(s: &str) -> Option<PcMode> {
        match s { "1pc" => Some(PcMode::V1pc), "2pc" => Some(PcMode::V2pc), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum RoomEv {
    affiliation,
    sync_required,
}
impl RoomEv {
    pub const ALL: &'static [RoomEv] = &[RoomEv::affiliation, RoomEv::sync_required];
    pub fn as_str(self) -> &'static str {
        match self { RoomEv::affiliation => "affiliation", RoomEv::sync_required => "sync_required", }
    }
    pub fn parse(s: &str) -> Option<RoomEv> {
        match s { "affiliation" => Some(RoomEv::affiliation), "sync_required" => Some(RoomEv::sync_required), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum RoomSt {
    NONE,
    JOINING,
    JOINED,
    LEAVING,
}
impl RoomSt {
    pub const ALL: &'static [RoomSt] = &[RoomSt::NONE, RoomSt::JOINING, RoomSt::JOINED, RoomSt::LEAVING];
    pub fn as_str(self) -> &'static str {
        match self { RoomSt::NONE => "NONE", RoomSt::JOINING => "JOINING", RoomSt::JOINED => "JOINED", RoomSt::LEAVING => "LEAVING", }
    }
    pub fn parse(s: &str) -> Option<RoomSt> {
        match s { "NONE" => Some(RoomSt::NONE), "JOINING" => Some(RoomSt::JOINING), "JOINED" => Some(RoomSt::JOINED), "LEAVING" => Some(RoomSt::LEAVING), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DeltaMsgT {
    PARTICIPANT_EVENT,
    PARTICIPANT_STATE,
    TRACK_EVENT,
    TRACK_STATE,
}
impl DeltaMsgT {
    pub const ALL: &'static [DeltaMsgT] = &[DeltaMsgT::PARTICIPANT_EVENT, DeltaMsgT::PARTICIPANT_STATE, DeltaMsgT::TRACK_EVENT, DeltaMsgT::TRACK_STATE];
    pub fn as_str(self) -> &'static str {
        match self { DeltaMsgT::PARTICIPANT_EVENT => "PARTICIPANT_EVENT", DeltaMsgT::PARTICIPANT_STATE => "PARTICIPANT_STATE", DeltaMsgT::TRACK_EVENT => "TRACK_EVENT", DeltaMsgT::TRACK_STATE => "TRACK_STATE", }
    }
    pub fn parse(s: &str) -> Option<DeltaMsgT> {
        match s { "PARTICIPANT_EVENT" => Some(DeltaMsgT::PARTICIPANT_EVENT), "PARTICIPANT_STATE" => Some(DeltaMsgT::PARTICIPANT_STATE), "TRACK_EVENT" => Some(DeltaMsgT::TRACK_EVENT), "TRACK_STATE" => Some(DeltaMsgT::TRACK_STATE), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Fx {
    #[cfg_attr(feature = "serde", serde(rename = "app.bug"))] app_bug,
    #[cfg_attr(feature = "serde", serde(rename = "app.join_failed"))] app_join_failed,
    #[cfg_attr(feature = "serde", serde(rename = "app.joined"))] app_joined,
    #[cfg_attr(feature = "serde", serde(rename = "app.left"))] app_left,
    #[cfg_attr(feature = "serde", serde(rename = "app.members"))] app_members,
    #[cfg_attr(feature = "serde", serde(rename = "app.room_gone"))] app_room_gone,
    #[cfg_attr(feature = "serde", serde(rename = "http.abandon"))] http_abandon,
    #[cfg_attr(feature = "serde", serde(rename = "ws.abandon"))] ws_abandon,
}
impl Fx {
    pub const ALL: &'static [Fx] = &[Fx::app_bug, Fx::app_join_failed, Fx::app_joined, Fx::app_left, Fx::app_members, Fx::app_room_gone, Fx::http_abandon, Fx::ws_abandon];
    pub fn as_str(self) -> &'static str {
        match self { Fx::app_bug => "app.bug", Fx::app_join_failed => "app.join_failed", Fx::app_joined => "app.joined", Fx::app_left => "app.left", Fx::app_members => "app.members", Fx::app_room_gone => "app.room_gone", Fx::http_abandon => "http.abandon", Fx::ws_abandon => "ws.abandon", }
    }
    pub fn parse(s: &str) -> Option<Fx> {
        match s { "app.bug" => Some(Fx::app_bug), "app.join_failed" => Some(Fx::app_join_failed), "app.joined" => Some(Fx::app_joined), "app.left" => Some(Fx::app_left), "app.members" => Some(Fx::app_members), "app.room_gone" => Some(Fx::app_room_gone), "http.abandon" => Some(Fx::http_abandon), "ws.abandon" => Some(Fx::ws_abandon), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SeamFx {
    #[cfg_attr(feature = "serde", serde(rename = "aff.down"))] aff_down,
    #[cfg_attr(feature = "serde", serde(rename = "aff.implicit"))] aff_implicit,
    #[cfg_attr(feature = "serde", serde(rename = "aff.join_failed"))] aff_join_failed,
    #[cfg_attr(feature = "serde", serde(rename = "aff.leave"))] aff_leave,
    #[cfg_attr(feature = "serde", serde(rename = "floor.join"))] floor_join,
    #[cfg_attr(feature = "serde", serde(rename = "floor.leave"))] floor_leave,
    #[cfg_attr(feature = "serde", serde(rename = "link.epoch_changed"))] link_epoch_changed,
    #[cfg_attr(feature = "serde", serde(rename = "link.revive"))] link_revive,
    #[cfg_attr(feature = "serde", serde(rename = "link.room_left"))] link_room_left,
    #[cfg_attr(feature = "serde", serde(rename = "link.server_ice"))] link_server_ice,
    #[cfg_attr(feature = "serde", serde(rename = "link.table"))] link_table,
    #[cfg_attr(feature = "serde", serde(rename = "pub.room_down"))] pub_room_down,
    #[cfg_attr(feature = "serde", serde(rename = "pub.room_gone"))] pub_room_gone,
    #[cfg_attr(feature = "serde", serde(rename = "pub.room_left"))] pub_room_left,
    #[cfg_attr(feature = "serde", serde(rename = "ready.tracks"))] ready_tracks,
    #[cfg_attr(feature = "serde", serde(rename = "room.sub_rooms"))] room_sub_rooms,
    #[cfg_attr(feature = "serde", serde(rename = "sdp.rebuild"))] sdp_rebuild,
    #[cfg_attr(feature = "serde", serde(rename = "store.drop"))] store_drop,
    #[cfg_attr(feature = "serde", serde(rename = "sub.drop"))] sub_drop,
    #[cfg_attr(feature = "serde", serde(rename = "trk.delta"))] trk_delta,
    #[cfg_attr(feature = "serde", serde(rename = "trk.snapshot"))] trk_snapshot,
}
impl SeamFx {
    pub const ALL: &'static [SeamFx] = &[SeamFx::aff_down, SeamFx::aff_implicit, SeamFx::aff_join_failed, SeamFx::aff_leave, SeamFx::floor_join, SeamFx::floor_leave, SeamFx::link_epoch_changed, SeamFx::link_revive, SeamFx::link_room_left, SeamFx::link_server_ice, SeamFx::link_table, SeamFx::pub_room_down, SeamFx::pub_room_gone, SeamFx::pub_room_left, SeamFx::ready_tracks, SeamFx::room_sub_rooms, SeamFx::sdp_rebuild, SeamFx::store_drop, SeamFx::sub_drop, SeamFx::trk_delta, SeamFx::trk_snapshot];
    pub fn as_str(self) -> &'static str {
        match self { SeamFx::aff_down => "aff.down", SeamFx::aff_implicit => "aff.implicit", SeamFx::aff_join_failed => "aff.join_failed", SeamFx::aff_leave => "aff.leave", SeamFx::floor_join => "floor.join", SeamFx::floor_leave => "floor.leave", SeamFx::link_epoch_changed => "link.epoch_changed", SeamFx::link_revive => "link.revive", SeamFx::link_room_left => "link.room_left", SeamFx::link_server_ice => "link.server_ice", SeamFx::link_table => "link.table", SeamFx::pub_room_down => "pub.room_down", SeamFx::pub_room_gone => "pub.room_gone", SeamFx::pub_room_left => "pub.room_left", SeamFx::ready_tracks => "ready.tracks", SeamFx::room_sub_rooms => "room.sub_rooms", SeamFx::sdp_rebuild => "sdp.rebuild", SeamFx::store_drop => "store.drop", SeamFx::sub_drop => "sub.drop", SeamFx::trk_delta => "trk.delta", SeamFx::trk_snapshot => "trk.snapshot", }
    }
    pub fn parse(s: &str) -> Option<SeamFx> {
        match s { "aff.down" => Some(SeamFx::aff_down), "aff.implicit" => Some(SeamFx::aff_implicit), "aff.join_failed" => Some(SeamFx::aff_join_failed), "aff.leave" => Some(SeamFx::aff_leave), "floor.join" => Some(SeamFx::floor_join), "floor.leave" => Some(SeamFx::floor_leave), "link.epoch_changed" => Some(SeamFx::link_epoch_changed), "link.revive" => Some(SeamFx::link_revive), "link.room_left" => Some(SeamFx::link_room_left), "link.server_ice" => Some(SeamFx::link_server_ice), "link.table" => Some(SeamFx::link_table), "pub.room_down" => Some(SeamFx::pub_room_down), "pub.room_gone" => Some(SeamFx::pub_room_gone), "pub.room_left" => Some(SeamFx::pub_room_left), "ready.tracks" => Some(SeamFx::ready_tracks), "room.sub_rooms" => Some(SeamFx::room_sub_rooms), "sdp.rebuild" => Some(SeamFx::sdp_rebuild), "store.drop" => Some(SeamFx::store_drop), "sub.drop" => Some(SeamFx::sub_drop), "trk.delta" => Some(SeamFx::trk_delta), "trk.snapshot" => Some(SeamFx::trk_snapshot), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TimerName {}
impl TimerName {
    pub const ALL: &'static [TimerName] = &[];
    pub fn as_str(self) -> &'static str {
        match self { }
    }
    pub fn parse(s: &str) -> Option<TimerName> {
        let _ = s;
        None
    }
}

pub type Rec<V> = std::collections::BTreeMap<String, V>;
fn rec<V: Clone>(kv: &[(&str, V)]) -> Rec<V> {
    kv.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct JoinResMsgServerConfig {
    pub pc_mode: PcMode,
    pub sfu_id: i64,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct JoinResMsgVersion {
    pub epoch: i64,
    pub seq: i64,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct JoinResMsg {
    pub code: i64,
    pub join_id: i64,
    pub part: Part,
    pub server_config: JoinResMsgServerConfig,
    pub version: JoinResMsgVersion,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LeaveResMsg {
    pub part: Part,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DeltaMsgVersion {
    pub epoch: i64,
    pub seq: i64,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DeltaMsg {
    pub t: DeltaMsgT,
    pub version: DeltaMsgVersion,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RoomEventMsg {
    pub r#type: RoomEv,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SnapshotMsgVersion {
    pub epoch: i64,
    pub seq: i64,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SnapshotMsg {
    pub version: SnapshotMsgVersion,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct St {
    pub sfu: i64,
    pub rs: RoomSt,
    pub cseq: i64,
    pub cepoch: i64,
    pub rsync: bool,
    pub ahead: i64,
    pub retry: bool,
    pub quit: bool,
    pub want: bool,
    #[cfg_attr(feature = "serde", serde(rename = "byApp"))]
    pub by_app: bool,
    pub jid: i64,
    pub jsure: bool,
}
pub fn initial() -> St {
    St { sfu: 0, rs: RoomSt::NONE, cseq: 0, cepoch: 0, rsync: false, ahead: 0, retry: false, quit: false, want: false, by_app: false, jid: 0, jsure: false }
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(untagged))]
pub enum Tx {
    RoomJoin { join_id: i64 },
    RoomLeave { join_id: i64 },
    GetRoom { tracks: i64 },
}
impl Tx {
    pub fn kind(&self) -> &'static str {
        match self {
            Tx::RoomJoin { .. } => "ws",
            Tx::RoomLeave { .. } => "ws",
            Tx::GetRoom { .. } => "ws",
        }
    }
    pub fn op(&self) -> &'static str {
        match self {
            Tx::RoomJoin { .. } => "ROOM_JOIN",
            Tx::RoomLeave { .. } => "ROOM_LEAVE",
            Tx::GetRoom { .. } => "GET_ROOM",
        }
    }
    pub fn part(&self) -> &'static str {
        match self {
            Tx::RoomJoin { .. } => "req",
            Tx::RoomLeave { .. } => "req",
            Tx::GetRoom { .. } => "req",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Seam {
    pub fx: SeamFx,
    pub to: &'static str,
    pub at: &'static str,
}
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Step {
    pub s: St,
    pub label: &'static str,
    pub out: Vec<Tx>,
    pub fx: Vec<Fx>,
    pub seams: Vec<Seam>,
    pub start: Vec<TimerName>,
}

pub const SEAMS: &[(SeamFx, &str, &[&str])] = &[(SeamFx::aff_down, "AFF", &["CDown"]), (SeamFx::aff_implicit, "AFF", &["CImplicit"]), (SeamFx::aff_join_failed, "AFF", &["CJoinFailed"]), (SeamFx::aff_leave, "AFF", &["CLeft"]), (SeamFx::floor_join, "FLR", &["CJoin"]), (SeamFx::floor_leave, "FLR", &["CLeave"]), (SeamFx::link_epoch_changed, "LINK", &["CEpochChanged"]), (SeamFx::link_revive, "LINK", &["CRevive"]), (SeamFx::link_room_left, "LINK", &["CRoomLeft"]), (SeamFx::link_server_ice, "LINK", &["CServerIce"]), (SeamFx::link_table, "LINK", &["CTableCarried"]), (SeamFx::pub_room_down, "PUB", &["CRoomGone"]), (SeamFx::pub_room_gone, "PUB", &["CRoomGone"]), (SeamFx::pub_room_left, "PUB", &["CRoomGone"]), (SeamFx::ready_tracks, "SUB", &["CReady"]), (SeamFx::room_sub_rooms, "ROOM", &["CSubRooms"]), (SeamFx::sdp_rebuild, "LINK", &["CRenego"]), (SeamFx::store_drop, "TRK", &["CStoreDrop"]), (SeamFx::sub_drop, "SUB", &["CDropRoom"]), (SeamFx::trk_delta, "TRK", &["CTrackEvent", "CTrackState"]), (SeamFx::trk_snapshot, "TRK", &["CSnapshot"])];
pub const REACTS: &[(&str, &[&str])] = &[("sub_rooms", &["ROOM:room.sub_rooms"]), ("down_all", &["SES:rooms.down_all", "LINK:store.drop_server"]), ("close_all", &["SES:rooms.close_all"]), ("rejoin", &["SES:rooms.rejoin", "LINK:rooms.rejoin_server"]), ("resume_snap", &["SES:rooms.snapshot"])];
pub const READS: &[(&str, &[&str])] = &[("join_res.pcm", &["SES.pcm"]), ("leave.off", &["SES.cs"])];

pub fn timer_ms(t: TimerName) -> Option<i64> {
    match t {}
}
#[allow(non_upper_case_globals)]
pub mod counts {
    pub const BundleCap: i64 = 128;
    pub const ClientMlines: i64 = 32;
    pub const Sub1pc: i64 = 96;
    pub const Sub2pc: i64 = 128;
    pub const DispatchCh: i64 = 20;
    pub const SlotBudget: i64 = 40;
    pub const FullAudio: i64 = 25;
    pub const FullVideo: i64 = 25;
    pub const MaxRooms: i64 = 20;
}

fn done(prev: &St, s: St, label: &'static str, out: Vec<Tx>, fx: Vec<Fx>, seams: Vec<Seam>, mut start: Vec<TimerName>) -> Step {
    let before = armed(prev);
    for t in armed(&s) {
        if !before.contains(&t) && !start.contains(&t) {
            start.push(t);
        }
    }
    Step { s, label, out, fx, seams, start }
}

pub fn armed(s: &St) -> Vec<TimerName> {
    let mut on = Vec::new();
    on
}

pub fn join(s: &St) -> Option<Step> {
    if !(s.rs == RoomSt::NONE) {
        return None;
    }
    Some(done(s, St { rs: RoomSt::JOINING, cseq: 0, cepoch: 0, rsync: false, ahead: 0, retry: false, quit: false, want: true, by_app: true, jid: if s.want { s.jid } else { 0 }, jsure: false, ..s.clone() }, "ROOM.C.NONE.join", vec![Tx::RoomJoin { join_id: if s.want { s.jid } else { 0 } }], vec![], vec![], vec![]))
}

pub fn join_res(s: &St, m: &JoinResMsg, pcm: PcMode) -> Option<Step> {
    if !(s.rs == RoomSt::JOINING) {
        return None;
    }
    if m.part == Part::res && s.quit {
        return Some(done(s, St { rs: RoomSt::LEAVING, quit: false, sfu: m.server_config.sfu_id, jid: m.join_id, jsure: true, ..s.clone() }, "ROOM.C.JOINING.join_ok_quit", vec![Tx::RoomLeave { join_id: m.join_id }], vec![], vec![Seam { fx: SeamFx::aff_leave, to: "AFF", at: "self" }, Seam { fx: SeamFx::room_sub_rooms, to: "ROOM", at: "sameServer" }], vec![]));
    }
    if m.part != Part::res && s.quit && m.code >= 2000 {
        return Some(done(s, St { rs: RoomSt::NONE, quit: false, retry: false, jid: 0, ..s.clone() }, "ROOM.C.JOINING.join_fail_quit", vec![], vec![Fx::app_left], vec![Seam { fx: SeamFx::aff_join_failed, to: "AFF", at: "self" }, Seam { fx: SeamFx::link_room_left, to: "LINK", at: "sameServer" }], vec![]));
    }
    if m.part == Part::res && m.server_config.pc_mode != pcm {
        return Some(done(s, St { rs: RoomSt::LEAVING, want: false, by_app: false, sfu: m.server_config.sfu_id, jid: m.join_id, jsure: true, ..s.clone() }, "ROOM.C.JOINING.join_pc_mismatch", vec![Tx::RoomLeave { join_id: m.join_id }], vec![Fx::app_join_failed], vec![Seam { fx: SeamFx::aff_leave, to: "AFF", at: "self" }, Seam { fx: SeamFx::room_sub_rooms, to: "ROOM", at: "sameServer" }], vec![]));
    }
    if m.part == Part::res && !s.by_app {
        return Some(done(s, St { rs: RoomSt::JOINED, cseq: m.version.seq, cepoch: m.version.epoch, sfu: m.server_config.sfu_id, jid: m.join_id, jsure: true, ..s.clone() }, "ROOM.C.JOINING.rejoin_ok", vec![], vec![Fx::app_joined], vec![Seam { fx: SeamFx::trk_snapshot, to: "TRK", at: "self" }, Seam { fx: SeamFx::link_server_ice, to: "LINK", at: "sameServer" }, Seam { fx: SeamFx::link_table, to: "LINK", at: "sameServer" }, Seam { fx: SeamFx::sdp_rebuild, to: "LINK", at: "sameServer" }, Seam { fx: SeamFx::ready_tracks, to: "SUB", at: "self" }, Seam { fx: SeamFx::room_sub_rooms, to: "ROOM", at: "sameServer" }, Seam { fx: SeamFx::floor_join, to: "FLR", at: "self" }, Seam { fx: SeamFx::aff_implicit, to: "AFF", at: "self" }], vec![]));
    }
    if m.part == Part::res {
        return Some(done(s, St { rs: RoomSt::JOINED, cseq: m.version.seq, cepoch: m.version.epoch, sfu: m.server_config.sfu_id, jid: m.join_id, jsure: true, by_app: false, ..s.clone() }, "ROOM.C.JOINING.join_ok", vec![], vec![Fx::app_joined], vec![Seam { fx: SeamFx::trk_snapshot, to: "TRK", at: "self" }, Seam { fx: SeamFx::link_server_ice, to: "LINK", at: "sameServer" }, Seam { fx: SeamFx::link_table, to: "LINK", at: "sameServer" }, Seam { fx: SeamFx::sdp_rebuild, to: "LINK", at: "sameServer" }, Seam { fx: SeamFx::ready_tracks, to: "SUB", at: "self" }, Seam { fx: SeamFx::room_sub_rooms, to: "ROOM", at: "sameServer" }, Seam { fx: SeamFx::floor_join, to: "FLR", at: "self" }, Seam { fx: SeamFx::aff_implicit, to: "AFF", at: "self" }, Seam { fx: SeamFx::link_revive, to: "LINK", at: "sameServer" }], vec![]));
    }
    if m.code == 4009 {
        return Some(done(s, St { retry: true, ..s.clone() }, "ROOM.C.JOINING.join_4009", vec![], vec![], vec![], vec![]));
    }
    if m.code < 2000 {
        return Some(done(s, St { rs: RoomSt::NONE, want: false, by_app: false, jid: 0, ..s.clone() }, "ROOM.C.JOINING.join_1xxx", vec![], vec![Fx::app_bug], vec![Seam { fx: SeamFx::aff_join_failed, to: "AFF", at: "self" }, Seam { fx: SeamFx::link_room_left, to: "LINK", at: "sameServer" }], vec![]));
    }
    Some(done(s, St { rs: RoomSt::NONE, want: false, by_app: false, jid: 0, ..s.clone() }, "ROOM.C.JOINING.join_fail", vec![], vec![Fx::app_join_failed], vec![Seam { fx: SeamFx::aff_join_failed, to: "AFF", at: "self" }, Seam { fx: SeamFx::link_room_left, to: "LINK", at: "sameServer" }], vec![]))
}

pub fn retry_due(s: &St) -> Option<Step> {
    if !(s.rs == RoomSt::JOINING && s.retry) {
        return None;
    }
    Some(done(s, St { retry: false, ..s.clone() }, "ROOM.C.JOINING.retry_join", vec![Tx::RoomJoin { join_id: s.jid }], vec![], vec![], vec![]))
}

pub fn leave(s: &St, off: bool) -> Option<Step> {
    if !(s.rs == RoomSt::JOINED || s.rs == RoomSt::JOINING && !s.quit || s.rs == RoomSt::NONE && s.want) {
        return None;
    }
    if off && s.rs == RoomSt::NONE {
        return Some(done(s, St { want: false, by_app: false, jid: 0, jsure: false, ..s.clone() }, "ROOM.C.NONE.app_leave_off", vec![Tx::RoomLeave { join_id: if s.jsure { s.jid } else { 0 } }], vec![Fx::app_left], vec![Seam { fx: SeamFx::aff_leave, to: "AFF", at: "self" }, Seam { fx: SeamFx::link_room_left, to: "LINK", at: "sameServer" }], vec![]));
    }
    if off && s.rs == RoomSt::JOINING && !s.retry {
        return Some(done(s, St { rs: RoomSt::NONE, want: false, by_app: false, jid: 0, jsure: false, ..s.clone() }, "ROOM.C.JOINING.app_leave_off", vec![Tx::RoomLeave { join_id: 0 }], vec![Fx::ws_abandon, Fx::app_left], vec![Seam { fx: SeamFx::aff_join_failed, to: "AFF", at: "self" }, Seam { fx: SeamFx::link_room_left, to: "LINK", at: "sameServer" }], vec![]));
    }
    if off && s.rs == RoomSt::JOINED {
        return Some(done(s, St { rs: RoomSt::NONE, want: false, by_app: false, cseq: 0, cepoch: 0, rsync: false, ahead: 0, jid: 0, jsure: false, ..s.clone() }, "ROOM.C.JOINED.leave_off", vec![Tx::RoomLeave { join_id: s.jid }], vec![Fx::http_abandon, Fx::app_left], vec![Seam { fx: SeamFx::floor_leave, to: "FLR", at: "self" }, Seam { fx: SeamFx::aff_leave, to: "AFF", at: "self" }, Seam { fx: SeamFx::sub_drop, to: "SUB", at: "self" }, Seam { fx: SeamFx::pub_room_left, to: "PUB", at: "sameRoom" }, Seam { fx: SeamFx::store_drop, to: "TRK", at: "self" }, Seam { fx: SeamFx::link_room_left, to: "LINK", at: "sameServer" }], vec![]));
    }
    if s.rs == RoomSt::NONE {
        return Some(done(s, St { rs: RoomSt::LEAVING, want: false, by_app: false, ..s.clone() }, "ROOM.C.NONE.app_leave", vec![Tx::RoomLeave { join_id: if s.jsure { s.jid } else { 0 } }], vec![], vec![Seam { fx: SeamFx::aff_leave, to: "AFF", at: "self" }], vec![]));
    }
    if s.rs == RoomSt::JOINING && s.retry {
        return Some(done(s, St { rs: RoomSt::NONE, want: false, by_app: false, retry: false, ..s.clone() }, "ROOM.C.JOINING.app_leave", vec![], vec![Fx::app_left], vec![Seam { fx: SeamFx::aff_join_failed, to: "AFF", at: "self" }, Seam { fx: SeamFx::link_room_left, to: "LINK", at: "sameServer" }], vec![]));
    }
    if s.rs == RoomSt::JOINING {
        return Some(done(s, St { want: false, by_app: false, quit: true, ..s.clone() }, "ROOM.C.JOINING.app_leave_wait", vec![], vec![], vec![], vec![]));
    }
    Some(done(s, St { rs: RoomSt::LEAVING, want: false, by_app: false, rsync: false, ahead: 0, ..s.clone() }, "ROOM.C.JOINED.leave", vec![Tx::RoomLeave { join_id: s.jid }], vec![Fx::http_abandon], vec![Seam { fx: SeamFx::floor_leave, to: "FLR", at: "self" }, Seam { fx: SeamFx::aff_leave, to: "AFF", at: "self" }, Seam { fx: SeamFx::sub_drop, to: "SUB", at: "self" }, Seam { fx: SeamFx::pub_room_left, to: "PUB", at: "sameRoom" }], vec![]))
}

pub fn leave_res(s: &St, m: &LeaveResMsg) -> Step {
    if s.rs != RoomSt::LEAVING {
        return done(s, s.clone(), "ROOM.C.any.leave_res_stale", vec![], vec![], vec![], vec![]);
    }
    if m.part == Part::res {
        return done(s, St { rs: RoomSt::NONE, cseq: 0, cepoch: 0, rsync: false, jid: 0, jsure: false, ..s.clone() }, "ROOM.C.LEAVING.leave_ok", vec![], vec![Fx::app_left], vec![Seam { fx: SeamFx::store_drop, to: "TRK", at: "self" }, Seam { fx: SeamFx::link_room_left, to: "LINK", at: "sameServer" }], vec![]);
    }
    done(s, St { rs: RoomSt::NONE, cseq: 0, cepoch: 0, rsync: false, jid: 0, jsure: false, ..s.clone() }, "ROOM.C.LEAVING.leave_fail", vec![], vec![Fx::app_left], vec![Seam { fx: SeamFx::store_drop, to: "TRK", at: "self" }, Seam { fx: SeamFx::link_room_left, to: "LINK", at: "sameServer" }], vec![])
}

pub fn delta(s: &St, m: &DeltaMsg, bare: bool) -> Step {
    if s.rs != RoomSt::JOINED {
        return done(s, s.clone(), "ROOM.C.any.delta_not_joined", vec![], vec![], vec![], vec![]);
    }
    if bare {
        return done(s, s.clone(), "ROOM.C.JOINED.delta_bare", vec![], vec![Fx::app_members], vec![], vec![]);
    }
    if m.version.epoch != s.cepoch {
        return done(s, s.clone(), "ROOM.C.JOINED.delta_epoch", vec![], vec![], vec![Seam { fx: SeamFx::link_epoch_changed, to: "LINK", at: "sameServer" }], vec![]);
    }
    if m.version.seq <= s.cseq {
        return done(s, s.clone(), "ROOM.C.JOINED.delta_old", vec![], vec![], vec![], vec![]);
    }
    if m.version.seq == s.cseq + 1 && (m.t == DeltaMsgT::TRACK_EVENT || m.t == DeltaMsgT::TRACK_STATE) {
        return done(s, St { cseq: m.version.seq, ..s.clone() }, "ROOM.C.JOINED.delta_apply_track", vec![], vec![], vec![Seam { fx: SeamFx::trk_delta, to: "TRK", at: "self" }], vec![]);
    }
    if m.version.seq == s.cseq + 1 {
        return done(s, St { cseq: m.version.seq, ..s.clone() }, "ROOM.C.JOINED.delta_apply", vec![], vec![Fx::app_members], vec![Seam { fx: SeamFx::trk_delta, to: "TRK", at: "self" }], vec![]);
    }
    if s.rsync {
        return done(s, St { ahead: if m.version.seq > s.ahead { m.version.seq } else { s.ahead }, ..s.clone() }, "ROOM.C.JOINED.delta_gap_inflight", vec![], vec![], vec![], vec![]);
    }
    done(s, St { rsync: true, ..s.clone() }, "ROOM.C.JOINED.delta_gap", vec![Tx::GetRoom { tracks: 1 }], vec![], vec![], vec![])
}

pub fn room_event(s: &St, m: &RoomEventMsg) -> Step {
    if s.rs != RoomSt::JOINED {
        return done(s, s.clone(), "ROOM.C.any.room_event_not_joined", vec![], vec![], vec![], vec![]);
    }
    if m.r#type == RoomEv::affiliation {
        return done(s, St { rs: RoomSt::NONE, want: false, by_app: false, cseq: 0, cepoch: 0, rsync: false, ahead: 0, jid: 0, jsure: false, ..s.clone() }, "ROOM.C.JOINED.kicked", vec![], vec![Fx::http_abandon, Fx::app_room_gone], vec![Seam { fx: SeamFx::store_drop, to: "TRK", at: "self" }, Seam { fx: SeamFx::floor_leave, to: "FLR", at: "self" }, Seam { fx: SeamFx::aff_leave, to: "AFF", at: "self" }, Seam { fx: SeamFx::sub_drop, to: "SUB", at: "self" }, Seam { fx: SeamFx::link_room_left, to: "LINK", at: "sameServer" }, Seam { fx: SeamFx::pub_room_gone, to: "PUB", at: "sameRoom" }], vec![]);
    }
    if s.rsync {
        return done(s, s.clone(), "ROOM.C.JOINED.sync_required_inflight", vec![], vec![], vec![], vec![]);
    }
    done(s, St { rsync: true, ..s.clone() }, "ROOM.C.JOINED.sync_required", vec![Tx::GetRoom { tracks: 1 }], vec![], vec![], vec![])
}

pub fn snapshot(s: &St, m: &SnapshotMsg) -> Step {
    if s.rs != RoomSt::JOINED || !s.rsync {
        return done(s, s.clone(), "ROOM.C.any.snapshot_stale", vec![], vec![], vec![], vec![]);
    }
    if m.version.epoch != s.cepoch {
        return done(s, St { rsync: false, ahead: 0, ..s.clone() }, "ROOM.C.JOINED.snapshot_epoch", vec![], vec![], vec![Seam { fx: SeamFx::link_epoch_changed, to: "LINK", at: "sameServer" }], vec![]);
    }
    if m.version.seq < s.ahead {
        return done(s, St { cseq: if m.version.seq > s.cseq { m.version.seq } else { s.cseq }, ahead: 0, ..s.clone() }, "ROOM.C.JOINED.snapshot_short", vec![Tx::GetRoom { tracks: 1 }], vec![], vec![], vec![]);
    }
    if m.version.seq < s.cseq {
        return done(s, St { rsync: false, ahead: 0, ..s.clone() }, "ROOM.C.JOINED.snapshot_behind", vec![], vec![], vec![], vec![]);
    }
    done(s, St { cseq: m.version.seq, rsync: false, ahead: 0, ..s.clone() }, "ROOM.C.JOINED.snapshot", vec![], vec![Fx::app_members], vec![Seam { fx: SeamFx::trk_snapshot, to: "TRK", at: "self" }, Seam { fx: SeamFx::sdp_rebuild, to: "LINK", at: "sameServer" }, Seam { fx: SeamFx::ready_tracks, to: "SUB", at: "self" }], vec![])
}

pub fn sub_rooms(s: &St, listed: bool) -> Step {
    if s.rs == RoomSt::JOINED && !listed {
        return done(s, St { rs: RoomSt::JOINING, cseq: 0, cepoch: 0, rsync: false, ahead: 0, retry: false, jid: 0, jsure: false, ..s.clone() }, "ROOM.C.JOINED.not_in_sub_rooms", vec![Tx::RoomJoin { join_id: 0 }], vec![Fx::http_abandon], vec![Seam { fx: SeamFx::store_drop, to: "TRK", at: "self" }, Seam { fx: SeamFx::floor_leave, to: "FLR", at: "self" }, Seam { fx: SeamFx::aff_down, to: "AFF", at: "self" }, Seam { fx: SeamFx::sub_drop, to: "SUB", at: "self" }, Seam { fx: SeamFx::pub_room_down, to: "PUB", at: "sameRoom" }], vec![]);
    }
    done(s, s.clone(), "ROOM.C.any.sub_rooms_ok", vec![], vec![], vec![], vec![])
}

pub fn down_all(s: &St) -> Step {
    if s.rs == RoomSt::LEAVING {
        return done(s, St { rs: RoomSt::NONE, cseq: 0, cepoch: 0, rsync: false, ahead: 0, retry: false, jid: 0, jsure: false, ..s.clone() }, "ROOM.C.LEAVING.down", vec![], vec![Fx::http_abandon, Fx::ws_abandon, Fx::app_left], vec![Seam { fx: SeamFx::store_drop, to: "TRK", at: "self" }, Seam { fx: SeamFx::aff_leave, to: "AFF", at: "self" }, Seam { fx: SeamFx::sub_drop, to: "SUB", at: "self" }], vec![]);
    }
    if s.rs == RoomSt::JOINING && s.quit {
        return done(s, St { rs: RoomSt::LEAVING, quit: false, cseq: 0, cepoch: 0, rsync: false, ahead: 0, retry: false, jid: 0, jsure: false, ..s.clone() }, "ROOM.C.JOINING.down_quit", vec![Tx::RoomLeave { join_id: 0 }], vec![Fx::http_abandon, Fx::ws_abandon], vec![Seam { fx: SeamFx::store_drop, to: "TRK", at: "self" }, Seam { fx: SeamFx::aff_leave, to: "AFF", at: "self" }, Seam { fx: SeamFx::sub_drop, to: "SUB", at: "self" }], vec![]);
    }
    done(s, St { rs: RoomSt::NONE, cseq: 0, cepoch: 0, rsync: false, ahead: 0, retry: false, ..s.clone() }, "ROOM.C.any.down", vec![], vec![Fx::http_abandon, Fx::ws_abandon], vec![Seam { fx: SeamFx::store_drop, to: "TRK", at: "self" }, Seam { fx: SeamFx::aff_down, to: "AFF", at: "self" }, Seam { fx: SeamFx::sub_drop, to: "SUB", at: "self" }], vec![])
}

pub fn req_expired(s: &St) -> Option<Step> {
    if !(s.rs == RoomSt::JOINING && !s.retry || s.rs == RoomSt::LEAVING) {
        return None;
    }
    if s.rs == RoomSt::JOINING && s.quit {
        return Some(done(s, St { rs: RoomSt::NONE, quit: false, jid: 0, jsure: false, ..s.clone() }, "ROOM.C.JOINING.expired_quit", vec![Tx::RoomLeave { join_id: 0 }], vec![Fx::ws_abandon, Fx::app_left], vec![Seam { fx: SeamFx::aff_join_failed, to: "AFF", at: "self" }, Seam { fx: SeamFx::link_room_left, to: "LINK", at: "sameServer" }], vec![]));
    }
    if s.rs == RoomSt::JOINING {
        return Some(done(s, St { rs: RoomSt::NONE, want: false, by_app: false, jid: 0, jsure: false, ..s.clone() }, "ROOM.C.JOINING.expired", vec![Tx::RoomLeave { join_id: 0 }], vec![Fx::ws_abandon, Fx::app_join_failed], vec![Seam { fx: SeamFx::aff_join_failed, to: "AFF", at: "self" }, Seam { fx: SeamFx::link_room_left, to: "LINK", at: "sameServer" }], vec![]));
    }
    Some(done(s, St { rs: RoomSt::NONE, cseq: 0, cepoch: 0, rsync: false, jid: 0, jsure: false, ..s.clone() }, "ROOM.C.LEAVING.expired", vec![Tx::RoomLeave { join_id: if s.jsure { s.jid } else { 0 } }], vec![Fx::ws_abandon, Fx::app_left], vec![Seam { fx: SeamFx::store_drop, to: "TRK", at: "self" }, Seam { fx: SeamFx::link_room_left, to: "LINK", at: "sameServer" }], vec![]))
}

pub fn close_all(s: &St) -> Step {
    done(s, St { rs: RoomSt::NONE, cseq: 0, cepoch: 0, rsync: false, ahead: 0, retry: false, want: false, by_app: false, jid: 0, jsure: false, ..s.clone() }, "ROOM.C.any.close_all", vec![], vec![Fx::http_abandon, Fx::ws_abandon], vec![Seam { fx: SeamFx::store_drop, to: "TRK", at: "self" }, Seam { fx: SeamFx::aff_leave, to: "AFF", at: "self" }, Seam { fx: SeamFx::sub_drop, to: "SUB", at: "self" }], vec![])
}

pub fn rejoin(s: &St) -> Option<Step> {
    if !(s.rs == RoomSt::NONE && s.want) {
        return None;
    }
    Some(done(s, St { rs: RoomSt::JOINING, cseq: 0, cepoch: 0, rsync: false, ahead: 0, retry: false, jsure: false, ..s.clone() }, "ROOM.C.NONE.rejoin", vec![Tx::RoomJoin { join_id: s.jid }], vec![], vec![], vec![]))
}

pub fn resume_snap(s: &St, present: bool, seq: i64, epoch: i64) -> Option<Step> {
    if !(s.rs == RoomSt::JOINED || s.rs == RoomSt::NONE && !s.want) {
        return None;
    }
    if s.rs == RoomSt::NONE && present {
        return Some(done(s, s.clone(), "ROOM.C.NONE.resume_orphan", vec![Tx::RoomLeave { join_id: 0 }], vec![], vec![], vec![]));
    }
    if s.rs == RoomSt::NONE {
        return Some(done(s, s.clone(), "ROOM.C.NONE.resume_absent", vec![], vec![], vec![], vec![]));
    }
    if !present {
        return Some(done(s, St { rs: RoomSt::NONE, want: false, by_app: false, cseq: 0, cepoch: 0, rsync: false, ahead: 0, retry: false, jid: 0, jsure: false, ..s.clone() }, "ROOM.C.JOINED.resume_gone", vec![], vec![Fx::http_abandon, Fx::app_room_gone], vec![Seam { fx: SeamFx::store_drop, to: "TRK", at: "self" }, Seam { fx: SeamFx::floor_leave, to: "FLR", at: "self" }, Seam { fx: SeamFx::aff_leave, to: "AFF", at: "self" }, Seam { fx: SeamFx::sub_drop, to: "SUB", at: "self" }, Seam { fx: SeamFx::link_room_left, to: "LINK", at: "sameServer" }, Seam { fx: SeamFx::pub_room_gone, to: "PUB", at: "sameRoom" }], vec![]));
    }
    if epoch != s.cepoch {
        return Some(done(s, s.clone(), "ROOM.C.JOINED.resume_epoch", vec![], vec![], vec![Seam { fx: SeamFx::link_epoch_changed, to: "LINK", at: "sameServer" }], vec![]));
    }
    Some(done(s, St { cseq: seq, ..s.clone() }, "ROOM.C.JOINED.resume_snapshot", vec![], vec![Fx::app_members], vec![Seam { fx: SeamFx::trk_snapshot, to: "TRK", at: "self" }, Seam { fx: SeamFx::link_table, to: "LINK", at: "sameServer" }], vec![]))
}

#[cfg(feature = "serde")]
pub fn call_json(entry: &str, s: &St, a: &[serde_json::Value]) -> Result<Option<Step>, String> {
    fn arg<T: serde::de::DeserializeOwned>(a: &[serde_json::Value], i: usize) -> Result<T, String> {
        serde_json::from_value(a.get(i).cloned().unwrap_or(serde_json::Value::Null)).map_err(|e| format!("인자 {i}: {e}"))
    }
    Ok(match entry {
        "join" => join(s),
        "joinRes" => join_res(s, &arg::<JoinResMsg>(a, 0)?, arg::<PcMode>(a, 1)?),
        "retryDue" => retry_due(s),
        "leave" => leave(s, arg::<bool>(a, 0)?),
        "leaveRes" => Some(leave_res(s, &arg::<LeaveResMsg>(a, 0)?)),
        "delta" => Some(delta(s, &arg::<DeltaMsg>(a, 0)?, arg::<bool>(a, 1)?)),
        "roomEvent" => Some(room_event(s, &arg::<RoomEventMsg>(a, 0)?)),
        "snapshot" => Some(snapshot(s, &arg::<SnapshotMsg>(a, 0)?)),
        "subRooms" => Some(sub_rooms(s, arg::<bool>(a, 0)?)),
        "downAll" => Some(down_all(s)),
        "reqExpired" => req_expired(s),
        "closeAll" => Some(close_all(s)),
        "rejoin" => rejoin(s),
        "resumeSnap" => resume_snap(s, arg::<bool>(a, 0)?, arg::<i64>(a, 1)?, arg::<i64>(a, 2)?),
        _ => return Err(format!("모르는 입구 {entry}")),
    })
}
