// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:RULE-CHAT-FILE-THUMB · 연:RULE-CHAT-FILE-PREVIEW · 연:RULE-CHAT-FILE-POSTER · 정:IMPL-CHAT-FILE-GUARD · model: claude-opus-5-5
//! 썸네일 · 미리보기 — 그림 머리에서 크기를 먼저 읽고 가로 × 세로가 상한(33,177,600 — 8K)을 넘으면 풀지 않는다 · 썸네일은 가로가 길면 너비 120 · 아니면 높이 100(비율 유지) · 미리보기는 너비 1920 이하(좁으면 그대로) · 둘 다 JPEG · 그림의 방향(EXIF)을 적용한 뒤의 크기다 · 큰 그림은 줄인 뒤에 돌린다(큰 사본을 만들지 않는다) · JPEG · WebP 파일 상한 64 MiB(풀기가 파일을 통째로 읽는다 — 넘으면 머리 1 MiB 로 크기만 본다 · PNG · GIF 는 흘려 읽어 상한이 없다) · 푼 그림 바이트 상한 256 MiB(8K × 16비트 RGBA) · 못 읽은 것과 그림이 아닌 것을 가른다 · 썸네일은 미리보기에서 줄인다(큰 그림을 두 번 줄이지 않는다) · 썸네일 엔진 스레드에서 부르고 원본은 디스크 문으로 덩이마다 읽는다.

use std::io::{BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};

use super::disk::{Engine, Fault, Reader};
use super::plane::CHUNK;

pub const PIXEL_MAX: u64 = 33_177_600;
pub const THUMB_W: u32 = 120;
pub const THUMB_H: u32 = 100;
pub const PREVIEW_W: u32 = 1920;
pub const QUALITY: u8 = 90;
pub const WHOLE_MAX: u64 = 64 * 1024 * 1024;
pub const HEAD_ONLY: u64 = 1024 * 1024;
pub const SNIFF: usize = 32;
pub const DECODE_MAX: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Made {
    pub w: Option<u32>,
    pub h: Option<u32>,
    pub thumb: Option<Vec<u8>>,
    pub preview: Option<Vec<u8>>,
}

pub fn is_picture(head: &[u8]) -> bool {
    matches!(image::guess_format(head), Ok(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::Gif | ImageFormat::WebP))
}

pub fn shape_of_bytes(b: &[u8]) -> Option<(u32, u32)> {
    ImageReader::new(Cursor::new(b)).with_guessed_format().ok()?.into_dimensions().ok()
}

pub fn too_big(w: u32, h: u32) -> bool {
    u64::from(w) * u64::from(h) > PIXEL_MAX
}

pub fn thumb_size(w: u32, h: u32) -> (u32, u32) {
    if w > h {
        let nh = (u64::from(h) * u64::from(THUMB_W) / u64::from(w.max(1))).max(1);
        (THUMB_W, u32::try_from(nh).unwrap_or(1))
    } else {
        let nw = (u64::from(w) * u64::from(THUMB_H) / u64::from(h.max(1))).max(1);
        (u32::try_from(nw).unwrap_or(1), THUMB_H)
    }
}

fn jpeg(img: &image::RgbImage) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    img.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, QUALITY)).ok()?;
    Some(out)
}

fn turned(o: Orientation) -> bool {
    matches!(o, Orientation::Rotate90 | Orientation::Rotate270 | Orientation::Rotate90FlipH | Orientation::Rotate270FlipH)
}

fn seen(w: u32, h: u32, o: Orientation) -> (u32, u32) {
    if turned(o) { (h, w) } else { (w, h) }
}

fn small(img: DynamicImage, o: Orientation) -> image::RgbImage {
    let (w, h) = seen(img.width(), img.height(), o);
    let mut s = if w > PREVIEW_W {
        let ph = u32::try_from((u64::from(h) * u64::from(PREVIEW_W) / u64::from(w)).max(1)).unwrap_or(1);
        let (tw, th) = seen(PREVIEW_W, ph, o);
        img.resize_exact(tw, th, FilterType::Lanczos3)
    } else {
        img
    };
    s.apply_orientation(o);
    s.into_rgb8()
}

fn look(mut r: Reader) -> Option<Made> {
    let mut head = [0u8; SNIFF];
    let n = r.read(&mut head).ok()?;
    r.seek(SeekFrom::Start(0)).ok()?;
    let whole = matches!(image::guess_format(&head[..n]), Ok(ImageFormat::Jpeg | ImageFormat::WebP));
    let big = whole && r.len() > WHOLE_MAX;
    if big {
        r.only(HEAD_ONLY);
    }
    let mut i = ImageReader::new(BufReader::with_capacity(CHUNK, r)).with_guessed_format().ok()?;
    let mut l = Limits::default();
    l.max_alloc = Some(DECODE_MAX);
    i.limits(l);
    let mut d = i.into_decoder().ok()?;
    let o = d.orientation().unwrap_or(Orientation::NoTransforms);
    let (rw, rh) = d.dimensions();
    let (w, h) = seen(rw, rh, o);
    if big || too_big(w, h) || d.total_bytes() > DECODE_MAX {
        return Some(Made { w: Some(w), h: Some(h), ..Made::default() });
    }
    let pics = DynamicImage::from_decoder(d).ok().and_then(|img| {
        let s = small(img, o);
        let preview = jpeg(&s)?;
        let (tw, th) = thumb_size(w, h);
        let thumb = jpeg(&DynamicImage::ImageRgb8(s).resize_exact(tw, th, FilterType::Lanczos3).into_rgb8())?;
        Some((thumb, preview))
    });
    let (thumb, preview) = pics.map_or((None, None), |(t, p)| (Some(t), Some(p)));
    Some(Made { w: Some(w), h: Some(h), thumb, preview })
}

pub fn make(d: &Arc<Engine>, src: &Path, poster: bool) -> Result<Made, Fault> {
    let r = Reader::open(d, src)?;
    let failed = r.failed();
    let got = look(r);
    if failed.load(Ordering::Relaxed) {
        return Err(Fault::Io(std::io::ErrorKind::Other));
    }
    let mut m = got.unwrap_or_default();
    if poster {
        (m.w, m.h) = (None, None);
    }
    Ok(m)
}
