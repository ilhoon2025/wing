//! 열린 창과 그 안의 단추·입력칸·글. 읽고 누르는 방법은 운영체제마다 다르다(sys).
use crate::screen::Rect;
pub use crate::sys::{Grip, Through, at, elements, focus, focused, front, leave_own, page, place, touch, window_at, windows};

#[derive(Clone, Debug, Default)]
pub struct Element {
    /// button edit link menu tab item check radio combo slider text
    pub kind: &'static str,
    pub name: String,
    pub area: Rect,
    pub value: String,
    /// on off open closed selected
    pub state: &'static str,
    pub focus: bool,
    pub password: bool,
    /// 마우스 없이 바로 누를 때 쓰는 손잡이
    pub grip: Grip,
}

impl Element {
    /// 누르거나 쓸 수 있는 것
    pub fn live(&self) -> bool {
        self.kind != "text"
    }
}

/// 마우스를 움직이지 않고 앱에 직접 부탁하는 일.
#[derive(Clone, Debug, PartialEq)]
pub enum Touch {
    Press,
    Toggle,
    Select,
    Expand(bool),
    Focus,
}

#[derive(Clone, Debug, Default)]
pub struct Spot {
    pub name: String,
    pub password: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Window {
    pub hwnd: isize,
    pub title: String,
    pub app: String,
}
