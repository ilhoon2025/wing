//! 컴퓨터와 똑같은 화면 코드를 자바가 내준 그림판에 그린다. 한 그림판의 일은 모두 그 그림판의 GL 스레드에서만 한다.
use super::{APP, hold, send, text};
use crate::agent::Cmd;
use crate::app::{self, App};
use crate::config::Theme;
use crate::gui::egui::{self, Event, ImeEvent, Key, Pos2, pos2};
use crate::gui::{egui_glow, glow};
use crate::screen::Rect;
use crate::settings::Settings;
use crate::sys;
use jni::JNIEnv;
use jni::objects::{JClass, JFloatArray, JString};
use jni::sys::{jboolean, jfloat, jint, jlong};
use std::ffi::{CString, c_char, c_void};
use std::sync::Arc;
use std::time::Instant;

#[link(name = "EGL")]
unsafe extern "C" {
    fn eglGetProcAddress(name: *const c_char) -> *const c_void;
}

enum What {
    Bar(Box<App>),
    Settings(Box<Settings>),
    /// 화면에 짚어 주는 그림. 비었다가 다시 생길 때마다 센다
    Marks(u32, bool),
}

struct Pane {
    ctx: egui::Context,
    painter: egui_glow::Painter,
    what: What,
    theme: Theme,
    events: Vec<Event>,
    start: Instant,
    scale: f32,
}

fn theme() -> Theme {
    APP.get().map(|a| hold(&a.cfg).theme).unwrap_or(Theme::System)
}

/// SAFETY: `p`는 `paneNew`가 준 값이고 아직 `paneFree`하지 않았으며, 늘 같은 스레드에서 불린다.
unsafe fn pane<'a>(p: jlong) -> Option<&'a mut Pane> {
    unsafe { (p as *mut Pane).as_mut() }
}

/// 무엇을 그릴지: 0 바, 1 설정, 2 표시. GL 문맥이 켜진 채로 불린다. 만들지 못하면 0.
#[unsafe(no_mangle)]
extern "system" fn Java_app_usewing_wing_Core_paneNew(_: JNIEnv, _: JClass, kind: jint) -> jlong {
    let Some(a) = APP.get() else { return 0 };
    // SAFETY: 이 스레드에 문맥이 켜져 있다.
    let gl = Arc::new(unsafe {
        glow::Context::from_loader_function(|n| CString::new(n).map_or(std::ptr::null(), |n| eglGetProcAddress(n.as_ptr())))
    });
    let painter = match egui_glow::Painter::new(gl, "", None, false) {
        Ok(p) => p,
        Err(e) => {
            let _ = sys::call("log", &format!("화면을 만들지 못했어요: {e}"));
            return 0;
        }
    };
    let ctx = egui::Context::default();
    let me = std::thread::current().id();
    ctx.set_request_repaint_callback(move |i| {
        // 그리는 중에 부탁한 것은 장면이 끝날 때 한꺼번에 돌려준다
        if std::thread::current().id() != me {
            let _ = sys::call("wake", &format!("{kind} {}", i.delay.as_millis().min(60_000)));
        }
    });
    let theme = theme();
    let what = match kind {
        0 => What::Bar(Box::new(App::new(&ctx, theme, a.view.clone(), hold(&a.tx).clone()))),
        1 => {
            app::style(&ctx, theme);
            What::Settings(Box::new(Settings::new(&hold(&a.cfg))))
        }
        _ => {
            app::style(&ctx, theme);
            What::Marks(0, false)
        }
    };
    Box::into_raw(Box::new(Pane { ctx, painter, what, theme, events: vec![], start: Instant::now(), scale: 1.0 })) as jlong
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_usewing_wing_Core_paneFree(_: JNIEnv, _: JClass, p: jlong) {
    if p != 0 {
        // SAFETY: paneNew가 만든 상자이고 자바는 이 뒤로 쓰지 않는다. 문맥이 아직 켜져 있다.
        let mut p = unsafe { Box::from_raw(p as *mut Pane) };
        p.painter.destroy();
    }
}

/// 한 장면을 그린다. `at`: 너비, 높이, 배율, 어두운지, 화면에서의 x·y, 가려진 네 가장자리(픽셀).
/// `out`: 다음 장면까지 밀리초, 자판(0 없음, 1 글, 2 비밀번호, 3 여러 줄), 만질 수 있는 자리 넷, 끌기 시작.
#[unsafe(no_mangle)]
extern "system" fn Java_app_usewing_wing_Core_paneFrame(env: JNIEnv, _: JClass, p: jlong, at: JFloatArray, out: JFloatArray) {
    let mut a = [0f32; 10];
    // SAFETY: 위에 적은 약속대로 불린다.
    let Some(p) = (unsafe { pane(p) }) else { return };
    if env.get_float_array_region(&at, 0, &mut a).is_err() {
        return;
    }
    let [w, h, k, dark, x, y, left, top, right, bottom] = a;
    p.scale = k;
    let theme = theme();
    if theme != p.theme {
        p.theme = theme;
        app::set_theme(&p.ctx, theme);
    }
    if matches!(p.what, What::Bar(_)) {
        *hold(&sys::PLACE) = Some(Rect { x: x as i32, y: y as i32, w: w as i32, h: h as i32 });
    }
    let mut raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(w / k, h / k))),
        safe_area_insets: Some(egui::SafeAreaInsets(egui::epaint::MarginF32 { left: left / k, right: right / k, top: top / k, bottom: bottom / k })),
        time: Some(p.start.elapsed().as_secs_f64()),
        events: std::mem::take(&mut p.events),
        focused: true,
        system_theme: Some(if dark > 0.5 { egui::Theme::Dark } else { egui::Theme::Light }),
        max_texture_side: Some(p.painter.max_texture_side()),
        ..Default::default()
    };
    raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(k);
    let what = &mut p.what;
    let mut full = p.ctx.run_ui(raw, |ui| match what {
        What::Bar(a) => a.frame(ui),
        What::Settings(s) => settings(ui, s),
        What::Marks(n, had) => {
            let Some(a) = APP.get() else { return };
            let (marks, area) = {
                let v = hold(&a.view);
                (v.marks.clone(), v.screen)
            };
            if marks.is_empty() != !*had {
                *had = !marks.is_empty();
                *n += *had as u32;
            }
            app::sketch(ui, &marks, area, *n);
        }
    });
    for c in &full.platform_output.commands {
        let _ = match c {
            egui::OutputCommand::CopyText(t) => sys::call("copy", t),
            egui::OutputCommand::OpenUrl(u) => sys::call("url", &u.url),
            _ => continue,
        };
    }
    let clear = if matches!(p.what, What::Settings(_)) { p.ctx.global_style().visuals.panel_fill.to_normalized_gamma_f32() } else { [0.0; 4] };
    let shapes = p.ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
    let size = [w as u32, h as u32];
    p.painter.clear(size, clear);
    p.painter.paint_and_update_textures(size, full.pixels_per_point, &shapes, &mut full.textures_delta);
    let wait = full.viewport_output.get(&egui::ViewportId::ROOT).map_or(60_000, |v| v.repaint_delay.as_millis().min(60_000));
    let ime = full.platform_output.ime.map_or(0, |i| match i.purpose {
        egui::IMEPurpose::Password => 2,
        _ if i.rect.height() > 60.0 => 3,
        _ => 1,
    });
    let mut give = [wait as f32, ime as f32, 0.0, 0.0, w, h, 0.0];
    if let What::Bar(a) = &mut p.what {
        for (g, r) in give[2..6].iter_mut().zip(a.region) {
            *g = r as f32;
        }
        give[6] = std::mem::take(&mut a.grabbed) as u8 as f32;
    }
    let _ = env.set_float_array_region(&out, 0, &give);
}

fn settings(ui: &mut egui::Ui, s: &mut Settings) {
    let Some(a) = APP.get() else { return };
    // 일하면서 새로 기억한 것도 보여 준다
    s.cfg.memory.clone_from(&hold(&a.cfg).memory);
    // 위아래 시스템 글씨 자리는 비켜 둔다
    let room = ui.ctx().content_rect();
    let out = ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| s.full(ui)).inner;
    if out.changed {
        let _ = s.cfg.save().map_err(|e| hold(&a.view).log.push((crate::agent::Who::Error, format!("설정을 저장하지 못했어요: {e}"))));
        *hold(&a.cfg) = s.cfg.clone();
        send(Cmd::Setup(Box::new(s.cfg.clone())));
    }
    if out.reset {
        send(Cmd::Reset);
    }
    if out.quit {
        let _ = sys::call("quit", "");
    }
    if out.close {
        let _ = sys::call("close", "");
    }
}

/// 손가락: 0 누름, 1 움직임, 2 뗌, 3 취소. 자리는 그림판의 픽셀이다.
#[unsafe(no_mangle)]
extern "system" fn Java_app_usewing_wing_Core_paneTouch(_: JNIEnv, _: JClass, p: jlong, what: jint, x: jfloat, y: jfloat) {
    // SAFETY: 위에 적은 약속대로 불린다.
    let Some(p) = (unsafe { pane(p) }) else { return };
    let pos = pos2(x, y) / p.scale;
    let press = |pressed| Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    let phase = [egui::TouchPhase::Start, egui::TouchPhase::Move, egui::TouchPhase::End, egui::TouchPhase::Cancel][what.clamp(0, 3) as usize];
    p.events.push(Event::Touch { device_id: egui::TouchDeviceId(0), id: egui::TouchId(0), phase, pos, force: None });
    match what {
        0 => p.events.extend([Event::PointerMoved(pos), press(true)]),
        1 => p.events.push(Event::PointerMoved(pos)),
        2 => p.events.extend([press(false), Event::PointerGone]),
        _ => p.events.push(Event::PointerGone),
    }
}

/// 자판: 0 쓰는 중인 글, 1 다 쓴 글, 2 앞뒤 지우기, 3 엔터, 4 지우기, 5 포커스 놓기, 6 바깥을 만짐.
#[unsafe(no_mangle)]
extern "system" fn Java_app_usewing_wing_Core_paneText(mut env: JNIEnv, _: JClass, p: jlong, what: jint, s: JString, before: jint, after: jint) {
    // SAFETY: 위에 적은 약속대로 불린다.
    let Some(p) = (unsafe { pane(p) }) else { return };
    let mut key = |key| {
        for pressed in [true, false] {
            p.events.push(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: Default::default() });
        }
    };
    match what {
        0 => {
            let t = text(&mut env, &s);
            p.events.push(Event::Ime(ImeEvent::Preedit { active_range_chars: None, text: t }));
        }
        1 => p.events.push(Event::Ime(ImeEvent::Commit(text(&mut env, &s)))),
        2 => p.events.push(Event::Ime(ImeEvent::DeleteSurrounding { before_chars: before.max(0) as usize, after_chars: after.max(0) as usize })),
        3 => key(Key::Enter),
        4 => key(Key::Backspace),
        _ => {
            p.ctx.memory_mut(|m| m.stop_text_input());
            if let (6, What::Bar(a)) = (what, &p.what) {
                a.outside();
            }
        }
    }
}

/// 그림판이 숨었다 나타나 처음부터 등장해야 할 때.
#[unsafe(no_mangle)]
extern "system" fn Java_app_usewing_wing_Core_paneAgain(_: JNIEnv, _: JClass, p: jlong, _on: jboolean) {
    // SAFETY: 위에 적은 약속대로 불린다.
    if let (Some(Pane { what: What::Settings(s), .. }), Some(a)) = (unsafe { pane(p) }, APP.get()) {
        **s = Settings::new(&hold(&a.cfg));
    }
}
