// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:RULE-ROOM-MEDIA-CODECS · 연:ERR.band.1 · 정:RULE-BUS-REQUEST · model: claude-opus-5-5
//! 1층 — 입력을 말없이 채우거나 엉뚱한 목록으로 답하지 않는다: 방 생성 `media_codecs` 의 audio 거절은 `details.supported` 에 audio 지원 표를 싣는다(video 표가 아니다) · op 봉투에 `sid` · `pc_mode` 가 없으면 `2pc` · 빈 세션 번호로 채우지 않고 거절한다.

mod support;

use common::envelope::CallKind;
use oxsfud::ops::{self, handle::Ctx};
use oxsig::Code;
use oxsig::msg::PcMode;
use serde_json::json;

use support::*;

#[test]
fn a_refused_room_codec_lists_the_supported_codecs_of_its_own_kind() {
    let _g = serial();
    let _ = sfu();
    let ask = |id: &str, codecs: serde_json::Value| {
        let mut e = envelope(CallKind::CreateRoom, None, None);
        e.body = json!({ "room_id": tag(id), "name": id, "media_codecs": codecs });
        drive(ops::rooms::create(&e)).expect_err("refused")
    };
    let a = ask("pcmu", json!({ "audio": "PCMU" }));
    assert_eq!((a.code, a.details.clone()), (Code::CodecRequired.num(), Some(json!({ "supported": ["opus"] }))), "연:RULE-ROOM-MEDIA-CODECS — an audio refusal lists the audio codecs");
    let v = ask("vp9", json!({ "video": "VP9" }));
    assert_eq!((v.code, v.details.clone()), (Code::CodecRequired.num(), Some(json!({ "supported": ["VP8", "H264"] }))), "positive control — a video refusal lists the video codecs");
}

#[test]
fn an_op_envelope_without_sid_or_pc_mode_is_refused_not_filled() {
    let mut e = envelope(CallKind::Op, Some("u1"), Some("s1"));
    e.pc_mode = Some(PcMode::One);
    let ok = Ctx::from(&e).expect("positive control — a full op envelope");
    assert_eq!((ok.sid.as_str(), ok.pc_mode), ("s1", PcMode::One));
    let mut no_mode = e.clone();
    no_mode.pc_mode = None;
    assert_eq!(Ctx::from(&no_mode).err().map(|f| f.code), Some(Code::InternalError.num()), "정:RULE-BUS-REQUEST — no pc_mode is not a silent 2pc");
    let mut no_sid = e.clone();
    no_sid.sid = None;
    assert_eq!(Ctx::from(&no_sid).err().map(|f| f.code), Some(Code::InternalError.num()), "정:RULE-BUS-REQUEST — no sid is not a silent empty session");
}
