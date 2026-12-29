// ★생성 파일 — gen/axis_client.mts 가 원천(context/spec/protocol · areas/aff/behavior)에서 짓는다. 손으로 고치지 않는다.
// IR sha256 340789ac6e4c3318 · 영역 AFF 클라 상태기 Rust 판 — 같은 생성기의 TS 판과 한 뿌리(같은 입구 · 같은 경우 · 같은 라벨).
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
    #[cfg_attr(feature = "serde", serde(rename = "app.aff_failed"))] app_aff_failed,
    #[cfg_attr(feature = "serde", serde(rename = "app.affiliation"))] app_affiliation,
}
impl Fx {
    pub const ALL: &'static [Fx] = &[Fx::app_aff_failed, Fx::app_affiliation];
    pub fn as_str(self) -> &'static str {
        match self { Fx::app_aff_failed => "app.aff_failed", Fx::app_affiliation => "app.affiliation", }
    }
    pub fn parse(s: &str) -> Option<Fx> {
        match s { "app.aff_failed" => Some(Fx::app_aff_failed), "app.affiliation" => Some(Fx::app_affiliation), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SeamFx {
    #[cfg_attr(feature = "serde", serde(rename = "floor.pub_away"))] floor_pub_away,
    #[cfg_attr(feature = "serde", serde(rename = "floor.pub_select"))] floor_pub_select,
    #[cfg_attr(feature = "serde", serde(rename = "pub.move_in"))] pub_move_in,
    #[cfg_attr(feature = "serde", serde(rename = "pub.move_out"))] pub_move_out,
    #[cfg_attr(feature = "serde", serde(rename = "pub.no_room"))] pub_no_room,
}
impl SeamFx {
    pub const ALL: &'static [SeamFx] = &[SeamFx::floor_pub_away, SeamFx::floor_pub_select, SeamFx::pub_move_in, SeamFx::pub_move_out, SeamFx::pub_no_room];
    pub fn as_str(self) -> &'static str {
        match self { SeamFx::floor_pub_away => "floor.pub_away", SeamFx::floor_pub_select => "floor.pub_select", SeamFx::pub_move_in => "pub.move_in", SeamFx::pub_move_out => "pub.move_out", SeamFx::pub_no_room => "pub.no_room", }
    }
    pub fn parse(s: &str) -> Option<SeamFx> {
        match s { "floor.pub_away" => Some(SeamFx::floor_pub_away), "floor.pub_select" => Some(SeamFx::floor_pub_select), "pub.move_in" => Some(SeamFx::pub_move_in), "pub.move_out" => Some(SeamFx::pub_move_out), "pub.no_room" => Some(SeamFx::pub_no_room), _ => None }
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
pub struct St {
    pub r#pub: String,
    pub wait: AffWait,
    pub want: String,
    pub from: String,
    pub back: String,
}
pub fn initial() -> St {
    St { r#pub: "NONE".to_string(), wait: AffWait::NONE, want: "NONE".to_string(), from: "NONE".to_string(), back: "NONE".to_string() }
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(untagged))]
pub enum Tx {
    Affiliation { #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))] pub_select: Option<String>, #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))] pub_deselect: Option<String> },
}
impl Tx {
    pub fn kind(&self) -> &'static str {
        match self {
            Tx::Affiliation { .. } => "ws",
        }
    }
    pub fn op(&self) -> &'static str {
        match self {
            Tx::Affiliation { .. } => "AFFILIATION",
        }
    }
    pub fn part(&self) -> &'static str {
        match self {
            Tx::Affiliation { .. } => "req",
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

pub const SEAMS: &[(SeamFx, &str, &[&str])] = &[(SeamFx::floor_pub_away, "FLR", &["CAway"]), (SeamFx::floor_pub_select, "FLR", &["CPubSel"]), (SeamFx::pub_move_in, "PUB", &["CMoveIn"]), (SeamFx::pub_move_out, "PUB", &["CMoveOut"]), (SeamFx::pub_no_room, "PUB", &["CNoRoom"])];
pub const REACTS: &[(&str, &[&str])] = &[("implicit", &["ROOM:aff.implicit"]), ("left", &["ROOM:aff.leave"]), ("down", &["ROOM:aff.down"]), ("join_failed", &["ROOM:aff.join_failed"]), ("resume_check", &["SES:aff.resume_check"])];
pub const READS: &[(&str, &[&str])] = &[("res.p_in", &["ROOM.rs"]), ("implicit.p_in", &["ROOM.rs"])];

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

pub fn select(s: &St, r: &String, same: bool) -> Option<Step> {
    if !(s.wait == AffWait::NONE && s.r#pub != *r) {
        return None;
    }
    if s.r#pub == "NONE" {
        return Some(done(s, St { wait: AffWait::SELECT, want: r.clone(), back: "NONE".to_string(), ..s.clone() }, "AFF.C.NOPUB.select", vec![Tx::Affiliation { pub_select: Some(r.clone()), pub_deselect: None }], vec![], vec![], vec![]));
    }
    if same {
        return Some(done(s, St { wait: AffWait::SELECT, want: r.clone(), back: "NONE".to_string(), ..s.clone() }, "AFF.C.PUB.switch_same", vec![Tx::Affiliation { pub_select: Some(r.clone()), pub_deselect: Some(s.r#pub.clone()) }], vec![], vec![], vec![]));
    }
    Some(done(s, St { wait: AffWait::DESELECT, want: r.clone(), from: s.r#pub.clone(), ..s.clone() }, "AFF.C.PUB.switch_cross", vec![Tx::Affiliation { pub_select: None, pub_deselect: Some(s.r#pub.clone()) }], vec![], vec![Seam { fx: SeamFx::pub_move_out, to: "PUB", at: "all" }], vec![]))
}

pub fn deselect(s: &St) -> Option<Step> {
    if !(s.wait == AffWait::NONE && (s.r#pub != "NONE" || s.back != "NONE")) {
        return None;
    }
    if s.r#pub == "NONE" {
        return Some(done(s, St { back: "NONE".to_string(), ..s.clone() }, "AFF.C.NOPUB.deselect_back", vec![], vec![], vec![], vec![]));
    }
    Some(done(s, St { wait: AffWait::DESELECT, want: "NONE".to_string(), back: "NONE".to_string(), ..s.clone() }, "AFF.C.PUB.deselect", vec![Tx::Affiliation { pub_select: None, pub_deselect: Some(s.r#pub.clone()) }], vec![], vec![], vec![]))
}

pub fn res(s: &St, ok: bool, p: &String, on_pub: bool, on_want: bool, p_in: bool, stray: bool) -> Step {
    if stray {
        return done(s, s.clone(), "AFF.C.any.res_stray", vec![], vec![], vec![], vec![]);
    }
    if s.wait == AffWait::DESELECT && s.want == "NONE" && s.from == "NONE" && s.r#pub == "NONE" && s.back != "NONE" {
        return done(s, St { wait: AffWait::NONE, back: "NONE".to_string(), ..s.clone() }, "AFF.C.NOPUB.res_deselect_back", vec![], vec![], vec![], vec![]);
    }
    if ok && s.wait == AffWait::DESELECT && *p != "NONE" && *p != s.r#pub && p_in {
        return done(s, s.clone(), "AFF.C.PUB.deselect_again", vec![Tx::Affiliation { pub_select: None, pub_deselect: Some(p.clone()) }], vec![], vec![], vec![]);
    }
    if !ok && s.wait == AffWait::SELECT && s.from != "NONE" {
        return done(s, St { want: s.from.clone(), from: "NONE".to_string(), ..s.clone() }, "AFF.C.PUB.switch_back", vec![Tx::Affiliation { pub_select: Some(s.from.clone()), pub_deselect: None }], vec![Fx::app_aff_failed], vec![], vec![]);
    }
    if !ok && s.wait == AffWait::DESELECT && s.want != "NONE" {
        return done(s, St { wait: AffWait::NONE, want: "NONE".to_string(), from: "NONE".to_string(), ..s.clone() }, "AFF.C.PUB.switch_out_fail", vec![], vec![Fx::app_aff_failed], vec![Seam { fx: SeamFx::pub_move_in, to: "PUB", at: "all" }], vec![]);
    }
    if !ok && s.r#pub == "NONE" && s.back == "NONE" {
        return done(s, St { wait: AffWait::NONE, want: "NONE".to_string(), from: "NONE".to_string(), ..s.clone() }, "AFF.C.NOPUB.fail", vec![], vec![Fx::app_aff_failed], vec![Seam { fx: SeamFx::pub_no_room, to: "PUB", at: "all" }], vec![]);
    }
    if !ok {
        return done(s, St { wait: AffWait::NONE, want: "NONE".to_string(), from: "NONE".to_string(), ..s.clone() }, "AFF.C.any.fail", vec![], vec![Fx::app_aff_failed], vec![], vec![]);
    }
    if *p != "NONE" && !p_in && s.from != "NONE" {
        return done(s, St { wait: AffWait::SELECT, want: s.from.clone(), from: "NONE".to_string(), ..s.clone() }, "AFF.C.PUB.res_gone_back", vec![Tx::Affiliation { pub_select: Some(s.from.clone()), pub_deselect: None }], vec![Fx::app_aff_failed], vec![], vec![]);
    }
    if *p != "NONE" && !p_in {
        return done(s, St { r#pub: "NONE".to_string(), wait: AffWait::NONE, want: "NONE".to_string(), ..s.clone() }, "AFF.C.any.res_gone", vec![], vec![Fx::app_affiliation, Fx::app_aff_failed], vec![Seam { fx: SeamFx::floor_pub_away, to: "FLR", at: "room" }, Seam { fx: SeamFx::pub_no_room, to: "PUB", at: "all" }], vec![]);
    }
    if s.wait == AffWait::DESELECT && s.want != "NONE" && !on_want && *p == "NONE" {
        return done(s, St { r#pub: "NONE".to_string(), wait: AffWait::SELECT, ..s.clone() }, "AFF.C.PUB.switch_in", vec![Tx::Affiliation { pub_select: Some(s.want.clone()), pub_deselect: None }], vec![Fx::app_affiliation], vec![Seam { fx: SeamFx::floor_pub_away, to: "FLR", at: "room" }], vec![]);
    }
    if s.wait == AffWait::DESELECT && s.want != "NONE" && !on_want {
        return done(s, St { wait: AffWait::NONE, want: "NONE".to_string(), from: "NONE".to_string(), ..s.clone() }, "AFF.C.PUB.switch_stuck", vec![], vec![Fx::app_aff_failed], vec![Seam { fx: SeamFx::pub_move_in, to: "PUB", at: "all" }], vec![]);
    }
    if s.wait == AffWait::SELECT && s.from != "NONE" && *p != s.want {
        return done(s, St { want: s.from.clone(), from: "NONE".to_string(), ..s.clone() }, "AFF.C.PUB.switch_in_skipped", vec![Tx::Affiliation { pub_select: Some(s.from.clone()), pub_deselect: None }], vec![Fx::app_aff_failed], vec![], vec![]);
    }
    if *p != "NONE" && s.r#pub == "NONE" {
        return done(s, St { r#pub: p.clone(), wait: AffWait::NONE, want: "NONE".to_string(), from: "NONE".to_string(), ..s.clone() }, "AFF.C.NOPUB.res_pub", vec![], vec![Fx::app_affiliation], vec![Seam { fx: SeamFx::floor_pub_select, to: "FLR", at: "room" }, Seam { fx: SeamFx::pub_move_out, to: "PUB", at: "all" }, Seam { fx: SeamFx::pub_move_in, to: "PUB", at: "all" }], vec![]);
    }
    if *p != "NONE" && s.r#pub != *p {
        return done(s, St { r#pub: p.clone(), wait: AffWait::NONE, want: "NONE".to_string(), from: "NONE".to_string(), ..s.clone() }, "AFF.C.PUB.res_moved", vec![], vec![Fx::app_affiliation], vec![Seam { fx: SeamFx::floor_pub_away, to: "FLR", at: "room" }, Seam { fx: SeamFx::floor_pub_select, to: "FLR", at: "room" }], vec![]);
    }
    if *p == "NONE" && on_pub && s.r#pub != "NONE" && s.from != "NONE" {
        return done(s, St { r#pub: "NONE".to_string(), wait: AffWait::NONE, want: "NONE".to_string(), from: "NONE".to_string(), ..s.clone() }, "AFF.C.PUB.res_away_nowhere", vec![], vec![Fx::app_affiliation], vec![Seam { fx: SeamFx::floor_pub_away, to: "FLR", at: "room" }, Seam { fx: SeamFx::pub_no_room, to: "PUB", at: "all" }], vec![]);
    }
    if *p == "NONE" && on_pub && s.r#pub != "NONE" {
        return done(s, St { r#pub: "NONE".to_string(), wait: AffWait::NONE, want: "NONE".to_string(), from: "NONE".to_string(), ..s.clone() }, "AFF.C.PUB.res_away", vec![], vec![Fx::app_affiliation], vec![Seam { fx: SeamFx::floor_pub_away, to: "FLR", at: "room" }], vec![]);
    }
    if *p == "NONE" && s.wait != AffWait::NONE && s.r#pub == "NONE" && s.back == "NONE" {
        return done(s, St { wait: AffWait::NONE, want: "NONE".to_string(), from: "NONE".to_string(), ..s.clone() }, "AFF.C.NOPUB.res_nowhere", vec![], vec![], vec![Seam { fx: SeamFx::pub_no_room, to: "PUB", at: "all" }], vec![]);
    }
    done(s, St { wait: AffWait::NONE, want: "NONE".to_string(), from: "NONE".to_string(), ..s.clone() }, "AFF.C.any.res_same", vec![], vec![], vec![], vec![])
}

pub fn join_select(s: &St, r: &String) -> Option<Step> {
    if !(s.wait == AffWait::NONE && s.r#pub == "NONE") {
        return None;
    }
    Some(done(s, St { wait: AffWait::JOIN, want: r.clone(), back: "NONE".to_string(), ..s.clone() }, "AFF.C.NOPUB.join_select", vec![], vec![], vec![], vec![]))
}

pub fn implicit(s: &St, r: &String, sel: bool, p: &String, on_pub: bool, p_in: bool) -> Step {
    if s.back != "NONE" && s.back == *r && *p == *r {
        return done(s, St { r#pub: p.clone(), back: "NONE".to_string(), ..s.clone() }, "AFF.C.any.implicit_back_held", vec![], vec![Fx::app_affiliation], vec![Seam { fx: SeamFx::floor_pub_select, to: "FLR", at: "room" }], vec![]);
    }
    if s.back != "NONE" && s.back == *r && s.wait == AffWait::NONE {
        return done(s, St { back: "NONE".to_string(), wait: AffWait::SELECT, want: r.clone(), ..s.clone() }, "AFF.C.any.implicit_back", vec![Tx::Affiliation { pub_select: Some(r.clone()), pub_deselect: None }], vec![], vec![], vec![]);
    }
    if s.back != "NONE" && s.back == *r {
        return done(s, St { back: "NONE".to_string(), ..s.clone() }, "AFF.C.any.implicit_back_busy", vec![], vec![], vec![], vec![]);
    }
    if sel && s.wait == AffWait::JOIN && s.want == *r && *p == *r {
        return done(s, St { r#pub: p.clone(), wait: AffWait::NONE, want: "NONE".to_string(), ..s.clone() }, "AFF.C.any.implicit_joined", vec![], vec![Fx::app_affiliation], vec![Seam { fx: SeamFx::floor_pub_select, to: "FLR", at: "room" }, Seam { fx: SeamFx::pub_move_out, to: "PUB", at: "all" }, Seam { fx: SeamFx::pub_move_in, to: "PUB", at: "all" }], vec![]);
    }
    if sel && s.wait == AffWait::JOIN && s.want == *r {
        return done(s, St { wait: AffWait::NONE, want: "NONE".to_string(), ..s.clone() }, "AFF.C.any.implicit_join_unselected", vec![], vec![Fx::app_aff_failed], vec![Seam { fx: SeamFx::pub_no_room, to: "PUB", at: "all" }], vec![]);
    }
    if s.wait != AffWait::NONE {
        return done(s, s.clone(), "AFF.C.any.implicit_busy", vec![], vec![], vec![], vec![]);
    }
    if *p != "NONE" && !p_in {
        return done(s, s.clone(), "AFF.C.any.implicit_gone", vec![], vec![], vec![], vec![]);
    }
    if *p != "NONE" && s.r#pub != *p && !on_pub {
        return done(s, s.clone(), "AFF.C.any.implicit_stray", vec![Tx::Affiliation { pub_select: None, pub_deselect: Some(p.clone()) }], vec![], vec![], vec![]);
    }
    if *p != "NONE" && s.r#pub != *p {
        return done(s, St { wait: AffWait::SELECT, want: s.r#pub.clone(), ..s.clone() }, "AFF.C.PUB.implicit_again", vec![Tx::Affiliation { pub_select: Some(s.r#pub.clone()), pub_deselect: None }], vec![], vec![], vec![]);
    }
    if *p == "NONE" && on_pub && s.r#pub != "NONE" {
        return done(s, St { r#pub: "NONE".to_string(), ..s.clone() }, "AFF.C.any.implicit_away", vec![], vec![Fx::app_affiliation], vec![Seam { fx: SeamFx::floor_pub_away, to: "FLR", at: "room" }], vec![]);
    }
    done(s, s.clone(), "AFF.C.any.implicit_same", vec![], vec![], vec![], vec![])
}

pub fn left(s: &St, r: &String) -> Step {
    if s.r#pub != "NONE" && s.r#pub == *r {
        return done(s, St { r#pub: "NONE".to_string(), from: if s.from == *r { "NONE".to_string() } else { s.from.clone() }, ..s.clone() }, "AFF.C.any.left", vec![], vec![Fx::app_affiliation], vec![], vec![]);
    }
    if s.back != "NONE" && s.back == *r {
        return done(s, St { back: "NONE".to_string(), ..s.clone() }, "AFF.C.any.left_back", vec![], vec![], vec![Seam { fx: SeamFx::pub_no_room, to: "PUB", at: "all" }], vec![]);
    }
    if s.from != "NONE" && s.from == *r {
        return done(s, St { from: "NONE".to_string(), ..s.clone() }, "AFF.C.any.left_from", vec![], vec![], vec![], vec![]);
    }
    if s.wait == AffWait::JOIN && s.want == *r {
        return done(s, St { wait: AffWait::NONE, want: "NONE".to_string(), ..s.clone() }, "AFF.C.any.left_join", vec![], vec![Fx::app_aff_failed], vec![Seam { fx: SeamFx::pub_no_room, to: "PUB", at: "all" }], vec![]);
    }
    if s.want != "NONE" && s.want == *r {
        return done(s, St { want: "NONE".to_string(), ..s.clone() }, "AFF.C.any.left_want", vec![], vec![], vec![], vec![]);
    }
    done(s, s.clone(), "AFF.C.any.left_other", vec![], vec![], vec![], vec![])
}

pub fn down(s: &St, r: &String) -> Step {
    if s.r#pub != "NONE" && s.r#pub == *r {
        return done(s, St { r#pub: "NONE".to_string(), back: r.clone(), ..s.clone() }, "AFF.C.any.down", vec![], vec![Fx::app_affiliation], vec![], vec![]);
    }
    if s.wait == AffWait::JOIN && s.want == *r {
        return done(s, St { wait: AffWait::NONE, want: "NONE".to_string(), back: r.clone(), ..s.clone() }, "AFF.C.any.down_join", vec![], vec![], vec![], vec![]);
    }
    if s.want != "NONE" && s.want == *r {
        return done(s, St { want: "NONE".to_string(), ..s.clone() }, "AFF.C.any.down_want", vec![], vec![], vec![], vec![]);
    }
    done(s, s.clone(), "AFF.C.any.down_other", vec![], vec![], vec![], vec![])
}

pub fn join_failed(s: &St, r: &String) -> Step {
    if s.back != "NONE" && s.back == *r {
        return done(s, St { back: "NONE".to_string(), ..s.clone() }, "AFF.C.any.join_failed_back", vec![], vec![], vec![Seam { fx: SeamFx::pub_no_room, to: "PUB", at: "all" }], vec![]);
    }
    if s.wait == AffWait::JOIN && s.want == *r {
        return done(s, St { wait: AffWait::NONE, want: "NONE".to_string(), ..s.clone() }, "AFF.C.any.join_failed", vec![], vec![Fx::app_aff_failed], vec![Seam { fx: SeamFx::pub_no_room, to: "PUB", at: "all" }], vec![]);
    }
    done(s, s.clone(), "AFF.C.any.join_failed_other", vec![], vec![], vec![], vec![])
}

pub fn resume_check(s: &St, p: &String, on_pub: bool) -> Step {
    if !on_pub && *p != "NONE" && (*p != s.want || s.wait == AffWait::DESELECT) && *p != s.back {
        return done(s, s.clone(), "AFF.C.any.resume_stray", vec![Tx::Affiliation { pub_select: None, pub_deselect: Some(p.clone()) }], vec![], vec![], vec![]);
    }
    if on_pub && *p != s.r#pub && s.wait == AffWait::NONE {
        return done(s, St { wait: AffWait::SELECT, want: s.r#pub.clone(), ..s.clone() }, "AFF.C.PUB.resume_again", vec![Tx::Affiliation { pub_select: Some(s.r#pub.clone()), pub_deselect: None }], vec![], vec![], vec![]);
    }
    done(s, s.clone(), "AFF.C.any.resume_same", vec![], vec![], vec![], vec![])
}

#[cfg(feature = "serde")]
pub fn call_json(entry: &str, s: &St, a: &[serde_json::Value]) -> Result<Option<Step>, String> {
    fn arg<T: serde::de::DeserializeOwned>(a: &[serde_json::Value], i: usize) -> Result<T, String> {
        serde_json::from_value(a.get(i).cloned().unwrap_or(serde_json::Value::Null)).map_err(|e| format!("인자 {i}: {e}"))
    }
    Ok(match entry {
        "select" => select(s, &arg::<String>(a, 0)?, arg::<bool>(a, 1)?),
        "deselect" => deselect(s),
        "res" => Some(res(s, arg::<bool>(a, 0)?, &arg::<String>(a, 1)?, arg::<bool>(a, 2)?, arg::<bool>(a, 3)?, arg::<bool>(a, 4)?, arg::<bool>(a, 5)?)),
        "joinSelect" => join_select(s, &arg::<String>(a, 0)?),
        "implicit" => Some(implicit(s, &arg::<String>(a, 0)?, arg::<bool>(a, 1)?, &arg::<String>(a, 2)?, arg::<bool>(a, 3)?, arg::<bool>(a, 4)?)),
        "left" => Some(left(s, &arg::<String>(a, 0)?)),
        "down" => Some(down(s, &arg::<String>(a, 0)?)),
        "joinFailed" => Some(join_failed(s, &arg::<String>(a, 0)?)),
        "resumeCheck" => Some(resume_check(s, &arg::<String>(a, 0)?, arg::<bool>(a, 1)?)),
        _ => return Err(format!("모르는 입구 {entry}")),
    })
}
