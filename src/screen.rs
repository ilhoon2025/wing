//! 모니터 목록과 화면 캡처.
use anyhow::{Result, bail};
use base64::Engine;
pub use crate::sys::{grab, monitors};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

/// 점이 들어 있는 모니터 번호.
pub fn at(p: Point) -> usize {
    monitors().iter().position(|r| p.x >= r.x && p.x < r.x + r.w && p.y >= r.y && p.y < r.y + r.h).unwrap_or(0)
}

/// AI가 보는 그림 한 장과, 그림 좌표를 실제 좌표로 되돌리는 정보.
#[derive(Clone)]
pub struct Shot {
    pub jpeg: Vec<u8>,
    pub area: Rect,
    pub w: u32,
    pub h: u32,
    /// 바뀐 것이 있는지 비교하는 축소판
    pub thumb: Vec<u8>,
}

impl Shot {
    pub fn base64(&self) -> String {
        base64::engine::general_purpose::STANDARD.encode(&self.jpeg)
    }

    pub fn differs(&self, other: &Shot) -> bool {
        self.area != other.area || self.thumb.iter().zip(&other.thumb).any(|(a, b)| a.abs_diff(*b) > 6)
    }
}

/// `area`를 긴 변 `max` 이하의 JPEG로 찍는다. Wing 창은 캡처에서 빠지게 해 두었다.
pub fn capture(area: Rect, max: u32) -> Result<Shot> {
    if area.w <= 0 || area.h <= 0 {
        bail!("화면을 찾지 못했어요");
    }
    let scale = (max as f32 / area.w.max(area.h) as f32).min(1.0);
    let (w, h) = (((area.w as f32 * scale) as i32).max(1), ((area.h as f32 * scale) as i32).max(1));
    let bgra = grab(area, w, h)?;
    let rgb: Vec<u8> = bgra.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
    let thumb = thumb(&rgb, w as usize, h as usize);
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 78).encode(&rgb, w as u32, h as u32, image::ExtendedColorType::Rgb8)?;
    Ok(Shot { jpeg, area, w: w as u32, h: h as u32, thumb })
}

fn thumb(rgb: &[u8], w: usize, h: usize) -> Vec<u8> {
    const N: usize = 48;
    let mut sum = vec![(0u32, 0u32); N * N];
    for y in (0..h).step_by(2) {
        for x in (0..w).step_by(2) {
            let p = &rgb[(y * w + x) * 3..][..3];
            let cell = &mut sum[y * N / h * N + x * N / w];
            cell.0 += p[0] as u32 + p[1] as u32 + p[2] as u32;
            cell.1 += 3;
        }
    }
    sum.into_iter().map(|(s, n)| (s / n.max(1)) as u8).collect()
}
