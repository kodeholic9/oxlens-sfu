// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:RULE-CHAT-MSG-ID · 연:RULE-CHAT-TALK-UPDATE · 정:IMPL-CHAT-TALK · model: claude-opus-5-5
//! 1층 — 멤버가 발언 기록 갱신(`:end` · `:rec`)의 `msg_id` 를 셈해 보통 글로 먼저 보내도 받지 않는다(서버 몫 사용자 해시 칸은 예약) — 그래서 끝 · 녹취 갱신이 저장된다.

use common::system::Visibility;
use common::talk::Report;
use oxhubd::chat::store::{Dir, Sent, Store};
use oxhubd::chat::{Chat, Limits};
use oxsig::msg::{ChatKind, TalkState};
use oxsig::{Code, Op};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_member_cannot_squat_the_talk_update_ids() {
    let st = Store::open("memory:", Visibility::Shared).expect("store");
    st.create_space("R", None).expect("space");
    st.join("R", "mallory", None, Some(1)).expect("join");
    st.join("R", "alice", None, Some(2)).expect("join");
    let talk_id = common::talk::talk_id(1_000);
    let start = Report::Start { talk_id: talk_id.clone(), room_id: "R".into(), user_id: "alice".into(), start: 1_000, deadline: 61_000, sfu_id: "s".into() };
    assert!(matches!(st.talk(&start, Some(1_000)), Ok(Sent::Fresh { .. })), "stand — the talk record is written");
    let chat = Chat::new(st, Limits::default());
    let plain = chat.handle("mallory", "s1", Op::Message, serde_json::json!({ "space_id": "R", "msg_id": "m-1", "content": "hi" }), 64).await;
    assert!(plain.is_ok(), "positive control — an ordinary message from the member");
    for tail in [":end", ":rec"] {
        let id = common::talk::update_msg_id(&talk_id, tail);
        let r = chat.handle("mallory", "s1", Op::Message, serde_json::json!({ "space_id": "R", "msg_id": id, "content": "squat" }), 64).await;
        assert_eq!(r.err().map(|f| f.code), Some(Code::InvalidPayload.num()), "연:RULE-CHAT-MSG-ID — the {tail} update id is the server's, not a member's");
    }
    let end = Report::End { talk_id: talk_id.clone(), state: TalkState::Ok, reason: None, duration_ms: 900 };
    assert!(chat.store.talk(&end, Some(2_000)).is_ok(), "the end update lands");
    let fid = oxhubd::chat::store::new_file_id();
    let row = oxhubd::chat::store::FileRow { id: fid.clone(), space_id: "R".into(), uploader: "rec-n1-R".into(), origin: oxhubd::chat::store::Origin::Rec, name: "a.ogg".into(), mime: "audio/ogg".into(), size: 10, state: oxhubd::chat::store::FileState::Created, w: None, h: None, thumb: false, msg_id: None, created_t: 1, expires_at: u64::MAX / 4 };
    chat.store.file_create(&row, false).expect("rec file");
    chat.store.file_done(&fid, 10, (None, None, false), 2).expect("done");
    let rec = Report::Rec { talk_id: talk_id.clone(), path: format!("files/{fid}"), size: 10, mime: "audio/ogg".into(), duration_ms: 900 };
    assert!(chat.store.talk(&rec, Some(2_100)).is_ok(), "the rec update lands");
    let page = chat.store.history("alice", "R", Dir::Latest, 50).expect("history");
    let ups: Vec<_> = page.relations.iter().filter(|m| m.kind == Some(ChatKind::TalkUpdate)).collect();
    assert_eq!(ups.len(), 1, "정:IMPL-CHAT-TALK — the talk's update is stored (one per talk in relations)");
    let info = ups[0].talk.clone().expect("update carries the talk state");
    assert_eq!((info.state, info.rec.is_some(), ups[0].user_id.as_str()), (TalkState::Ok, true, "alice"), "the end and the recording both reached the record — not a member's squat");
}
