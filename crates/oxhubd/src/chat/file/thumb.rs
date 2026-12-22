// author: kodeholic (powered by Claude)
// spec: v1.14 · 연:RULE-CHAT-FILE-THUMB · 연:RULE-CHAT-FILE-PREVIEW · 연:RULE-CHAT-FILE-POSTER · 정:IMPL-CHAT-FILE-GUARD · model: claude-opus-5-5
//! 썸네일 · 미리보기 — 그림 머리에서 크기를 먼저 읽고 가로 × 세로가 상한(33,177,600 — 8K)을 넘으면 풀지 않는다 · 썸네일은 가로가 길면 너비 120 · 아니면 높이 100(비율 유지) · 미리보기는 너비 1920 이하(좁으면 그대로) · 둘 다 JPEG · 푼 그림 바이트 상한 256 MiB(8K × 16비트 RGBA) · 썸네일은 미리보기에서 줄인다(큰 그림을 두 번 줄이지 않는다) · 썸네일 엔진 스레드에서 부르고 원본은 디스크 문으로 덩이마다 읽는다.

use std::io::{BufReader, Cursor};
use std::path::Path;
use std::sync::Arc;

use image::imageops::FilterType;
use image::{DynamicImage, ImageReader, Limits};

use super::disk::{Engine, Reader};
use super::plane::CHUNK;

pub const PIXEL_MAX: u64 = 33_177_600;
pub const THUMB_W: u32 = 120;
pub const THUMB_H: u32 = 100;
pub const PREVIEW_W: u32 = 1920;
pub const QUALITY: u8 = 90;
pub const DECODE_MAX: u64 = 256 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Made {
    pub w: Option<u32>,
    pub h: Option<u32>,
    pub thumb: Option<Vec<u8>>,
    pub preview: Option<Vec<u8>>,
}

fn reader(d: &Arc<Engine>, p: &Path) -> Option<ImageReader<BufReader<Reader>>> {
    let r = Reader::open(d, p).ok()?;
    let mut i = ImageReader::new(BufReader::with_capacity(CHUNK, r)).with_guessed_format().ok()?;
    let mut l = Limits::default();
    l.max_alloc = Some(DECODE_MAX);
    i.limits(l);
    Some(i)
}

pub fn shape_of(d: &Arc<Engine>, p: &Path) -> Option<(u32, u32)> {
    reader(d, p)?.into_dimensions().ok()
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

pub fn render(d: &Arc<Engine>, src: &Path) -> Option<(Vec<u8>, Vec<u8>)> {
    let (w, h) = shape_of(d, src)?;
    if too_big(w, h) {
        return None;
    }
    let img = reader(d, src)?.decode().ok()?;
    let (w, h) = (img.width(), img.height());
    let small = if w > PREVIEW_W {
        let ph = (u64::from(h) * u64::from(PREVIEW_W) / u64::from(w)).max(1);
        img.resize_exact(PREVIEW_W, u32::try_from(ph).unwrap_or(1), FilterType::Lanczos3)
    } else {
        img
    };
    let small = small.into_rgb8();
    let preview = jpeg(&small)?;
    let (tw, th) = thumb_size(w, h);
    let thumb = jpeg(&DynamicImage::ImageRgb8(small).resize_exact(tw, th, FilterType::Lanczos3).into_rgb8())?;
    Some((thumb, preview))
}

pub fn make(d: &Arc<Engine>, original: &Path, poster: Option<&Path>) -> Made {
    let shape = shape_of(d, original);
    let src = poster.unwrap_or(original);
    let pics = render(d, src);
    let (w, h) = match (poster, shape) {
        (None, Some((w, h))) => (Some(w), Some(h)),
        _ => (None, None),
    };
    match pics {
        Some((t, p)) => Made { w, h, thumb: Some(t), preview: Some(p) },
        None => Made { w, h, thumb: None, preview: None },
    }
}
