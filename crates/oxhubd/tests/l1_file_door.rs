// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-CHAT-FILE-GUARD · model: claude-opus-5-5
//! 1층 가드 — 파일 모듈에서 막히는 파일 호출은 디스크 문(`disk.rs`)만 부른다. 문 밖의 `std::fs` · `tokio::fs` · `File::` · 경로 조회(`exists` · `is_file` · `metadata`)와, 메타 DB 자리 밖의 `spawn_blocking` 을 잡는다.

const BAD: [&str; 11] = ["std::fs", "tokio::fs", "File::", "OpenOptions", ".exists()", ".is_file()", ".is_dir()", ".metadata()", ".canonicalize()", "read_dir(", "rustix::"];

fn faults(name: &str, text: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (i, l) in text.lines().enumerate().filter(|(_, l)| !l.trim_start().starts_with("//")) {
        if name != "disk.rs" {
            out.extend(BAD.iter().filter(|b| l.contains(*b)).map(|b| format!("{name}:{} — {b}", i + 1)));
        }
        if l.contains("spawn_blocking") && !(l.contains("st.file_") || name == "http.rs" && l.contains("spawn_blocking(f)")) {
            out.push(format!("{name}:{} — spawn_blocking outside the metadata calls", i + 1));
        }
    }
    out
}

#[test]
fn only_the_door_touches_the_disk() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/chat/file");
    let mut seen = 0;
    let mut bad = Vec::new();
    for e in std::fs::read_dir(dir).expect("dir").flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        seen += 1;
        bad.extend(faults(&name, &std::fs::read_to_string(e.path()).expect("source")));
    }
    assert!(seen >= 9, "the module files are there ({seen})");
    assert!(bad.is_empty(), "S-sym-IMPL-CHAT-FILE-GUARD-4② 디스크 문 밖의 파일 호출: {bad:#?}");
}

#[test]
fn the_guard_sees_a_leak() {
    assert_eq!(faults("local.rs", "let a = std::fs::metadata(p);\ntokio::task::spawn_blocking(move || thumb());").len(), 2);
    assert!(faults("disk.rs", "std::fs::metadata(p)").is_empty() && faults("mod.rs", "spawn_blocking(move || st.file_gone(1))").is_empty());
}
