// author: kodeholic (powered by Claude)
// spec: v1.13 · 정:RULE-FLR-SERVER-SCOPE · 연:FLR.S · 연:RULE-FLR-SEQ · 연:FLR.S.ws.join · 정:IMPL-FLR-MEMBER-JOIN · 연:FLR.S.ws.half_away · model: claude-opus-5-5
//! 1층 발언권 판정 로직 — `flr::core` 는 생성 서버 상태기(`protocol/out/floor/server/floor_server.ts`)의 이식이다. 같은 원천의 검증 모형 발자취를 재생하며 TS 생성 코드가 부른 서버 입구마다(앞 상태 · 인자 → 다음 상태 · 라벨 · 보낸 것 · 효과 · 걸린 타이머) 적은 호출 벡터(`testdata/spec/protocol/out/floor/server/floor_server_vectors.json` — sync:server)를 제품 상태기에 그대로 넣어 견준다 · 벡터에 없는 경계(일련번호 감김 · 재입장 칸)는 따로 잰다(context 202612/20261210c U4-9 · U4-6 · U4-7).

use std::collections::BTreeMap;
use std::path::PathBuf;

use oxsfud::flr::core::{Floor, Fx, G, Msg, Mt, Out, P, Part, Step, Waiter};
use serde_json::{Value, json};

fn vectors() -> Value {
    let spec = match std::env::var("OXLENS_SPEC") {
        Ok(p) => PathBuf::from(p),
        Err(_) => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/spec"),
    };
    let p = spec.join("protocol/out/floor/server/floor_server_vectors.json");
    let text = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("server call vectors {} unreadable: {e}", p.display()));
    serde_json::from_str(&text).expect("vector json")
}

fn user(v: &Value) -> Option<String> {
    v.as_str().filter(|s| !s.is_empty()).map(str::to_string)
}

fn g_of(s: &str) -> G {
    match s {
        "IDLE" => G::Idle,
        "TAKEN" => G::Taken,
        "PREVOKE" => G::Prevoke,
        x => panic!("g {x}"),
    }
}

fn p_of(s: &str) -> P {
    match s {
        "NP_IDLE" => P::NpIdle,
        "NP_TAKEN" => P::NpTaken,
        "PERMITTED" => P::Permitted,
        "PREVOKE" => P::Prevoke,
        "NPSENDS" => P::NpSends,
        "RELEASING" => P::Releasing,
        x => panic!("part {x}"),
    }
}

fn mt_of(s: &str) -> Mt {
    match s {
        "REQUEST" => Mt::Request,
        "GRANTED" => Mt::Granted,
        "TAKEN" => Mt::Taken,
        "DENY" => Mt::Deny,
        "RELEASE" => Mt::Release,
        "IDLE" => Mt::Idle,
        "REVOKE" => Mt::Revoke,
        "QPOS_REQ" => Mt::QposReq,
        "QINFO" => Mt::Qinfo,
        "ACK" => Mt::Ack,
        "RTP" => Mt::Rtp,
        x => panic!("msg {x}"),
    }
}

fn mt_name(t: Mt) -> &'static str {
    match t {
        Mt::Request => "REQUEST",
        Mt::Granted => "GRANTED",
        Mt::Taken => "TAKEN",
        Mt::Deny => "DENY",
        Mt::Release => "RELEASE",
        Mt::Idle => "IDLE",
        Mt::Revoke => "REVOKE",
        Mt::QposReq => "QPOS_REQ",
        Mt::Qinfo => "QINFO",
        Mt::Ack => "ACK",
        Mt::Rtp => "RTP",
    }
}

fn u32_of(v: &Value) -> u32 {
    v.as_u64().unwrap_or_else(|| panic!("number {v}")) as u32
}

fn floor_of(s: &Value, qmax: usize, t2_full: u32) -> Floor {
    let mut f = Floor::new(qmax, t2_full);
    f.g = g_of(s["g"].as_str().expect("g"));
    f.speaker = user(&s["speaker"]);
    f.sprio = u32_of(&s["sprio"]);
    f.revoking = user(&s["revoking"]);
    f.rprio = u32_of(&s["rprio"]);
    f.rcause_g = u32_of(&s["rcauseG"]);
    f.queue = s["queue"].as_array().expect("queue").iter().map(|w| Waiter { u: w["u"].as_str().expect("u").to_string(), p: u32_of(&w["p"]), pre: w["pre"].as_bool().expect("pre") }).collect();
    f.succ = s["succ"].as_bool().expect("succ");
    f.rtp_seen = s["rtpSeen"].as_bool().expect("rtpSeen");
    f.first_rtp = s["firstRtp"].as_bool().expect("firstRtp");
    f.c20 = u32_of(&s["c20"]);
    f.c7 = u32_of(&s["c7"]);
    f.idle_bcast = s["idleBcast"].as_bool().expect("idleBcast");
    f.prev = user(&s["prev"]);
    f.members = s["members"].as_array().expect("members").iter().map(|u| u.as_str().expect("member").to_string()).collect();
    f.seq = u32_of(&s["seq"]);
    for (u, part) in s["part"].as_object().expect("part") {
        let b = |k: &str| s[k][u].as_bool().unwrap_or_else(|| panic!("{k}[{u}]"));
        let n = |k: &str| u32_of(&s[k][u]);
        f.parts.insert(u.clone(), Part { part: Some(p_of(part.as_str().expect("part"))), pub_room: b("pub"), perm: b("perm"), retry: b("retry"), released: b("released"), g_taken: b("gTaken"), c8: n("c8"), c21: n("c21"), rcause: n("rcause") });
    }
    f
}

fn snap(f: &Floor, users: &[String]) -> Value {
    let per = |get: &dyn Fn(&Part) -> Value| -> Value {
        let m: serde_json::Map<String, Value> = users.iter().map(|u| (u.clone(), get(&f.parts.get(u).cloned().unwrap_or_default()))).collect();
        Value::Object(m)
    };
    let mut members: Vec<&String> = f.members.iter().collect();
    members.sort();
    json!({
        "g": f.g.as_str(), "speaker": f.speaker, "sprio": f.sprio, "revoking": f.revoking, "rprio": f.rprio, "rcauseG": f.rcause_g,
        "queue": f.queue.iter().map(|w| json!({ "u": w.u, "p": w.p, "pre": w.pre })).collect::<Vec<_>>(),
        "succ": f.succ, "rtpSeen": f.rtp_seen, "firstRtp": f.first_rtp, "c20": f.c20, "c7": f.c7, "idleBcast": f.idle_bcast, "prev": f.prev,
        "members": members, "seq": f.seq,
        "part": per(&|p| json!(p.part.map(|x| x.as_str()).unwrap_or("NP_IDLE"))),
        "pub": per(&|p| json!(p.pub_room)), "perm": per(&|p| json!(p.perm)), "retry": per(&|p| json!(p.retry)), "released": per(&|p| json!(p.released)),
        "gTaken": per(&|p| json!(p.g_taken)), "c8": per(&|p| json!(p.c8)), "c21": per(&|p| json!(p.c21)), "rcause": per(&|p| json!(p.rcause)),
    })
}

fn out_key(to: &str, t: &str, a: &str, n: u64, d: u64, q: u64) -> String {
    format!("{to}|{t}|{a}|{n}|{d}|{q}")
}

fn by_to(mut v: Vec<String>) -> Vec<String> {
    v.sort_by(|x, y| x.split('|').next().cmp(&y.split('|').next()));
    v
}

fn outs(o: &[Out]) -> Vec<String> {
    by_to(o.iter().map(|o| out_key(&o.to, mt_name(o.m.t), o.m.a.as_deref().unwrap_or(""), o.m.n as u64, o.m.d as u64, o.m.q as u64)).collect())
}

fn want_outs(o: &Value) -> Vec<String> {
    by_to(o.as_array().expect("o").iter().map(|o| {
        let m = &o["m"];
        out_key(o["to"].as_str().expect("to"), m["t"].as_str().expect("t"), m["a"].as_str().unwrap_or(""), m["n"].as_u64().expect("n"), m["d"].as_u64().expect("d"), m["q"].as_u64().expect("q"))
    }).collect())
}

fn fx(st: &Step) -> Vec<String> {
    st.fx.iter().map(|x| match x {
        Fx::Bind(u) => format!("media.bind:{u}"),
        Fx::Release(u) => format!("media.release:{}", u.clone().unwrap_or_default()),
    }).collect()
}

fn want_fx(v: &Value) -> Vec<String> {
    v.as_array().expect("fx").iter().map(|x| format!("{}:{}", x["e"].as_str().expect("e"), x["u"].as_str().unwrap_or(""))).collect()
}

fn armed(f: &Floor, users: &[String]) -> Value {
    let part: BTreeMap<&String, Vec<&str>> = users.iter().map(|u| (u, f.armed_participant(u))).collect();
    json!({ "server": f.armed_server(), "part": part })
}

fn call(f: &mut Floor, e: &str, a: &[Value], t2_remain: u32) -> Step {
    let who = || a[0].as_str().expect("user").to_string();
    match e {
        "ServerRx" => {
            let u = who();
            let m = &a[1];
            let t = mt_of(m["t"].as_str().expect("t"));
            if t == Mt::Rtp {
                return f.rtp(&u);
            }
            f.server_rx(&u, &Msg::new(t, None, u32_of(&m["n"]), 0), a[2].as_bool().expect("half"), t2_remain)
        }
        "SrvT1" => f.t1(),
        "SrvT2" => f.t2(),
        "SrvT3" => f.t3(),
        "SrvT7" => f.t7(),
        "SrvT20" => f.t20(),
        "SrvT8" => f.t8(&who()),
        "SrvT9" => f.t9(&who()),
        "SrvT21" => f.t21(&who()),
        "PermDown" => f.perm_down(&who()),
        "PermUp" => f.perm_up(&who()),
        "Ready" => f.ready(&who()),
        "WsPubSelect" => f.ws_pub_select(&who()),
        "WsPubAway" => f.ws_pub_away(&who()),
        "WsHalfAway" => f.ws_half_away(&who()),
        "WsLeave" => f.ws_leave(&who()),
        "WsJoin" => f.ws_join(&who(), a[1].as_bool().expect("perm")),
        x => panic!("unknown entry {x}"),
    }
}

fn timer_of(e: &str) -> Option<(&'static str, bool)> {
    Some(match e {
        "SrvT1" => ("T1", false),
        "SrvT2" => ("T2", false),
        "SrvT3" => ("T3", false),
        "SrvT7" => ("T7", false),
        "SrvT20" => ("T20", false),
        "SrvT8" => ("T8", true),
        "SrvT9" => ("T9", true),
        "SrvT21" => ("T21", true),
        _ => return None,
    })
}

#[test]
fn the_product_floor_answers_every_generated_server_call_the_same() {
    let v = vectors();
    let rows = v["v"].as_array().expect("v");
    let (t2_remain, t2_full) = (u32_of(&v["t2_remain"]), u32_of(&v["t2_full"]));
    assert_eq!(rows.len() as u64, v["n"].as_u64().expect("n"), "stand check — the header counts the rows");
    assert!(rows.len() > 1000, "정:RULE-FLR-SERVER-SCOPE the vectors are not empty — a vacuous replay is red ({} rows)", rows.len());
    let mut bad: Vec<String> = Vec::new();
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for (i, r) in rows.iter().enumerate() {
        let e = r["e"].as_str().expect("e");
        seen.entry(e.to_string()).and_modify(|n| *n += 1).or_insert(1);
        let s = &r["s"];
        let users: Vec<String> = s["part"].as_object().expect("part").keys().cloned().collect();
        let mut f = floor_of(s, r["qmax"].as_u64().expect("qmax") as usize, t2_full);
        let a = r["a"].as_array().expect("a");
        let who = a.first().and_then(|x| x.as_str()).unwrap_or("");
        if let Some((t, per_user)) = timer_of(e) {
            let on = if per_user { f.armed_participant(who) } else { f.armed_server() };
            if !on.contains(&t) {
                bad.push(format!("#{i} {e}({who}) — the generated code fires {t} but the product does not arm it ({on:?})"));
            }
        }
        let st = call(&mut f, e, a, t2_remain);
        let want = &r["r"];
        let got_s = snap(&f, &users);
        if got_s != want["s"] {
            let d: Vec<String> = got_s.as_object().expect("snap").iter().filter(|(k, x)| want["s"][k.as_str()] != **x).map(|(k, x)| format!("{k}: product {x} · generated {}", want["s"][k.as_str()])).collect();
            bad.push(format!("#{i} {e}({who}) — state differs: {}", d.join(" · ")));
        }
        let want_l: Vec<&str> = want["l"].as_array().expect("l").iter().map(|l| l.as_str().expect("label")).collect();
        if st.labels != want_l {
            bad.push(format!("#{i} {e}({who}) — labels product {:?} · generated {want_l:?}", st.labels));
        }
        let (go, wo) = (outs(&st.out), want_outs(&want["o"]));
        if go != wo {
            bad.push(format!("#{i} {e}({who}) — sent product {go:?} · generated {wo:?}"));
        }
        let (gf, wf) = (fx(&st), want_fx(&want["fx"]));
        if gf != wf {
            bad.push(format!("#{i} {e}({who}) — effects product {gf:?} · generated {wf:?}"));
        }
        let ga = armed(&f, &users);
        if ga != want["armed"] {
            bad.push(format!("#{i} {e}({who}) — armed timers product {ga} · generated {}", want["armed"]));
        }
    }
    for need in ["ServerRx", "WsJoin", "WsLeave", "WsPubAway", "WsHalfAway", "WsPubSelect", "Ready", "PermDown", "PermUp", "SrvT1", "SrvT2", "SrvT3", "SrvT7", "SrvT8", "SrvT9", "SrvT20", "SrvT21"] {
        assert!(seen.get(need).copied().unwrap_or(0) > 0, "정:RULE-FLR-SERVER-SCOPE every server entry is exercised by the vectors — {need} has no row ({seen:?})");
    }
    for b in bad.iter().take(30) {
        println!("DIFF {b}");
    }
    assert!(bad.is_empty(), "정:RULE-FLR-SERVER-SCOPE the product floor (flr::core) is a port of the generated server state machine — {} of {} calls differ", bad.len(), rows.len());
}

fn room(users: &[&str]) -> Floor {
    let mut f = Floor::new(10, 30);
    for u in users {
        f.ws_join(u, true);
        f.ws_pub_select(u);
    }
    f
}

fn rx(f: &mut Floor, u: &str, t: Mt) -> Step {
    f.server_rx(u, &Msg::new(t, None, 0, 0), true, 30)
}

fn seqs(st: &Step, t: Mt) -> Vec<(String, u32)> {
    st.out.iter().filter(|o| o.m.t == t).map(|o| (o.to.clone(), o.m.q)).collect()
}

#[test]
fn a_broadcast_at_the_wrap_carries_one_number_to_everyone() {
    let mut f = room(&["a", "b", "c", "d"]);
    f.seq = 65_534;
    let st = rx(&mut f, "a", Mt::Request);
    let taken = seqs(&st, Mt::Taken);
    assert_eq!(taken.len(), 3, "stand check — three listeners are told");
    assert!(taken.iter().all(|(_, q)| *q == 65_535) && f.seq == 65_535, "연:RULE-FLR-SEQ one broadcast = one number below the wrap: {taken:?}");
    let st = rx(&mut f, "a", Mt::Release);
    let idle = seqs(&st, Mt::Idle);
    assert_eq!(idle.len(), 3, "stand check — the released speaker is not told IDLE, the three others are");
    assert!(idle.iter().all(|(_, q)| *q == 0), "연:RULE-FLR-SEQ the broadcast that wraps 65535 → 0 carries 0 to every listener (one number per broadcast, not one per listener): {idle:?}");
    assert_eq!(f.seq, 0, "연:RULE-FLR-SEQ the room number wraps to 0 once per broadcast, not once per listener");
    let st = f.ready("b");
    assert_eq!(seqs(&st, Mt::Idle), vec![("b".to_string(), 1)], "연:RULE-FLR-SEQ a unicast after a wrapped broadcast takes the next number for itself");
}

#[test]
fn a_rejoined_member_starts_with_zero_retransmission_and_revoke_counters() {
    let mut f = room(&["a", "b", "c"]);
    rx(&mut f, "a", Mt::Request);
    assert_eq!((f.parts["b"].c21, f.armed_participant("b")), (1, vec!["T21"]), "stand check — b owes an ACK for the TAKEN");
    f.ws_leave("b");
    let st = f.ws_join("b", true);
    assert_eq!(st.labels, vec!["FLR.S.ws.join"], "stand check — an ordinary re-join");
    assert_eq!(f.part_name("b"), "NP_TAKEN", "stand check — the re-joined member sees the floor taken");
    assert_eq!((f.parts["b"].c21, f.parts["b"].c8), (0, 0), "연:FLR.S.ws.join · 정:IMPL-FLR-MEMBER-JOIN a re-joined member starts with retransmit · revoke counters at 0");
    assert!(f.armed_participant("b").is_empty(), "연:FLR.S.ws.join the old TAKEN's retransmission does not follow the re-joined member — READY tells them once");
    f.ws_join("d", true);
    assert_eq!(f.armed_participant("b"), f.armed_participant("d"), "연:FLR.S.ws.join a re-joined member is the same as a fresh one");
}

#[test]
fn a_speakers_half_track_gone_returns_the_floor_without_a_release() {
    let mut f = room(&["a", "b"]);
    rx(&mut f, "a", Mt::Request);
    let st = f.ws_half_away("a");
    assert_eq!(st.labels.first().copied(), Some("FLR.S.ws.half_away"), "stand check — the half-away entry");
    assert!(st.labels.contains(&"FLR.S.G.TAKEN.client_release"), "연:FLR.S.ws.half_away the speaker's half track gone is the no-notice return (client_release), not a synthesized RELEASE");
    assert!(!st.out.iter().any(|o| o.to == "a" && o.m.t == Mt::Ack), "연:FLR.S.ws.half_away no ACK for a RELEASE the speaker never sent");
    assert!(!f.parts["a"].released, "연:FLR.S.ws.half_away the return does not set the after-release RTP mark");
    assert!(f.parts["a"].pub_room, "연:FLR.S.ws.half_away the publish room stays — only the half track went");
    assert_eq!(f.g, G::Idle, "stand check — the floor is idle after the return");
    let mut g = room(&["a", "b"]);
    rx(&mut g, "a", Mt::Request);
    g.server_rx("b", &Msg::new(Mt::Request, None, 5, 0), true, 30);
    assert_eq!(g.g, G::Prevoke, "stand check — a higher priority request starts revoking a");
    let st = g.ws_half_away("a");
    assert_eq!(g.g, G::Prevoke, "연:FLR.S.G.PREVOKE.client_release a revoking speaker's half track gone does nothing — T3 · T1 close the grace");
    assert!(st.out.is_empty(), "연:FLR.S.G.PREVOKE.client_release nothing is sent");
}
