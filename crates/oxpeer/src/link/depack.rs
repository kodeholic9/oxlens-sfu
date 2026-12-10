// author: kodeholic (powered by Claude)
// spec: v1.14 · SDK:RULE-PLAT-SERVER · model: claude-opus-5-5
//! RTP 꼴 → 코덱 원래 꼴(SDK:RULE-PLAT-SERVER 수신 단위 · 시각 — ★조립은 디코딩이 아니다).
//! VP8 은 페이로드 서술자를 뗀다(RFC 7741) · H264 는 단일 NAL · STAP-A · FU-A 를 Annex-B 로 잇는다(RFC 6184 · `packetization-mode=1`) · Opus 는 패킷 하나가 프레임 하나다.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Codec {
    Opus,
    Vp8,
    H264,
    Other,
}

impl Codec {
    pub(crate) fn of(name: &str) -> Codec {
        match name.to_ascii_lowercase().as_str() {
            "opus" => Codec::Opus,
            "vp8" => Codec::Vp8,
            "h264" => Codec::H264,
            _ => Codec::Other,
        }
    }

    pub(crate) fn clock(self, kind_video: bool) -> u32 {
        match self {
            Codec::Opus => 48_000,
            Codec::Vp8 | Codec::H264 => 90_000,
            Codec::Other if kind_video => 90_000,
            Codec::Other => 48_000,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Piece {
    pub data: Vec<u8>,
    pub start: bool,
    pub key: bool,
}

const ANNEX_B: [u8; 4] = [0, 0, 0, 1];
const NAL_IDR: u8 = 5;
const NAL_STAP_A: u8 = 24;
const NAL_FU_A: u8 = 28;

pub(crate) fn unpack(codec: Codec, p: &[u8]) -> Option<Piece> {
    match codec {
        Codec::Vp8 => vp8(p),
        Codec::H264 => h264(p),
        Codec::Opus | Codec::Other => Some(Piece { data: p.to_vec(), start: true, key: true }),
    }
}

fn vp8(p: &[u8]) -> Option<Piece> {
    let b0 = *p.first()?;
    let mut i = 1;
    if b0 & 0x80 != 0 {
        let x = *p.get(i)?;
        i += 1;
        if x & 0x80 != 0 {
            let pid = *p.get(i)?;
            i += if pid & 0x80 != 0 { 2 } else { 1 };
        }
        if x & 0x40 != 0 {
            i += 1;
        }
        if x & 0x30 != 0 {
            i += 1;
        }
    }
    let body = p.get(i..)?;
    if body.is_empty() {
        return None;
    }
    let start = b0 & 0x10 != 0 && b0 & 0x07 == 0;
    let key = start && body[0] & 0x01 == 0;
    Some(Piece { data: body.to_vec(), start, key })
}

fn h264(p: &[u8]) -> Option<Piece> {
    let h = *p.first()?;
    let t = h & 0x1f;
    match t {
        1..=23 => {
            let mut data = ANNEX_B.to_vec();
            data.extend_from_slice(p);
            Some(Piece { data, start: true, key: t == NAL_IDR })
        }
        NAL_STAP_A => {
            let mut data = Vec::with_capacity(p.len() + 8);
            let mut key = false;
            let mut i = 1;
            while i + 2 <= p.len() {
                let n = usize::from(u16::from_be_bytes([p[i], p[i + 1]]));
                i += 2;
                let nal = p.get(i..i + n)?;
                if nal.is_empty() {
                    return None;
                }
                key |= nal[0] & 0x1f == NAL_IDR;
                data.extend_from_slice(&ANNEX_B);
                data.extend_from_slice(nal);
                i += n;
            }
            if i != p.len() || data.is_empty() {
                return None;
            }
            Some(Piece { data, start: true, key })
        }
        NAL_FU_A => {
            let fu = *p.get(1)?;
            let body = p.get(2..)?;
            let start = fu & 0x80 != 0;
            let nt = fu & 0x1f;
            let mut data = Vec::with_capacity(body.len() + 5);
            if start {
                data.extend_from_slice(&ANNEX_B);
                data.push((h & 0xe0) | nt);
            }
            data.extend_from_slice(body);
            Some(Piece { data, start, key: start && nt == NAL_IDR })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vp8_strips_descriptor_and_marks_key() {
        let p = [0x90, 0xe0, 0x80, 0x05, 0x07, 0x20, 0x10, 0xaa, 0xbb];
        let got = unpack(Codec::Vp8, &p).unwrap();
        assert_eq!(got, Piece { data: vec![0x10, 0xaa, 0xbb], start: true, key: true });
        let p = [0x80, 0x80, 0x05, 0x10, 0xcc];
        assert_eq!(unpack(Codec::Vp8, &p).unwrap(), Piece { data: vec![0x10, 0xcc], start: false, key: false });
        assert_eq!(unpack(Codec::Vp8, &[0x10, 0x01, 0x02]).unwrap(), Piece { data: vec![0x01, 0x02], start: true, key: false });
        assert!(unpack(Codec::Vp8, &[0x90, 0x80]).is_none());
    }

    #[test]
    fn h264_single_stap_fu() {
        let single = [0x65, 0x88, 0x84];
        assert_eq!(unpack(Codec::H264, &single).unwrap(), Piece { data: vec![0, 0, 0, 1, 0x65, 0x88, 0x84], start: true, key: true });
        let stap = [0x78, 0x00, 0x02, 0x67, 0x42, 0x00, 0x01, 0x68];
        assert_eq!(unpack(Codec::H264, &stap).unwrap(), Piece { data: vec![0, 0, 0, 1, 0x67, 0x42, 0, 0, 0, 1, 0x68], start: true, key: false });
        assert!(unpack(Codec::H264, &[0x78, 0x00, 0x05, 0x67]).is_none());
        let fu_s = [0x7c, 0x85, 0xaa];
        assert_eq!(unpack(Codec::H264, &fu_s).unwrap(), Piece { data: vec![0, 0, 0, 1, 0x65, 0xaa], start: true, key: true });
        let fu_m = [0x7c, 0x45, 0xbb];
        assert_eq!(unpack(Codec::H264, &fu_m).unwrap(), Piece { data: vec![0xbb], start: false, key: false });
    }

    #[test]
    fn codec_names_and_clock() {
        assert_eq!(Codec::of("H264"), Codec::H264);
        assert_eq!(Codec::of("VP8"), Codec::Vp8);
        assert_eq!(Codec::of("opus").clock(false), 48_000);
        assert_eq!(Codec::of("AV1").clock(true), 90_000);
    }
}
