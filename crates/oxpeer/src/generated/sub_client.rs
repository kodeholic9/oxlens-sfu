// ★생성 파일 — gen/axis_client.mts 가 원천(context/spec/protocol · areas/sub/behavior)에서 짓는다. 손으로 고치지 않는다.
// IR sha256 7bc8100f7a883a54 · 영역 SUB 클라 상태기 Rust 판 — 같은 생성기의 TS 판과 한 뿌리(같은 입구 · 같은 경우 · 같은 라벨).
// 집행은 부르는 쪽 몫이다 — out(보낼 것) · fx(이 영역의 효과) · seams(다른 영역 입구로 — 받는 곳은 위가 정했다) · start(새로 걸 타이머). armed() 밖의 타이머는 멈춘다.
// 모형 자리(트랙 · 배정표 사본의 열쇠)는 문자열이다 — 실제 값을 넣는 법은 결합이 정한다(SDK:RULE-MOD-BINDING-VALUES).
#![allow(dead_code, unused_variables, unused_mut, unused_parens, non_camel_case_types, clippy::all)]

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
pub enum SubReady {
    NONE,
    WANT,
    SENT,
    OK,
}
impl SubReady {
    pub const ALL: &'static [SubReady] = &[SubReady::NONE, SubReady::WANT, SubReady::SENT, SubReady::OK];
    pub fn as_str(self) -> &'static str {
        match self { SubReady::NONE => "NONE", SubReady::WANT => "WANT", SubReady::SENT => "SENT", SubReady::OK => "OK", }
    }
    pub fn parse(s: &str) -> Option<SubReady> {
        match s { "NONE" => Some(SubReady::NONE), "WANT" => Some(SubReady::WANT), "SENT" => Some(SubReady::SENT), "OK" => Some(SubReady::OK), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Fx {
    #[cfg_attr(feature = "serde", serde(rename = "app.bug"))] app_bug,
}
impl Fx {
    pub const ALL: &'static [Fx] = &[Fx::app_bug];
    pub fn as_str(self) -> &'static str {
        match self { Fx::app_bug => "app.bug", }
    }
    pub fn parse(s: &str) -> Option<Fx> {
        match s { "app.bug" => Some(Fx::app_bug), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SeamFx {
    #[cfg_attr(feature = "serde", serde(rename = "sdp.rebuild"))] sdp_rebuild,
}
impl SeamFx {
    pub const ALL: &'static [SeamFx] = &[SeamFx::sdp_rebuild];
    pub fn as_str(self) -> &'static str {
        match self { SeamFx::sdp_rebuild => "sdp.rebuild", }
    }
    pub fn parse(s: &str) -> Option<SeamFx> {
        match s { "sdp.rebuild" => Some(SeamFx::sdp_rebuild), _ => None }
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
pub struct ReadyResMsg {
    pub part: Part,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct St {
    pub ready: SubReady,
}
pub fn initial() -> St {
    St { ready: SubReady::NONE }
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(untagged))]
pub enum Tx {
    Ready,
    SubscribeLayer,
}
impl Tx {
    pub fn kind(&self) -> &'static str {
        match self {
            Tx::Ready => "ws",
            Tx::SubscribeLayer => "ws",
        }
    }
    pub fn op(&self) -> &'static str {
        match self {
            Tx::Ready => "READY",
            Tx::SubscribeLayer => "SUBSCRIBE_LAYER",
        }
    }
    pub fn part(&self) -> &'static str {
        match self {
            Tx::Ready => "req",
            Tx::SubscribeLayer => "req",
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

pub const SEAMS: &[(SeamFx, &str, &[&str])] = &[(SeamFx::sdp_rebuild, "LINK", &["CRenego"])];
pub const REACTS: &[(&str, &[&str])] = &[("ready", &["ROOM:ready.tracks"]), ("nego_ok", &["LINK:sub.nego_ok"]), ("nego_fail", &["LINK:sub.nego_fail"]), ("table_changed", &["LINK:sub.table_changed"]), ("table_rebound", &["LINK:sub.table_rebound"]), ("drop_room", &["ROOM:sub.drop"])];
pub const READS: &[(&str, &[&str])] = &[];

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

pub fn ready(s: &St) -> Step {
    done(s, St { ready: SubReady::WANT, ..s.clone() }, "SUB.C.any.ready_want", vec![], vec![], vec![], vec![])
}

pub fn nego_ok(s: &St) -> Step {
    if s.ready == SubReady::WANT {
        return done(s, St { ready: SubReady::SENT, ..s.clone() }, "SUB.C.WANT.nego_ok", vec![Tx::Ready], vec![], vec![], vec![]);
    }
    done(s, s.clone(), "SUB.C.any.nego_ok_other", vec![], vec![], vec![], vec![])
}

pub fn nego_fail(s: &St) -> Step {
    if s.ready == SubReady::WANT {
        return done(s, s.clone(), "SUB.C.WANT.nego_fail", vec![], vec![], vec![], vec![]);
    }
    done(s, s.clone(), "SUB.C.any.nego_fail_other", vec![], vec![], vec![], vec![])
}

pub fn ready_res(s: &St, m: &ReadyResMsg) -> Step {
    if s.ready != SubReady::SENT {
        return done(s, s.clone(), "SUB.C.any.ready_res_old", vec![], vec![], vec![], vec![]);
    }
    if m.part == Part::res {
        return done(s, St { ready: SubReady::OK, ..s.clone() }, "SUB.C.SENT.ready_ok", vec![], vec![], vec![], vec![]);
    }
    done(s, St { ready: SubReady::NONE, ..s.clone() }, "SUB.C.SENT.ready_fail", vec![], vec![Fx::app_bug], vec![], vec![])
}

pub fn table_changed(s: &St) -> Step {
    done(s, St { ready: SubReady::WANT, ..s.clone() }, "SUB.C.any.table_changed", vec![], vec![], vec![Seam { fx: SeamFx::sdp_rebuild, to: "LINK", at: "sameServer" }], vec![])
}

pub fn table_rebound(s: &St) -> Step {
    if s.ready == SubReady::WANT {
        return done(s, s.clone(), "SUB.C.WANT.table_rebound", vec![], vec![], vec![], vec![]);
    }
    if s.ready == SubReady::NONE {
        return done(s, s.clone(), "SUB.C.NONE.table_rebound", vec![], vec![], vec![], vec![]);
    }
    done(s, St { ready: SubReady::SENT, ..s.clone() }, "SUB.C.any.table_rebound", vec![Tx::Ready], vec![], vec![], vec![])
}

pub fn layer(s: &St) -> Step {
    done(s, s.clone(), "SUB.C.any.layer", vec![Tx::SubscribeLayer], vec![], vec![], vec![])
}

pub fn layer_res(s: &St) -> Step {
    done(s, s.clone(), "SUB.C.any.layer_res", vec![], vec![], vec![], vec![])
}

pub fn drop_room(s: &St) -> Step {
    done(s, St { ready: SubReady::NONE, ..s.clone() }, "SUB.C.any.drop", vec![], vec![], vec![], vec![])
}

#[cfg(feature = "serde")]
pub fn call_json(entry: &str, s: &St, a: &[serde_json::Value]) -> Result<Option<Step>, String> {
    fn arg<T: serde::de::DeserializeOwned>(a: &[serde_json::Value], i: usize) -> Result<T, String> {
        serde_json::from_value(a.get(i).cloned().unwrap_or(serde_json::Value::Null)).map_err(|e| format!("인자 {i}: {e}"))
    }
    Ok(match entry {
        "ready" => Some(ready(s)),
        "negoOk" => Some(nego_ok(s)),
        "negoFail" => Some(nego_fail(s)),
        "readyRes" => Some(ready_res(s, &arg::<ReadyResMsg>(a, 0)?)),
        "tableChanged" => Some(table_changed(s)),
        "tableRebound" => Some(table_rebound(s)),
        "layer" => Some(layer(s)),
        "layerRes" => Some(layer_res(s)),
        "dropRoom" => Some(drop_room(s)),
        _ => return Err(format!("모르는 입구 {entry}")),
    })
}
