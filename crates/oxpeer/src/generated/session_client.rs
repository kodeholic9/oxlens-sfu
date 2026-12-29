// ★생성 파일 — gen/axis_client.mts 가 원천(context/spec/protocol · areas/ses/behavior)에서 짓는다. 손으로 고치지 않는다.
// IR sha256 340789ac6e4c3318 · 영역 SES 클라 상태기 Rust 판 — 같은 생성기의 TS 판과 한 뿌리(같은 입구 · 같은 경우 · 같은 라벨).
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
pub enum Sock {
    CLOSED,
    OPENING,
    OPEN,
}
impl Sock {
    pub const ALL: &'static [Sock] = &[Sock::CLOSED, Sock::OPENING, Sock::OPEN];
    pub fn as_str(self) -> &'static str {
        match self { Sock::CLOSED => "CLOSED", Sock::OPENING => "OPENING", Sock::OPEN => "OPEN", }
    }
    pub fn parse(s: &str) -> Option<Sock> {
        match s { "CLOSED" => Some(Sock::CLOSED), "OPENING" => Some(Sock::OPENING), "OPEN" => Some(Sock::OPEN), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Token {
    NONE,
    VALID,
    EXPIRED,
    FORGED,
}
impl Token {
    pub const ALL: &'static [Token] = &[Token::NONE, Token::VALID, Token::EXPIRED, Token::FORGED];
    pub fn as_str(self) -> &'static str {
        match self { Token::NONE => "NONE", Token::VALID => "VALID", Token::EXPIRED => "EXPIRED", Token::FORGED => "FORGED", }
    }
    pub fn parse(s: &str) -> Option<Token> {
        match s { "NONE" => Some(Token::NONE), "VALID" => Some(Token::VALID), "EXPIRED" => Some(Token::EXPIRED), "FORGED" => Some(Token::FORGED), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Wait {
    NONE,
    TOKEN,
    BIND,
    RESUME,
}
impl Wait {
    pub const ALL: &'static [Wait] = &[Wait::NONE, Wait::TOKEN, Wait::BIND, Wait::RESUME];
    pub fn as_str(self) -> &'static str {
        match self { Wait::NONE => "NONE", Wait::TOKEN => "TOKEN", Wait::BIND => "BIND", Wait::RESUME => "RESUME", }
    }
    pub fn parse(s: &str) -> Option<Wait> {
        match s { "NONE" => Some(Wait::NONE), "TOKEN" => Some(Wait::TOKEN), "BIND" => Some(Wait::BIND), "RESUME" => Some(Wait::RESUME), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum Fx {
    #[cfg_attr(feature = "serde", serde(rename = "app.bug"))] app_bug,
    #[cfg_attr(feature = "serde", serde(rename = "app.connected"))] app_connected,
    #[cfg_attr(feature = "serde", serde(rename = "app.disconnected"))] app_disconnected,
    #[cfg_attr(feature = "serde", serde(rename = "app.rebuilt"))] app_rebuilt,
    #[cfg_attr(feature = "serde", serde(rename = "app.resumed"))] app_resumed,
    #[cfg_attr(feature = "serde", serde(rename = "token.fetch"))] token_fetch,
}
impl Fx {
    pub const ALL: &'static [Fx] = &[Fx::app_bug, Fx::app_connected, Fx::app_disconnected, Fx::app_rebuilt, Fx::app_resumed, Fx::token_fetch];
    pub fn as_str(self) -> &'static str {
        match self { Fx::app_bug => "app.bug", Fx::app_connected => "app.connected", Fx::app_disconnected => "app.disconnected", Fx::app_rebuilt => "app.rebuilt", Fx::app_resumed => "app.resumed", Fx::token_fetch => "token.fetch", }
    }
    pub fn parse(s: &str) -> Option<Fx> {
        match s { "app.bug" => Some(Fx::app_bug), "app.connected" => Some(Fx::app_connected), "app.disconnected" => Some(Fx::app_disconnected), "app.rebuilt" => Some(Fx::app_rebuilt), "app.resumed" => Some(Fx::app_resumed), "token.fetch" => Some(Fx::token_fetch), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum SeamFx {
    #[cfg_attr(feature = "serde", serde(rename = "aff.resume_check"))] aff_resume_check,
    #[cfg_attr(feature = "serde", serde(rename = "floor.down_all"))] floor_down_all,
    #[cfg_attr(feature = "serde", serde(rename = "media.close_all"))] media_close_all,
    #[cfg_attr(feature = "serde", serde(rename = "media.repair"))] media_repair,
    #[cfg_attr(feature = "serde", serde(rename = "pub.reregister_all"))] pub_reregister_all,
    #[cfg_attr(feature = "serde", serde(rename = "pub.resume_check"))] pub_resume_check,
    #[cfg_attr(feature = "serde", serde(rename = "rooms.close_all"))] rooms_close_all,
    #[cfg_attr(feature = "serde", serde(rename = "rooms.down_all"))] rooms_down_all,
    #[cfg_attr(feature = "serde", serde(rename = "rooms.rejoin"))] rooms_rejoin,
    #[cfg_attr(feature = "serde", serde(rename = "rooms.snapshot"))] rooms_snapshot,
}
impl SeamFx {
    pub const ALL: &'static [SeamFx] = &[SeamFx::aff_resume_check, SeamFx::floor_down_all, SeamFx::media_close_all, SeamFx::media_repair, SeamFx::pub_reregister_all, SeamFx::pub_resume_check, SeamFx::rooms_close_all, SeamFx::rooms_down_all, SeamFx::rooms_rejoin, SeamFx::rooms_snapshot];
    pub fn as_str(self) -> &'static str {
        match self { SeamFx::aff_resume_check => "aff.resume_check", SeamFx::floor_down_all => "floor.down_all", SeamFx::media_close_all => "media.close_all", SeamFx::media_repair => "media.repair", SeamFx::pub_reregister_all => "pub.reregister_all", SeamFx::pub_resume_check => "pub.resume_check", SeamFx::rooms_close_all => "rooms.close_all", SeamFx::rooms_down_all => "rooms.down_all", SeamFx::rooms_rejoin => "rooms.rejoin", SeamFx::rooms_snapshot => "rooms.snapshot", }
    }
    pub fn parse(s: &str) -> Option<SeamFx> {
        match s { "aff.resume_check" => Some(SeamFx::aff_resume_check), "floor.down_all" => Some(SeamFx::floor_down_all), "media.close_all" => Some(SeamFx::media_close_all), "media.repair" => Some(SeamFx::media_repair), "pub.reregister_all" => Some(SeamFx::pub_reregister_all), "pub.resume_check" => Some(SeamFx::pub_resume_check), "rooms.close_all" => Some(SeamFx::rooms_close_all), "rooms.down_all" => Some(SeamFx::rooms_down_all), "rooms.rejoin" => Some(SeamFx::rooms_rejoin), "rooms.snapshot" => Some(SeamFx::rooms_snapshot), _ => None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum TimerName {
    TBind,
    TToken,
    TReq,
    THb,
    Backoff,
    TStable,
}
impl TimerName {
    pub const ALL: &'static [TimerName] = &[TimerName::TBind, TimerName::TToken, TimerName::TReq, TimerName::THb, TimerName::Backoff, TimerName::TStable];
    pub fn as_str(self) -> &'static str {
        match self { TimerName::TBind => "TBind", TimerName::TToken => "TToken", TimerName::TReq => "TReq", TimerName::THb => "THb", TimerName::Backoff => "Backoff", TimerName::TStable => "TStable", }
    }
    pub fn parse(s: &str) -> Option<TimerName> {
        match s { "TBind" => Some(TimerName::TBind), "TToken" => Some(TimerName::TToken), "TReq" => Some(TimerName::TReq), "THb" => Some(TimerName::THb), "Backoff" => Some(TimerName::Backoff), "TStable" => Some(TimerName::TStable), _ => None }
    }
}

pub type Rec<V> = std::collections::BTreeMap<String, V>;
fn rec<V: Clone>(kv: &[(&str, V)]) -> Rec<V> {
    kv.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BindResMsg {
    pub code: i64,
    pub heartbeat_interval: i64,
    pub part: Part,
    pub pc_mode: PcMode,
    pub resume_window_ms: i64,
    pub session_id: i64,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ResumeResMsg {
    pub part: Part,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct St {
    pub cs: Conn,
    pub sock: Sock,
    pub wait: Wait,
    pub sid: i64,
    pub sent: i64,
    pub late: bool,
    pub tries: i64,
    pub hb: bool,
    #[cfg_attr(feature = "serde", serde(rename = "hbMs"))]
    pub hb_ms: i64,
    #[cfg_attr(feature = "serde", serde(rename = "winMs"))]
    pub win_ms: i64,
    pub token: Token,
    pub asked: bool,
    pub est: bool,
    #[cfg_attr(feature = "serde", serde(rename = "pcAsk"))]
    pub pc_ask: PcMode,
    pub pcm: PcMode,
}
pub fn initial() -> St {
    St { cs: Conn::DISCONNECTED, sock: Sock::CLOSED, wait: Wait::NONE, sid: 0, sent: 0, late: false, tries: 0, hb: false, hb_ms: 0, win_ms: 0, token: Token::NONE, asked: false, est: false, pc_ask: PcMode::V2pc, pcm: PcMode::V2pc }
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[cfg_attr(feature = "serde", serde(untagged))]
pub enum Tx {
    Bind { token: Token, pc_mode: PcMode, #[cfg_attr(feature = "serde", serde(skip_serializing_if = "Option::is_none"))] session_id: Option<i64> },
    Resume,
    Leave,
    Heartbeat,
}
impl Tx {
    pub fn kind(&self) -> &'static str {
        match self {
            Tx::Bind { .. } => "ws",
            Tx::Resume => "ws",
            Tx::Leave => "ws",
            Tx::Heartbeat => "ws",
        }
    }
    pub fn op(&self) -> &'static str {
        match self {
            Tx::Bind { .. } => "BIND",
            Tx::Resume => "RESUME",
            Tx::Leave => "LEAVE",
            Tx::Heartbeat => "HEARTBEAT",
        }
    }
    pub fn part(&self) -> &'static str {
        match self {
            Tx::Bind { .. } => "req",
            Tx::Resume => "req",
            Tx::Leave => "req",
            Tx::Heartbeat => "req",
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

pub const SEAMS: &[(SeamFx, &str, &[&str])] = &[(SeamFx::aff_resume_check, "AFF", &["CResumeCheck"]), (SeamFx::floor_down_all, "FLR", &["CDown"]), (SeamFx::media_close_all, "LINK", &["CCloseAll"]), (SeamFx::media_repair, "LINK", &["CRepair"]), (SeamFx::pub_reregister_all, "PUB", &["CReregister"]), (SeamFx::pub_resume_check, "PUB", &["CResumeCheck"]), (SeamFx::rooms_close_all, "ROOM", &["CCloseAll"]), (SeamFx::rooms_down_all, "ROOM", &["CDownAll"]), (SeamFx::rooms_rejoin, "ROOM", &["CRejoin"]), (SeamFx::rooms_snapshot, "ROOM", &["CResumeSnap"])];
pub const REACTS: &[(&str, &[&str])] = &[];
pub const READS: &[(&str, &[&str])] = &[];

pub fn timer_ms(t: TimerName) -> Option<i64> {
    match t { TimerName::TBind => Some(10000), TimerName::TToken => Some(10000), TimerName::TReq => Some(30000), TimerName::THb => Some(10000), TimerName::Backoff => None, TimerName::TStable => Some(10000), }
}
#[allow(non_upper_case_globals)]
pub mod counts {
    pub const CBackoff: i64 = 10;
}
pub struct Ladder {
    pub name: &'static str,
    pub waits: &'static [i64],
    pub jitter_from: i64,
    pub jitter_ms: i64,
}
pub const LADDER: Ladder = Ladder { name: "Backoff", waits: &[0, 300, 1200, 2700, 4800, 7000, 7000, 7000, 7000, 7000], jitter_from: 3, jitter_ms: 1000 };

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
    if s.sock == Sock::OPENING || s.wait == Wait::BIND {
        on.push(TimerName::TBind);
    }
    if s.cs == Conn::CONNECTING && s.wait == Wait::TOKEN {
        on.push(TimerName::TToken);
    }
    if s.wait == Wait::RESUME {
        on.push(TimerName::TReq);
    }
    if s.hb && s.sock == Sock::OPEN {
        on.push(TimerName::THb);
    }
    if (s.cs == Conn::CONNECTING || s.cs == Conn::RESUMING) && s.sock == Sock::CLOSED && s.wait != Wait::TOKEN {
        on.push(TimerName::Backoff);
    }
    if s.cs == Conn::ACTIVE && s.tries > 0 {
        on.push(TimerName::TStable);
    }
    on
}

pub fn connect(s: &St) -> Option<Step> {
    if !(s.cs == Conn::DISCONNECTED || (s.cs == Conn::CONNECTING || s.cs == Conn::RESUMING) && s.sock == Sock::CLOSED && s.wait != Wait::TOKEN) {
        return None;
    }
    if s.cs == Conn::DISCONNECTED {
        return Some(done(s, St { cs: Conn::CONNECTING, wait: Wait::TOKEN, token: Token::NONE, asked: true, tries: 0, late: false, sid: 0, est: false, ..s.clone() }, "SES.C.DISCONNECTED.connect", vec![], vec![Fx::token_fetch], vec![], vec![]));
    }
    if s.cs == Conn::CONNECTING && s.token == Token::NONE {
        return Some(done(s, St { wait: Wait::TOKEN, asked: true, ..s.clone() }, "SES.C.CONNECTING.connect_now_token", vec![], vec![Fx::token_fetch], vec![], vec![]));
    }
    Some(done(s, St { sock: Sock::OPENING, ..s.clone() }, "SES.C.any.connect_now", vec![], vec![], vec![], vec![]))
}

pub fn token_res(s: &St, t: Token, end: bool) -> Option<Step> {
    if !(s.cs == Conn::CONNECTING && s.wait == Wait::TOKEN) {
        return None;
    }
    if t != Token::NONE {
        return Some(done(s, St { token: t, wait: Wait::NONE, sock: Sock::OPENING, ..s.clone() }, "SES.C.CONNECTING.token_ok", vec![], vec![], vec![], vec![]));
    }
    if end {
        return Some(done(s, St { cs: Conn::DISCONNECTED, wait: Wait::NONE, ..s.clone() }, "SES.C.CONNECTING.token_end", vec![], vec![Fx::app_disconnected], vec![Seam { fx: SeamFx::rooms_close_all, to: "ROOM", at: "all" }, Seam { fx: SeamFx::media_close_all, to: "LINK", at: "all" }], vec![]));
    }
    Some(done(s, St { wait: Wait::NONE, ..s.clone() }, "SES.C.CONNECTING.token_fail", vec![], vec![], vec![], vec![]))
}

pub fn sock_open(s: &St) -> Option<Step> {
    if !(s.cs == Conn::CONNECTING || s.cs == Conn::RESUMING) {
        return None;
    }
    if s.cs == Conn::CONNECTING {
        return Some(done(s, St { sock: Sock::OPEN, wait: Wait::BIND, sent: 0, ..s.clone() }, "SES.C.CONNECTING.open", vec![Tx::Bind { token: s.token, pc_mode: s.pc_ask, session_id: None }], vec![], vec![], vec![]));
    }
    if s.late {
        return Some(done(s, St { sock: Sock::OPEN, wait: Wait::BIND, sent: 0, ..s.clone() }, "SES.C.RESUMING.open_late", vec![Tx::Bind { token: s.token, pc_mode: s.pc_ask, session_id: None }], vec![], vec![], vec![]));
    }
    Some(done(s, St { sock: Sock::OPEN, wait: Wait::BIND, sent: s.sid, ..s.clone() }, "SES.C.RESUMING.open", vec![Tx::Bind { token: s.token, pc_mode: s.pc_ask, session_id: Some(s.sid) }], vec![], vec![], vec![]))
}

pub fn bind_res(s: &St, m: &BindResMsg) -> Option<Step> {
    if !(s.cs == Conn::CONNECTING || s.cs == Conn::RESUMING) {
        return None;
    }
    if s.cs == Conn::CONNECTING && m.part == Part::res && s.est {
        return Some(done(s, St { sid: m.session_id, hb_ms: m.heartbeat_interval, win_ms: m.resume_window_ms, pcm: m.pc_mode, wait: Wait::NONE, hb: true, asked: false, cs: Conn::ACTIVE, ..s.clone() }, "SES.C.CONNECTING.bind_ok_rebuild", vec![], vec![Fx::app_rebuilt], vec![Seam { fx: SeamFx::rooms_rejoin, to: "ROOM", at: "all" }, Seam { fx: SeamFx::pub_reregister_all, to: "PUB", at: "all" }], vec![]));
    }
    if s.cs == Conn::CONNECTING && m.part == Part::res {
        return Some(done(s, St { sid: m.session_id, hb_ms: m.heartbeat_interval, win_ms: m.resume_window_ms, pcm: m.pc_mode, wait: Wait::NONE, hb: true, asked: false, est: true, cs: Conn::ACTIVE, ..s.clone() }, "SES.C.CONNECTING.bind_ok", vec![], vec![Fx::app_connected], vec![], vec![]));
    }
    if s.cs == Conn::CONNECTING && m.code == 2002 {
        return Some(done(s, St { cs: Conn::DISCONNECTED, sock: Sock::CLOSED, wait: Wait::NONE, ..s.clone() }, "SES.C.CONNECTING.bind_2002", vec![], vec![Fx::app_disconnected], vec![Seam { fx: SeamFx::rooms_close_all, to: "ROOM", at: "all" }, Seam { fx: SeamFx::media_close_all, to: "LINK", at: "all" }], vec![]));
    }
    if s.cs == Conn::CONNECTING && m.code == 2003 && s.asked {
        return Some(done(s, St { sock: Sock::CLOSED, wait: Wait::NONE, token: Token::NONE, ..s.clone() }, "SES.C.CONNECTING.bind_2003_again", vec![], vec![], vec![], vec![]));
    }
    if s.cs == Conn::CONNECTING && m.code == 2003 {
        return Some(done(s, St { sock: Sock::CLOSED, wait: Wait::TOKEN, token: Token::NONE, asked: true, ..s.clone() }, "SES.C.CONNECTING.bind_2003", vec![], vec![Fx::token_fetch], vec![], vec![]));
    }
    if s.cs == Conn::CONNECTING && m.code < 2000 {
        return Some(done(s, St { cs: Conn::DISCONNECTED, sock: Sock::CLOSED, wait: Wait::NONE, ..s.clone() }, "SES.C.CONNECTING.bind_1xxx", vec![], vec![Fx::app_bug], vec![Seam { fx: SeamFx::rooms_close_all, to: "ROOM", at: "all" }, Seam { fx: SeamFx::media_close_all, to: "LINK", at: "all" }], vec![]));
    }
    if s.cs == Conn::CONNECTING {
        return Some(done(s, St { sock: Sock::CLOSED, wait: Wait::NONE, ..s.clone() }, "SES.C.CONNECTING.bind_fail", vec![], vec![], vec![], vec![]));
    }
    if m.code == 2003 {
        return Some(done(s, St { cs: Conn::CONNECTING, sock: Sock::CLOSED, wait: Wait::TOKEN, token: Token::NONE, asked: true, sid: 0, late: false, ..s.clone() }, "SES.C.RESUMING.bind_2003", vec![], vec![Fx::token_fetch], vec![Seam { fx: SeamFx::floor_down_all, to: "FLR", at: "all" }, Seam { fx: SeamFx::rooms_down_all, to: "ROOM", at: "all" }, Seam { fx: SeamFx::media_close_all, to: "LINK", at: "all" }], vec![]));
    }
    if m.code == 2002 {
        return Some(done(s, St { cs: Conn::DISCONNECTED, sock: Sock::CLOSED, wait: Wait::NONE, ..s.clone() }, "SES.C.RESUMING.bind_2002", vec![], vec![Fx::app_disconnected], vec![Seam { fx: SeamFx::floor_down_all, to: "FLR", at: "all" }, Seam { fx: SeamFx::rooms_close_all, to: "ROOM", at: "all" }, Seam { fx: SeamFx::media_close_all, to: "LINK", at: "all" }], vec![]));
    }
    if m.part == Part::fail && m.code < 2000 {
        return Some(done(s, St { cs: Conn::DISCONNECTED, sock: Sock::CLOSED, wait: Wait::NONE, ..s.clone() }, "SES.C.RESUMING.bind_1xxx", vec![], vec![Fx::app_bug], vec![Seam { fx: SeamFx::floor_down_all, to: "FLR", at: "all" }, Seam { fx: SeamFx::rooms_close_all, to: "ROOM", at: "all" }, Seam { fx: SeamFx::media_close_all, to: "LINK", at: "all" }], vec![]));
    }
    if m.part == Part::fail {
        return Some(done(s, St { sock: Sock::CLOSED, wait: Wait::NONE, ..s.clone() }, "SES.C.RESUMING.bind_fail", vec![], vec![], vec![], vec![]));
    }
    if s.sent != 0 && m.session_id == s.sent {
        return Some(done(s, St { sid: m.session_id, hb_ms: m.heartbeat_interval, win_ms: m.resume_window_ms, pcm: m.pc_mode, hb: true, wait: Wait::RESUME, ..s.clone() }, "SES.C.RESUMING.bind_same", vec![Tx::Resume], vec![], vec![], vec![]));
    }
    Some(done(s, St { sid: m.session_id, hb_ms: m.heartbeat_interval, win_ms: m.resume_window_ms, pcm: m.pc_mode, hb: true, wait: Wait::NONE, cs: Conn::ACTIVE, late: false, ..s.clone() }, "SES.C.RESUMING.bind_new", vec![], vec![Fx::app_rebuilt], vec![Seam { fx: SeamFx::floor_down_all, to: "FLR", at: "all" }, Seam { fx: SeamFx::rooms_down_all, to: "ROOM", at: "all" }, Seam { fx: SeamFx::media_close_all, to: "LINK", at: "all" }, Seam { fx: SeamFx::rooms_rejoin, to: "ROOM", at: "all" }, Seam { fx: SeamFx::pub_reregister_all, to: "PUB", at: "all" }], vec![]))
}

pub fn resume_res(s: &St, m: &ResumeResMsg) -> Option<Step> {
    if !(s.cs == Conn::RESUMING) {
        return None;
    }
    if m.part == Part::res {
        return Some(done(s, St { cs: Conn::ACTIVE, wait: Wait::NONE, late: false, ..s.clone() }, "SES.C.RESUMING.resume_ok", vec![], vec![Fx::app_resumed], vec![Seam { fx: SeamFx::rooms_snapshot, to: "ROOM", at: "all" }, Seam { fx: SeamFx::aff_resume_check, to: "AFF", at: "all" }, Seam { fx: SeamFx::pub_resume_check, to: "PUB", at: "all" }, Seam { fx: SeamFx::media_repair, to: "LINK", at: "all" }], vec![]));
    }
    Some(done(s, St { wait: Wait::NONE, cs: Conn::ACTIVE, late: false, ..s.clone() }, "SES.C.RESUMING.resume_2008", vec![], vec![Fx::app_rebuilt], vec![Seam { fx: SeamFx::floor_down_all, to: "FLR", at: "all" }, Seam { fx: SeamFx::rooms_down_all, to: "ROOM", at: "all" }, Seam { fx: SeamFx::media_close_all, to: "LINK", at: "all" }, Seam { fx: SeamFx::rooms_rejoin, to: "ROOM", at: "all" }, Seam { fx: SeamFx::pub_reregister_all, to: "PUB", at: "all" }], vec![]))
}

pub fn drop(s: &St, c: i64) -> Step {
    if c == 1008 || c == 2001 || c == 4006 || c == 4007 || c == 2010 {
        return done(s, St { cs: Conn::DISCONNECTED, sock: Sock::CLOSED, wait: Wait::NONE, hb: false, ..s.clone() }, "SES.C.any.drop_final", vec![], vec![Fx::app_disconnected], vec![Seam { fx: SeamFx::floor_down_all, to: "FLR", at: "all" }, Seam { fx: SeamFx::rooms_close_all, to: "ROOM", at: "all" }, Seam { fx: SeamFx::media_close_all, to: "LINK", at: "all" }], vec![]);
    }
    if c == 2009 || c == 5004 {
        return done(s, St { cs: Conn::CONNECTING, sock: Sock::CLOSED, wait: Wait::NONE, hb: false, sid: 0, late: false, ..s.clone() }, "SES.C.any.drop_reclaimed", vec![], vec![], vec![Seam { fx: SeamFx::floor_down_all, to: "FLR", at: "all" }, Seam { fx: SeamFx::rooms_down_all, to: "ROOM", at: "all" }, Seam { fx: SeamFx::media_close_all, to: "LINK", at: "all" }], vec![]);
    }
    if s.sid != 0 {
        return done(s, St { cs: Conn::RESUMING, sock: Sock::CLOSED, wait: Wait::NONE, hb: false, late: if s.cs == Conn::ACTIVE || s.wait == Wait::RESUME { false } else { s.late }, ..s.clone() }, "SES.C.any.drop_carry", vec![], vec![], vec![], vec![]);
    }
    done(s, St { cs: Conn::CONNECTING, sock: Sock::CLOSED, wait: Wait::NONE, hb: false, ..s.clone() }, "SES.C.any.drop", vec![], vec![], vec![], vec![])
}

pub fn late(s: &St) -> Option<Step> {
    if !(s.cs == Conn::RESUMING && !s.late) {
        return None;
    }
    Some(done(s, St { late: true, ..s.clone() }, "SES.C.RESUMING.window_passed", vec![], vec![], vec![], vec![]))
}

pub fn disconnect(s: &St) -> Option<Step> {
    if !(s.cs != Conn::DISCONNECTED) {
        return None;
    }
    if s.cs == Conn::ACTIVE {
        return Some(done(s, St { cs: Conn::DISCONNECTED, sock: Sock::CLOSED, wait: Wait::NONE, hb: false, ..s.clone() }, "SES.C.ACTIVE.disconnect", vec![Tx::Leave], vec![Fx::app_disconnected], vec![Seam { fx: SeamFx::floor_down_all, to: "FLR", at: "all" }, Seam { fx: SeamFx::rooms_close_all, to: "ROOM", at: "all" }, Seam { fx: SeamFx::media_close_all, to: "LINK", at: "all" }], vec![]));
    }
    Some(done(s, St { cs: Conn::DISCONNECTED, sock: Sock::CLOSED, wait: Wait::NONE, hb: false, ..s.clone() }, "SES.C.any.disconnect", vec![], vec![Fx::app_disconnected], vec![Seam { fx: SeamFx::floor_down_all, to: "FLR", at: "all" }, Seam { fx: SeamFx::rooms_close_all, to: "ROOM", at: "all" }, Seam { fx: SeamFx::media_close_all, to: "LINK", at: "all" }], vec![]))
}

pub fn token_aged(s: &St) -> Step {
    done(s, St { token: Token::EXPIRED, ..s.clone() }, "SES.C.any.token_expired", vec![], vec![], vec![], vec![])
}

pub fn expire(s: &St, t: TimerName) -> Option<Step> {
    if !armed(s).contains(&t) {
        return None;
    }
    match t {
        TimerName::TBind => {
            Some(done(s, St { sock: Sock::CLOSED, wait: Wait::NONE, ..s.clone() }, "SES.C.any.TBind", vec![], vec![], vec![], vec![]))
        }
        TimerName::TToken => {
            Some(done(s, St { wait: Wait::NONE, ..s.clone() }, "SES.C.CONNECTING.TToken", vec![], vec![], vec![], vec![]))
        }
        TimerName::TReq => {
            Some(done(s, St { sock: Sock::CLOSED, wait: Wait::NONE, hb: false, ..s.clone() }, "SES.C.any.TReq", vec![], vec![], vec![], vec![]))
        }
        TimerName::THb => {
            Some(done(s, s.clone(), "SES.C.any.THb", vec![Tx::Heartbeat], vec![], vec![], vec![]))
        }
        TimerName::Backoff => {
            if s.cs == Conn::CONNECTING && s.token == Token::NONE && s.tries < counts::CBackoff {
                return Some(done(s, St { wait: Wait::TOKEN, asked: true, tries: s.tries + 1, ..s.clone() }, "SES.C.CONNECTING.Backoff_token", vec![], vec![Fx::token_fetch], vec![], vec![]));
            }
            if s.tries < counts::CBackoff {
                return Some(done(s, St { sock: Sock::OPENING, tries: s.tries + 1, ..s.clone() }, "SES.C.any.Backoff", vec![], vec![], vec![], vec![]));
            }
            if s.cs == Conn::RESUMING {
                return Some(done(s, St { cs: Conn::DISCONNECTED, ..s.clone() }, "SES.C.RESUMING.Backoff_exhaust", vec![], vec![Fx::app_disconnected], vec![Seam { fx: SeamFx::floor_down_all, to: "FLR", at: "all" }, Seam { fx: SeamFx::rooms_close_all, to: "ROOM", at: "all" }, Seam { fx: SeamFx::media_close_all, to: "LINK", at: "all" }], vec![]));
            }
            Some(done(s, St { cs: Conn::DISCONNECTED, ..s.clone() }, "SES.C.CONNECTING.Backoff_exhaust", vec![], vec![Fx::app_disconnected], vec![Seam { fx: SeamFx::rooms_close_all, to: "ROOM", at: "all" }, Seam { fx: SeamFx::media_close_all, to: "LINK", at: "all" }], vec![]))
        }
        TimerName::TStable => {
            Some(done(s, St { tries: 0, ..s.clone() }, "SES.C.any.TStable", vec![], vec![], vec![], vec![]))
        }
    }
}

#[cfg(feature = "serde")]
pub fn call_json(entry: &str, s: &St, a: &[serde_json::Value]) -> Result<Option<Step>, String> {
    fn arg<T: serde::de::DeserializeOwned>(a: &[serde_json::Value], i: usize) -> Result<T, String> {
        serde_json::from_value(a.get(i).cloned().unwrap_or(serde_json::Value::Null)).map_err(|e| format!("인자 {i}: {e}"))
    }
    Ok(match entry {
        "connect" => connect(s),
        "tokenRes" => token_res(s, arg::<Token>(a, 0)?, arg::<bool>(a, 1)?),
        "sockOpen" => sock_open(s),
        "bindRes" => bind_res(s, &arg::<BindResMsg>(a, 0)?),
        "resumeRes" => resume_res(s, &arg::<ResumeResMsg>(a, 0)?),
        "drop" => Some(drop(s, arg::<i64>(a, 0)?)),
        "late" => late(s),
        "disconnect" => disconnect(s),
        "tokenAged" => Some(token_aged(s)),
        "expire" => expire(s, arg::<TimerName>(a, 0)?),
        _ => return Err(format!("모르는 입구 {entry}")),
    })
}
