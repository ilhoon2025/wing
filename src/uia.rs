//! 열린 창과 그 안의 단추·입력칸. 읽는 방법은 운영체제마다 다르다(sys).
use crate::screen::Rect;
pub use crate::sys::{Through, at, elements, focus, focused, front, leave_own, place, window_at, windows};

#[derive(Clone, Debug)]
pub struct Element {
    pub kind: &'static str,
    pub name: String,
    pub area: Rect,
}

#[derive(Clone, Debug, Default)]
pub struct Spot {
    pub name: String,
    pub password: bool,
}

#[derive(Clone, Debug)]
pub struct Window {
    pub hwnd: isize,
    pub title: String,
    pub app: String,
}
