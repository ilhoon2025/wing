//! 화면 위쪽에 떠 있는 작은 바와, 화면에 짚어 주는 그림.
use crate::act::Shape;
use crate::agent::{self, Cmd, Mark, Mode, Shared, Who};
use crate::config::Theme;
#[cfg(not(target_os = "android"))]
use crate::settings::Settings;
use crate::glass::{self, Glass};
use crate::motion::{self, back, ease, enter, rise, since, spring};
use crate::{input, screen, sys};
#[cfg(not(target_os = "android"))]
use crate::config::Config;
use crate::gui::egui::{self, Align, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Key, Layout, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, TextEdit, TextStyle, Ui, Vec2, pos2, vec2};
#[cfg(not(target_os = "android"))]
use crate::gui::egui::ViewportCommand as VC;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::Sender;

pub const TITLE: &str = "Wing";
pub const WIDTH: f32 = 480.0;
/// 빛이 번지고 튕길 자리
pub const PAD: f32 = 28.0;
pub const WINDOW: [f32; 2] = [WIDTH + PAD * 2.0, 500.0];
pub const ACCENT: Color32 = Color32::from_rgb(240, 120, 72);
pub const ON_ACCENT: Color32 = Color32::from_rgb(40, 16, 8);

static FOCUS: AtomicBool = AtomicBool::new(false);
static LEAVE: AtomicBool = AtomicBool::new(false);

#[cfg(not(target_os = "android"))]
pub fn already_running() -> bool {
    // 시험용 폴더를 쓰면 따로 켤 수 있다
    if std::env::var_os("WING_DIR").is_some() {
        return false;
    }
    sys::single()
}

#[cfg(not(target_os = "android"))]
/// 화면을 찍을 때 이 창은 빠지게 한다. 명령을 보내면 화면을 다시 그리므로 막 떴을 때만 보낸다.
pub fn protect(ctx: &egui::Context, sent: &mut u8) {
    if *sent < 3 {
        *sent += 1;
        ctx.send_viewport_cmd(VC::ContentProtected(true));
    }
}

#[cfg(not(target_os = "android"))]
/// 단축키: 앞에 있으면 숨기고, 아니면 불러서 바로 쓸 수 있게 한다.
fn toggle() {
    if sys::visible() && sys::is_front() {
        LEAVE.store(true, Relaxed);
    } else {
        LEAVE.store(false, Relaxed);
        sys::show(true);
        FOCUS.store(true, Relaxed);
    }
}

/// 휴대폰의 날개를 눌러 바를 부른다.
#[cfg(target_os = "android")]
pub fn summon() {
    LEAVE.store(false, Relaxed);
    FOCUS.store(true, Relaxed);
    sys::show(true);
}

pub fn style(ctx: &egui::Context, theme: Theme) {
    let mut fonts = FontDefinitions::default();
    if let Some((bytes, index)) = sys::font() {
        #[cfg(not(target_os = "android"))]
        let font = FontData { index, ..FontData::from_owned(bytes) };
        // 요즘 안드로이드의 글꼴은 굵기를 정하지 않으면 아주 가늘게 나온다
        #[cfg(target_os = "android")]
        let font = FontData { index, tweak: egui::FontTweak { coords: egui::epaint::text::VariationCoords::new([(b"wght", 400.0)]), ..Default::default() }, ..FontData::from_static(bytes) };
        fonts.font_data.insert("korean".into(), Arc::new(font));
        for f in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.entry(f).or_default().insert(0, "korean".into());
        }
    }
    ctx.set_fonts(fonts);
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Heading, FontId::proportional(19.0)),
            (TextStyle::Body, FontId::proportional(14.5)),
            (TextStyle::Button, FontId::proportional(14.5)),
            (TextStyle::Monospace, FontId::monospace(13.5)),
            (TextStyle::Small, FontId::proportional(12.5)),
        ]
        .into();
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 6.0);
        s.spacing.interact_size.y = 32.0;
        s.animation_time = 0.16;
    });
    for (t, dark) in [(egui::Theme::Dark, true), (egui::Theme::Light, false)] {
        ctx.style_mut_of(t, |s| {
            let v = &mut s.visuals;
            let (back, field, soft, hover, text, dim) = if dark {
                (0x202123, 0x2C2D30, 0x2C2D30, 0x3A3B3F, 0xECECEE, 0xA6A7AD)
            } else {
                (0xFFFFFF, 0xF1F1F3, 0xF1F1F3, 0xE4E4E8, 0x1D1D20, 0x66676D)
            };
            let c = |h: u32| Color32::from_rgb((h >> 16) as u8, (h >> 8) as u8, h as u8);
            v.panel_fill = c(back);
            v.window_fill = c(back);
            v.window_stroke = Stroke::NONE;
            v.extreme_bg_color = c(field);
            v.text_edit_bg_color = Some(c(field));
            v.faint_bg_color = c(soft);
            v.weak_text_color = Some(c(dim));
            v.selection.bg_fill = ACCENT;
            v.selection.stroke = Stroke::new(1.0, ON_ACCENT);
            v.error_fg_color = if dark { c(0xFF8A80) } else { c(0xB3261E) };
            for (w, fill) in [(&mut v.widgets.noninteractive, back), (&mut v.widgets.inactive, soft), (&mut v.widgets.hovered, hover), (&mut v.widgets.active, hover), (&mut v.widgets.open, hover)] {
                w.bg_fill = c(fill);
                w.weak_bg_fill = c(fill);
                w.bg_stroke = Stroke::NONE;
                w.fg_stroke = Stroke::new(1.5, c(text));
                w.corner_radius = CornerRadius::same(9);
                w.expansion = 0.0;
            }
            v.widgets.hovered.expansion = 1.5;
            v.widgets.active.expansion = -1.5;
            v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, c(hover));
        });
    }
    set_theme(ctx, theme);
}

pub fn set_theme(ctx: &egui::Context, theme: Theme) {
    ctx.set_theme(match theme {
        Theme::System => egui::ThemePreference::System,
        Theme::Light => egui::ThemePreference::Light,
        Theme::Dark => egui::ThemePreference::Dark,
    });
}

/// 꼭 눌러야 하는 하나에만 쓰는 단추.
pub fn primary(text: &str) -> egui::Button<'_> {
    egui::Button::new(RichText::new(text).color(ON_ACCENT)).fill(ACCENT)
}

#[derive(Clone, Copy, PartialEq)]
enum Icon {
    Mic,
    Gear,
    Stop,
    Fold,
}

fn icon(ui: &mut Ui, what: Icon, on: bool, name: &str, power: f32) -> egui::Response {
    let (r, res) = ui.allocate_exact_size(vec2(36.0, 36.0), Sense::click());
    res.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let vis = ui.style().interact(&res);
    let ctx = ui.ctx().clone();
    // 커서가 오면 부풀고 누르면 눌렸다 튕긴다
    let size = if res.is_pointer_button_down_on() { 0.78 } else if res.hovered() { 1.14 } else { 1.0 };
    let k = spring(&ctx, res.id.with("size"), size, if what == Icon::Stop { 0.0 } else { 1.0 }, 520.0, 17.0);
    let lit = spring(&ctx, res.id.with("lit"), on as u8 as f32, on as u8 as f32, 260.0, 26.0).clamp(0.0, 1.0);
    let hover = ctx.animate_bool(res.id.with("hover"), res.hovered() || res.has_focus());
    let ink = vis.fg_stroke.color.lerp_to_gamma(ON_ACCENT, lit);
    let p = ui.painter();
    let (c, s) = (r.center(), Stroke::new(1.8 * k, ink));
    let t = ui.input(|i| i.time) as f32;
    if what == Icon::Mic && on && !motion::calm() {
        // 소리 크기만큼 물결이 퍼진다
        for i in 0..2 {
            let q = (t * 0.8 + i as f32 * 0.5).fract();
            p.circle_filled(c, 16.0 + q * (6.0 + power * 12.0), ACCENT.gamma_multiply((1.0 - q) * (0.18 + power * 0.4)));
        }
    }
    p.circle_filled(c, 18.0 * k, vis.weak_bg_fill.gamma_multiply(hover).lerp_to_gamma(ACCENT, lit));
    match what {
        Icon::Mic if on => {
            for i in 0..4 {
                let wave = 0.5 + 0.5 * (t * 9.0 + i as f32 * 1.7).sin();
                let h = 4.0 + (power * 16.0 + 2.0) * if motion::calm() { 0.5 } else { wave };
                p.rect_filled(Rect::from_center_size(c + vec2((i as f32 - 1.5) * 5.0, 0.0) * k, vec2(2.8, h) * k), 1.4, ink);
            }
            motion::flow(&ctx);
        }
        Icon::Mic => {
            p.rect_filled(Rect::from_center_size(c - vec2(0.0, 3.0) * k, vec2(7.0, 12.0) * k), 3.5, ink);
            let arc: Vec<Pos2> = (0..=12).map(|i| (i as f32 / 12.0) * std::f32::consts::PI).map(|a| c + vec2(a.cos() * 6.5, a.sin() * 6.5 - 1.5) * k).collect();
            p.line(arc, s);
            p.line_segment([c + vec2(0.0, 5.0) * k, c + vec2(0.0, 8.5) * k], s);
        }
        Icon::Gear => {
            let to = if power > 0.0 { std::f32::consts::PI } else { 0.0 } + if res.hovered() { 0.8 } else { 0.0 };
            let turn = spring(&ctx, res.id.with("turn"), to, 0.0, 120.0, 11.0);
            p.circle_stroke(c, 5.5 * k, s);
            p.circle_filled(c, 1.8 * k, ink);
            for i in 0..8 {
                let d = Vec2::angled(turn + i as f32 * std::f32::consts::TAU / 8.0) * k;
                p.line_segment([c + d * 6.0, c + d * 8.6], Stroke::new(2.4 * k, ink));
            }
        }
        Icon::Stop => {
            p.rect_filled(Rect::from_center_size(c, vec2(12.0, 12.0) * k), 2.5, ink);
        }
        Icon::Fold => {
            // 펼치고 접을 때 화살표가 뒤집힌다
            let y = 3.0 * spring(&ctx, res.id.with("flip"), power, power, 300.0, 16.0);
            p.line(vec![c + vec2(-6.0, y) * k, c + vec2(0.0, -y) * k, c + vec2(6.0, y) * k], s);
        }
    }
    res.on_hover_text(name)
}

fn hint(v: &agent::View) -> &'static str {
    match () {
        _ if v.connecting => "AI를 켜는 중…",
        _ if v.mic => "듣고 있어요",
        _ if v.mode != Mode::Idle => "하는 중에도 말할 수 있어요",
        _ => "무엇을 할까요?",
    }
}

fn status(v: &agent::View) -> String {
    if !v.hearing.is_empty() {
        return v.hearing.clone();
    }
    let mut s = match v.mode {
        Mode::Idle => String::new(),
        Mode::Thinking => "생각하는 중".into(),
        Mode::Acting => v.doing.clone(),
    };
    if v.helpers > 0 {
        s += &format!("{}맡긴 일 {}개 진행 중", if s.is_empty() { "" } else { " · " }, v.helpers);
    }
    s
}

pub struct App {
    #[cfg(not(target_os = "android"))]
    cfg: Config,
    view: Shared,
    tx: Sender<Cmd>,
    text: String,
    open: bool,
    seen: usize,
    #[cfg(not(target_os = "android"))]
    settings: Option<Settings>,
    #[cfg(not(target_os = "android"))]
    placed: bool,
    /// 빈 곳을 잡고 끌기 시작했다
    #[cfg(target_os = "android")]
    pub grabbed: bool,
    /// 할 일이 없어진 때와 그때의 말
    #[cfg(target_os = "android")]
    rest: (std::time::Instant, usize),
    /// 바가 지금 그려진 자리
    shape: Rect,
    pub region: [i32; 4],
    /// 숨긴 뒤 다시 부르면 처음부터 등장한다
    gone: bool,
    born: u32,
    sends: u32,
    flown: String,
    /// 대화를 펼친 횟수와 그때 있던 말의 수
    opens: u32,
    old: usize,
    epoch: u32,
    errors: u32,
    #[cfg(not(target_os = "android"))]
    drawn: u32,
    /// 마지막으로 그린 손의 번호와 누른 때
    #[cfg(not(target_os = "android"))]
    hand: (u32, std::time::Instant),
    tip: bool,
    #[cfg(not(target_os = "android"))]
    last: std::time::Instant,
    glass: Glass,
    /// 뒤가 어두워서 흰 글씨를 쓰는 중
    night: bool,
    drop: (Pos2, f32),
    #[cfg(not(target_os = "android"))]
    hide: bool,
    #[cfg(not(target_os = "android"))]
    protected: u8,
}

impl App {
    #[cfg(target_os = "android")]
    pub fn new(ctx: &egui::Context, theme: Theme, view: Shared, tx: Sender<Cmd>) -> Self {
        style(ctx, theme);
        Self { view, tx, text: String::new(), open: true, seen: 0, grabbed: false, rest: (std::time::Instant::now(), 0), shape: Rect::ZERO, region: [0; 4], gone: true, born: 0, sends: 0, flown: String::new(), opens: 0, old: 0, epoch: 0, errors: 0, tip: false, glass: Glass::new(ctx), night: true, drop: (Pos2::ZERO, 0.0) }
    }

    /// 휴대폰에서 한 장면.
    #[cfg(target_os = "android")]
    pub fn frame(&mut self, ui: &mut Ui) {
        self.grabbed = ui.interact(self.shape, egui::Id::unique("move"), Sense::drag()).drag_started();
        self.body(ui);
        let (quiet, count, long) = {
            let v = self.view.lock().unwrap_or_else(|e| e.into_inner());
            (v.mode == Mode::Idle && !v.mic && v.confirm.is_none(), v.log.len(), v.log.last().map_or(0, |l| l.1.chars().count()))
        };
        // 답을 읽을 만큼 두었다가 날개로 접는다
        let using = !self.text.is_empty() || ui.ctx().memory(|m| m.focused().is_some()) || ui.input(|i| i.pointer.any_down());
        if !quiet || using || count != self.rest.1 || count == 0 {
            self.rest = (std::time::Instant::now(), count);
        } else if !self.gone {
            let stay = std::time::Duration::from_millis(7000 + long as u64 * 70);
            match stay.checked_sub(self.rest.0.elapsed()) {
                Some(d) => ui.ctx().request_repaint_after(d),
                None => {
                    LEAVE.store(true, Relaxed);
                    motion::tick(ui.ctx());
                }
            }
        }
    }

    /// 바깥을 만졌을 때. 하는 일도 쓰던 글도 없으면 접는다.
    #[cfg(target_os = "android")]
    pub fn outside(&self) {
        let quiet = self.view.lock().is_ok_and(|v| v.mode == Mode::Idle && !v.mic && v.confirm.is_none());
        if quiet && self.text.is_empty() {
            LEAVE.store(true, Relaxed);
        }
    }

    #[cfg(not(target_os = "android"))]
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let cfg = Config::load();
        style(&cc.egui_ctx, cfg.theme);
        sys::attach(cc);
        let view: Shared = Default::default();
        let ctx = cc.egui_ctx.clone();
        let v = view.clone();
        let tx = agent::start(
            cfg.clone(),
            view.clone(),
            Arc::new(move || {
                // 숨겨 둔 동안에도 확인은 보여야 한다
                if v.lock().is_ok_and(|v| v.confirm.is_some()) {
                    sys::show(false);
                }
                ctx.request_repaint();
            }),
        );
        let (t, ctx, v) = (tx.clone(), cc.egui_ctx.clone(), view.clone());
        input::watch(cfg.hotkey, move |e| {
            match e {
                // 톡 누르면 부르거나 숨기고, 누르고 있으면 그동안 말을 듣는다
                input::Event::Hotkey => {
                    let (t, ctx, vk) = (t.clone(), ctx.clone(), cfg.hotkey.vk);
                    std::thread::spawn(move || {
                        let nap = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
                        for _ in 0..16 {
                            nap(20);
                            if !sys::pressed(vk) {
                                toggle();
                                ctx.request_repaint();
                                return;
                            }
                        }
                        LEAVE.store(false, Relaxed);
                        sys::show(false);
                        let _ = t.send(Cmd::Mic(true));
                        ctx.request_repaint();
                        while sys::pressed(vk) {
                            nap(20);
                        }
                        nap(150);
                        let _ = t.send(Cmd::MicEnd);
                    });
                }
                input::Event::Lens => {
                    sys::show(true);
                    LEAVE.store(false, Relaxed);
                    FOCUS.store(true, Relaxed);
                    let _ = t.send(Cmd::Lens);
                }
                input::Event::Stop => {
                    let _ = t.send(Cmd::Stop);
                }
                input::Event::HotkeyTaken => {
                    if let Ok(mut v) = v.lock() {
                        v.log.push((Who::Error, "단축키를 다른 앱이 쓰고 있어요. 설정에서 바꿔 주세요.".into()));
                    }
                }
            }
            ctx.request_repaint();
        });
        // 화면을 찍을 때 우리 창은 빠지게 한다. 확인용으로만 끌 수 있다.
        let hide = std::env::var_os("WING_SHOW").is_none();
        #[allow(unused_mut)]
        let mut settings = cfg.connections.is_empty().then(|| Settings::new(&cfg));
        #[cfg(debug_assertions)]
        if let Ok(tab) = std::env::var("WING_DEMO") {
            demo(&mut view.lock().unwrap());
            if tab == "empty" {
                *view.lock().unwrap() = Default::default();
            }
            settings = tab.parse().ok().map(|n| Settings::at(&cfg, n));
        }
        Self { cfg, view, tx, text: String::new(), open: true, seen: 0, settings, placed: false, shape: Rect::ZERO, region: [0; 4], gone: false, born: 0, sends: 0, flown: String::new(), opens: 0, old: 0, epoch: 0, errors: 0, drawn: 0, hand: (0, std::time::Instant::now()), tip: false, last: std::time::Instant::now(), glass: Glass::new(&cc.egui_ctx), night: true, drop: (Pos2::ZERO, 0.0), hide, protected: 0 }
    }

    fn send(&self, c: Cmd) {
        let _ = self.tx.send(c);
    }

    fn stop(&self) {
        input::STOP.store(true, Relaxed);
        self.send(Cmd::Stop);
    }

    /// 바가 가장 넓을 때의 너비. 휴대폰에서는 화면만큼만
    fn room(ctx: &egui::Context) -> f32 {
        WIDTH.min(ctx.content_rect().width() - 20.0)
    }

    /// 바의 너비. 평소엔 안내 글만큼 짧고, 쓰는 글이 길어지면 함께 늘어난다.
    fn wide(&self, ui: &Ui) -> f32 {
        let most = Self::room(ui.ctx());
        let v = self.view.lock().unwrap_or_else(|e| e.into_inner());
        if v.confirm.is_some() || (self.open && !v.log.is_empty()) {
            return most;
        }
        let long = |t: &str| ui.painter().layout_no_wrap(t.into(), TextStyle::Body.resolve(ui.style()), Color32::WHITE).size().x;
        let icons = 2 + !v.log.is_empty() as usize + (v.mode != Mode::Idle) as usize;
        let field = if self.text.is_empty() { long(hint(&v)) } else { long(&self.text).max(long(hint(&v))) };
        let line = long(&status(&v));
        (field + 46.0 + icons as f32 * 44.0).max(line + 46.0).min(most - 24.0) + 24.0
    }

    fn bar(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let (mode, confirm, mic, level, count, hint, status) = {
            let v = self.view.lock().unwrap_or_else(|e| e.into_inner());
            (v.mode, v.confirm.clone(), v.mic, v.level, v.log.len(), hint(&v), status(&v))
        };
        let loud = spring(&ctx, egui::Id::unique("loud"), if mic { (level * 12.0).min(1.0) } else { 0.0 }, 0.0, 400.0, 28.0);
        self.tip = false;
        ui.horizontal(|ui| {
            let r = icon(ui, Icon::Mic, mic, if mic { "마이크 끄기" } else { "말로 하기" }, loud);
            self.tip |= r.hovered();
            if r.clicked() {
                self.send(Cmd::Mic(!mic));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                #[cfg(not(target_os = "android"))]
                let shown = self.settings.is_some() as u8 as f32;
                #[cfg(target_os = "android")]
                let shown = 0.0;
                let r = icon(ui, Icon::Gear, false, "설정", shown);
                self.tip |= r.hovered();
                #[cfg(target_os = "android")]
                if r.clicked() {
                    let _ = sys::call("open", "settings");
                }
                #[cfg(not(target_os = "android"))]
                if r.clicked() {
                    self.settings = if self.settings.is_some() { None } else { Some(Settings::new(&self.cfg)) };
                }
                if count > 0 {
                    let r = ui.push_id("fold", |ui| icon(ui, Icon::Fold, false, if self.open { "대화 접기" } else { "대화 보기" }, if self.open { 1.0 } else { -1.0 })).inner;
                    self.tip |= r.hovered();
                    if r.clicked() {
                        self.open = !self.open;
                        self.opens += 1;
                        self.old = count;
                    }
                }
                if mode != Mode::Idle {
                    // 다시 나타날 때마다 새로 튀어나온다
                    let r = ui.push_id(("stop", self.sends), |ui| icon(ui, Icon::Stop, true, "정지 (Esc 두 번)", 0.0)).inner;
                    self.tip |= r.hovered();
                    if r.clicked() {
                        self.stop();
                    }
                }
                let fade = ease(enter(&ctx, egui::Id::unique("hint"), (hint, self.sends), 0.08, 0.35));
                let faint = RichText::new(hint).color(ui.visuals().weak_text_color().gamma_multiply(fade));
                let field = ui.add(TextEdit::singleline(&mut self.text).id_salt("ask").hint_text(faint).desired_width(f32::INFINITY).frame(Frame::NONE.inner_margin(Margin::symmetric(12, 8))));
                // 보낸 글은 위로 날아가며 사라진다
                let p = enter(&ctx, egui::Id::unique("flown"), self.sends, 0.0, 0.32);
                if p < 1.0 && self.sends > 0 {
                    let at = field.rect.left_center() + vec2(12.0 + 30.0 * p * p, -9.0 - 34.0 * p * p);
                    ui.painter().with_clip_rect(field.rect.expand2(vec2(0.0, 10.0))).text(at, egui::Align2::LEFT_TOP, &self.flown, TextStyle::Body.resolve(ui.style()), ACCENT.gamma_multiply(1.0 - p));
                }
                if field.changed() {
                    ctx.request_repaint();
                }
                if FOCUS.swap(false, Relaxed) {
                    field.request_focus();
                }
                if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    let t = std::mem::take(&mut self.text).trim().to_string();
                    if !t.is_empty() {
                        self.sends += 1;
                        self.flown = t.clone();
                        self.send(Cmd::Say(t));
                    }
                    field.request_focus();
                }
            });
        });
        if !status.is_empty() && confirm.is_none() {
            // 듣는 중에는 글이 계속 바뀌므로 하는 일이 바뀔 때만 다시 떠오른다
            let p = enter(&ctx, egui::Id::unique("status"), (mode as u8, mic, self.sends), 0.0, 0.3);
            rise(ui, p, vec2(0.0, 10.0), |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(4.0);
                    if mode != Mode::Idle {
                        motion::dots(ui);
                        let job = motion::shimmer(ui, &status);
                        ui.add(egui::Label::new(job).truncate());
                    } else {
                        ui.add(egui::Label::new(RichText::new(status).weak()).truncate());
                    }
                });
            });
        }
        let p = enter(&ctx, egui::Id::unique("confirm"), &confirm, 0.0, 0.42);
        if let Some(what) = confirm {
            rise(ui, p, vec2(0.0, 22.0), |ui| {
                ui.horizontal(|ui| {
                    ui.add_space(4.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add(primary("진행")).clicked() {
                            self.send(Cmd::Answer(true));
                        }
                        if ui.button("하지 않기").clicked() {
                            self.send(Cmd::Answer(false));
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(format!("{what} — 할까요?")).wrap()));
                    });
                });
            });
        }
        if self.open && count > 0 {
            let log = self.view.lock().unwrap_or_else(|e| e.into_inner()).log.clone();
            ScrollArea::vertical().max_height(260.0).stick_to_bottom(true).show(ui, |ui| {
                ui.set_width(ui.available_width());
                for (i, (who, text)) in log.iter().enumerate() {
                    let id = egui::Id::unique(("msg", self.epoch, i));
                    // 펼치면 아래 말부터 차례로, 새 말은 바로 나타난다
                    let wait = if i < self.old { ((self.old - 1 - i) as f32 * 0.035).min(0.3) } else { 0.0 };
                    let p = enter(&ctx, id, self.opens, wait, 0.4);
                    let from = if *who == Who::Me { vec2(46.0, 10.0) } else { vec2(-22.0, 14.0) };
                    rise(ui, p, from, |ui| match who {
                        Who::Me => {
                            ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                                Frame::NONE.fill(ui.visuals().faint_bg_color).corner_radius(12).inner_margin(Margin::symmetric(12, 7)).show(ui, |ui| {
                                    ui.set_max_width(340f32.min(ui.available_width() * 0.86));
                                    ui.add(egui::Label::new(text).wrap());
                                });
                            });
                        }
                        Who::Ai => {
                            ui.horizontal(|ui| {
                                ui.add_space(4.0);
                                let n = motion::reveal(&ctx, id.with("typed"), text.chars().count());
                                let job = motion::typed(ui, text, n);
                                ui.add(egui::Label::new(job).wrap());
                            });
                        }
                        Who::Did => {
                            ui.horizontal(|ui| {
                                ui.add_space(4.0);
                                ui.add(egui::Label::new(RichText::new(format!("· {text}")).small().weak()).truncate());
                            });
                        }
                        Who::Error => {
                            ui.horizontal(|ui| {
                                ui.add_space(4.0);
                                ui.add(egui::Label::new(RichText::new(text).color(ui.visuals().error_fg_color)).wrap());
                            });
                        }
                    });
                }
            });
        }
    }

    /// 바 전체: 등장, 크기, 빛, 떨림.
    fn body(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let (all, count, errors, busy, mic, level, asks) = {
            let v = self.view.lock().unwrap_or_else(|e| e.into_inner());
            // 한 단계씩 늘어나는 것 때문에 접어 둔 대화를 펼치지는 않는다
            (v.log.len(), v.log.iter().filter(|l| l.0 != Who::Did).count(), v.log.iter().filter(|l| l.0 == Who::Error).count() as u32, v.mode != Mode::Idle, v.mic, v.level, v.confirm.is_some())
        };
        if count != self.seen {
            if count < self.seen {
                self.epoch += 1;
                self.old = 0;
            } else if !self.open {
                self.open = true;
                self.opens += 1;
                self.old = all;
            }
            self.seen = count;
        }
        if self.gone && sys::visible() {
            self.gone = false;
            self.born += 1;
        }
        let born = self.born;
        let id = |what: &str| egui::Id::unique((what, born));
        let leaving = LEAVE.load(Relaxed);
        let up = spring(&ctx, id("up"), if leaving || self.gone { 1.0 } else { 0.0 }, 1.0, if leaving { 420.0 } else { 230.0 }, if leaving { 34.0 } else { 17.0 });
        if leaving && up > 0.92 {
            LEAVE.store(false, Relaxed);
            self.gone = true;
            sys::hide();
        }
        let wide = self.wide(ui);
        let w = spring(&ctx, id("w"), wide, 60.0, 300.0, 23.0).clamp(40.0, Self::room(&ctx) + 20.0);
        let glow = spring(&ctx, id("glow"), if busy || asks { 1.0 } else if mic { 0.55 + (level * 12.0).min(0.6) } else { 0.0 }, 0.0, 90.0, 16.0).max(0.0);
        // 문제가 생기면 고개를 젓고, 물어볼 때는 통 튄다
        let bad = since(&ctx, egui::Id::unique("bad"), errors);
        let mut nudge = Vec2::ZERO;
        if errors > self.errors && bad < 0.7 && !motion::calm() {
            nudge.x = (bad * 42.0).sin() * (-bad * 6.0).exp() * 11.0;
            motion::tick(&ctx);
        } else {
            self.errors = errors;
        }
        let hop = enter(&ctx, egui::Id::unique("hop"), (asks, self.sends), 0.0, 0.45);
        if asks || self.sends > 0 {
            nudge.y = (hop * std::f32::consts::PI * 2.0).sin() * (1.0 - hop) * if asks { 9.0 } else { 4.0 };
        }
        let top = pos2(ctx.content_rect().center().x + nudge.x, PAD - 80.0 * up + nudge.y);
        // 줄어든 자리에 억지로 넣지 않도록 내용은 거의 다 자란 너비로 놓는다
        let inner = w.max(wide - 30.0) - 24.0;
        let room = Rect::from_min_size(pos2(top.x - inner / 2.0, top.y + 12.0), vec2(inner, 700.0));
        let shape = ui.scope(|ui| {
            let fade = (1.0 - up).clamp(0.0, 1.0);
            ui.multiply_opacity(fade);
            // 뒤가 밝으면 검은 글씨, 어두우면 흰 글씨. 경계에서 깜빡이지 않게 여유를 둔다
            let real = self.glass.ready();
            let mut busy_back = 0.0;
            let dark = if real {
                let (l, mess) = self.glass.light(self.shape, ctx.pixels_per_point());
                busy_back = ctx.animate_value_with_time(egui::Id::unique("mess"), ((mess - 0.05) / 0.11).clamp(0.0, 1.0), 0.3);
                self.night = l < if self.night { 0.58 } else { 0.46 };
                ctx.animate_bool_with_time(egui::Id::unique("night"), self.night, 0.3)
            } else {
                0.0
            };
            if real {
                glass::inks(ui.visuals_mut(), dark);
            }
            let plate = ui.painter().add(egui::Shape::Noop);
            let ray = ui.painter().with_clip_rect(self.shape).add(egui::Shape::Noop);
            let clip = self.shape;
            let used = ui.scope_builder(egui::UiBuilder::new().max_rect(room), |ui| {
                ui.set_clip_rect(clip);
                ui.set_width(inner);
                self.bar(ui);
                ui.min_rect().height()
            }).inner;
            let h = spring(&ctx, id("h"), used + 24.0, 40.0, 300.0, 24.0).clamp(36.0, WINDOW[1] - PAD);
            let r = Rect::from_min_size(pos2(top.x - w / 2.0, top.y), vec2(w, h));
            let p = ui.painter();
            if real {
                // 커서가 닿으면 유리가 물방울처럼 따라 부푼다
                let on = ctx.pointer_latest_pos().filter(|q| r.expand(8.0).contains(*q) && !leaving);
                // 가운데가 유리 안에 있어야 떨어져 나가지 않고 둥글게 부푼다
                let inside = r.shrink(9.0);
                let to = on.map_or(self.drop.0, |q| inside.clamp(q));
                let start = if self.drop.1 < 0.5 { to } else { self.drop.0 };
                if self.drop.1 < 0.5 {
                    ctx.data_mut(|d| {
                        d.remove_temp::<(f32, f32, f64)>(egui::Id::unique("dropx"));
                        d.remove_temp::<(f32, f32, f64)>(egui::Id::unique("dropy"));
                    });
                }
                let x = spring(&ctx, egui::Id::unique("dropx"), to.x, start.x, 260.0, 20.0);
                let y = spring(&ctx, egui::Id::unique("dropy"), to.y, start.y, 260.0, 20.0);
                let size = spring(&ctx, egui::Id::unique("drops"), if on.is_some() { 20.0 } else { 0.0 }, 0.0, 200.0, 15.0).max(0.0);
                self.drop = (pos2(x, y), size);
                p.set(plate, self.glass.paint(glass::Look { shape: r, window: ctx.content_rect().size(), fade, dark, busy: busy_back, power: glow, time: ui.input(|i| i.time) as f32, drop: self.drop }, ctx.pixels_per_point()));
            } else {
                p.set(plate, egui::Shape::rect_filled(r, 20.0, ui.visuals().panel_fill));
            }
            if glow > 0.01 {
                motion::flow(&ctx);
            }
            let q = enter(&ctx, egui::Id::unique("ray"), self.sends, 0.0, 0.6);
            if q < 1.0 && self.sends > 0 {
                p.with_clip_rect(clip).set(ray, motion::sweep(r, q));
            }
            r
        }).inner;
        if shape != self.shape {
            self.shape = shape;
            ctx.request_repaint();
        }
        let mut see = shape.expand(if glow > 0.01 || self.drop.1 > 0.0 { PAD } else { 11.0 });
        if self.tip {
            // 단추 설명이 뜰 자리
            see.max.y += 48.0;
            see = see.expand2(vec2(PAD, 0.0));
        }
        // 비치는 창을 못 그리는 데스크톱에서는 바의 모양대로만 남긴다
        #[cfg(target_os = "linux")]
        let see = if sys::flat() { shape } else { see };
        let k = ctx.pixels_per_point();
        let region = [(see.left() * k).floor() as i32, (see.top() * k).floor() as i32, (see.right() * k).ceil() as i32, (see.bottom() * k).ceil() as i32];
        if region != self.region {
            self.region = region;
            sys::unit(k);
            sys::clip(region);
        }
    }

    #[cfg(not(target_os = "android"))]
    fn overlay(&mut self, ctx: &egui::Context) {
        let (marks, area, hand) = {
            let v = self.view.lock().unwrap_or_else(|e| e.into_inner());
            (v.marks.clone(), v.screen, v.hand)
        };
        const STAY: std::time::Duration = std::time::Duration::from_millis(1600);
        if let Some(h) = hand.filter(|h| h.2 != self.hand.0) {
            self.hand = (h.2, std::time::Instant::now());
        }
        let left = STAY.checked_sub(self.hand.1.elapsed());
        let hand = hand.filter(|_| left.is_some());
        #[cfg(target_os = "linux")]
        let hand = hand.filter(|_| !sys::flat());
        if let Some(d) = left.filter(|_| hand.is_some()) {
            ctx.request_repaint_after(d);
        }
        if (marks.is_empty() && hand.is_none()) || area.w == 0 {
            if self.protected > 0 {
                self.protected = 0;
                self.drawn += 1;
            }
            return;
        }
        let (hide, drawn, sent) = (self.hide, self.drawn, &mut self.protected);
        let id = egui::ViewportId::from_hash_of("marks");
        // 화면을 꽉 채우면 전체 화면 앱으로 취급되어 검게 나올 수 있어 1픽셀 줄인다
        let scale = sys::unit(ctx.pixels_per_point());
        let builder = egui::ViewportBuilder::default()
            .with_title("Wing 표시")
            .with_position(pos2(area.x as f32 / scale, area.y as f32 / scale))
            .with_inner_size(vec2(area.w as f32 / scale, (area.h - 1) as f32 / scale))
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_mouse_passthrough(true)
            .with_taskbar(false)
            .with_has_shadow(false)
            .with_active(false);
        ctx.show_viewport_immediate(id, builder, |ui, _| {
            if hide {
                protect(ui.ctx(), sent);
            }
            sys::no_border("Wing 표시");
            sketch(ui, &marks, area, drawn);
            if let Some((x, y, n)) = hand {
                let k = sys::unit(ui.ctx().pixels_per_point());
                pointer(ui, pos2((x - area.x) as f32 / k, (y - area.y) as f32 / k), n, left.unwrap_or_default().as_secs_f32());
            }
        });
    }
}

/// 화면에 짚어 주는 그림 모두. `drawn`이 바뀌면 처음부터 다시 그려진다.
pub fn sketch(ui: &Ui, marks: &[Mark], area: screen::Rect, drawn: u32) {
    let k = sys::unit(ui.ctx().pixels_per_point());
    let at = |p: (i32, i32)| pos2((p.0 - area.x) as f32 / k, (p.1 - area.y) as f32 / k);
    for (i, m) in marks.iter().enumerate() {
        let p = enter(ui.ctx(), egui::Id::unique(("mark", drawn, i)), 0, 0.0, 0.9);
        draw(ui, m, &at, k, p);
    }
}

/// 사용자의 마우스와 따로 움직이는 Wing의 커서. 누른 자리로 미끄러져 가서 물결을 낸다.
#[cfg(not(target_os = "android"))]
fn pointer(ui: &Ui, to: Pos2, n: u32, left: f32) {
    let ctx = ui.ctx();
    let x = spring(ctx, egui::Id::unique("handx"), to.x, to.x + 46.0, 420.0, 30.0);
    let y = spring(ctx, egui::Id::unique("handy"), to.y, to.y + 60.0, 420.0, 30.0);
    let fade = (left / 0.3).clamp(0.0, 1.0);
    let p = ui.painter();
    let wave = enter(ctx, egui::Id::unique("wave"), n, 0.1, 0.55);
    if wave > 0.0 && wave < 1.0 {
        p.circle_stroke(to, 8.0 + 26.0 * ease(wave), egui::Stroke::new(3.0 * (1.0 - wave) + 0.5, ACCENT.gamma_multiply(1.0 - wave)));
    }
    let tip = pos2(x, y);
    let all = [(0.0, 0.0), (0.0, 21.0), (5.2, 16.2), (8.9, 24.4), (12.6, 22.8), (9.0, 14.8), (16.0, 14.6)].map(|(a, b)| tip + vec2(a, b));
    // 오목한 모양이라 세 조각으로 칠한다
    for part in [&[0, 1, 2][..], &[0, 2, 5, 6][..], &[2, 3, 4, 5][..]] {
        p.add(egui::Shape::convex_polygon(part.iter().map(|i| all[*i]).collect(), ACCENT.gamma_multiply(fade), egui::Stroke::NONE));
    }
    p.add(egui::Shape::closed_line(all.to_vec(), egui::Stroke::new(1.6, Color32::WHITE.gamma_multiply(fade))));
    if left < 0.3 {
        motion::tick(ctx);
    }
}

/// 모양을 확인할 때 쓰는 보기 상태.
#[cfg(all(debug_assertions, not(target_os = "android")))]
fn demo(v: &mut crate::agent::View) {
    v.log = vec![
        (Who::Me, "이번 달 매출 표에서 합계를 구해서 맨 아래에 적어 줘".into()),
        (Who::Did, "'합계' 칸에 입력".into()),
        (Who::Ai, "합계는 12,480,000원이에요. 맨 아래 줄에 적었어요.".into()),
        (Who::Error, "사용 한도에 걸렸어요. 잠시 뒤 다시 해 주세요.".into()),
        (Who::Me, "그걸 팀장님께 보내 줘".into()),
    ];
    v.mode = Mode::Acting;
    v.doing = "클릭".into();
    v.confirm = Some("'보내기' 누르기".into());
    v.screen = screen::monitors()[0];
    v.hand = Some((860, 420, 1));
    let mark = |shape, points: &[(i32, i32)], radius, text: &str| Mark { shape, points: points.to_vec(), radius, text: text.into() };
    v.marks = vec![
        mark(Shape::Circle, &[(700, 500)], 60.0, "이 단추를 누르면 저장돼요"),
        mark(Shape::Arrow, &[(300, 300), (620, 460)], 0.0, "여기"),
        mark(Shape::Box, &[(1000, 500), (300, 160)], 0.0, "이 칸에 적어요"),
        mark(Shape::Note, &[(20, 900)], 0.0, "화면 끝에 있어도 안쪽으로 들어와요"),
    ];
}

/// `p`는 0에서 1로 가며, 선이 그어진 다음 글이 튀어나온다.
fn draw(ui: &Ui, m: &Mark, at: &dyn Fn((i32, i32)) -> Pos2, k: f32, p: f32) {
    let line = ease((p / 0.6).min(1.0));
    let pop = ((p - 0.4) / 0.6).clamp(0.0, 1.0);
    let ring = ACCENT.gamma_multiply((1.0 - p) * 0.8);
    let paint = ui.painter();
    let s = Stroke::new(4.0, ACCENT);
    let a = at(m.points[0]);
    let mut label = a;
    match m.shape {
        Shape::Circle => {
            let r = (m.radius / k).max(14.0);
            let n = (64.0 * line) as usize;
            let turn = |i: usize| a + Vec2::angled(i as f32 / 64.0 * std::f32::consts::TAU - 1.6) * r;
            if n >= 64 {
                paint.circle_stroke(a, r, s);
            } else {
                paint.line((0..=n).map(turn).collect(), s);
            }
            // 다 그려지면 물결이 한 번 퍼진다
            if pop > 0.0 && pop < 1.0 {
                paint.circle_stroke(a, r + 46.0 * ease(pop), Stroke::new(3.0, ring));
            }
            label = a + vec2(0.0, r + 20.0);
        }
        Shape::Box => {
            let size = vec2(m.points[1].0 as f32 / k, m.points[1].1 as f32 / k);
            let r = Rect::from_center_size(a + size / 2.0, size * (1.35 - 0.35 * back(line)));
            paint.rect_stroke(r, 8.0, Stroke::new(4.0, ACCENT.gamma_multiply(line)), egui::StrokeKind::Outside);
            if pop > 0.0 && pop < 1.0 {
                paint.rect_stroke(r.expand(30.0 * ease(pop)), 14.0, Stroke::new(3.0, ring), egui::StrokeKind::Outside);
            }
            label = a + vec2(size.x / 2.0, size.y + 20.0);
        }
        Shape::Line | Shape::Arrow => {
            let end = at(m.points[1]);
            let b = a + (end - a) * line;
            paint.line_segment([a, b], s);
            let d = (end - a).normalized();
            if m.shape == Shape::Arrow {
                for turn in [2.6f32, -2.6] {
                    paint.line_segment([b, b + egui::emath::Rot2::from_angle(turn) * d * 18.0 * line], s);
                }
                if pop > 0.0 && pop < 1.0 {
                    paint.circle_stroke(end, 34.0 * ease(pop), Stroke::new(3.0, ring));
                }
            }
            label = a - d * 22.0;
        }
        Shape::Note => {}
    }
    if m.text.is_empty() || pop <= 0.0 {
        return;
    }
    let fade = ease(pop);
    let ink = ON_ACCENT.gamma_multiply(fade);
    let g = paint.layout(m.text.clone(), FontId::proportional(17.0), ink, 340.0);
    let mut r = Rect::from_center_size(label, g.size() + vec2(24.0, 14.0));
    let max = ui.ctx().content_rect().shrink(8.0);
    // 화면 밖으로 나가지 않게 안쪽으로 민다
    r = r.translate(vec2((max.left() - r.left()).max(0.0) - (r.right() - max.right()).max(0.0), (max.top() - r.top()).max(0.0) - (r.bottom() - max.bottom()).max(0.0)));
    r = r.translate(vec2(0.0, 16.0 * (1.0 - back(pop))));
    paint.rect_filled(r, 10.0, ACCENT.gamma_multiply(fade));
    paint.galley(r.min + vec2(12.0, 7.0), g, ink);
}

#[cfg(all(debug_assertions, not(target_os = "android")))]
impl App {
    /// 확인용: 글을 한 자씩 치고, 정한 때마다 실제로 그려진 그림을 시험 폴더에 남긴다.
    fn rehearse(&mut self, ctx: &egui::Context) {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            std::thread::spawn(|| loop {
                std::thread::sleep(std::time::Duration::from_secs(1));
                eprintln!("{:?}", glass::COUNT.each_ref().map(|c| c.swap(0, Relaxed)));
            });
        });
        static HIDE: std::sync::Once = std::sync::Once::new();
        if std::env::var_os("WING_HIDE").is_some() {
            let ctx = ctx.clone();
            HIDE.call_once(move || {
                std::thread::spawn(move || {
                    let see = |what: &str| eprintln!("{what} {}", sys::visible());
                    let nap = |ms| std::thread::sleep(std::time::Duration::from_millis(ms));
                    nap(2000);
                    LEAVE.store(true, Relaxed);
                    ctx.request_repaint();
                    nap(60);
                    see("숨기는 중");
                    nap(700);
                    see("숨긴 뒤");
                    sys::show(false);
                    ctx.request_repaint();
                    nap(900);
                    see("다시 부른 뒤");
                });
            });
        }
        let t = ctx.input(|i| i.time) as f32;
        if let Ok(text) = std::env::var("WING_TEXT") {
            self.text = text.chars().take(((t - 1.5).max(0.0) * 14.0) as usize).collect();
            if t < 8.0 {
                motion::tick(ctx);
            }
        }
        if let Ok(list) = std::env::var("WING_SNAP") {
            for (i, at) in list.split(',').filter_map(|s| s.parse::<f32>().ok()).enumerate() {
                let id = egui::Id::unique(("snap", i));
                if t < at {
                    ctx.request_repaint_after(std::time::Duration::from_secs_f32(at - t));
                } else if !ctx.data(|d| d.get_temp::<bool>(id).unwrap_or(false)) {
                    ctx.data_mut(|d| d.insert_temp(id, true));
                    let to = std::path::PathBuf::from(std::env::var_os("WING_DIR").unwrap_or_default()).join(format!("snap{i:02}.png"));
                    let set = std::env::var("WING_DEMO").is_ok_and(|d| d.parse::<usize>().is_ok());
                    let whose = if set { egui::ViewportId::from_hash_of("settings") } else { egui::ViewportId::ROOT };
                    ctx.send_viewport_cmd_to(whose, VC::Screenshot(egui::ScreenshotCallback::new(move |image| {
                        let raw: Vec<u8> = image.pixels().iter().flat_map(|c| [c.r(), c.g(), c.b(), c.a()]).collect();
                        let _ = image::save_buffer(to, &raw, image.width() as u32, image.height() as u32, image::ExtendedColorType::Rgba8);
                    })));
                }
            }
        }
    }
}

#[cfg(not(target_os = "android"))]
impl eframe::App for App {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // 무엇이 다시 그리자고 하든 1초에 120번을 넘지 않는다
        if let Some(rest) = std::time::Duration::from_millis(8).checked_sub(self.last.elapsed()) {
            std::thread::sleep(rest);
        }
        self.last = std::time::Instant::now();
        // 빈 곳을 잡고 옮긴다. 먼저 깔아 두면 단추와 입력칸이 항상 위에서 먼저 눌린다.
        if ui.interact(self.shape, egui::Id::unique("move"), Sense::drag()).drag_started() {
            ctx.send_viewport_cmd(VC::StartDrag);
        }
        #[cfg(debug_assertions)]
        self.rehearse(&ctx);
        self.body(ui);
        if !self.placed {
            self.placed = true;
            let m = screen::monitors().first().copied().unwrap_or_default();
            let k = ctx.pixels_per_point();
            ctx.send_viewport_cmd(VC::OuterPosition(pos2((m.x as f32 + m.w as f32 / 2.0) / k - WINDOW[0] / 2.0, m.y as f32 / k + 14.0 - PAD)));
            if self.hide {
                ctx.send_viewport_cmd(VC::ContentProtected(true));
            }
            FOCUS.store(true, Relaxed);
        }
        self.overlay(&ctx);
        if std::mem::take(&mut self.view.lock().unwrap_or_else(|e| e.into_inner()).settings) && self.settings.is_none() {
            self.settings = Some(Settings::new(&self.cfg));
        }
        if let Some(m) = self.view.lock().unwrap_or_else(|e| e.into_inner()).memory.take() {
            self.cfg.memory = m;
            let _ = self.cfg.save();
            if let Some(s) = &mut self.settings {
                s.cfg.memory = self.cfg.memory.clone();
            }
        }
        if let Some(mut s) = self.settings.take() {
            let out = s.show(&ctx, self.hide);
            if out.changed {
                if s.cfg.theme != self.cfg.theme {
                    set_theme(&ctx, s.cfg.theme);
                }
                self.cfg = s.cfg.clone();
                if let Err(e) = self.cfg.save() {
                    self.view.lock().unwrap_or_else(|e| e.into_inner()).log.push((Who::Error, format!("설정을 저장하지 못했어요: {e}")));
                }
                self.send(Cmd::Setup(Box::new(self.cfg.clone())));
            }
            if out.reset {
                self.send(Cmd::Reset);
            }
            if out.quit {
                ctx.send_viewport_cmd(VC::Close);
            }
            if !out.close {
                self.settings = Some(s);
            }
        }
    }
}
