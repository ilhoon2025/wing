//! 화면을 그리는 라이브러리. 컴퓨터에서는 eframe이 창까지 맡고, 휴대폰에서는 그리기만 가져다 쓴다.
#[cfg(not(target_os = "android"))]
pub use eframe::{egui, egui_glow, glow};
#[cfg(target_os = "android")]
pub use {egui, egui_glow, glow};
