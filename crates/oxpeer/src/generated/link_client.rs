// ★생성 파일 — gen/axis_client.mts 가 원천(context/spec/protocol · areas/link/behavior)에서 짓는다. 손으로 고치지 않는다.
// IR sha256 3007f8e04023de4e · 영역 LINK 클라 상태기 Rust 판 — 같은 생성기의 TS 판과 한 뿌리(같은 입구 · 같은 경우 · 같은 라벨).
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
pub enum Ice {
    OK,
    DISC,
    FAILED,
}
impl Ice {
    pub const ALL: &'static [Ice] = &[Ice::OK, Ice::DISC, Ice::FAILED];
    pub fn as_str(self) -> &'static str {
        match self { Ice::OK => "OK", Ice::DISC => "DISC", Ice::FAILED => "FAILED", }
    }
    pub fn parse(s: &str) -> Option<Ice> {
        match s { "OK" => Some(Ice::OK), "DISC" => Some(Ice::DISC), "FAILED" => Some(Ice::FAILED), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum LinkSt {
    OK,
    WAIT,
    CHECK,
    RESTART,
    APPLY,
    REOPEN,
    REBUILD,
    NONE,
    LOST,
}
impl LinkSt {
    pub const ALL: &'static [LinkSt] = &[LinkSt::OK, LinkSt::WAIT, LinkSt::CHECK, LinkSt::RESTART, LinkSt::APPLY, LinkSt::REOPEN, LinkSt::REBUILD, LinkSt::NONE, LinkSt::LOST];
    pub fn as_str(self) -> &'static str {
        match self { LinkSt::OK => "OK", LinkSt::WAIT => "WAIT", LinkSt::CHECK => "CHECK", LinkSt::RESTART => "RESTART", LinkSt::APPLY => "APPLY", LinkSt::REOPEN => "REOPEN", LinkSt::REBUILD => "REBUILD", LinkSt::NONE => "NONE", LinkSt::LOST => "LOST", }
    }
    pub fn parse(s: &str) -> Option<LinkSt> {
        match s { "OK" => Some(LinkSt::OK), "WAIT" => Some(LinkSt::WAIT), "CHECK" => Some(LinkSt::CHECK), "RESTART" => Some(LinkSt::RESTART), "APPLY" => Some(LinkSt::APPLY), "REOPEN" => Some(LinkSt::REOPEN), "REBUILD" => Some(LinkSt::REBUILD), "NONE" => Some(LinkSt::NONE), "LOST" => Some(LinkSt::LOST), _ => None }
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
pub enum RebuildCause {
    NONE,
    RESTART_3XXX,
    ASSOC,
    DC_EXHAUST,
    EPOCH,
    PUB_LOST,
    REVIVE,
}
impl RebuildCause {
    pub const ALL: &'static [RebuildCause] = &[RebuildCause::NONE, RebuildCause::RESTART_3XXX, RebuildCause::ASSOC, RebuildCause::DC_EXHAUST, RebuildCause::EPOCH, RebuildCause::PUB_LOST, RebuildCause::REVIVE];
    pub fn as_str(self) -> &'static str {
        match self { RebuildCause::NONE => "NONE", RebuildCause::RESTART_3XXX => "RESTART_3XXX", RebuildCause::ASSOC => "ASSOC", RebuildCause::DC_EXHAUST => "DC_EXHAUST", RebuildCause::EPOCH => "EPOCH", RebuildCause::PUB_LOST => "PUB_LOST", RebuildCause::REVIVE => "REVIVE", }
    }
    pub fn parse(s: &str) -> Option<RebuildCause> {
        match s { "NONE" => Some(RebuildCause::NONE), "RESTART_3XXX" => Some(RebuildCause::RESTART_3XXX), "ASSOC" => Some(RebuildCause::ASSOC), "DC_EXHAUST" => Some(RebuildCause::DC_EXHAUST), "EPOCH" => Some(RebuildCause::EPOCH), "PUB_LOST" => Some(RebuildCause::PUB_LOST), "REVIVE" => Some(RebuildCause::REVIVE), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Reopen {
    ok,
    fail,
    exhausted,
}
impl Reopen {
    pub const ALL: &'static [Reopen] = &[Reopen::ok, Reopen::fail, Reopen::exhausted];
    pub fn as_str(self) -> &'static str {
        match self { Reopen::ok => "ok", Reopen::fail => "fail", Reopen::exhausted => "exhausted", }
    }
    pub fn parse(s: &str) -> Option<Reopen> {
        match s { "ok" => Some(Reopen::ok), "fail" => Some(Reopen::fail), "exhausted" => Some(Reopen::exhausted), _ => None }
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
pub enum Fx {
    #[cfg_attr(feature = "serde", serde(rename = "app.link_blocked"))] app_link_blocked,
    #[cfg_attr(feature = "serde", serde(rename = "app.link_failed"))] app_link_failed,
    #[cfg_attr(feature = "serde", serde(rename = "app.link_ok"))] app_link_ok,
    #[cfg_attr(feature = "serde", serde(rename = "app.link_rebuilding"))] app_link_rebuilding,
    #[cfg_attr(feature = "serde", serde(rename = "app.link_reviving"))] app_link_reviving,
    #[cfg_attr(feature = "serde", serde(rename = "app.link_shaky"))] app_link_shaky,
    #[cfg_attr(feature = "serde", serde(rename = "conn.close"))] conn_close,
    #[cfg_attr(feature = "serde", serde(rename = "dc.reopen"))] dc_reopen,
    #[cfg_attr(feature = "serde", serde(rename = "sdp.restart"))] sdp_restart,
}
impl Fx {
    pub const ALL: &'static [Fx] = &[Fx::app_link_blocked, Fx::app_link_failed, Fx::app_link_ok, Fx::app_link_rebuilding, Fx::app_link_reviving, Fx::app_link_shaky, Fx::conn_close, Fx::dc_reopen, Fx::sdp_restart];
    pub fn as_str(self) -> &'static str {
        match self { Fx::app_link_blocked => "app.link_blocked", Fx::app_link_failed => "app.link_failed", Fx::app_link_ok => "app.link_ok", Fx::app_link_rebuilding => "app.link_rebuilding", Fx::app_link_reviving => "app.link_reviving", Fx::app_link_shaky => "app.link_shaky", Fx::conn_close => "conn.close", Fx::dc_reopen => "dc.reopen", Fx::sdp_restart => "sdp.restart", }
    }
    pub fn parse(s: &str) -> Option<Fx> {
        match s { "app.link_blocked" => Some(Fx::app_link_blocked), "app.link_failed" => Some(Fx::app_link_failed), "app.link_ok" => Some(Fx::app_link_ok), "app.link_rebuilding" => Some(Fx::app_link_rebuilding), "app.link_reviving" => Some(Fx::app_link_reviving), "app.link_shaky" => Some(Fx::app_link_shaky), "conn.close" => Some(Fx::conn_close), "dc.reopen" => Some(Fx::dc_reopen), "sdp.restart" => Some(Fx::sdp_restart), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SeamFx {
    #[cfg_attr(feature = "serde", serde(rename = "floor.dc_down"))] floor_dc_down,
    #[cfg_attr(feature = "serde", serde(rename = "floor.dc_up"))] floor_dc_up,
    #[cfg_attr(feature = "serde", serde(rename = "floor.down_server"))] floor_down_server,
    #[cfg_attr(feature = "serde", serde(rename = "pub.drop_server"))] pub_drop_server,
    #[cfg_attr(feature = "serde", serde(rename = "pub.link_lost"))] pub_link_lost,
    #[cfg_attr(feature = "serde", serde(rename = "pub.nego_fail"))] pub_nego_fail,
    #[cfg_attr(feature = "serde", serde(rename = "pub.nego_ok"))] pub_nego_ok,
    #[cfg_attr(feature = "serde", serde(rename = "pub.reregister_server"))] pub_reregister_server,
    #[cfg_attr(feature = "serde", serde(rename = "rooms.rejoin_server"))] rooms_rejoin_server,
    #[cfg_attr(feature = "serde", serde(rename = "store.drop_server"))] store_drop_server,
    #[cfg_attr(feature = "serde", serde(rename = "sub.nego_fail"))] sub_nego_fail,
    #[cfg_attr(feature = "serde", serde(rename = "sub.nego_ok"))] sub_nego_ok,
    #[cfg_attr(feature = "serde", serde(rename = "sub.table_changed"))] sub_table_changed,
    #[cfg_attr(feature = "serde", serde(rename = "sub.table_rebound"))] sub_table_rebound,
}
impl SeamFx {
    pub const ALL: &'static [SeamFx] = &[SeamFx::floor_dc_down, SeamFx::floor_dc_up, SeamFx::floor_down_server, SeamFx::pub_drop_server, SeamFx::pub_link_lost, SeamFx::pub_nego_fail, SeamFx::pub_nego_ok, SeamFx::pub_reregister_server, SeamFx::rooms_rejoin_server, SeamFx::store_drop_server, SeamFx::sub_nego_fail, SeamFx::sub_nego_ok, SeamFx::sub_table_changed, SeamFx::sub_table_rebound];
    pub fn as_str(self) -> &'static str {
        match self { SeamFx::floor_dc_down => "floor.dc_down", SeamFx::floor_dc_up => "floor.dc_up", SeamFx::floor_down_server => "floor.down_server", SeamFx::pub_drop_server => "pub.drop_server", SeamFx::pub_link_lost => "pub.link_lost", SeamFx::pub_nego_fail => "pub.nego_fail", SeamFx::pub_nego_ok => "pub.nego_ok", SeamFx::pub_reregister_server => "pub.reregister_server", SeamFx::rooms_rejoin_server => "rooms.rejoin_server", SeamFx::store_drop_server => "store.drop_server", SeamFx::sub_nego_fail => "sub.nego_fail", SeamFx::sub_nego_ok => "sub.nego_ok", SeamFx::sub_table_changed => "sub.table_changed", SeamFx::sub_table_rebound => "sub.table_rebound", }
    }
    pub fn parse(s: &str) -> Option<SeamFx> {
        match s { "floor.dc_down" => Some(SeamFx::floor_dc_down), "floor.dc_up" => Some(SeamFx::floor_dc_up), "floor.down_server" => Some(SeamFx::floor_down_server), "pub.drop_server" => Some(SeamFx::pub_drop_server), "pub.link_lost" => Some(SeamFx::pub_link_lost), "pub.nego_fail" => Some(SeamFx::pub_nego_fail), "pub.nego_ok" => Some(SeamFx::pub_nego_ok), "pub.reregister_server" => Some(SeamFx::pub_reregister_server), "rooms.rejoin_server" => Some(SeamFx::rooms_rejoin_server), "store.drop_server" => Some(SeamFx::store_drop_server), "sub.nego_fail" => Some(SeamFx::sub_nego_fail), "sub.nego_ok" => Some(SeamFx::sub_nego_ok), "sub.table_changed" => Some(SeamFx::sub_table_changed), "sub.table_rebound" => Some(SeamFx::sub_table_rebound), _ => None }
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
pub struct LinkEventMsg {
    pub ufrag: i64,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct HbResMsg {
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RestartResMsgPublish {
    pub ufrag: i64,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RestartResMsg {
    pub code: i64,
    pub part: Part,
    pub pid: i64,
    pub publish: RestartResMsgPublish,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MlineEventMsgTable {
    pub arev: i64,
    pub mid: Rec<i64>,
    pub rows: i64,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MlineEventMsg {
    pub table: MlineEventMsgTable,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct St {
    pub ls: LinkSt,
    pub ice: Ice,
    pub assoc: bool,
    pub dc: bool,
    pub r#gen: i64,
    pub pgen: i64,
    pub req: i64,
    pub rid: i64,
    pub sync: bool,
    pub nego: bool,
    pub dirty: bool,
    #[cfg_attr(feature = "serde", serde(rename = "everUp"))]
    pub ever_up: bool,
    pub tries: i64,
    pub cause: RebuildCause,
    pub mid: Rec<i64>,
    pub rows: i64,
    pub arev: i64,
}
pub fn initial() -> St {
    St { ls: LinkSt::OK, ice: Ice::OK, assoc: true, dc: true, r#gen: 1, pgen: 0, req: 0, rid: 0, sync: true, nego: false, dirty: false, ever_up: true, tries: 0, cause: RebuildCause::NONE, mid: rec(&[("A", 0), ("B", 0), ("Sa", 1), ("Sb", 2)]), rows: 2, arev: 0 }
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(untagged))]
pub enum Tx {
    Ready,
    Heartbeat,
    IceRestart,
}
impl Tx {
    pub fn kind(&self) -> &'static str {
        match self {
            Tx::Ready => "ws",
            Tx::Heartbeat => "ws",
            Tx::IceRestart => "ws",
        }
    }
    pub fn op(&self) -> &'static str {
        match self {
            Tx::Ready => "READY",
            Tx::Heartbeat => "HEARTBEAT",
            Tx::IceRestart => "ICE_RESTART",
        }
    }
    pub fn part(&self) -> &'static str {
        match self {
            Tx::Ready => "req",
            Tx::Heartbeat => "req",
            Tx::IceRestart => "req",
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

pub const SEAMS: &[(SeamFx, &str, &[&str])] = &[(SeamFx::floor_dc_down, "FLR", &["CDcDown"]), (SeamFx::floor_dc_up, "FLR", &["CDcUp"]), (SeamFx::floor_down_server, "FLR", &["CDown"]), (SeamFx::pub_drop_server, "PUB", &["CDropServer"]), (SeamFx::pub_link_lost, "PUB", &["CLinkLost"]), (SeamFx::pub_nego_fail, "PUB", &["CNego"]), (SeamFx::pub_nego_ok, "PUB", &["CNego"]), (SeamFx::pub_reregister_server, "PUB", &["CReregister"]), (SeamFx::rooms_rejoin_server, "ROOM", &["CRejoin"]), (SeamFx::store_drop_server, "ROOM", &["CDownAll"]), (SeamFx::sub_nego_fail, "SUB", &["CNegoFail"]), (SeamFx::sub_nego_ok, "SUB", &["CNegoOk"]), (SeamFx::sub_table_changed, "SUB", &["CTableChanged"]), (SeamFx::sub_table_rebound, "SUB", &["CTableRebound"])];
pub const REACTS: &[(&str, &[&str])] = &[("server_ice", &["ROOM:link.server_ice"]), ("close_all", &["SES:media.close_all"]), ("room_left", &["ROOM:link.room_left"]), ("repair", &["SES:media.repair"]), ("revive", &["ROOM:link.revive"]), ("epoch_changed", &["ROOM:link.epoch_changed"]), ("pub_lost", &["PUB:link.pub_lost"]), ("renego", &["ROOM:sdp.rebuild", "PUB:sdp.rebuild", "SUB:sdp.rebuild"]), ("table_carried", &["ROOM:link.table"])];
pub const READS: &[(&str, &[&str])] = &[("ice_disc.leaving", &["ROOM.rs"]), ("wait_over.leaving", &["ROOM.rs"]), ("assoc_lost.leaving", &["ROOM.rs"]), ("dc_closed.leaving", &["ROOM.rs"]), ("close_all.over", &["SES.cs"])];

pub fn timer_ms(t: TimerName) -> Option<i64> {
    match t {}
}
#[allow(non_upper_case_globals)]
pub mod counts {
    pub const CRecover: i64 = 10;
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

pub fn ice_disc(s: &St, leaving: bool) -> Step {
    if leaving && s.ls != LinkSt::REBUILD {
        return done(s, s.clone(), "LINK.C.any.ice_disc_leaving", vec![], vec![], vec![], vec![]);
    }
    if s.ls == LinkSt::OK {
        return done(s, St { ls: LinkSt::WAIT, sync: false, ice: Ice::DISC, ..s.clone() }, "LINK.C.OK.ice_disc", vec![], vec![Fx::app_link_shaky], vec![], vec![]);
    }
    done(s, St { ice: Ice::DISC, ..s.clone() }, "LINK.C.any.ice_disc_absorbed", vec![], vec![], vec![], vec![])
}

pub fn ice_back(s: &St) -> Option<Step> {
    if !(s.ls == LinkSt::WAIT && s.ice == Ice::DISC) {
        return None;
    }
    if !s.dc {
        return Some(done(s, St { ls: LinkSt::REOPEN, ice: Ice::OK, ..s.clone() }, "LINK.C.WAIT.ice_back_dc", vec![], vec![Fx::dc_reopen], vec![], vec![]));
    }
    Some(done(s, St { ls: LinkSt::OK, sync: true, ice: Ice::OK, ..s.clone() }, "LINK.C.WAIT.ice_back", vec![Tx::Ready], vec![Fx::app_link_ok], vec![], vec![]))
}

pub fn wait_over(s: &St, failed: bool, leaving: bool) -> Step {
    if leaving && s.ls != LinkSt::REBUILD {
        return done(s, s.clone(), "LINK.C.any.wait_over_leaving", vec![], vec![], vec![], vec![]);
    }
    if s.ls == LinkSt::WAIT {
        return done(s, St { ls: LinkSt::CHECK, sync: false, ice: if failed { Ice::FAILED } else { s.ice }, ..s.clone() }, "LINK.C.WAIT.wait_over", vec![Tx::Heartbeat], vec![], vec![], vec![]);
    }
    if s.ls == LinkSt::OK {
        return done(s, St { ls: LinkSt::CHECK, sync: false, ice: if failed { Ice::FAILED } else { s.ice }, ..s.clone() }, "LINK.C.OK.wait_over", vec![Tx::Heartbeat], vec![], vec![], vec![]);
    }
    if s.ls == LinkSt::REOPEN {
        return done(s, St { ls: LinkSt::CHECK, sync: false, ice: if failed { Ice::FAILED } else { s.ice }, ..s.clone() }, "LINK.C.REOPEN.wait_over", vec![Tx::Heartbeat], vec![], vec![], vec![]);
    }
    done(s, St { ice: if failed { Ice::FAILED } else { s.ice }, ..s.clone() }, "LINK.C.any.wait_over_absorbed", vec![], vec![], vec![], vec![])
}

pub fn link_event(s: &St, m: &LinkEventMsg) -> Step {
    if m.ufrag != s.r#gen {
        return done(s, s.clone(), "LINK.C.any.link_event_stale", vec![], vec![], vec![], vec![]);
    }
    if s.ls == LinkSt::OK {
        return done(s, St { ls: LinkSt::CHECK, sync: false, ..s.clone() }, "LINK.C.OK.link_event", vec![Tx::Heartbeat], vec![], vec![], vec![]);
    }
    done(s, s.clone(), "LINK.C.any.link_event_absorbed", vec![], vec![], vec![], vec![])
}

pub fn online(s: &St) -> Step {
    if s.ls == LinkSt::OK {
        return done(s, St { ls: LinkSt::CHECK, sync: false, ..s.clone() }, "LINK.C.OK.online", vec![Tx::Heartbeat], vec![], vec![], vec![]);
    }
    done(s, s.clone(), "LINK.C.any.online_absorbed", vec![], vec![], vec![], vec![])
}

pub fn hb_res(s: &St, m: &HbResMsg) -> Step {
    if s.ls == LinkSt::CHECK && s.tries >= counts::CRecover {
        return done(s, St { ls: LinkSt::LOST, cause: RebuildCause::NONE, dc: false, sync: false, nego: false, dirty: false, pgen: 0, req: 0, ..s.clone() }, "LINK.C.CHECK.exhaust", vec![], vec![Fx::conn_close, Fx::app_link_failed], vec![Seam { fx: SeamFx::floor_dc_down, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::floor_down_server, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::pub_link_lost, to: "PUB", at: "sameServer" }], vec![]);
    }
    if s.ls == LinkSt::CHECK {
        return done(s, St { ls: LinkSt::RESTART, tries: s.tries + 1, rid: s.rid + 1, req: s.rid + 1, ..s.clone() }, "LINK.C.CHECK.ws_alive", vec![Tx::IceRestart], vec![Fx::app_link_reviving], vec![], vec![]);
    }
    done(s, s.clone(), "LINK.C.any.hb_res", vec![], vec![], vec![], vec![])
}

pub fn restart_res(s: &St, m: &RestartResMsg) -> Step {
    if s.ls != LinkSt::RESTART || m.pid != s.req {
        return done(s, s.clone(), "LINK.C.any.restart_res_other", vec![], vec![], vec![], vec![]);
    }
    if m.part == Part::res && s.nego {
        return done(s, St { ls: LinkSt::APPLY, pgen: m.publish.ufrag, req: 0, dirty: true, ..s.clone() }, "LINK.C.RESTART.restart_ok_queued", vec![], vec![], vec![], vec![]);
    }
    if m.part == Part::res {
        return done(s, St { ls: LinkSt::APPLY, pgen: m.publish.ufrag, req: 0, nego: true, ..s.clone() }, "LINK.C.RESTART.restart_ok", vec![], vec![Fx::sdp_restart], vec![], vec![]);
    }
    if m.code >= 3000 && m.code < 4000 {
        return done(s, St { ls: LinkSt::REBUILD, cause: RebuildCause::RESTART_3XXX, req: 0, ..s.clone() }, "LINK.C.RESTART.restart_3xxx", vec![], vec![Fx::conn_close, Fx::app_link_rebuilding], vec![Seam { fx: SeamFx::floor_dc_down, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::floor_down_server, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::store_drop_server, to: "ROOM", at: "sameServer" }, Seam { fx: SeamFx::rooms_rejoin_server, to: "ROOM", at: "sameServer" }, Seam { fx: SeamFx::pub_reregister_server, to: "PUB", at: "sameServer" }], vec![]);
    }
    done(s, St { ls: LinkSt::CHECK, req: 0, ..s.clone() }, "LINK.C.RESTART.restart_5xxx", vec![Tx::Heartbeat], vec![], vec![], vec![])
}

pub fn apply_timeout(s: &St) -> Option<Step> {
    if !(s.ls == LinkSt::APPLY) {
        return None;
    }
    if !s.ever_up {
        return Some(done(s, St { ls: LinkSt::CHECK, pgen: 0, ..s.clone() }, "LINK.C.APPLY.apply_timeout_blocked", vec![Tx::Heartbeat], vec![Fx::app_link_blocked], vec![], vec![]));
    }
    Some(done(s, St { ls: LinkSt::CHECK, pgen: 0, ..s.clone() }, "LINK.C.APPLY.apply_timeout", vec![Tx::Heartbeat], vec![], vec![], vec![]))
}

pub fn applied(s: &St) -> Option<Step> {
    if !(s.ls == LinkSt::APPLY && !s.nego) {
        return None;
    }
    if !s.dc {
        return Some(done(s, St { ls: LinkSt::REOPEN, ice: Ice::OK, r#gen: s.pgen, pgen: 0, ever_up: true, ..s.clone() }, "LINK.C.APPLY.applied_dc", vec![], vec![Fx::dc_reopen], vec![], vec![]));
    }
    Some(done(s, St { ls: LinkSt::OK, ice: Ice::OK, r#gen: s.pgen, pgen: 0, sync: true, ever_up: true, ..s.clone() }, "LINK.C.APPLY.applied", vec![Tx::Ready], vec![Fx::app_link_ok], vec![], vec![]))
}

pub fn assoc_lost(s: &St, leaving: bool) -> Step {
    if leaving && s.ls != LinkSt::REBUILD {
        return done(s, s.clone(), "LINK.C.any.assoc_lost_leaving", vec![], vec![], vec![], vec![]);
    }
    if s.ls == LinkSt::LOST {
        return done(s, s.clone(), "LINK.C.LOST.assoc_lost", vec![], vec![], vec![], vec![]);
    }
    if s.ls == LinkSt::REBUILD {
        return done(s, St { assoc: false, dc: false, ..s.clone() }, "LINK.C.REBUILD.assoc_lost_absorbed", vec![], vec![], vec![], vec![]);
    }
    if s.tries >= counts::CRecover {
        return done(s, St { ls: LinkSt::LOST, cause: RebuildCause::NONE, dc: false, sync: false, nego: false, dirty: false, pgen: 0, req: 0, assoc: false, ..s.clone() }, "LINK.C.any.assoc_exhaust", vec![], vec![Fx::conn_close, Fx::app_link_failed], vec![Seam { fx: SeamFx::floor_dc_down, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::floor_down_server, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::pub_link_lost, to: "PUB", at: "sameServer" }], vec![]);
    }
    done(s, St { ls: LinkSt::REBUILD, tries: s.tries + 1, cause: RebuildCause::ASSOC, assoc: false, dc: false, sync: false, pgen: 0, req: 0, ..s.clone() }, "LINK.C.any.assoc_lost", vec![], vec![Fx::conn_close, Fx::app_link_rebuilding], vec![Seam { fx: SeamFx::floor_dc_down, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::floor_down_server, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::store_drop_server, to: "ROOM", at: "sameServer" }, Seam { fx: SeamFx::rooms_rejoin_server, to: "ROOM", at: "sameServer" }, Seam { fx: SeamFx::pub_reregister_server, to: "PUB", at: "sameServer" }], vec![])
}

pub fn dc_closed(s: &St, leaving: bool) -> Step {
    if leaving && s.ls != LinkSt::REBUILD {
        return done(s, s.clone(), "LINK.C.any.dc_closed_leaving", vec![], vec![], vec![], vec![]);
    }
    if s.ls == LinkSt::OK {
        return done(s, St { ls: LinkSt::REOPEN, dc: false, sync: false, ..s.clone() }, "LINK.C.OK.dc_closed", vec![], vec![Fx::dc_reopen], vec![Seam { fx: SeamFx::floor_dc_down, to: "FLR", at: "sameServer" }], vec![]);
    }
    done(s, St { dc: false, ..s.clone() }, "LINK.C.any.dc_closed_absorbed", vec![], vec![], vec![Seam { fx: SeamFx::floor_dc_down, to: "FLR", at: "sameServer" }], vec![])
}

pub fn reopened(s: &St, r: Reopen) -> Option<Step> {
    if !(s.ls == LinkSt::REOPEN) {
        return None;
    }
    if r == Reopen::ok {
        return Some(done(s, St { ls: LinkSt::OK, dc: true, sync: true, ..s.clone() }, "LINK.C.REOPEN.reopen_ok", vec![Tx::Ready], vec![Fx::app_link_ok], vec![Seam { fx: SeamFx::floor_dc_up, to: "FLR", at: "sameServer" }], vec![]));
    }
    if r == Reopen::fail {
        return Some(done(s, s.clone(), "LINK.C.REOPEN.reopen_retry", vec![], vec![Fx::dc_reopen], vec![], vec![]));
    }
    if s.tries >= counts::CRecover {
        return Some(done(s, St { ls: LinkSt::LOST, cause: RebuildCause::NONE, dc: false, sync: false, nego: false, dirty: false, pgen: 0, req: 0, ..s.clone() }, "LINK.C.REOPEN.reopen_give_up", vec![], vec![Fx::conn_close, Fx::app_link_failed], vec![Seam { fx: SeamFx::floor_dc_down, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::floor_down_server, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::pub_link_lost, to: "PUB", at: "sameServer" }], vec![]));
    }
    Some(done(s, St { ls: LinkSt::REBUILD, tries: s.tries + 1, cause: RebuildCause::DC_EXHAUST, ..s.clone() }, "LINK.C.REOPEN.reopen_exhaust", vec![], vec![Fx::conn_close, Fx::app_link_rebuilding], vec![Seam { fx: SeamFx::floor_dc_down, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::floor_down_server, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::store_drop_server, to: "ROOM", at: "sameServer" }, Seam { fx: SeamFx::rooms_rejoin_server, to: "ROOM", at: "sameServer" }, Seam { fx: SeamFx::pub_reregister_server, to: "PUB", at: "sameServer" }], vec![]))
}

pub fn rebuilt(s: &St, g: i64, stood: bool) -> Option<Step> {
    if !(s.ls == LinkSt::REBUILD) {
        return None;
    }
    if !stood {
        return Some(done(s, St { ls: LinkSt::CHECK, ice: Ice::FAILED, ever_up: false, assoc: true, r#gen: g, pgen: 0, sync: false, cause: RebuildCause::NONE, nego: false, dirty: false, ..s.clone() }, "LINK.C.REBUILD.rebuilt_unstood", vec![Tx::Heartbeat], vec![], vec![], vec![]));
    }
    Some(done(s, St { ls: LinkSt::OK, ice: Ice::OK, assoc: true, dc: true, r#gen: g, pgen: 0, sync: true, cause: RebuildCause::NONE, nego: false, dirty: false, ever_up: true, ..s.clone() }, "LINK.C.REBUILD.rebuilt", vec![], vec![Fx::app_link_ok], vec![Seam { fx: SeamFx::floor_dc_up, to: "FLR", at: "sameServer" }], vec![]))
}

pub fn server_ice(s: &St, fresh: bool, g: i64) -> Step {
    if !fresh {
        return done(s, s.clone(), "LINK.C.any.server_ice_same", vec![], vec![], vec![], vec![]);
    }
    if s.ls == LinkSt::REBUILD {
        return done(s, s.clone(), "LINK.C.REBUILD.server_ice_rebuild", vec![], vec![], vec![], vec![]);
    }
    if s.ls == LinkSt::NONE {
        return done(s, s.clone(), "LINK.C.NONE.server_ice_closed", vec![], vec![], vec![], vec![]);
    }
    if s.ls == LinkSt::LOST {
        return done(s, s.clone(), "LINK.C.LOST.server_ice_lost", vec![], vec![], vec![], vec![]);
    }
    done(s, St { ls: LinkSt::OK, ice: Ice::OK, assoc: true, dc: true, r#gen: g, tries: 0, pgen: 0, req: 0, sync: true, cause: RebuildCause::NONE, nego: false, dirty: false, ever_up: true, ..s.clone() }, "LINK.C.any.peer_replaced", vec![], vec![Fx::app_link_ok], vec![Seam { fx: SeamFx::floor_dc_down, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::floor_down_server, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::pub_reregister_server, to: "PUB", at: "sameServer" }, Seam { fx: SeamFx::floor_dc_up, to: "FLR", at: "sameServer" }], vec![])
}

pub fn close_all(s: &St, over: bool) -> Step {
    if s.ls == LinkSt::LOST && !over {
        return done(s, s.clone(), "LINK.C.LOST.close_all_lost", vec![], vec![], vec![Seam { fx: SeamFx::pub_drop_server, to: "PUB", at: "sameServer" }], vec![]);
    }
    done(s, St { ls: LinkSt::NONE, tries: 0, dc: false, sync: false, nego: false, dirty: false, pgen: 0, req: 0, ..s.clone() }, "LINK.C.any.close_all", vec![], vec![Fx::conn_close], vec![Seam { fx: SeamFx::pub_drop_server, to: "PUB", at: "sameServer" }], vec![])
}

pub fn room_left(s: &St, last: bool) -> Step {
    if last {
        return done(s, St { ls: LinkSt::NONE, tries: 0, dc: false, sync: false, nego: false, dirty: false, pgen: 0, req: 0, ..s.clone() }, "LINK.C.any.last_room_left", vec![], vec![Fx::conn_close], vec![Seam { fx: SeamFx::pub_drop_server, to: "PUB", at: "sameServer" }], vec![]);
    }
    done(s, s.clone(), "LINK.C.any.room_left", vec![], vec![], vec![], vec![])
}

pub fn repair(s: &St) -> Step {
    if s.ls == LinkSt::NONE || s.ls == LinkSt::LOST {
        return done(s, s.clone(), "LINK.C.any.repair_closed", vec![], vec![], vec![], vec![]);
    }
    if s.ls == LinkSt::REBUILD {
        return done(s, s.clone(), "LINK.C.REBUILD.repair_absorbed", vec![], vec![], vec![], vec![]);
    }
    if !s.assoc && s.tries >= counts::CRecover {
        return done(s, St { ls: LinkSt::LOST, cause: RebuildCause::NONE, dc: false, sync: false, nego: false, dirty: false, pgen: 0, req: 0, ..s.clone() }, "LINK.C.any.repair_give_up", vec![], vec![Fx::conn_close, Fx::app_link_failed], vec![Seam { fx: SeamFx::floor_dc_down, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::floor_down_server, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::pub_link_lost, to: "PUB", at: "sameServer" }], vec![]);
    }
    if !s.assoc {
        return done(s, St { ls: LinkSt::REBUILD, tries: s.tries + 1, cause: RebuildCause::ASSOC, dc: false, sync: false, pgen: 0, req: 0, ..s.clone() }, "LINK.C.any.repair_rebuild", vec![], vec![Fx::conn_close, Fx::app_link_rebuilding], vec![Seam { fx: SeamFx::floor_dc_down, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::floor_down_server, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::store_drop_server, to: "ROOM", at: "sameServer" }, Seam { fx: SeamFx::rooms_rejoin_server, to: "ROOM", at: "sameServer" }, Seam { fx: SeamFx::pub_reregister_server, to: "PUB", at: "sameServer" }], vec![]);
    }
    if s.ice != Ice::OK {
        return done(s, St { ls: LinkSt::RESTART, rid: s.rid + 1, req: s.rid + 1, ..s.clone() }, "LINK.C.any.repair_restart", vec![Tx::IceRestart], vec![Fx::app_link_reviving], vec![], vec![]);
    }
    if s.ls == LinkSt::CHECK || s.ls == LinkSt::RESTART {
        return done(s, St { ls: LinkSt::RESTART, rid: s.rid + 1, req: s.rid + 1, ..s.clone() }, "LINK.C.any.repair_recheck", vec![Tx::IceRestart], vec![Fx::app_link_reviving], vec![], vec![]);
    }
    done(s, s.clone(), "LINK.C.any.repair_ok", vec![], vec![], vec![], vec![])
}

pub fn stable(s: &St) -> Option<Step> {
    if !(s.ls == LinkSt::OK && s.tries > 0) {
        return None;
    }
    Some(done(s, St { tries: 0, ..s.clone() }, "LINK.C.OK.stable", vec![], vec![], vec![], vec![]))
}

pub fn revive(s: &St) -> Step {
    if s.ls == LinkSt::LOST {
        return done(s, St { ls: LinkSt::REBUILD, cause: RebuildCause::REVIVE, tries: 0, dc: false, sync: false, pgen: 0, req: 0, ..s.clone() }, "LINK.C.LOST.revive", vec![], vec![Fx::conn_close, Fx::app_link_rebuilding], vec![Seam { fx: SeamFx::floor_dc_down, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::floor_down_server, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::store_drop_server, to: "ROOM", at: "sameServer" }, Seam { fx: SeamFx::rooms_rejoin_server, to: "ROOM", at: "sameServer" }, Seam { fx: SeamFx::pub_reregister_server, to: "PUB", at: "sameServer" }], vec![]);
    }
    done(s, s.clone(), "LINK.C.any.revive_other", vec![], vec![], vec![], vec![])
}

pub fn epoch_changed(s: &St) -> Step {
    if s.ls == LinkSt::REBUILD {
        return done(s, s.clone(), "LINK.C.REBUILD.epoch_absorbed", vec![], vec![], vec![], vec![]);
    }
    if s.ls == LinkSt::LOST {
        return done(s, s.clone(), "LINK.C.LOST.epoch_rejoin", vec![], vec![], vec![Seam { fx: SeamFx::store_drop_server, to: "ROOM", at: "sameServer" }, Seam { fx: SeamFx::rooms_rejoin_server, to: "ROOM", at: "sameServer" }, Seam { fx: SeamFx::pub_drop_server, to: "PUB", at: "sameServer" }], vec![]);
    }
    done(s, St { ls: LinkSt::REBUILD, cause: RebuildCause::EPOCH, dc: false, sync: false, pgen: 0, req: 0, ..s.clone() }, "LINK.C.any.epoch_rebuild", vec![], vec![Fx::conn_close, Fx::app_link_rebuilding], vec![Seam { fx: SeamFx::floor_dc_down, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::floor_down_server, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::store_drop_server, to: "ROOM", at: "sameServer" }, Seam { fx: SeamFx::rooms_rejoin_server, to: "ROOM", at: "sameServer" }, Seam { fx: SeamFx::pub_reregister_server, to: "PUB", at: "sameServer" }], vec![])
}

pub fn pub_lost(s: &St) -> Step {
    if s.ls == LinkSt::REBUILD {
        return done(s, s.clone(), "LINK.C.REBUILD.publost_absorbed", vec![], vec![], vec![], vec![]);
    }
    if s.ls == LinkSt::LOST {
        return done(s, s.clone(), "LINK.C.LOST.publost_lost", vec![], vec![], vec![Seam { fx: SeamFx::pub_drop_server, to: "PUB", at: "sameServer" }], vec![]);
    }
    done(s, St { ls: LinkSt::REBUILD, cause: RebuildCause::PUB_LOST, dc: false, sync: false, pgen: 0, req: 0, ..s.clone() }, "LINK.C.any.publost_rebuild", vec![], vec![Fx::conn_close, Fx::app_link_rebuilding], vec![Seam { fx: SeamFx::floor_dc_down, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::floor_down_server, to: "FLR", at: "sameServer" }, Seam { fx: SeamFx::store_drop_server, to: "ROOM", at: "sameServer" }, Seam { fx: SeamFx::rooms_rejoin_server, to: "ROOM", at: "sameServer" }, Seam { fx: SeamFx::pub_reregister_server, to: "PUB", at: "sameServer" }], vec![])
}

pub fn renego(s: &St) -> Step {
    if s.ls == LinkSt::LOST {
        return done(s, s.clone(), "LINK.C.LOST.renego_closed", vec![], vec![], vec![], vec![]);
    }
    if s.ls == LinkSt::NONE {
        return done(s, s.clone(), "LINK.C.NONE.renego_closed", vec![], vec![], vec![], vec![]);
    }
    if s.nego {
        return done(s, St { dirty: true, ..s.clone() }, "LINK.C.any.renego_queued", vec![], vec![], vec![], vec![]);
    }
    done(s, St { nego: true, ..s.clone() }, "LINK.C.any.renego", vec![], vec![], vec![], vec![])
}

pub fn nego_res(s: &St, ok: bool) -> Step {
    if ok && s.dirty {
        return done(s, St { dirty: false, ..s.clone() }, "LINK.C.any.nego_ok_next", vec![], vec![], vec![], vec![]);
    }
    if ok {
        return done(s, St { nego: false, ..s.clone() }, "LINK.C.any.nego_ok", vec![], vec![], vec![Seam { fx: SeamFx::sub_nego_ok, to: "SUB", at: "sameServer" }, Seam { fx: SeamFx::pub_nego_ok, to: "PUB", at: "sameServer" }], vec![]);
    }
    if s.dirty {
        return done(s, St { dirty: false, ..s.clone() }, "LINK.C.any.nego_fail_next", vec![], vec![], vec![], vec![]);
    }
    done(s, St { nego: false, ..s.clone() }, "LINK.C.any.nego_fail", vec![], vec![], vec![Seam { fx: SeamFx::sub_nego_fail, to: "SUB", at: "sameServer" }, Seam { fx: SeamFx::pub_nego_fail, to: "PUB", at: "sameServer" }], vec![])
}

pub fn mline_event(s: &St, m: &MlineEventMsg) -> Step {
    if m.table.arev > s.arev && m.table.mid == s.mid && m.table.rows == s.rows {
        return done(s, St { arev: m.table.arev, ..s.clone() }, "LINK.C.any.table_same", vec![], vec![], vec![], vec![]);
    }
    if m.table.arev > s.arev && m.table.rows != s.rows {
        return done(s, St { mid: m.table.mid.clone(), rows: m.table.rows, arev: m.table.arev, ..s.clone() }, "LINK.C.any.table", vec![], vec![], vec![Seam { fx: SeamFx::sub_table_changed, to: "SUB", at: "sameServer" }], vec![]);
    }
    if m.table.arev > s.arev {
        return done(s, St { mid: m.table.mid.clone(), arev: m.table.arev, ..s.clone() }, "LINK.C.any.table_rebound", vec![], vec![], vec![Seam { fx: SeamFx::sub_table_rebound, to: "SUB", at: "sameServer" }], vec![]);
    }
    done(s, s.clone(), "LINK.C.any.table_old", vec![], vec![], vec![], vec![])
}

pub fn table_carried(s: &St, t_arev: i64, t_mid: &Rec<i64>, t_rows: i64) -> Step {
    if t_arev > s.arev && *t_mid == s.mid && t_rows == s.rows {
        return done(s, St { arev: t_arev, ..s.clone() }, "LINK.C.any.table_carried_same", vec![], vec![], vec![], vec![]);
    }
    if t_arev > s.arev && t_rows != s.rows {
        return done(s, St { mid: t_mid.clone(), rows: t_rows, arev: t_arev, ..s.clone() }, "LINK.C.any.table_carried", vec![], vec![], vec![Seam { fx: SeamFx::sub_table_changed, to: "SUB", at: "sameServer" }], vec![]);
    }
    if t_arev > s.arev {
        return done(s, St { mid: t_mid.clone(), arev: t_arev, ..s.clone() }, "LINK.C.any.table_carried_rebound", vec![], vec![], vec![Seam { fx: SeamFx::sub_table_rebound, to: "SUB", at: "sameServer" }], vec![]);
    }
    done(s, s.clone(), "LINK.C.any.table_carried_old", vec![], vec![], vec![], vec![])
}

#[cfg(feature = "serde")]
pub fn call_json(entry: &str, s: &St, a: &[serde_json::Value]) -> Result<Option<Step>, String> {
    fn arg<T: serde::de::DeserializeOwned>(a: &[serde_json::Value], i: usize) -> Result<T, String> {
        serde_json::from_value(a.get(i).cloned().unwrap_or(serde_json::Value::Null)).map_err(|e| format!("인자 {i}: {e}"))
    }
    Ok(match entry {
        "iceDisc" => Some(ice_disc(s, arg::<bool>(a, 0)?)),
        "iceBack" => ice_back(s),
        "waitOver" => Some(wait_over(s, arg::<bool>(a, 0)?, arg::<bool>(a, 1)?)),
        "linkEvent" => Some(link_event(s, &arg::<LinkEventMsg>(a, 0)?)),
        "online" => Some(online(s)),
        "hbRes" => Some(hb_res(s, &arg::<HbResMsg>(a, 0)?)),
        "restartRes" => Some(restart_res(s, &arg::<RestartResMsg>(a, 0)?)),
        "applyTimeout" => apply_timeout(s),
        "applied" => applied(s),
        "assocLost" => Some(assoc_lost(s, arg::<bool>(a, 0)?)),
        "dcClosed" => Some(dc_closed(s, arg::<bool>(a, 0)?)),
        "reopened" => reopened(s, arg::<Reopen>(a, 0)?),
        "rebuilt" => rebuilt(s, arg::<i64>(a, 0)?, arg::<bool>(a, 1)?),
        "serverIce" => Some(server_ice(s, arg::<bool>(a, 0)?, arg::<i64>(a, 1)?)),
        "closeAll" => Some(close_all(s, arg::<bool>(a, 0)?)),
        "roomLeft" => Some(room_left(s, arg::<bool>(a, 0)?)),
        "repair" => Some(repair(s)),
        "stable" => stable(s),
        "revive" => Some(revive(s)),
        "epochChanged" => Some(epoch_changed(s)),
        "pubLost" => Some(pub_lost(s)),
        "renego" => Some(renego(s)),
        "negoRes" => Some(nego_res(s, arg::<bool>(a, 0)?)),
        "mlineEvent" => Some(mline_event(s, &arg::<MlineEventMsg>(a, 0)?)),
        "tableCarried" => Some(table_carried(s, arg::<i64>(a, 0)?, &arg::<Rec<i64>>(a, 1)?, arg::<i64>(a, 2)?)),
        _ => return Err(format!("모르는 입구 {entry}")),
    })
}
