// author: kodeholic (powered by Claude)
// spec: v1.12 · 연:SES.op.RESUME · 연:RULE-SES-RESUME-APP-VALUE · 정:IMPL-SES-RESUME · model: claude-opus-5-6
//! 1층 제어 층 — 이어받기 응답의 서버 몫은 그 사람의 발행 방을 싣는다: 고르기 전에는 없고 · 고르면 그 방 · 옮기면 옮긴 방 · 빼면 다시 없다(context 202612/20261229a).

mod support;

use common::envelope::CallKind;
use oxsfud::ops::{self};

use support::*;

#[test]
fn resume_part_tells_the_publish_room_this_server_knows() {
    let _g = serial();
    let (r1, r2) = (room(&tag("rpr-1")), room(&tag("rpr-2")));
    let u = subscriber(&tag("rpr-u"));
    enter(&u.p, &r1);
    enter(&u.p, &r2);
    let ask = || ops::rooms::resume(&envelope(CallKind::Resume, Some(&u.p.user), Some(&u.p.sid))).expect("stand check — RESUME answers")["pub_room"].clone();
    assert!(ask().is_null(), "RULE-SES-RESUME-APP-VALUE① no publish room is selected — the part carries none");
    ops::media::move_pub(&u.p, Some(&r1), None).expect("stand check — pub_select r1");
    assert_eq!(ask().as_str(), Some(r1.id.as_str()), "RULE-SES-RESUME-APP-VALUE① the selected publish room rides the part");
    ops::media::move_pub(&u.p, Some(&r2), None).expect("stand check — pub_select r2");
    assert_eq!(ask().as_str(), Some(r2.id.as_str()), "RULE-SES-RESUME-APP-VALUE① a switch whose answer was lost is still told");
    oxsfud::aff::set_pub_room(&u.p, None);
    assert!(ask().is_null(), "RULE-SES-RESUME-APP-VALUE① a deselect whose answer was lost is still told");
}
