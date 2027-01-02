//! 설정 창: AI 연결, 조작 방식, 기억.
use crate::app::primary;
use crate::config::{self, Ask, Config, Connection, Kind, PRESETS, Speed, Theme};
use crate::motion::{enter, rise, segments, spring, switch};
use crate::{ai, cli, local, sys};
use crate::gui::egui::{self, Align, CentralPanel, ComboBox, Frame, Layout, Margin, RichText, ScrollArea, Sense, TextEdit, Ui, ViewportCommand as VC, vec2};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Receiver, channel};

#[derive(PartialEq, Clone, Copy)]
enum Tab {
    Ai,
    Work,
    Memory,
    App,
}

#[derive(Default)]
pub struct Out {
    pub changed: bool,
    pub reset: bool,
    pub quit: bool,
    pub close: bool,
}

type Found = (&'static str, &'static str, Vec<String>);

pub struct Settings {
    pub cfg: Config,
    tab: Tab,
    adding: bool,
    installed: Vec<bool>,
    key: String,
    has_key: bool,
    models: Option<Result<Vec<String>, String>>,
    fetching: Option<Receiver<Result<Vec<String>, String>>>,
    /// 켜져 있는 로컬 AI 프로그램. 아직 찾는 중이면 None
    servers: Option<Vec<Found>>,
    seeking: Option<Receiver<Vec<Found>>>,
    picking: Option<Receiver<Option<std::path::PathBuf>>>,
    trouble: Option<String>,
    fact: String,
    #[cfg(not(target_os = "android"))]
    login: bool,
    /// 이 기기에 있는 다른 AI 앱과, Wing이 올라가 있는지
    #[cfg(not(target_os = "android"))]
    apps: Vec<(&'static crate::connect::App, bool)>,
    /// 뒤에서 하는 일과 그 결과
    #[cfg(not(target_os = "android"))]
    job: Option<Receiver<(String, Option<crate::update::New>)>>,
    #[cfg(not(target_os = "android"))]
    note: String,
    #[cfg(not(target_os = "android"))]
    new: Option<crate::update::New>,
    /// 글자를 칠 때마다 저장하지 않고 칸을 떠날 때 저장한다
    dirty: bool,
    protected: u8,
    /// 창이 막 떴을 때만 모서리를 둥글린다
    fresh: u8,
    /// 창을 열 때마다 달라서 등장이 다시 나온다
    born: egui::Id,
}

#[derive(Clone, Copy, PartialEq)]
enum Breeze {
    Close,
    Maximize,
    Restore,
    Minimize,
}

/// KDE 플라즈마(브리즈)의 창 단추: 얇은 선, 커서가 오면 동그라미가 스며들고 선이 뒤집힌다.
fn breeze(ui: &mut Ui, what: Breeze, name: &str) -> bool {
    let (r, res) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
    res.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let (ink, back) = (ui.visuals().text_color(), ui.visuals().panel_fill);
    let on = ui.ctx().animate_bool_with_time(res.id.with("on"), res.hovered() || res.has_focus(), 0.15);
    // 확인용: 커서가 온 모습을 그대로 찍는다
    #[cfg(debug_assertions)]
    let on = if std::env::var_os("WING_HOVER").is_some() { 1.0 } else { on };
    let down = ui.ctx().animate_bool_with_time(res.id.with("down"), res.is_pointer_button_down_on(), 0.08);
    let red = egui::Color32::from_rgb(0xDA, 0x44, 0x53);
    let fill = if what == Breeze::Close { red.lerp_to_gamma(egui::Color32::from_rgb(0x9C, 0x2B, 0x38), down) } else { ink.lerp_to_gamma(back, 0.45 * down) };
    let line = if what == Breeze::Close { ink.lerp_to_gamma(egui::Color32::WHITE, on) } else { ink.lerp_to_gamma(back, on) };
    let (p, c) = (ui.painter(), r.center());
    p.circle_filled(c, 11.0, fill.gamma_multiply(on));
    // 브리즈의 18칸 눈금 그대로
    let at = |x: f32, y: f32| c + vec2(x - 9.0, y - 9.0) * (22.0 / 18.0);
    let pen = egui::Stroke::new(1.25, line);
    match what {
        Breeze::Close => {
            p.line_segment([at(5.0, 5.0), at(13.0, 13.0)], pen);
            p.line_segment([at(13.0, 5.0), at(5.0, 13.0)], pen);
        }
        Breeze::Maximize => {
            p.line(vec![at(4.0, 11.0), at(9.0, 6.0), at(14.0, 11.0)], pen);
        }
        Breeze::Minimize => {
            p.line(vec![at(4.0, 7.0), at(9.0, 12.0), at(14.0, 7.0)], pen);
        }
        Breeze::Restore => {
            p.add(egui::Shape::closed_line(vec![at(4.5, 9.0), at(9.0, 4.5), at(13.5, 9.0), at(9.0, 13.5)], pen));
        }
    }
    res.on_hover_text(name).clicked()
}

#[cfg(not(target_os = "android"))]
/// 커서가 창 가장자리에 있으면 어느 쪽인지.
fn edge(ctx: &egui::Context, all: egui::Rect) -> Option<egui::ResizeDirection> {
    use egui::ResizeDirection as D;
    let p = ctx.pointer_hover_pos()?;
    let near = |a: f32, b: f32| (a - b).abs() < 5.0;
    let (l, r, t, b) = (near(p.x, all.left()), near(p.x, all.right()), near(p.y, all.top()), near(p.y, all.bottom()));
    Some(match (l, r, t, b) {
        (true, _, true, _) => D::NorthWest,
        (_, true, true, _) => D::NorthEast,
        (true, _, _, true) => D::SouthWest,
        (_, true, _, true) => D::SouthEast,
        (true, ..) => D::West,
        (_, true, ..) => D::East,
        (_, _, true, _) => D::North,
        (_, _, _, true) => D::South,
        _ => return None,
    })
}

/// 접근성 권한이 꺼져 있으면 켜는 길을 먼저 보여 준다.
#[cfg(target_os = "android")]
fn power(ui: &mut Ui) {
    let p = enter(ui.ctx(), egui::Id::unique("power"), sys::on(), 0.0, 0.45);
    if sys::on() {
        return;
    }
    rise(ui, p, vec2(0.0, 26.0), |ui| {
        Frame::NONE.fill(ui.visuals().faint_bg_color).corner_radius(12).inner_margin(Margin::same(14)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("화면 조작 켜기").strong());
            ui.label("Wing이 화면을 보고 대신 누르려면 접근성 권한이 필요해요. 시킨 일을 할 때만 화면을 AI에게 보내요.");
            if ui.add(primary("접근성 설정 열기")).clicked() {
                let _ = sys::call("open", "access");
            }
            ui.label(RichText::new("스위치가 회색이면 앱 정보에서 오른쪽 위 점 세 개를 누르고 ‘제한된 설정 허용’을 골라 주세요.").weak());
            if ui.button("앱 정보 열기").clicked() {
                let _ = sys::call("open", "info");
            }
        });
        ui.add_space(12.0);
    });
}

impl Settings {
    pub fn new(cfg: &Config) -> Self {
        let mut s = Self {
            cfg: cfg.clone(),
            tab: Tab::Ai,
            adding: cfg.connections.is_empty(),
            installed: PRESETS.iter().map(|p| p.2 != Kind::Cli || p.3.is_empty() || cli::installed(p.3)).collect(),
            key: String::new(),
            has_key: false,
            models: None,
            fetching: None,
            servers: None,
            seeking: None,
            picking: None,
            trouble: None,
            fact: String::new(),
            #[cfg(not(target_os = "android"))]
            login: sys::at_login(None),
            #[cfg(not(target_os = "android"))]
            apps: Self::apps(),
            #[cfg(not(target_os = "android"))]
            job: None,
            #[cfg(not(target_os = "android"))]
            note: String::new(),
            #[cfg(not(target_os = "android"))]
            new: None,
            dirty: false,
            protected: 0,
            fresh: 0,
            born: egui::Id::unique(("settings", std::time::SystemTime::now())),
        };
        s.pick();
        s
    }

    #[cfg(debug_assertions)]
    pub fn at(cfg: &Config, tab: usize) -> Self {
        Self { tab: [Tab::Ai, Tab::Work, Tab::Memory, Tab::App][tab], ..Self::new(cfg) }
    }

    fn pick(&mut self) {
        self.key.clear();
        self.models = None;
        self.fetching = None;
        self.has_key = self.cfg.current().is_some_and(|c| config::key(&c.id).is_some());
    }

    #[cfg(not(target_os = "android"))]
    pub fn show(&mut self, ctx: &egui::Context, hide: bool) -> Out {
        let mut out = Out::default();
        match local::finished() {
            Some(Ok((name, file))) => self.join(name, file, &mut out),
            Some(Err(e)) => self.trouble = Some(e),
            None => {}
        }
        if let Some(r) = self.picking.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.picking = None;
            if let Some(file) = r {
                match local::check(&file) {
                    Ok(()) => self.join(file.file_stem().unwrap_or_default().to_string_lossy().into(), file, &mut out),
                    Err(e) => self.trouble = Some(format!("{e:#}")),
                }
            }
        }
        let id = egui::ViewportId::from_hash_of("settings");
        let b = egui::ViewportBuilder::default().with_title("Wing 설정").with_inner_size([640.0, 520.0]).with_min_inner_size([560.0, 380.0]).with_decorations(false);
        ctx.show_viewport_immediate(id, b, |ui, _| {
            if hide {
                crate::app::protect(ui.ctx(), &mut self.protected);
            }
            if self.fresh < 3 {
                self.fresh += 1;
                sys::round("Wing 설정");
            }
            // 제목줄이 없으니 위쪽을 잡아 옮기고 가장자리를 끌어 크기를 바꾼다
            let all = ui.ctx().content_rect();
            let top = egui::Rect::from_min_size(all.min, vec2(all.width(), 48.0));
            let full = ui.input(|i| i.viewport().maximized.unwrap_or(false));
            let grip = ui.interact(top, egui::Id::unique("settings-move"), Sense::click_and_drag());
            if grip.double_clicked() {
                ui.ctx().send_viewport_cmd(VC::Maximized(!full));
            } else if grip.drag_started() && (full || edge(ui.ctx(), all).is_none()) {
                ui.ctx().send_viewport_cmd(VC::StartDrag);
            }
            let mut shut = false;
            egui::Panel::left("tabs").exact_size(132.0).resizable(false).show_separator_line(false).frame(Frame::NONE.fill(ui.visuals().faint_bg_color).inner_margin(Margin::same(12))).show(ui, |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.add(egui::Label::new(RichText::new("Wing").size(17.0).strong()).selectable(false));
                });
                ui.add_space(8.0);
                self.tabs(ui, false);
            });
            egui::Panel::top("buttons").exact_size(48.0).resizable(false).show_separator_line(false).frame(Frame::NONE.fill(ui.visuals().panel_fill).inner_margin(Margin::symmetric(10, 6))).show(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let big = ui.input(|i| i.viewport().maximized.unwrap_or(false));
                    shut = breeze(ui, Breeze::Close, "닫기");
                    if breeze(ui, if big { Breeze::Restore } else { Breeze::Maximize }, if big { "원래 크기로" } else { "크게" }) {
                        ui.ctx().send_viewport_cmd(VC::Maximized(!big));
                    }
                    if breeze(ui, Breeze::Minimize, "내리기") {
                        ui.ctx().send_viewport_cmd(VC::Minimized(true));
                    }
                });
            });
            CentralPanel::default().frame(Frame::NONE.fill(ui.visuals().panel_fill).inner_margin(Margin { left: 20, right: 20, top: 0, bottom: 20 })).show(ui, |ui| {
                self.page(ui, &mut out);
            });
            if !full && let Some(d) = edge(ui.ctx(), all) {
                use egui::{CursorIcon as C, ResizeDirection as D};
                ui.ctx().set_cursor_icon(match d {
                    D::North | D::South => C::ResizeVertical,
                    D::East | D::West => C::ResizeHorizontal,
                    D::NorthWest | D::SouthEast => C::ResizeNwSe,
                    D::NorthEast | D::SouthWest => C::ResizeNeSw,
                });
                if ui.input(|i| i.pointer.primary_pressed()) {
                    ui.ctx().send_viewport_cmd(VC::BeginResize(d));
                }
            }
            out.close = shut || ui.ctx().input(|i| i.viewport().close_requested());
        });
        if self.dirty && (out.close || out.changed) {
            out.changed = true;
            self.dirty = false;
        }
        out
    }

    /// 휴대폰에서는 앱 화면 전체가 설정이다. 넓으면 컴퓨터와 같이, 좁으면 탭을 위에 눕힌다.
    #[cfg(target_os = "android")]
    pub fn full(&mut self, ui: &mut Ui) -> Out {
        let mut out = Out::default();
        let wide = ui.available_width() >= 560.0;
        let (soft, back) = (ui.visuals().faint_bg_color, ui.visuals().panel_fill);
        if wide {
            egui::Panel::left("tabs").exact_size(132.0).resizable(false).show_separator_line(false).frame(Frame::NONE.fill(soft).inner_margin(Margin::same(12))).show(ui, |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.add(egui::Label::new(RichText::new("Wing").size(17.0).strong()).selectable(false));
                });
                ui.add_space(8.0);
                self.tabs(ui, false);
            });
        }
        egui::Panel::top("buttons").exact_size(48.0).resizable(false).show_separator_line(false).frame(Frame::NONE.fill(back).inner_margin(Margin::symmetric(10, 6))).show(ui, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                out.close = breeze(ui, Breeze::Close, "닫기");
                if !wide {
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.add_space(10.0);
                        ui.add(egui::Label::new(RichText::new("Wing").size(17.0).strong()).selectable(false));
                    });
                }
            });
        });
        if !wide {
            egui::Panel::top("tabs").exact_size(52.0).resizable(false).show_separator_line(false).frame(Frame::NONE.fill(back).inner_margin(Margin { left: 16, right: 16, top: 2, bottom: 10 })).show(ui, |ui| {
                let r = ui.max_rect();
                ui.painter().rect_filled(egui::Rect::from_min_size(r.min, vec2(r.width(), 34.0)).expand(3.0), 13.0, soft);
                self.tabs(ui, true);
            });
        }
        CentralPanel::default().frame(Frame::NONE.fill(back).inner_margin(Margin { left: 20, right: 20, top: 6, bottom: 0 })).show(ui, |ui| self.page(ui, &mut out));
        if self.dirty && (out.close || out.changed) {
            out.changed = true;
            self.dirty = false;
        }
        out
    }

    /// 고른 자리로 알약이 미끄러진다. `flat`이면 옆으로 늘어놓는다.
    fn tabs(&mut self, ui: &mut Ui, flat: bool) {
        let ctx = ui.ctx().clone();
        let pill = ui.painter().add(egui::Shape::Noop);
        let mut on = egui::Rect::NOTHING;
        let size = if flat { vec2(ui.available_width() / 4.0, 34.0) } else { vec2(108.0, 34.0) };
        let start = ui.cursor().min;
        for (i, (t, name)) in [(Tab::Ai, "AI 연결"), (Tab::Work, "조작"), (Tab::Memory, "기억"), (Tab::App, "앱")].into_iter().enumerate() {
            let p = enter(&ctx, self.born.with(("tab", i)), 0, i as f32 * 0.05, 0.4);
            rise(ui, p, vec2(-30.0, 0.0), |ui| {
                let (r, res) = if flat {
                    let r = egui::Rect::from_min_size(start + vec2(size.x * i as f32, 0.0), size);
                    (r, ui.interact(r, self.born.with(("cell", i)), Sense::click()))
                } else {
                    ui.allocate_exact_size(size, Sense::click())
                };
                if res.clicked() {
                    self.tab = t;
                }
                let picked = self.tab == t;
                res.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, picked, name));
                if picked {
                    on = r;
                }
                let k = spring(&ctx, res.id.with("ink"), picked as u8 as f32, picked as u8 as f32, 260.0, 28.0).clamp(0.0, 1.0);
                let push = spring(&ctx, res.id.with("push"), if res.is_pointer_button_down_on() { -3.0 } else if res.hovered() && !picked { 5.0 } else { 0.0 }, 0.0, 420.0, 20.0);
                let ink = ui.visuals().text_color().lerp_to_gamma(crate::app::ON_ACCENT, k);
                let (at, side) = if flat { (r.center() + vec2(0.0, -push / 3.0), egui::Align2::CENTER_CENTER) } else { (r.left_center() + vec2(14.0 + push, 0.0), egui::Align2::LEFT_CENTER) };
                ui.painter().text(at, side, name, egui::TextStyle::Button.resolve(ui.style()), ink);
                if res.has_focus() {
                    ui.painter().rect_stroke(r.shrink(2.0), 8.0, egui::Stroke::new(1.5, ink), egui::StrokeKind::Inside);
                }
            });
        }
        if on.is_positive() {
            let c = on.center();
            // 빨리 움직일수록 길게 늘어난다
            let (at, long) = if flat {
                let x = spring(&ctx, self.born.with("pill"), c.x, c.x, 340.0, 24.0);
                (egui::pos2(x, c.y), vec2((x - c.x).abs().min(26.0) * 0.5, 0.0))
            } else {
                let y = spring(&ctx, self.born.with("pill"), c.y, c.y, 340.0, 24.0);
                (egui::pos2(c.x, y), vec2(0.0, (y - c.y).abs().min(26.0) * 0.5))
            };
            ui.painter().set(pill, egui::Shape::rect_filled(egui::Rect::from_center_size(at, on.size() + long), 10.0, crate::app::ACCENT));
        }
    }

    /// 고른 탭의 내용.
    fn page(&mut self, ui: &mut Ui, out: &mut Out) {
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            #[cfg(target_os = "android")]
            power(ui);
            let p = enter(ui.ctx(), self.born.with("page"), (self.tab as u8, self.adding), 0.0, 0.45);
            rise(ui, p, vec2(0.0, 26.0), |ui| match self.tab {
                Tab::Ai if self.adding => self.add(ui, out),
                Tab::Ai => self.ai(ui, out),
                Tab::Work => self.work(ui, out),
                Tab::Memory => self.memory(ui, out),
                Tab::App => self.app(ui, out),
            });
            #[cfg(target_os = "android")]
            ui.add_space(24.0);
        });
    }

    fn link(&mut self, c: Connection, out: &mut Out) {
        self.cfg.active = c.id.clone();
        self.cfg.connections.push(c);
        self.adding = false;
        self.pick();
        out.changed = true;
    }

    #[cfg(not(target_os = "android"))]
    /// 이 PC의 모델 파일을 연결한다. 이미 있으면 그것을 고른다.
    fn join(&mut self, name: String, file: std::path::PathBuf, out: &mut Out) {
        self.trouble = None;
        let model = file.to_string_lossy().into_owned();
        if let Some(c) = self.cfg.connections.iter().find(|c| c.kind == Kind::Local && c.model == model) {
            self.cfg.active = c.id.clone();
            self.adding = false;
            self.pick();
            out.changed = true;
        } else {
            self.link(Connection { id: config::new_id(), name, kind: Kind::Local, base: String::new(), model }, out);
        }
    }

    #[cfg(not(target_os = "android"))]
    /// 뒤에서 하고 끝나면 화면을 다시 그린다.
    fn later<T: Send + 'static>(ctx: &egui::Context, f: impl FnOnce() -> T + Send + 'static) -> Receiver<T> {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(f());
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        });
        rx
    }

    #[cfg(not(target_os = "android"))]
    /// 내 PC에서 도는 모델: 바로 받기, 파일 고르기, 켜져 있는 프로그램
    fn at_home(&mut self, ui: &mut Ui, out: &mut Out) {
        let row = |ui: &mut Ui, on: bool, name: &str, note: String| {
            ui.add_enabled_ui(on, |ui| ui.add(egui::Button::new(name).right_text(RichText::new(note).weak()).min_size(vec2(ui.available_width(), 38.0)))).inner.clicked()
        };
        ui.label(RichText::new("내 컴퓨터에서 실행 (무료, 화면이 밖으로 나가지 않음)").weak());
        let busy = *local::GETTING.lock().unwrap_or_else(|e| e.into_inner());
        for m in &local::MODELS {
            if busy == Some(m.name) {
                let p = local::PERCENT.load(Relaxed);
                ui.horizontal(|ui| {
                    ui.add(egui::ProgressBar::new(p as f32 / 100.0).desired_width(ui.available_width() - 80.0).desired_height(38.0).corner_radius(8.0).fill(crate::app::ACCENT).text(format!("{} 받는 중 {p}%", m.name)));
                    if ui.add(egui::Button::new("멈추기").min_size(vec2(64.0, 38.0))).clicked() {
                        local::CANCEL.store(true, Relaxed);
                    }
                });
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
                continue;
            }
            let have = local::have(m);
            if row(ui, have.is_some() || busy.is_none(), m.name, if have.is_some() { "받아 둠".into() } else { m.note.into() }) {
                self.trouble = None;
                match have {
                    Some(file) => self.join(m.name.into(), file, out),
                    None => {
                        let ctx = ui.ctx().clone();
                        local::begin(m, move || ctx.request_repaint_of(egui::ViewportId::ROOT));
                    }
                }
            }
        }
        if row(ui, self.picking.is_none(), "모델 파일 고르기", "가지고 있는 .gguf".into()) {
            self.picking = Some(Self::later(ui.ctx(), local::pick));
        }
        if self.servers.is_none() && self.seeking.is_none() {
            self.seeking = Some(Self::later(ui.ctx(), local::running));
        }
        if let Some(r) = self.seeking.as_ref().and_then(|rx| rx.try_recv().ok()) {
            self.servers = Some(r);
            self.seeking = None;
        }
        let found = self.servers.clone().unwrap_or_default();
        for (name, base, models) in &found {
            for m in models.iter().take(12) {
                if ui.push_id((name, m), |ui| row(ui, true, m, format!("{name}에 있음"))).inner {
                    self.link(Connection { id: config::new_id(), name: name.to_string(), kind: Kind::OpenAi, base: base.to_string(), model: m.clone() }, out);
                }
            }
        }
        if let Some(e) = &self.trouble {
            ui.add(egui::Label::new(RichText::new(e).color(ui.visuals().error_fg_color)).wrap());
        }
        ui.horizontal_wrapped(|ui| {
            let t = if self.seeking.is_some() { "Ollama, LM Studio를 찾는 중" } else if found.is_empty() { "Ollama나 LM Studio를 켜 두면 여기에 모델이 나와요" } else { "더 켠 프로그램이 있으면" };
            ui.label(RichText::new(t).weak());
            if ui.add_enabled(self.seeking.is_none(), egui::Button::new("다시 찾기")).clicked() {
                self.servers = None;
            }
        });
        ui.add_space(8.0);
    }

    fn add(&mut self, ui: &mut Ui, out: &mut Out) {
        ui.heading("어떤 AI를 연결할까요?");
        ui.add_space(4.0);
        #[cfg(not(target_os = "android"))]
        self.at_home(ui, out);
        for (title, pick) in [("설치된 CLI (내 구독 그대로)", Some(true)), ("실시간 음성·화면", None), ("API", Some(false))] {
            // 휴대폰에는 설치된 CLI가 없다
            if cfg!(target_os = "android") && pick == Some(true) {
                continue;
            }
            ui.label(RichText::new(title).weak());
            for (i, p) in PRESETS.iter().enumerate() {
                let group = if p.2.live() { None } else { Some(p.2 == Kind::Cli) };
                if group != pick {
                    continue;
                }
                let note = if self.installed[i] { p.1 } else { "설치되어 있지 않음" };
                let q = enter(ui.ctx(), self.born.with(("preset", i)), self.adding, (i as f32 * 0.03).min(0.4), 0.4);
                let r = rise(ui, q, vec2(40.0, 0.0), |ui| ui.add_enabled_ui(self.installed[i], |ui| {
                    let b = egui::Button::new(p.0).right_text(RichText::new(note).weak()).min_size(vec2(ui.available_width(), 38.0));
                    ui.add(b)
                }));
                if r.inner.clicked() {
                    let c = Connection { id: config::new_id(), name: p.0.into(), kind: p.2, base: p.3.into(), model: p.4.into() };
                    self.link(c, out);
                }
            }
            ui.add_space(8.0);
        }
        if !self.cfg.connections.is_empty() && ui.button("돌아가기").clicked() {
            self.adding = false;
        }
    }

    fn ai(&mut self, ui: &mut Ui, out: &mut Out) {
        ui.heading("AI 연결");
        ui.add_space(4.0);
        let active = self.cfg.current().map(|c| c.id.clone()).unwrap_or_default();
        let mut choose = None;
        for c in &self.cfg.connections {
            let note = if c.kind == Kind::Local { "내 컴퓨터".to_string() } else if c.model.is_empty() { "기본 모델".to_string() } else { c.model.clone() };
            let on = c.id == active;
            let ink = if on { crate::app::ON_ACCENT } else { ui.visuals().weak_text_color() };
            if ui.push_id(&c.id, |ui| ui.add(egui::Button::selectable(on, c.name.as_str()).right_text(RichText::new(note).color(ink)).min_size(vec2(ui.available_width(), 38.0)))).inner.clicked() && !on {
                choose = Some(c.id.clone());
            }
        }
        if let Some(id) = choose {
            self.cfg.active = id;
            self.pick();
            out.changed = true;
        }
        if ui.button("AI 추가").clicked() {
            self.adding = true;
        }
        ui.add_space(12.0);
        let Some(i) = self.cfg.connections.iter().position(|c| c.id == active) else { return };
        let mut c = self.cfg.connections[i].clone();
        let before = c.clone();
        let mut left = false;
        let all = ui.available_width();
        egui::Grid::new("edit").num_columns(2).spacing([16.0, 10.0]).show(ui, |ui| {
            let w = (all - 76.0).clamp(160.0, 330.0);
            ui.label("이름");
            left |= ui.add(TextEdit::singleline(&mut c.name).desired_width(w)).lost_focus();
            ui.end_row();
            if c.kind == Kind::Local {
                ui.label("모델 파일");
                ui.add(egui::Label::new(RichText::new(&c.model).weak()).wrap());
                ui.end_row();
                return;
            }
            let known = PRESETS.iter().any(|p| p.3 == c.base && p.2 == Kind::Cli && !p.3.is_empty());
            if !known {
                ui.label(if c.kind == Kind::Cli { "실행 명령" } else { "주소" });
                let hint = if c.kind == Kind::Cli { "내프로그램 --acp" } else { "https://…/v1" };
                left |= ui.add(TextEdit::singleline(&mut c.base).hint_text(hint).desired_width(w)).lost_focus();
                ui.end_row();
            }
            if c.kind != Kind::Cli {
                ui.label("API 키");
                let hint = if self.has_key { "저장됨 (바꾸려면 새 키)" } else { "여기에 붙여넣기" };
                let r = ui.add(TextEdit::singleline(&mut self.key).password(true).hint_text(hint).desired_width(w));
                if r.lost_focus() && !self.key.trim().is_empty() {
                    match config::set_key(&c.id, &self.key) {
                        Ok(()) => self.has_key = true,
                        Err(e) => self.models = Some(Err(format!("키를 저장하지 못했어요: {e}"))),
                    }
                    self.key.clear();
                    // 새 키로 다시 연결하게 한다
                    out.reset = true;
                }
                ui.end_row();
                #[cfg(target_os = "android")]
                {
                    ui.label("");
                    if ui.button("복사한 키 붙여넣기").clicked() {
                        match sys::call("paste", "").and_then(|k| config::set_key(&c.id, &k).map(|_| !k.trim().is_empty())) {
                            Ok(have) => self.has_key = have,
                            Err(e) => self.models = Some(Err(format!("키를 저장하지 못했어요: {e}"))),
                        }
                        out.reset = true;
                    }
                    ui.end_row();
                }
            }
            ui.label("모델");
            ui.horizontal(|ui| {
                left |= ui.add(TextEdit::singleline(&mut c.model).hint_text("비워 두면 기본 모델").desired_width(w - 110.0)).lost_focus();
                if matches!(c.kind, Kind::OpenAi | Kind::Anthropic) && ui.add_enabled(self.fetching.is_none(), egui::Button::new("목록 보기")).clicked() {
                    let (tx, rx) = channel();
                    let (c, ctx) = (c.clone(), ui.ctx().clone());
                    std::thread::spawn(move || {
                        let _ = tx.send(ai::models(&c).map_err(|e| format!("{e:#}")));
                        ctx.request_repaint_of(egui::ViewportId::ROOT);
                    });
                    self.fetching = Some(rx);
                }
            });
            ui.end_row();
            if let Some(r) = self.fetching.as_ref().and_then(|rx| rx.try_recv().ok()) {
                self.models = Some(r);
                self.fetching = None;
            }
            match &self.models {
                Some(Ok(list)) => {
                    ui.label("");
                    ComboBox::from_id_salt("models").width(w).selected_text(format!("모델 {}개 중에서 고르기", list.len())).show_ui(ui, |ui| {
                        for m in list {
                            left |= ui.selectable_value(&mut c.model, m.clone(), m).clicked();
                        }
                    });
                    ui.end_row();
                }
                Some(Err(e)) => {
                    ui.label("");
                    ui.add(egui::Label::new(RichText::new(e).color(ui.visuals().error_fg_color)).wrap());
                    ui.end_row();
                }
                None => {}
            }
        });
        if c != before {
            self.cfg.connections[i] = c.clone();
            self.dirty = true;
        }
        if left && self.dirty {
            out.changed = true;
        }
        ui.add_space(6.0);
        let ours = if c.kind == Kind::Local { local::ours(&self.cfg.connections[i].model) } else { None };
        let mut drop = ui.button("이 연결 지우기").clicked();
        if let Some(m) = ours && ui.button("받은 모델 파일까지 지우기").clicked() {
            local::remove(m);
            drop = true;
        }
        if drop {
            let _ = config::set_key(&active, "");
            self.cfg.connections.remove(i);
            self.cfg.active = self.cfg.connections.first().map(|c| c.id.clone()).unwrap_or_default();
            self.adding = self.cfg.connections.is_empty();
            self.pick();
            out.changed = true;
        }
    }

    fn work(&mut self, ui: &mut Ui, out: &mut Out) {
        ui.heading("조작");
        ui.add_space(4.0);
        ui.label(RichText::new("속도").weak());
        ui.horizontal(|ui| {
            out.changed |= segments(ui, "speed", &mut self.cfg.speed, &[(Speed::Careful, "꼼꼼하게"), (Speed::Balanced, "보통"), (Speed::Fast, "빠르게")]);
        });
        ui.add_space(8.0);
        ui.label(RichText::new("먼저 물어보기").weak());
        ui.horizontal(|ui| {
            out.changed |= segments(ui, "ask", &mut self.cfg.ask, &[(Ask::Risky, "보내기·삭제·결제만"), (Ask::Always, "모든 클릭과 입력"), (Ask::Never, "전체 허용")]);
        });
        if self.cfg.ask == Ask::Never {
            ui.label(RichText::new("묻지 않고 전부 해요. 보내기, 삭제, 결제, 비밀번호 입력도요. 멈추려면 ".to_owned() + if cfg!(target_os = "android") { "화면을 만지세요" } else { "Esc 두 번" }).color(ui.visuals().warn_fg_color));
        }
        ui.add_space(8.0);
        #[cfg(not(target_os = "android"))]
        {
            out.changed |= switch(ui, &mut self.cfg.free_mouse, "내 마우스는 그대로 두고 조작하기");
        }
        out.changed |= switch(ui, &mut self.cfg.early, "말이 끝나기 전에 분명한 일부터 시작하기");
        ui.add_space(8.0);
        ui.label(RichText::new("항상 지킬 규칙").weak());
        let r = ui.add(TextEdit::multiline(&mut self.cfg.instructions).hint_text("예: 브라우저는 항상 크롬을 써").desired_rows(5).desired_width(f32::INFINITY));
        self.dirty |= r.changed();
        out.changed |= r.lost_focus() && self.dirty;
    }

    fn memory(&mut self, ui: &mut Ui, out: &mut Out) {
        ui.heading("기억");
        ui.add_space(4.0);
        if self.cfg.memory.is_empty() {
            ui.label(RichText::new("아직 기억한 것이 없어요. 말로 '기억해 줘'라고 하거나 여기에 적어 주세요.").weak());
        }
        let mut gone = None;
        for (i, m) in self.cfg.memory.iter().enumerate() {
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("지우기").clicked() {
                            gone = Some(i);
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| ui.add(egui::Label::new(m).wrap()));
                    });
                });
            });
        }
        if let Some(i) = gone {
            self.cfg.memory.remove(i);
            out.changed = true;
        }
        ui.horizontal(|ui| {
            let r = ui.add(TextEdit::singleline(&mut self.fact).hint_text("기억할 내용").desired_width(320f32.min(ui.available_width() - 100.0)));
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (ui.add(primary("기억하기")).clicked() || enter) && !self.fact.trim().is_empty() {
                self.cfg.memory.push(std::mem::take(&mut self.fact).trim().into());
                out.changed = true;
            }
        });
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.button("대화 새로 시작").clicked() {
                out.reset = true;
            }
            if ui.add_enabled(!self.cfg.memory.is_empty(), egui::Button::new("기억 모두 지우기")).clicked() {
                self.cfg.memory.clear();
                out.changed = true;
            }
        });
    }

    fn app(&mut self, ui: &mut Ui, out: &mut Out) {
        ui.heading("앱");
        ui.add_space(4.0);
        ui.label(RichText::new("화면").weak());
        ui.horizontal(|ui| {
            out.changed |= segments(ui, "theme", &mut self.cfg.theme, &[(Theme::System, &format!("{} 따라가기", sys::SYSTEM)), (Theme::Light, "밝게"), (Theme::Dark, "어둡게")]);
        });
        ui.add_space(8.0);
        ui.label(RichText::new("소리").weak());
        out.changed |= switch(ui, &mut self.cfg.speak, "대답을 소리로 읽어 주기");
        ui.horizontal(|ui| {
            ui.label("내가 말하는 언어");
            let all = [("", "기기 언어"), ("ko", "한국어"), ("en", "영어"), ("ja", "일본어"), ("zh", "중국어"), ("auto", "자동으로 알아듣기")];
            let now = all.iter().find(|l| l.0 == self.cfg.voice_lang).map_or("기기 언어", |l| l.1);
            ComboBox::from_id_salt("lang").selected_text(now).show_ui(ui, |ui| {
                for (l, n) in all {
                    out.changed |= ui.selectable_value(&mut self.cfg.voice_lang, l.to_string(), n).changed();
                }
            });
        });
        #[cfg(not(target_os = "android"))]
        {
            out.changed |= switch(ui, &mut self.cfg.wake, "‘헤이 윙’ 하고 부르면 듣기");
            if self.cfg.wake {
                ui.label(RichText::new("마이크가 계속 켜져 있어요. 들은 소리는 이 기기 안에서만 알아듣고 저장하지 않아요.").weak());
            }
        }
        out.changed |= switch(ui, &mut self.cfg.raw_voice, "실시간 AI에는 받아쓰지 않고 목소리를 그대로 보내기");
        ui.horizontal(|ui| {
            ui.label("말이 없으면 마이크 끄기");
            let r = ui.add(egui::DragValue::new(&mut self.cfg.mic_off_min).range(0..=60).custom_formatter(|n, _| if n == 0.0 { "끄지 않음".into() } else { format!("{n}분 뒤") }).custom_parser(|s| s.trim_end_matches("분 뒤").trim().parse().ok()));
            self.dirty |= r.changed();
            out.changed |= self.dirty && (r.lost_focus() || r.drag_stopped());
        });
        #[cfg(not(target_os = "android"))]
        self.hotkey(ui, out);
        #[cfg(not(target_os = "android"))]
        self.more(ui);
        ui.add_space(16.0);
        if ui.button("Wing 끄기").clicked() {
            out.quit = true;
        }
    }

    #[cfg(not(target_os = "android"))]
    fn apps() -> Vec<(&'static crate::connect::App, bool)> {
        crate::connect::APPS.iter().filter_map(|a| Some((a, crate::connect::state(a.id)?))).collect()
    }

    #[cfg(not(target_os = "android"))]
    fn more(&mut self, ui: &mut Ui) {
        ui.add_space(8.0);
        if switch(ui, &mut self.login, &format!("{} 켤 때 함께 켜기", sys::SYSTEM)) {
            self.login = sys::at_login(Some(self.login));
        }
        ui.add_space(8.0);
        ui.label("다른 AI 채팅에 연결 (MCP)");
        ui.label(RichText::new("켜면 그 채팅에서 “Wing으로 화면 봐 줘”처럼 시킬 수 있어요.").weak());
        let free = self.job.is_none();
        for (app, on) in &mut self.apps {
            if ui.add_enabled_ui(free, |ui| switch(ui, on, app.name)).inner {
                let (id, on) = (app.id, *on);
                self.note.clear();
                self.job = Some(Self::later(ui.ctx(), move || (crate::connect::set(id, on).unwrap_or_else(|e| format!("{e:#}")), None)));
            }
        }
        if ui.button("연결 글 복사").on_hover_text("목록에 없는 앱의 MCP 설정에 붙여 넣으세요").clicked() {
            self.note = match crate::connect::snippet() {
                Ok(t) => {
                    ui.copy_text(t);
                    "복사했어요. 그 앱의 MCP 설정에 붙여 넣으세요.".into()
                }
                Err(e) => format!("{e:#}"),
            };
        }
        ui.add_space(8.0);
        ui.label(RichText::new(format!("버전 {}", env!("CARGO_PKG_VERSION"))).weak());
        if let Some((t, new)) = self.job.as_ref().and_then(|j| j.try_recv().ok()) {
            (self.job, self.note, self.new) = (None, t, new);
            self.apps = Self::apps();
        }
        ui.horizontal(|ui| {
            if self.job.is_some() {
                ui.spinner();
            } else if let Some(new) = self.new.clone() {
                if ui.add(primary(&format!("{} 받기", new.version))).clicked() {
                    self.job = Some(Self::later(ui.ctx(), move || (crate::update::install(&new).unwrap_or_else(|e| format!("{e:#}")), None)));
                }
            } else if ui.button("새 버전 확인").clicked() {
                self.note.clear();
                self.job = Some(Self::later(ui.ctx(), || match crate::update::check() {
                    Ok(Some(n)) => (format!("새 버전 {}이 나왔어요.", n.version), Some(n)),
                    Ok(None) => ("가장 새 버전이에요.".into(), None),
                    Err(e) => (format!("{e:#}"), None),
                }));
            }
        });
        if !self.note.is_empty() {
            ui.add(egui::Label::new(&self.note).wrap());
        }
    }

    #[cfg(not(target_os = "android"))]
    fn hotkey(&mut self, ui: &mut Ui, out: &mut Out) {
        ui.add_space(8.0);
        ui.label(RichText::new("부르는 단축키 (바꾸면 다시 켤 때 적용)").weak());
        ui.horizontal(|ui| {
            let h = &mut self.cfg.hotkey;
            out.changed |= switch(ui, &mut h.ctrl, sys::MODS[0]) | switch(ui, &mut h.alt, sys::MODS[1]) | switch(ui, &mut h.shift, sys::MODS[2]);
            let name = |vk: u16| match vk {
                0x20 => "Space".to_string(),
                0x70..=0x7B => format!("F{}", vk - 0x6F),
                _ => (vk as u8 as char).to_string(),
            };
            ComboBox::from_id_salt("key").selected_text(name(h.vk)).show_ui(ui, |ui| {
                for vk in std::iter::once(0x20).chain(0x41..=0x5A).chain(0x70..=0x7B) {
                    out.changed |= ui.selectable_value(&mut h.vk, vk, name(vk)).changed();
                }
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 화면에 나온 글과 그 오른쪽 끝
    fn texts(s: &mut Settings, now: f64, ctx: &egui::Context) -> Vec<(String, egui::Rect)> {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(640.0, 900.0));
        let mut full = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), time: Some(now), ..Default::default() }, |ui| {
            s.show(ui.ctx(), false);
        });
        full.textures_delta.clear();
        full.shapes.iter().filter_map(|c| match &c.shape {
            egui::Shape::Text(t) => Some((t.galley.text().to_string(), t.visual_bounding_rect())),
            _ => None,
        }).collect()
    }

    #[test]
    fn local_models_are_offered() {
        let ctx = egui::Context::default();
        let mut s = Settings::new(&Config::default());
        s.servers = Some(vec![("Ollama", "http://localhost:11434/v1", vec!["gemma4:e4b".into()])]);
        let mut seen = vec![];
        for i in 0..40 {
            seen = texts(&mut s, i as f64 * 0.1, &ctx);
        }
        for want in ["Qwen3.5 4B", "Qwen3.5 9B", "모델 파일 고르기", "gemma4:e4b", "Ollama에 있음"] {
            let at = seen.iter().find(|t| t.0 == want).unwrap_or_else(|| panic!("{want} 없음: {seen:?}"));
            assert!(at.1.right() <= 640.0 && at.1.left() >= 132.0, "{want}이 창 밖으로 나감 {:?}", at.1);
        }
        // 고른 파일은 한 번만 연결되고 다시 고르면 그것을 쓴다
        let mut out = Out::default();
        for _ in 0..2 {
            s.join("내 모델".into(), r"C:\m\a.gguf".into(), &mut out);
        }
        assert!(out.changed && s.cfg.connections.len() == 1 && s.cfg.current().unwrap().kind == Kind::Local);
        for i in 0..20 {
            seen = texts(&mut s, 9.0 + i as f64 * 0.1, &ctx);
        }
        assert!(seen.iter().any(|t| t.0.contains("a.gguf")) && !seen.iter().any(|t| t.0 == "API 키"), "{seen:?}");
    }

    #[test]
    fn title_buttons_answer_clicks() {
        let ctx = egui::Context::default();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 700.0));
        let mut s = Settings::new(&Config::default());
        let (mut closed, mut other) = (0, 0);
        let mut time = 0.0;
        for y in (0..90).step_by(9) {
            for x in (0..900).step_by(9) {
                let at = egui::pos2(x as f32, y as f32);
                let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
                for events in [vec![egui::Event::PointerMoved(at)], vec![press(true)], vec![press(false)]] {
                    time += 0.4;
                    let input = egui::RawInput { screen_rect: Some(screen), time: Some(time), events, ..Default::default() };
                    let mut out = Out::default();
                    let mut full = ctx.run_ui(input, |ui| out = s.show(ui.ctx(), false));
                    full.textures_delta.clear();
                    closed += out.close as u32;
                    other += full.viewport_output.values().flat_map(|v| &v.commands).filter(|c| matches!(c, VC::Maximized(_) | VC::Minimized(_))).count() as u32;
                }
            }
        }
        assert!(closed > 0, "닫기가 눌리지 않아요");
        assert!(other > 1, "크게·내리기가 눌리지 않아요");
    }
}
