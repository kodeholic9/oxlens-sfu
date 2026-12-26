// ★생성 파일 — gen/axis_client.mts 가 원천(context/spec/protocol · areas/trk/behavior)에서 짓는다. 손으로 고치지 않는다.
// IR sha256 2c39050d96962cc8 · 영역 TRK 클라 상태기 Rust 판 — 같은 생성기의 TS 판과 한 뿌리(같은 입구 · 같은 경우 · 같은 라벨).
// 집행은 부르는 쪽 몫이다 — out(보낼 것) · fx(이 영역의 효과) · seams(다른 영역 입구로 — 받는 곳은 위가 정했다) · start(새로 걸 타이머). armed() 밖의 타이머는 멈춘다.
// 모형 자리(트랙 · 배정표 사본의 열쇠)는 문자열이다 — 실제 값을 넣는 법은 결합이 정한다(SDK:RULE-MOD-BINDING-VALUES).
#![allow(dead_code, unused_variables, unused_mut, unused_parens, non_camel_case_types, clippy::all)]

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum AffWait {
    NONE,
    SELECT,
    DESELECT,
    JOIN,
}
impl AffWait {
    pub const ALL: &'static [AffWait] = &[AffWait::NONE, AffWait::SELECT, AffWait::DESELECT, AffWait::JOIN];
    pub fn as_str(self) -> &'static str {
        match self { AffWait::NONE => "NONE", AffWait::SELECT => "SELECT", AffWait::DESELECT => "DESELECT", AffWait::JOIN => "JOIN", }
    }
    pub fn parse(s: &str) -> Option<AffWait> {
        match s { "NONE" => Some(AffWait::NONE), "SELECT" => Some(AffWait::SELECT), "DESELECT" => Some(AffWait::DESELECT), "JOIN" => Some(AffWait::JOIN), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Layer {
    NONE,
    ACTIVE,
    RESTING,
}
impl Layer {
    pub const ALL: &'static [Layer] = &[Layer::NONE, Layer::ACTIVE, Layer::RESTING];
    pub fn as_str(self) -> &'static str {
        match self { Layer::NONE => "NONE", Layer::ACTIVE => "ACTIVE", Layer::RESTING => "RESTING", }
    }
    pub fn parse(s: &str) -> Option<Layer> {
        match s { "NONE" => Some(Layer::NONE), "ACTIVE" => Some(Layer::ACTIVE), "RESTING" => Some(Layer::RESTING), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TrackAction {
    add,
    remove,
}
impl TrackAction {
    pub const ALL: &'static [TrackAction] = &[TrackAction::add, TrackAction::remove];
    pub fn as_str(self) -> &'static str {
        match self { TrackAction::add => "add", TrackAction::remove => "remove", }
    }
    pub fn parse(s: &str) -> Option<TrackAction> {
        match s { "add" => Some(TrackAction::add), "remove" => Some(TrackAction::remove), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TrackEventMsgT {
    TRACK_EVENT,
    TRACK_STATE,
}
impl TrackEventMsgT {
    pub const ALL: &'static [TrackEventMsgT] = &[TrackEventMsgT::TRACK_EVENT, TrackEventMsgT::TRACK_STATE];
    pub fn as_str(self) -> &'static str {
        match self { TrackEventMsgT::TRACK_EVENT => "TRACK_EVENT", TrackEventMsgT::TRACK_STATE => "TRACK_STATE", }
    }
    pub fn parse(s: &str) -> Option<TrackEventMsgT> {
        match s { "TRACK_EVENT" => Some(TrackEventMsgT::TRACK_EVENT), "TRACK_STATE" => Some(TrackEventMsgT::TRACK_STATE), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Fx {
    #[cfg_attr(feature = "serde", serde(rename = "app.track_state"))] app_track_state,
    #[cfg_attr(feature = "serde", serde(rename = "app.tracks"))] app_tracks,
}
impl Fx {
    pub const ALL: &'static [Fx] = &[Fx::app_track_state, Fx::app_tracks];
    pub fn as_str(self) -> &'static str {
        match self { Fx::app_track_state => "app.track_state", Fx::app_tracks => "app.tracks", }
    }
    pub fn parse(s: &str) -> Option<Fx> {
        match s { "app.track_state" => Some(Fx::app_track_state), "app.tracks" => Some(Fx::app_tracks), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SeamFx {
    #[cfg_attr(feature = "serde", serde(rename = "pub.revoked"))] pub_revoked,
}
impl SeamFx {
    pub const ALL: &'static [SeamFx] = &[SeamFx::pub_revoked];
    pub fn as_str(self) -> &'static str {
        match self { SeamFx::pub_revoked => "pub.revoked", }
    }
    pub fn parse(s: &str) -> Option<SeamFx> {
        match s { "pub.revoked" => Some(SeamFx::pub_revoked), _ => None }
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
pub struct TrackEventMsgTracks {
    pub active: bool,
    pub muted: bool,
    pub track_id: String,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TrackEventMsg {
    pub action: TrackAction,
    pub t: TrackEventMsgT,
    pub tracks: TrackEventMsgTracks,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct TrackStateMsg {
    pub muted: bool,
    pub t: TrackEventMsgT,
    pub track_id: String,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct St {
    pub lay: Rec<Layer>,
    pub muted: Rec<bool>,
}
pub fn initial() -> St {
    St { lay: rec(&[("A", Layer::NONE), ("B", Layer::NONE), ("S", Layer::ACTIVE)]), muted: rec(&[("A", false), ("B", false), ("S", false)]) }
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(untagged))]
pub enum Tx {}
impl Tx {
    pub fn kind(&self) -> &'static str {
        match *self {}
    }
    pub fn op(&self) -> &'static str {
        match *self {}
    }
    pub fn part(&self) -> &'static str {
        match *self {}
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

pub const SEAMS: &[(SeamFx, &str, &[&str])] = &[(SeamFx::pub_revoked, "PUB", &["CRevoked"])];
pub const REACTS: &[(&str, &[&str])] = &[("track_event", &["ROOM:trk.delta"]), ("track_state", &["ROOM:trk.delta"]), ("snapshot", &["ROOM:trk.snapshot"]), ("store_drop", &["ROOM:store.drop"])];
pub const READS: &[(&str, &[&str])] = &[("track_event.here", &["AFF.pub"]), ("track_event.moving", &["AFF.wait"])];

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

pub fn track_event(s: &St, m: &TrackEventMsg, mine: bool, here: bool, moving: bool) -> Option<Step> {
    if !(m.t == TrackEventMsgT::TRACK_EVENT) {
        return None;
    }
    if mine && m.action == TrackAction::remove && here && !moving {
        return Some(done(s, s.clone(), "TRK.C.any.mine_removed", vec![], vec![], vec![Seam { fx: SeamFx::pub_revoked, to: "PUB", at: "sameRoom" }], vec![]));
    }
    if mine && m.action == TrackAction::remove {
        return Some(done(s, s.clone(), "TRK.C.any.mine_moved", vec![], vec![], vec![], vec![]));
    }
    if mine {
        return Some(done(s, s.clone(), "TRK.C.any.mine_other", vec![], vec![], vec![], vec![]));
    }
    if m.action == TrackAction::remove {
        return Some(done(s, St { lay: { let mut r = s.lay.clone(); r.insert(m.tracks.track_id.clone(), Layer::NONE); r }, muted: { let mut r = s.muted.clone(); r.insert(m.tracks.track_id.clone(), false); r }, ..s.clone() }, "TRK.C.any.remove", vec![], vec![Fx::app_tracks], vec![], vec![]));
    }
    Some(done(s, St { lay: { let mut r = s.lay.clone(); r.insert(m.tracks.track_id.clone(), if m.tracks.active { Layer::ACTIVE } else { Layer::RESTING }); r }, muted: { let mut r = s.muted.clone(); r.insert(m.tracks.track_id.clone(), m.tracks.muted); r }, ..s.clone() }, "TRK.C.any.track_event", vec![], vec![Fx::app_tracks], vec![], vec![]))
}

pub fn track_state(s: &St, m: &TrackStateMsg) -> Option<Step> {
    if !(m.t == TrackEventMsgT::TRACK_STATE) {
        return None;
    }
    Some(done(s, St { muted: { let mut r = s.muted.clone(); r.insert(m.track_id.clone(), m.muted); r }, ..s.clone() }, "TRK.C.any.track_state", vec![], vec![Fx::app_track_state], vec![], vec![]))
}

pub fn snapshot(s: &St, s_lay: &Rec<Layer>, s_muted: &Rec<bool>) -> Step {
    if *s_lay != s.lay || *s_muted != s.muted {
        return done(s, St { lay: s_lay.clone(), muted: s_muted.clone(), ..s.clone() }, "TRK.C.any.snapshot", vec![], vec![Fx::app_tracks], vec![], vec![]);
    }
    done(s, s.clone(), "TRK.C.any.snapshot_same", vec![], vec![], vec![], vec![])
}

pub fn store_drop(s: &St) -> Step {
    done(s, St { lay: rec(&[("A", Layer::NONE), ("B", Layer::NONE), ("S", Layer::NONE)]), muted: rec(&[("A", false), ("B", false), ("S", false)]), ..s.clone() }, "TRK.C.any.store_drop", vec![], vec![Fx::app_tracks], vec![], vec![])
}

#[cfg(feature = "serde")]
pub fn call_json(entry: &str, s: &St, a: &[serde_json::Value]) -> Result<Option<Step>, String> {
    fn arg<T: serde::de::DeserializeOwned>(a: &[serde_json::Value], i: usize) -> Result<T, String> {
        serde_json::from_value(a.get(i).cloned().unwrap_or(serde_json::Value::Null)).map_err(|e| format!("인자 {i}: {e}"))
    }
    Ok(match entry {
        "trackEvent" => track_event(s, &arg::<TrackEventMsg>(a, 0)?, arg::<bool>(a, 1)?, arg::<bool>(a, 2)?, arg::<bool>(a, 3)?),
        "trackState" => track_state(s, &arg::<TrackStateMsg>(a, 0)?),
        "snapshot" => Some(snapshot(s, &arg::<Rec<Layer>>(a, 0)?, &arg::<Rec<bool>>(a, 1)?)),
        "storeDrop" => Some(store_drop(s)),
        _ => return Err(format!("모르는 입구 {entry}")),
    })
}
