// ★생성 파일 — gen/axis_client.mts 가 원천(context/spec/protocol · areas/pub/behavior)에서 짓는다. 손으로 고치지 않는다.
// IR sha256 78a47ffdcb4bec7c · 영역 PUB 클라 상태기 Rust 판 — 같은 생성기의 TS 판과 한 뿌리(같은 입구 · 같은 경우 · 같은 라벨).
// 집행은 부르는 쪽 몫이다 — out(보낼 것) · fx(이 영역의 효과) · seams(다른 영역 입구로 — 받는 곳은 위가 정했다) · start(새로 걸 타이머). armed() 밖의 타이머는 멈춘다.
// 모형 자리(트랙 · 배정표 사본의 열쇠)는 문자열이다 — 실제 값을 넣는 법은 결합이 정한다(SDK:RULE-MOD-BINDING-VALUES).
#![allow(dead_code, unused_variables, unused_mut, unused_parens, non_camel_case_types, clippy::all)]

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Duplex {
    full,
    half,
}
impl Duplex {
    pub const ALL: &'static [Duplex] = &[Duplex::full, Duplex::half];
    pub fn as_str(self) -> &'static str {
        match self { Duplex::full => "full", Duplex::half => "half", }
    }
    pub fn parse(s: &str) -> Option<Duplex> {
        match s { "full" => Some(Duplex::full), "half" => Some(Duplex::half), _ => None }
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
pub enum PubAction {
    add,
    remove,
}
impl PubAction {
    pub const ALL: &'static [PubAction] = &[PubAction::add, PubAction::remove];
    pub fn as_str(self) -> &'static str {
        match self { PubAction::add => "add", PubAction::remove => "remove", }
    }
    pub fn parse(s: &str) -> Option<PubAction> {
        match s { "add" => Some(PubAction::add), "remove" => Some(PubAction::remove), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PubSt {
    IDLE,
    STAGED,
    REGISTERED,
    SENDING,
}
impl PubSt {
    pub const ALL: &'static [PubSt] = &[PubSt::IDLE, PubSt::STAGED, PubSt::REGISTERED, PubSt::SENDING];
    pub fn as_str(self) -> &'static str {
        match self { PubSt::IDLE => "IDLE", PubSt::STAGED => "STAGED", PubSt::REGISTERED => "REGISTERED", PubSt::SENDING => "SENDING", }
    }
    pub fn parse(s: &str) -> Option<PubSt> {
        match s { "IDLE" => Some(PubSt::IDLE), "STAGED" => Some(PubSt::STAGED), "REGISTERED" => Some(PubSt::REGISTERED), "SENDING" => Some(PubSt::SENDING), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PublishTracksAction {
    add,
    remove,
}
impl PublishTracksAction {
    pub const ALL: &'static [PublishTracksAction] = &[PublishTracksAction::add, PublishTracksAction::remove];
    pub fn as_str(self) -> &'static str {
        match self { PublishTracksAction::add => "add", PublishTracksAction::remove => "remove", }
    }
    pub fn parse(s: &str) -> Option<PublishTracksAction> {
        match s { "add" => Some(PublishTracksAction::add), "remove" => Some(PublishTracksAction::remove), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum PublishTracksDuplex {
    half,
    full,
}
impl PublishTracksDuplex {
    pub const ALL: &'static [PublishTracksDuplex] = &[PublishTracksDuplex::half, PublishTracksDuplex::full];
    pub fn as_str(self) -> &'static str {
        match self { PublishTracksDuplex::half => "half", PublishTracksDuplex::full => "full", }
    }
    pub fn parse(s: &str) -> Option<PublishTracksDuplex> {
        match s { "half" => Some(PublishTracksDuplex::half), "full" => Some(PublishTracksDuplex::full), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Fx {
    #[cfg_attr(feature = "serde", serde(rename = "app.duplex"))] app_duplex,
    #[cfg_attr(feature = "serde", serde(rename = "app.duplex_failed"))] app_duplex_failed,
    #[cfg_attr(feature = "serde", serde(rename = "app.publish_failed"))] app_publish_failed,
    #[cfg_attr(feature = "serde", serde(rename = "app.publishing"))] app_publishing,
    #[cfg_attr(feature = "serde", serde(rename = "app.revoked"))] app_revoked,
    #[cfg_attr(feature = "serde", serde(rename = "app.stopped"))] app_stopped,
    #[cfg_attr(feature = "serde", serde(rename = "track.attach"))] track_attach,
    #[cfg_attr(feature = "serde", serde(rename = "track.detach"))] track_detach,
    #[cfg_attr(feature = "serde", serde(rename = "transceiver.inactive"))] transceiver_inactive,
}
impl Fx {
    pub const ALL: &'static [Fx] = &[Fx::app_duplex, Fx::app_duplex_failed, Fx::app_publish_failed, Fx::app_publishing, Fx::app_revoked, Fx::app_stopped, Fx::track_attach, Fx::track_detach, Fx::transceiver_inactive];
    pub fn as_str(self) -> &'static str {
        match self { Fx::app_duplex => "app.duplex", Fx::app_duplex_failed => "app.duplex_failed", Fx::app_publish_failed => "app.publish_failed", Fx::app_publishing => "app.publishing", Fx::app_revoked => "app.revoked", Fx::app_stopped => "app.stopped", Fx::track_attach => "track.attach", Fx::track_detach => "track.detach", Fx::transceiver_inactive => "transceiver.inactive", }
    }
    pub fn parse(s: &str) -> Option<Fx> {
        match s { "app.duplex" => Some(Fx::app_duplex), "app.duplex_failed" => Some(Fx::app_duplex_failed), "app.publish_failed" => Some(Fx::app_publish_failed), "app.publishing" => Some(Fx::app_publishing), "app.revoked" => Some(Fx::app_revoked), "app.stopped" => Some(Fx::app_stopped), "track.attach" => Some(Fx::track_attach), "track.detach" => Some(Fx::track_detach), "transceiver.inactive" => Some(Fx::transceiver_inactive), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SeamFx {
    #[cfg_attr(feature = "serde", serde(rename = "link.pub_lost"))] link_pub_lost,
    #[cfg_attr(feature = "serde", serde(rename = "sdp.rebuild"))] sdp_rebuild,
}
impl SeamFx {
    pub const ALL: &'static [SeamFx] = &[SeamFx::link_pub_lost, SeamFx::sdp_rebuild];
    pub fn as_str(self) -> &'static str {
        match self { SeamFx::link_pub_lost => "link.pub_lost", SeamFx::sdp_rebuild => "sdp.rebuild", }
    }
    pub fn parse(s: &str) -> Option<SeamFx> {
        match s { "link.pub_lost" => Some(SeamFx::link_pub_lost), "sdp.rebuild" => Some(SeamFx::sdp_rebuild), _ => None }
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

#[cfg(feature = "serde")]
fn empty_none<'de, D: serde::Deserializer<'de>, T: serde::de::DeserializeOwned>(d: D) -> Result<Option<T>, D::Error> {
    let v = <serde_json::Value as serde::Deserialize>::deserialize(d)?;
    if v.is_null() || v.as_str() == Some("") { return Ok(None) }
    serde_json::from_value(v).map(Some).map_err(serde::de::Error::custom)
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PubResMsg {
    #[cfg_attr(feature = "serde", serde(default, deserialize_with = "empty_none"))]
    pub action: Option<PubAction>,
    pub code: i64,
    pub part: Part,
    pub pid: i64,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RevokedMsg {
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SetDuplexResMsg {
    pub code: i64,
    #[cfg_attr(feature = "serde", serde(default, deserialize_with = "empty_none"))]
    pub duplex: Option<Duplex>,
    pub noop: bool,
    pub part: Part,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct St {
    pub sfu: i64,
    pub room: i64,
    pub ps: PubSt,
    pub want: bool,
    pub half: bool,
    pub nego: bool,
    pub mv: bool,
    pub dset: bool,
    pub lost: bool,
    pub req: i64,
    pub rid: i64,
}
pub fn initial() -> St {
    St { sfu: 0, room: 0, ps: PubSt::IDLE, want: false, half: false, nego: false, mv: false, dset: false, lost: false, req: 0, rid: 0 }
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(untagged))]
pub enum Tx {
    PublishTracks { action: PublishTracksAction, #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))] duplex: Option<PublishTracksDuplex> },
    TrackSet { duplex: Duplex },
}
impl Tx {
    pub fn kind(&self) -> &'static str {
        match self {
            Tx::PublishTracks { .. } => "ws",
            Tx::TrackSet { .. } => "ws",
        }
    }
    pub fn op(&self) -> &'static str {
        match self {
            Tx::PublishTracks { .. } => "PUBLISH_TRACKS",
            Tx::TrackSet { .. } => "TRACK_SET",
        }
    }
    pub fn part(&self) -> &'static str {
        match self {
            Tx::PublishTracks { .. } => "req",
            Tx::TrackSet { .. } => "req",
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

pub const SEAMS: &[(SeamFx, &str, &[&str])] = &[(SeamFx::link_pub_lost, "LINK", &["CPubLost"]), (SeamFx::sdp_rebuild, "LINK", &["CRenego"])];
pub const REACTS: &[(&str, &[&str])] = &[("nego", &["LINK:pub.nego_ok", "LINK:pub.nego_fail"]), ("revoked", &["TRK:pub.revoked"]), ("reregister", &["LINK:pub.reregister_server", "SES:pub.reregister_all"]), ("floor_open", &["FLR:mic.open"]), ("floor_close", &["FLR:mic.close"]), ("resume_check", &["SES:pub.resume_check"]), ("drop_server", &["LINK:pub.drop_server"]), ("link_lost", &["LINK:pub.link_lost"]), ("room_gone", &["ROOM:pub.room_gone", "ROOM:pub.room_left", "ROOM:pub.room_down"]), ("move_out", &["AFF:pub.move_out"]), ("move_in", &["AFF:pub.move_in"]), ("no_room", &["AFF:pub.no_room"])];
pub const READS: &[(&str, &[&str])] = &[("on.gone", &["LINK.ls"]), ("move_out.here", &["AFF.pub", "AFF.want", "ROOM.sfu"]), ("move_in.gone", &["LINK.ls"])];

pub fn timer_ms(t: TimerName) -> Option<i64> {
    match t {}
}
#[allow(non_upper_case_globals)]
pub mod counts {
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

pub fn on(s: &St, gone: bool) -> Option<Step> {
    if !(s.ps == PubSt::IDLE) {
        return None;
    }
    if s.mv {
        return Some(done(s, St { want: true, ..s.clone() }, "PUB.C.IDLE.on_moving", vec![], vec![], vec![], vec![]));
    }
    if gone {
        return Some(done(s, St { want: false, ..s.clone() }, "PUB.C.IDLE.on_lost", vec![], vec![Fx::app_publish_failed], vec![], vec![]));
    }
    Some(done(s, St { ps: PubSt::STAGED, want: true, nego: true, ..s.clone() }, "PUB.C.IDLE.on", vec![], vec![], vec![Seam { fx: SeamFx::sdp_rebuild, to: "LINK", at: "sameServer" }], vec![]))
}

pub fn nego(s: &St, ok: bool) -> Option<Step> {
    if !(s.ps == PubSt::STAGED && s.nego) {
        return None;
    }
    if ok && !s.want {
        return Some(done(s, St { ps: PubSt::IDLE, nego: false, ..s.clone() }, "PUB.C.STAGED.nego_ok_unwanted", vec![], vec![], vec![], vec![]));
    }
    if ok {
        return Some(done(s, St { nego: false, rid: s.rid + 1, req: s.rid + 1, ..s.clone() }, "PUB.C.STAGED.nego_ok", vec![Tx::PublishTracks { action: PublishTracksAction::add, duplex: Some(if s.half { PublishTracksDuplex::half } else { PublishTracksDuplex::full }) }], vec![], vec![], vec![]));
    }
    Some(done(s, St { ps: PubSt::IDLE, nego: false, want: false, ..s.clone() }, "PUB.C.STAGED.nego_fail", vec![], vec![Fx::app_publish_failed], vec![], vec![]))
}

pub fn pub_res(s: &St, m: &PubResMsg) -> Step {
    if s.ps == PubSt::IDLE && m.part == Part::res && m.action == Some(PubAction::add) && m.pid == s.req {
        return done(s, s.clone(), "PUB.C.IDLE.pub_ok_late", vec![Tx::PublishTracks { action: PublishTracksAction::remove, duplex: None }], vec![], vec![], vec![]);
    }
    if s.ps == PubSt::STAGED && s.nego && m.part == Part::res && m.action == Some(PubAction::add) && m.pid == s.req {
        return done(s, s.clone(), "PUB.C.STAGED.pub_ok_late", vec![Tx::PublishTracks { action: PublishTracksAction::remove, duplex: None }], vec![], vec![], vec![]);
    }
    if s.ps != PubSt::STAGED || s.nego || m.part == Part::res && m.action == Some(PubAction::remove) || m.code == 3005 || m.pid != s.req {
        return done(s, s.clone(), "PUB.C.any.pub_res_other", vec![], vec![], vec![], vec![]);
    }
    if m.part == Part::res && !s.want {
        return done(s, St { ps: PubSt::IDLE, ..s.clone() }, "PUB.C.STAGED.pub_ok_unwanted", vec![Tx::PublishTracks { action: PublishTracksAction::remove, duplex: None }], vec![], vec![], vec![]);
    }
    if m.part == Part::res {
        return done(s, St { ps: PubSt::REGISTERED, ..s.clone() }, "PUB.C.STAGED.pub_ok", vec![], vec![], vec![], vec![]);
    }
    done(s, St { ps: PubSt::IDLE, want: false, ..s.clone() }, "PUB.C.STAGED.pub_fail", vec![], vec![Fx::app_publish_failed], vec![], vec![])
}

pub fn attach(s: &St, ok: bool) -> Option<Step> {
    if !(s.ps == PubSt::REGISTERED) {
        return None;
    }
    if ok && s.half {
        return Some(done(s, s.clone(), "PUB.C.REGISTERED.attach_ok_half", vec![], vec![Fx::app_publishing], vec![], vec![]));
    }
    if ok {
        return Some(done(s, St { ps: PubSt::SENDING, ..s.clone() }, "PUB.C.REGISTERED.attach_ok", vec![], vec![Fx::track_attach, Fx::app_publishing], vec![], vec![]));
    }
    Some(done(s, St { ps: PubSt::IDLE, want: false, ..s.clone() }, "PUB.C.REGISTERED.attach_fail", vec![Tx::PublishTracks { action: PublishTracksAction::remove, duplex: None }], vec![Fx::app_publish_failed], vec![], vec![]))
}

pub fn off(s: &St) -> Step {
    if s.ps == PubSt::SENDING {
        return done(s, St { ps: PubSt::IDLE, want: false, ..s.clone() }, "PUB.C.SENDING.off", vec![Tx::PublishTracks { action: PublishTracksAction::remove, duplex: None }], vec![Fx::track_detach], vec![], vec![]);
    }
    if s.ps == PubSt::REGISTERED {
        return done(s, St { ps: PubSt::IDLE, want: false, ..s.clone() }, "PUB.C.REGISTERED.off", vec![Tx::PublishTracks { action: PublishTracksAction::remove, duplex: None }], vec![], vec![], vec![]);
    }
    if s.ps == PubSt::STAGED {
        return done(s, St { want: false, ..s.clone() }, "PUB.C.STAGED.off", vec![], vec![], vec![], vec![]);
    }
    done(s, St { want: false, ..s.clone() }, "PUB.C.IDLE.off", vec![], vec![], vec![], vec![])
}

pub fn revoked(s: &St, m: &RevokedMsg) -> Step {
    if s.ps == PubSt::SENDING {
        return done(s, St { ps: PubSt::IDLE, want: false, ..s.clone() }, "PUB.C.SENDING.revoked", vec![], vec![Fx::track_detach, Fx::transceiver_inactive, Fx::app_revoked], vec![], vec![]);
    }
    if s.ps == PubSt::REGISTERED {
        return done(s, St { ps: PubSt::IDLE, want: false, ..s.clone() }, "PUB.C.REGISTERED.revoked", vec![], vec![Fx::track_detach, Fx::transceiver_inactive, Fx::app_revoked], vec![], vec![]);
    }
    done(s, s.clone(), "PUB.C.any.revoked_other", vec![], vec![], vec![], vec![])
}

pub fn reregister(s: &St) -> Step {
    if s.mv {
        return done(s, s.clone(), "PUB.C.any.reregister_moving", vec![], vec![], vec![], vec![]);
    }
    if s.want {
        return done(s, St { ps: PubSt::STAGED, nego: true, ..s.clone() }, "PUB.C.any.reregister", vec![], vec![], vec![Seam { fx: SeamFx::sdp_rebuild, to: "LINK", at: "sameServer" }], vec![]);
    }
    done(s, St { ps: PubSt::IDLE, nego: false, ..s.clone() }, "PUB.C.any.reregister_off", vec![], vec![], vec![], vec![])
}

pub fn floor_open(s: &St) -> Step {
    if s.half && s.ps == PubSt::REGISTERED {
        return done(s, St { ps: PubSt::SENDING, ..s.clone() }, "PUB.C.REGISTERED.floor_open", vec![], vec![Fx::track_attach], vec![], vec![]);
    }
    done(s, s.clone(), "PUB.C.any.floor_open_other", vec![], vec![], vec![], vec![])
}

pub fn floor_close(s: &St) -> Step {
    if s.half && s.ps == PubSt::SENDING {
        return done(s, St { ps: PubSt::REGISTERED, ..s.clone() }, "PUB.C.SENDING.floor_close", vec![], vec![Fx::track_detach], vec![], vec![]);
    }
    done(s, s.clone(), "PUB.C.any.floor_close_other", vec![], vec![], vec![], vec![])
}

pub fn resume_check(s: &St, listed: bool, shalf: bool) -> Step {
    if s.lost && (s.ps == PubSt::REGISTERED || s.ps == PubSt::SENDING) && !listed {
        return done(s, St { lost: false, ps: PubSt::IDLE, nego: false, want: false, ..s.clone() }, "PUB.C.any.resume_lost_drop", vec![], vec![Fx::track_detach, Fx::app_stopped], vec![], vec![]);
    }
    if s.lost && !s.dset && (s.ps == PubSt::REGISTERED || s.ps == PubSt::SENDING) {
        return done(s, St { lost: false, half: shalf, ps: if shalf { PubSt::REGISTERED } else { s.ps }, ..s.clone() }, "PUB.C.any.resume_lost_keep", vec![], vec![Fx::track_detach, Fx::app_duplex], vec![], vec![]);
    }
    if (s.ps == PubSt::REGISTERED || s.ps == PubSt::SENDING) && !listed {
        return done(s, s.clone(), "PUB.C.any.resume_unlisted", vec![], vec![], vec![Seam { fx: SeamFx::link_pub_lost, to: "LINK", at: "sameServer" }], vec![]);
    }
    if (s.ps == PubSt::REGISTERED || s.ps == PubSt::SENDING) && shalf && !s.half {
        return done(s, St { half: true, ps: PubSt::REGISTERED, ..s.clone() }, "PUB.C.any.resume_half", vec![], vec![Fx::track_detach, Fx::app_duplex], vec![], vec![]);
    }
    if (s.ps == PubSt::REGISTERED || s.ps == PubSt::SENDING) && !shalf && s.half {
        return done(s, St { half: false, ps: PubSt::SENDING, ..s.clone() }, "PUB.C.any.resume_full", vec![], vec![Fx::track_attach, Fx::app_duplex], vec![], vec![]);
    }
    if s.ps == PubSt::STAGED && !s.nego {
        return done(s, s.clone(), "PUB.C.STAGED.resume_pending", vec![], vec![], vec![], vec![]);
    }
    if (s.ps == PubSt::IDLE || s.ps == PubSt::STAGED && s.nego) && listed {
        return done(s, s.clone(), "PUB.C.any.resume_orphan", vec![Tx::PublishTracks { action: PublishTracksAction::remove, duplex: None }], vec![], vec![], vec![]);
    }
    done(s, s.clone(), "PUB.C.any.resume_listed", vec![], vec![], vec![], vec![])
}

pub fn drop_server(s: &St, waiting: bool) -> Step {
    if s.ps == PubSt::STAGED && waiting {
        return done(s, St { ps: PubSt::IDLE, nego: false, want: false, ..s.clone() }, "PUB.C.STAGED.drop_server", vec![], vec![Fx::app_publish_failed], vec![], vec![]);
    }
    if s.lost && !s.half {
        return done(s, St { ps: PubSt::IDLE, nego: false, lost: false, want: false, ..s.clone() }, "PUB.C.any.drop_server_lost", vec![], vec![Fx::track_detach, Fx::app_stopped], vec![], vec![]);
    }
    done(s, St { ps: PubSt::IDLE, nego: false, ..s.clone() }, "PUB.C.any.drop_server", vec![], vec![], vec![], vec![])
}

pub fn link_lost(s: &St) -> Step {
    if s.mv {
        return done(s, s.clone(), "PUB.C.any.link_lost_moving", vec![], vec![], vec![], vec![]);
    }
    if s.ps == PubSt::REGISTERED || s.ps == PubSt::SENDING {
        return done(s, St { ps: PubSt::IDLE, want: false, lost: false, ..s.clone() }, "PUB.C.any.link_lost", vec![Tx::PublishTracks { action: PublishTracksAction::remove, duplex: None }], vec![Fx::track_detach, Fx::app_publish_failed], vec![], vec![]);
    }
    if s.ps == PubSt::STAGED && !s.nego {
        return done(s, St { want: false, ..s.clone() }, "PUB.C.STAGED.link_lost_sent", vec![], vec![Fx::app_publish_failed], vec![], vec![]);
    }
    if s.ps == PubSt::STAGED {
        return done(s, St { ps: PubSt::IDLE, nego: false, want: false, ..s.clone() }, "PUB.C.STAGED.link_lost", vec![], vec![Fx::app_publish_failed], vec![], vec![]);
    }
    done(s, St { want: false, ..s.clone() }, "PUB.C.IDLE.link_lost", vec![], vec![], vec![], vec![])
}

pub fn room_gone(s: &St, self_: bool, again: bool) -> Step {
    if again && !s.half && (s.ps == PubSt::REGISTERED || s.ps == PubSt::SENDING) {
        return done(s, St { ps: PubSt::IDLE, nego: false, lost: false, ..s.clone() }, "PUB.C.any.room_down", vec![], vec![Fx::track_detach], vec![], vec![]);
    }
    if again && !s.half && s.ps == PubSt::STAGED {
        return done(s, St { ps: PubSt::IDLE, nego: false, want: false, ..s.clone() }, "PUB.C.STAGED.room_down", vec![], vec![Fx::app_publish_failed], vec![], vec![]);
    }
    if self_ && s.dset && (s.ps == PubSt::REGISTERED || s.ps == PubSt::SENDING) {
        return done(s, St { lost: true, ..s.clone() }, "PUB.C.any.room_gone_pending", vec![], vec![], vec![], vec![]);
    }
    if !self_ && s.dset && (s.ps == PubSt::REGISTERED || s.ps == PubSt::SENDING) {
        return done(s, St { lost: true, ..s.clone() }, "PUB.C.any.room_gone_kicked_pending", vec![], vec![], vec![], vec![]);
    }
    if !s.half && (s.ps == PubSt::REGISTERED || s.ps == PubSt::SENDING) {
        return done(s, St { ps: PubSt::IDLE, nego: false, lost: false, want: false, ..s.clone() }, "PUB.C.any.room_gone", vec![], vec![Fx::track_detach, Fx::app_stopped], vec![], vec![]);
    }
    if !s.half && s.ps == PubSt::STAGED {
        return done(s, St { ps: PubSt::IDLE, nego: false, want: false, ..s.clone() }, "PUB.C.STAGED.room_gone", vec![], vec![Fx::app_publish_failed], vec![], vec![]);
    }
    if !s.half && s.ps == PubSt::IDLE && s.want && !s.mv {
        return done(s, St { want: false, lost: false, ..s.clone() }, "PUB.C.IDLE.room_gone", vec![], vec![], vec![], vec![]);
    }
    done(s, St { lost: false, ..s.clone() }, "PUB.C.any.room_gone_other", vec![], vec![], vec![], vec![])
}

pub fn move_out(s: &St, here: bool) -> Step {
    if !here {
        return done(s, s.clone(), "PUB.C.any.move_out_other", vec![], vec![], vec![], vec![]);
    }
    if s.ps == PubSt::SENDING {
        return done(s, St { ps: PubSt::IDLE, mv: true, ..s.clone() }, "PUB.C.SENDING.move_out", vec![Tx::PublishTracks { action: PublishTracksAction::remove, duplex: None }], vec![Fx::track_detach], vec![], vec![]);
    }
    if s.ps == PubSt::REGISTERED {
        return done(s, St { ps: PubSt::IDLE, mv: true, ..s.clone() }, "PUB.C.REGISTERED.move_out", vec![Tx::PublishTracks { action: PublishTracksAction::remove, duplex: None }], vec![], vec![], vec![]);
    }
    if s.ps == PubSt::STAGED && !s.nego {
        return done(s, St { ps: PubSt::IDLE, mv: true, ..s.clone() }, "PUB.C.STAGED.move_out_sent", vec![], vec![], vec![], vec![]);
    }
    if s.ps == PubSt::STAGED {
        return done(s, St { ps: PubSt::IDLE, nego: false, mv: true, ..s.clone() }, "PUB.C.STAGED.move_out_nego", vec![], vec![], vec![], vec![]);
    }
    done(s, St { mv: s.want, ..s.clone() }, "PUB.C.IDLE.move_out", vec![], vec![], vec![], vec![])
}

pub fn move_in(s: &St, gone: bool) -> Step {
    if s.mv && s.want && gone {
        return done(s, St { mv: false, want: false, ..s.clone() }, "PUB.C.any.move_in_lost", vec![], vec![Fx::app_publish_failed], vec![], vec![]);
    }
    if s.mv && s.want {
        return done(s, St { mv: false, ps: PubSt::STAGED, nego: true, ..s.clone() }, "PUB.C.any.move_in", vec![], vec![], vec![Seam { fx: SeamFx::sdp_rebuild, to: "LINK", at: "sameServer" }], vec![]);
    }
    if s.mv {
        return done(s, St { mv: false, ..s.clone() }, "PUB.C.any.move_in_off", vec![], vec![], vec![], vec![]);
    }
    done(s, s.clone(), "PUB.C.any.move_in_other", vec![], vec![], vec![], vec![])
}

pub fn no_room(s: &St) -> Step {
    if s.half || s.lost {
        return done(s, s.clone(), "PUB.C.any.no_room_other", vec![], vec![], vec![], vec![]);
    }
    if s.ps == PubSt::SENDING {
        return done(s, St { ps: PubSt::IDLE, want: false, ..s.clone() }, "PUB.C.SENDING.no_room", vec![Tx::PublishTracks { action: PublishTracksAction::remove, duplex: None }], vec![Fx::track_detach, Fx::app_stopped], vec![], vec![]);
    }
    if s.ps == PubSt::REGISTERED {
        return done(s, St { ps: PubSt::IDLE, want: false, ..s.clone() }, "PUB.C.REGISTERED.no_room", vec![Tx::PublishTracks { action: PublishTracksAction::remove, duplex: None }], vec![Fx::app_stopped], vec![], vec![]);
    }
    if s.ps == PubSt::STAGED && !s.nego {
        return done(s, St { want: false, ..s.clone() }, "PUB.C.STAGED.no_room_sent", vec![], vec![Fx::app_publish_failed], vec![], vec![]);
    }
    if s.ps == PubSt::STAGED {
        return done(s, St { ps: PubSt::IDLE, nego: false, want: false, ..s.clone() }, "PUB.C.STAGED.no_room", vec![], vec![Fx::app_publish_failed], vec![], vec![]);
    }
    if s.want {
        return done(s, St { mv: false, want: false, ..s.clone() }, "PUB.C.IDLE.no_room", vec![], vec![Fx::app_stopped], vec![], vec![]);
    }
    done(s, St { mv: false, ..s.clone() }, "PUB.C.IDLE.no_room_off", vec![], vec![], vec![], vec![])
}

pub fn req_expired(s: &St) -> Option<Step> {
    if !(s.ps == PubSt::STAGED && !s.nego || s.dset) {
        return None;
    }
    if s.ps == PubSt::STAGED && !s.nego {
        return Some(done(s, St { ps: PubSt::IDLE, req: 0, want: false, ..s.clone() }, "PUB.C.STAGED.expired", vec![], vec![Fx::app_publish_failed], vec![], vec![]));
    }
    if s.lost {
        return Some(done(s, St { dset: false, ..s.clone() }, "PUB.C.any.expired_lost", vec![], vec![Fx::app_duplex_failed], vec![], vec![]));
    }
    Some(done(s, St { dset: false, lost: false, ..s.clone() }, "PUB.C.any.expired_set", vec![], vec![Fx::app_duplex_failed], vec![], vec![]))
}

pub fn set_duplex(s: &St, d: Duplex) -> Option<Step> {
    if !((s.ps == PubSt::REGISTERED || s.ps == PubSt::SENDING) && !s.dset && !s.lost) {
        return None;
    }
    Some(done(s, St { dset: true, ..s.clone() }, "PUB.C.any.set_duplex", vec![Tx::TrackSet { duplex: d }], vec![], vec![], vec![]))
}

pub fn set_duplex_res(s: &St, m: &SetDuplexResMsg) -> Step {
    if !s.dset {
        return done(s, s.clone(), "PUB.C.any.set_res_other", vec![], vec![], vec![], vec![]);
    }
    if s.ps != PubSt::REGISTERED && s.ps != PubSt::SENDING {
        return done(s, St { dset: false, lost: false, ..s.clone() }, "PUB.C.any.set_res_gone", vec![], vec![Fx::app_duplex_failed], vec![], vec![]);
    }
    if s.lost && (m.part == Part::res && m.duplex == Some(Duplex::full) || m.part != Part::res && (!s.half || m.code == 3005)) {
        return done(s, St { dset: false, lost: false, ps: PubSt::IDLE, nego: false, want: false, ..s.clone() }, "PUB.C.any.set_lost_drop", vec![], vec![Fx::track_detach, Fx::app_duplex_failed, Fx::app_stopped], vec![], vec![]);
    }
    if m.part != Part::res {
        return done(s, St { dset: false, lost: false, ..s.clone() }, "PUB.C.any.set_fail", vec![], vec![Fx::app_duplex_failed], vec![], vec![]);
    }
    if m.noop && (m.duplex == Some(Duplex::half)) == s.half {
        return done(s, St { dset: false, lost: false, ..s.clone() }, "PUB.C.any.set_noop", vec![], vec![Fx::app_duplex], vec![], vec![]);
    }
    if m.duplex == Some(Duplex::half) && s.ps == PubSt::SENDING {
        return done(s, St { dset: false, lost: false, half: true, ps: PubSt::REGISTERED, ..s.clone() }, "PUB.C.SENDING.set_half", vec![], vec![Fx::track_detach, Fx::app_duplex], vec![], vec![]);
    }
    if m.duplex == Some(Duplex::half) && s.ps == PubSt::REGISTERED {
        return done(s, St { dset: false, lost: false, half: true, ..s.clone() }, "PUB.C.REGISTERED.set_half", vec![], vec![Fx::app_duplex], vec![], vec![]);
    }
    if s.half && s.ps == PubSt::REGISTERED {
        return done(s, St { dset: false, lost: false, half: false, ps: PubSt::SENDING, ..s.clone() }, "PUB.C.REGISTERED.set_full", vec![], vec![Fx::track_attach, Fx::app_duplex], vec![], vec![]);
    }
    done(s, St { dset: false, lost: false, half: false, ..s.clone() }, "PUB.C.any.set_full", vec![], vec![Fx::app_duplex], vec![], vec![])
}

#[cfg(feature = "serde")]
pub fn call_json(entry: &str, s: &St, a: &[serde_json::Value]) -> Result<Option<Step>, String> {
    fn arg<T: serde::de::DeserializeOwned>(a: &[serde_json::Value], i: usize) -> Result<T, String> {
        serde_json::from_value(a.get(i).cloned().unwrap_or(serde_json::Value::Null)).map_err(|e| format!("인자 {i}: {e}"))
    }
    Ok(match entry {
        "on" => on(s, arg::<bool>(a, 0)?),
        "nego" => nego(s, arg::<bool>(a, 0)?),
        "pubRes" => Some(pub_res(s, &arg::<PubResMsg>(a, 0)?)),
        "attach" => attach(s, arg::<bool>(a, 0)?),
        "off" => Some(off(s)),
        "revoked" => Some(revoked(s, &arg::<RevokedMsg>(a, 0)?)),
        "reregister" => Some(reregister(s)),
        "floorOpen" => Some(floor_open(s)),
        "floorClose" => Some(floor_close(s)),
        "resumeCheck" => Some(resume_check(s, arg::<bool>(a, 0)?, arg::<bool>(a, 1)?)),
        "dropServer" => Some(drop_server(s, arg::<bool>(a, 0)?)),
        "linkLost" => Some(link_lost(s)),
        "roomGone" => Some(room_gone(s, arg::<bool>(a, 0)?, arg::<bool>(a, 1)?)),
        "moveOut" => Some(move_out(s, arg::<bool>(a, 0)?)),
        "moveIn" => Some(move_in(s, arg::<bool>(a, 0)?)),
        "noRoom" => Some(no_room(s)),
        "reqExpired" => req_expired(s),
        "setDuplex" => set_duplex(s, arg::<Duplex>(a, 0)?),
        "setDuplexRes" => Some(set_duplex_res(s, &arg::<SetDuplexResMsg>(a, 0)?)),
        _ => return Err(format!("모르는 입구 {entry}")),
    })
}
