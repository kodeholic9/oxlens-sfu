// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:RULE-CFG-THREE-PLACES · 정책:logging · 정책:media · 정책:floor · 정책:hub · 정책:quota · 정책:hook · model: claude-opus-5-5
//! 1층 정책 거울 = 정책서 생성본 — 정책서가 지은 `policy/out/policy.rs`(키 · 기본값 · 범위 · 교차 규칙 · `sync:server` 가 `testdata/spec/policy/out/` 로 옮긴다)와 거울 `common::policy` 에 같은 정책 파일을 넣어 기동 성패 · 읽은 값이 같다. 넣는 파일은 키 표(`keys.json`)에서 짓는다 — 키마다 기본값 · 범위 끝 · 끝 하나 밖 · 0 · enum 값 · 모르는 값, 같은 묶음 두 키의 끝 짝(교차 규칙은 모두 한 묶음 안).

use std::path::{Path, PathBuf};

use serde_json::Value;

#[allow(dead_code, non_camel_case_types, clippy::all)]
#[path = "../../../testdata/spec/policy/out/policy.rs"]
mod book;

fn spec_dir() -> PathBuf {
    if let Ok(p) = std::env::var("OXLENS_SPEC") {
        return PathBuf::from(p);
    }
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/spec")
}

fn keys() -> Vec<Value> {
    let p = spec_dir().join("policy/out/keys.json");
    let text = std::fs::read_to_string(&p).unwrap_or_else(|e| panic!("정책서 키 표 없음 {}: {e} — context/spec 에서 npm run sync:server", p.display()));
    serde_json::from_str::<Value>(&text).expect("keys.json")["keys"].as_array().expect("keys").clone()
}

fn toml_value(v: &Value) -> String {
    match v {
        Value::String(s) => format!("\"{s}\""),
        Value::Array(a) => format!("[{}]", a.iter().map(toml_value).collect::<Vec<_>>().join(", ")),
        other => other.to_string(),
    }
}

fn values(k: &Value) -> Vec<String> {
    let ty = &k["ty"];
    let mut out = vec![toml_value(&k["def"])];
    match ty["k"].as_str().unwrap_or("") {
        "enum" => {
            out.extend(ty["values"].as_array().expect("values").iter().map(toml_value));
            out.push("\"no_such_value\"".into());
        }
        "string[]" => out.push("[]".into()),
        "u32[]" => out.extend(["[]".to_string(), "[1]".to_string()]),
        _ => {
            out.push("0".into());
            for edge in [ty["min"].as_u64(), ty["max"].as_u64()].into_iter().flatten() {
                out.push(edge.to_string());
                out.push((edge + 1).to_string());
                if edge > 0 {
                    out.push((edge - 1).to_string());
                }
            }
        }
    }
    out
}

fn shape(debug: String) -> String {
    debug.to_lowercase().replace('_', "")
}

fn same(text: &str) -> Option<String> {
    let (b, m) = (book::Policy::parse(text), common::policy::Policy::parse(text));
    match (b, m) {
        (Ok(b), Ok(m)) if shape(format!("{b:?}")) == shape(format!("{m:?}")) => None,
        (Ok(b), Ok(m)) => Some(format!("{text:?} — 읽은 값이 다르다\n  생성본 {b:?}\n  거울   {m:?}")),
        (Err(_), Err(_)) => None,
        (b, m) => Some(format!("{text:?} — 기동 성패가 다르다 · 생성본 {:?} · 거울 {:?}", b.map(|_| "ok"), m.map(|_| "ok"))),
    }
}

#[test]
fn the_mirror_boots_and_reads_what_the_policy_book_does() {
    let ks = keys();
    assert!(ks.len() >= 40, "stand check — the key table was read ({})", ks.len());
    let mut texts = vec![String::new()];
    for k in &ks {
        let (g, key) = (k["group"].as_str().expect("group"), k["key"].as_str().expect("key"));
        texts.extend(values(k).into_iter().map(|v| format!("[{g}]\n{key} = {v}\n")));
    }
    for (i, a) in ks.iter().enumerate() {
        for b in ks.iter().skip(i + 1).filter(|b| b["group"] == a["group"]) {
            for va in values(a) {
                for vb in values(b) {
                    texts.push(format!("[{}]\n{} = {va}\n{} = {vb}\n", a["group"].as_str().expect("group"), a["key"].as_str().expect("key"), b["key"].as_str().expect("key")));
                }
            }
        }
    }
    let bad: Vec<String> = texts.iter().filter_map(|t| same(t)).collect();
    assert!(
        bad.is_empty(),
        "정:RULE-CFG-THREE-PLACES — common::policy 는 정책서 생성본 그대로(키 · 기본값 · 범위 · 교차 규칙): 정책 파일 {} 중 어긋남 {}\n{}",
        texts.len(),
        bad.len(),
        bad.iter().take(8).cloned().collect::<Vec<_>>().join("\n")
    );
}
