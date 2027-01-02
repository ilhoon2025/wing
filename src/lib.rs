//! Wing: 말하거나 쓰면 화면을 보고 기기를 대신 조작한다.
mod act;
mod agent;
mod ai;
mod audio;
mod config;
mod files;
mod gui;
mod input;
mod live;
mod memory;
mod plan;
mod prompt;
mod quick;
mod scene;
mod talk;
mod screen;
mod sys;
mod uia;
mod app;
#[cfg(not(target_os = "android"))]
mod cli;
#[cfg(not(target_os = "android"))]
mod connect;
mod glass;
#[cfg(not(target_os = "android"))]
mod local;
mod motion;
#[cfg(not(target_os = "android"))]
mod update;
mod settings;
#[cfg(not(target_os = "android"))]
mod voice;
#[cfg(target_os = "android")]
mod phone;
#[cfg(target_os = "android")]
use phone::{none::{cli, local}, voice};


#[cfg(not(target_os = "android"))]
pub fn run() -> eframe::Result {
    if agent::serve::command() {
        return Ok(());
    }
    if app::already_running() {
        return Ok(());
    }
    // 새 버전으로 바꾸고 남은 옛 파일
    if let Ok(me) = std::env::current_exe() {
        let _ = std::fs::remove_file(me.with_extension("old"));
    }
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icon.png")).unwrap_or_default();
    use eframe::egui;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(app::TITLE)
            .with_icon(icon)
            .with_inner_size(app::WINDOW)
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(false)
            .with_has_shadow(false)
            .with_always_on_top(),
        // 화면 주기를 기다리는 동안 CPU를 태우는 드라이버가 있어 간격은 motion이 맞춘다
        glow_options: eframe::egui_glow::GlowConfiguration { vsync: false, ..Default::default() },
        ..Default::default()
    };
    eframe::run_native("Wing", options, Box::new(|cc| Ok(Box::new(app::App::new(cc)))))
}


