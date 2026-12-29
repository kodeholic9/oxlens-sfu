// author: kodeholic (powered by Claude)
// spec: v1.12 · 연:PUB.S.room_gone · 연:RULE-AFF-NO-ROOM · 연:RULE-PUB-REMOVE-FORM · 정:IMPL-PUB-TRACK-SET · model: claude-opus-5-6
//! 1층 제어 층 — 발행한 방을 잃으면(떠남 · 강퇴 · 방 닫힘) 같은 서버에 다른 방이 남아 있어도 그 방의 발행이 전이중 · 반이중 모두 지워진다.
//! 발언 방을 비운 뒤 떠나도 같고, 다른 방으로 옮겨 간 발행은 남는다(context 202612/20261229a §9).

mod support;

use oxsfud::gc::Why;
use oxsfud::ops;
use oxsig::msg::{Duplex, Kind};

use support::*;

fn left(user: &str) -> Vec<String> {
    sfu().pubs.get(user).map(|c| c.streams().iter().map(|s| s.track_id.clone()).collect()).unwrap_or_default()
}

#[test]
fn losing_the_published_room_ends_half_and_full_alike() {
    let _g = serial();
    for why in [Why::Leave, Why::Kick, Why::Destroy] {
        let (r1, r2) = (room(&tag("lep-1")), room(&tag("lep-2")));
        let u = subscriber(&tag("lep-u"));
        enter(&u.p, &r1);
        enter(&u.p, &r2);
        ops::media::move_pub(&u.p, Some(&r1), None).expect("stand check — pub_select r1");
        let (h, _) = published(&u.p, &r1.id, Kind::Audio, Duplex::Half);
        let (f, _) = published(&u.p, &r1.id, Kind::Video, Duplex::Full);
        list(&f, true);
        assert_eq!(left(&u.p.user).len(), 2, "stand check — both are published");
        oxsfud::gc::leave(&u.p, &r1.id, why, false);
        assert_eq!(left(&u.p.user), Vec::<String>::new(), "PUB.S.room_gone {} — the half {} and the full {} end with the room they were published in", why.as_str(), h.track_id, f.track_id);
    }
}

#[test]
fn a_deselect_before_the_leave_does_not_keep_the_publish() {
    let _g = serial();
    let (r1, r2) = (room(&tag("led-1")), room(&tag("led-2")));
    let u = subscriber(&tag("led-u"));
    enter(&u.p, &r1);
    enter(&u.p, &r2);
    ops::media::move_pub(&u.p, Some(&r1), None).expect("stand check — pub_select r1");
    published(&u.p, &r1.id, Kind::Audio, Duplex::Half);
    let (f, _) = published(&u.p, &r1.id, Kind::Video, Duplex::Full);
    list(&f, true);
    ops::media::move_pub(&u.p, None, None).expect("stand check — pub_deselect");
    assert_eq!(left(&u.p.user).len(), 2, "RULE-AFF-NO-ROOM a deselect alone keeps the publish");
    oxsfud::gc::leave(&u.p, &r1.id, Why::Leave, false);
    assert_eq!(left(&u.p.user), Vec::<String>::new(), "PUB.S.room_gone the publish ends with the room even after a deselect");
}

#[test]
fn a_publish_moved_to_another_room_survives_the_leave_of_the_old_one() {
    let _g = serial();
    let (r1, r2) = (room(&tag("lem-1")), room(&tag("lem-2")));
    let u = subscriber(&tag("lem-u"));
    enter(&u.p, &r1);
    enter(&u.p, &r2);
    ops::media::move_pub(&u.p, Some(&r1), None).expect("stand check — pub_select r1");
    published(&u.p, &r1.id, Kind::Audio, Duplex::Half);
    ops::media::move_pub(&u.p, Some(&r2), None).expect("stand check — pub_select r2");
    oxsfud::gc::leave(&u.p, &r1.id, Why::Kick, false);
    assert_eq!(left(&u.p.user).len(), 1, "PUB.S.room_gone only the room the publish is in ends it");
}
