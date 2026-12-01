// author: kodeholic (powered by Claude)
// spec: v1.14 · 정:IMPL-OPS-BOT-UNIT · 운영:RULE-READ-BOT-DIAG · 정:IMPL-CFG-SYSTEM-FILE · 정:RULE-BUS-KEYSPACE · model: claude-opus-5-5
//! 봇 방 진단 파일의 자리 — `<[data] root>/bot/{room_id}/{node}.jsonl` · 쓰는 쪽(봇 유닛)과 읽는 쪽(hub)이 같은 함수를 부른다 · 방 id · node 가 키 조각으로 무효이거나 `.` · `..` 이면 자리가 없다.

use std::path::{Path, PathBuf};

pub const DIR: &str = "bot";
pub const EXT: &str = "jsonl";

pub fn piece_ok(s: &str) -> bool {
    crate::keyspace::valid_piece(s) && s != "." && s != ".." && !s.contains('\0')
}

pub fn room_dir(root: &Path, room: &str) -> Option<PathBuf> {
    piece_ok(room).then(|| root.join(DIR).join(room))
}

pub fn file_of(root: &Path, room: &str, node: &str) -> Option<PathBuf> {
    if !piece_ok(node) {
        return None;
    }
    room_dir(root, room).map(|d| d.join(format!("{node}.{EXT}")))
}

pub fn node_of(file_name: &str) -> Option<&str> {
    file_name.strip_suffix(&format!(".{EXT}")).filter(|n| piece_ok(n))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_is_room_then_node_and_refuses_bad_pieces() {
        let root = Path::new("/d");
        assert_eq!(file_of(root, "r1", "node-a"), Some(PathBuf::from("/d/bot/r1/node-a.jsonl")));
        for bad in ["", ".", "..", "a/b", "a*", "a#"] {
            assert_eq!(file_of(root, bad, "n"), None, "room {bad:?}");
            assert_eq!(file_of(root, "r", bad), None, "node {bad:?}");
        }
        assert_eq!(node_of("node-a.jsonl"), Some("node-a"));
        assert_eq!(node_of("node-a.json"), None);
        assert_eq!(node_of("..jsonl"), None);
    }
}
