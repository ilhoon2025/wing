//! 유리: 바 뒤의 실제 화면을 받아 와서, 가장자리에서 빛이 휘는 두꺼운 유리로 그린다.
//! 유리의 광학은 rust-glass의 셰이더와 재질 값을 쓴다 (assets/liquid-glass).
//! 받아 온 화면은 메모리에만 있고 저장하거나 보내지 않는다.
use crate::screen;
use anyhow::Result;
use crate::gui::egui::{self, Color32, Rect, Vec2};
use crate::gui::egui_glow;
use crate::gui::glow::{self, HasContext as _};
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use crate::sys;

#[cfg(debug_assertions)]
pub static COUNT: [std::sync::atomic::AtomicU32; 4] = [const { std::sync::atomic::AtomicU32::new(0) }; 4];
/// 확인용으로 일이 몇 번 일어나는지 센다: 화면 신호, 받아 옴, 바뀜, 그림.
macro_rules! count {
    ($i:expr) => {
        #[cfg(debug_assertions)]
        COUNT[$i].fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    };
}

/// 굴절은 창 밖의 화면도 끌어오므로 조금 넓게 받는다
const MARGIN: i32 = 48;

#[derive(Default)]
struct Back {
    bgra: Vec<u8>,
    area: screen::Rect,
    turn: u64,
}

fn hold<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Glass {
    back: Arc<Mutex<Back>>,
    gl: Arc<Mutex<Option<Result<Gl, ()>>>>,
    /// 유리가 창 위에서부터 차지하는 높이(픽셀). 그만큼만 받아 온다
    need: Arc<AtomicI32>,
    /// 어느 화면의 어느 자리를 재었는지와 그 밝기
    lum: ((u64, screen::Rect), (f32, f32)),
}

/// 한 장면의 유리 모양. 길이는 모두 egui 점 단위다.
pub struct Look {
    pub shape: Rect,
    pub window: Vec2,
    pub fade: f32,
    /// 바탕이 밝으면 0, 어두우면 1
    pub dark: f32,
    /// 뒤가 글자처럼 어지러우면 1. 그만큼 뿌옇게 해서 바 위의 글이 읽히게 한다
    pub busy: f32,
    /// 일하는 동안 테두리에 도는 빛
    pub power: f32,
    pub time: f32,
    /// 커서를 따라 부푸는 물방울
    pub drop: (egui::Pos2, f32),
}

impl Glass {
    pub fn new(ctx: &egui::Context) -> Self {
        let back = Arc::new(Mutex::new(Back::default()));
        let need = Arc::new(AtomicI32::new(200));
        let (b, n, ctx) = (back.clone(), need.clone(), ctx.clone());
        std::thread::spawn(move || watch(&b, &n, &ctx));
        Self { back, need, gl: Default::default(), lum: Default::default() }
    }

    pub fn ready(&self) -> bool {
        hold(&self.back).turn > 0 && !matches!(*hold(&self.gl), Some(Err(())))
    }

    fn origin(&self) -> screen::Rect {
        place().unwrap_or_default()
    }

    /// 바 바로 뒤의 평균 밝기와 어지러운 정도 (0~1).
    pub fn light(&mut self, shape: Rect, k: f32) -> (f32, f32) {
        let o = self.origin();
        let b = hold(&self.back);
        let at = screen::Rect { x: o.x + (shape.left() * k) as i32 - b.area.x, y: o.y + (shape.top() * k) as i32 - b.area.y, w: (shape.width() * k) as i32, h: (shape.height() * k) as i32 };
        if self.lum.0 != (b.turn, at) {
            let (mut sum, mut square, mut n) = (0.0f32, 0.0, 0.0);
            for y in (at.y.max(0)..(at.y + at.h).min(b.area.h)).step_by(5) {
                for x in (at.x.max(0)..(at.x + at.w).min(b.area.w)).step_by(6) {
                    let p = &b.bgra[((y * b.area.w + x) * 4) as usize..][..3];
                    let l = (p[0] as f32 * 0.114 + p[1] as f32 * 0.587 + p[2] as f32 * 0.299) / 255.0;
                    sum += l;
                    square += l * l;
                    n += 1.0;
                }
            }
            let v = if n > 0.0 { (sum / n, (square / n - (sum / n) * (sum / n)).max(0.0).sqrt()) } else { self.lum.1 };
            self.lum = ((b.turn, at), v);
        }
        self.lum.1
    }

    pub fn paint(&self, look: Look, k: f32) -> egui::Shape {
        // 자라는 동안 매번 크기를 바꾸지 않게 넉넉히 끊는다
        self.need.store(((look.shape.bottom() * k) as i32 / 160 + 1) * 160, Relaxed);
        let (back, gl, o) = (self.back.clone(), self.gl.clone(), self.origin());
        let draw = move |info: egui::PaintCallbackInfo, painter: &egui_glow::Painter| {
            let mut slot = hold(&gl);
            // SAFETY: egui_glow가 이 그림판의 문맥을 켠 채로 부른다.
            let gl = slot.get_or_insert_with(|| unsafe { Gl::new(painter.gl()) }.map_err(|e| eprintln!("유리를 만들지 못했어요: {e}")));
            if let Ok(g) = gl {
                unsafe { g.draw(painter.gl(), &hold(&back), o, &look, info.pixels_per_point) };
            }
        };
        egui::Shape::Callback(egui::PaintCallback { rect: Rect::from_min_size(egui::Pos2::ZERO, look_size(&self.origin(), 1.0)), callback: Arc::new(egui_glow::CallbackFn::new(draw)) })
    }
}

/// 창 전체를 덮는 넉넉한 크기. 실제 자리는 셰이더가 픽셀로 센다.
/// 바의 자리를 실제 픽셀로. 맥만 화면 좌표가 픽셀이 아니다.
fn place() -> Option<screen::Rect> {
    #[cfg(target_os = "macos")]
    return sys::glass_place();
    #[cfg(not(target_os = "macos"))]
    sys::place_of_bar()
}

fn look_size(o: &screen::Rect, k: f32) -> Vec2 {
    egui::vec2(o.w as f32 / k, o.h as f32 / k)
}

/// 유리 위에서 읽히도록 글자색과 바탕을 바꾼다.
pub fn inks(v: &mut egui::Visuals, dark: f32) {
    let ink = Color32::from_rgb(14, 14, 18).lerp_to_gamma(Color32::WHITE, dark);
    for (w, a) in [(&mut v.widgets.noninteractive, 0.0), (&mut v.widgets.inactive, 0.12), (&mut v.widgets.hovered, 0.2), (&mut v.widgets.active, 0.26), (&mut v.widgets.open, 0.2)] {
        w.fg_stroke.color = ink;
        w.weak_bg_fill = ink.gamma_multiply(a);
        w.bg_fill = w.weak_bg_fill;
    }
    v.weak_text_color = Some(ink.gamma_multiply(0.74));
    v.text_edit_bg_color = Some(Color32::TRANSPARENT);
    v.faint_bg_color = ink.gamma_multiply(0.13);
    v.error_fg_color = Color32::from_rgb(160, 20, 20).lerp_to_gamma(Color32::from_rgb(255, 168, 158), dark);
}

/// 휴대폰의 OpenGL ES는 첫 줄이 다르다
fn dialect(src: &str) -> String {
    let body = src.strip_prefix("#version 330 core").unwrap_or(src);
    let head = if cfg!(target_os = "android") { "#version 300 es\nprecision highp float;\nprecision highp int;\nprecision highp sampler2D;" } else { "#version 330 core" };
    format!("{head}{body}")
}

const VERTEX: &str = "#version 330 core
void main() {
    vec2 p = vec2((gl_VertexID << 1) & 2, gl_VertexID & 2);
    gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}";

const FRAGMENT: &str = include_str!("../assets/liquid-glass/glass.glsl");
const BLOCKS: [&str; 3] = ["Globals_block_0Fragment", "type_7_block_1Fragment", "type_8_block_2Fragment"];

/// rust-glass의 재질. 차례는 아래 `material`이 푸는 순서다.
type Material = [f32; 27];
/// 단추와 막대: 뒤가 뿌옇게 비쳐 글이 잘 읽힌다
const REGULAR: Material = [31.0, 14.0, 3.0, 4.0, 0.0, 0.6, 0.7, 20.0, 0.49, 0.992, 0.34, 0.114, 0.585, 0.92, 1.12, 0.42, 0.8, 0.34, 0.74, 1.0, 0.0, 0.4, 0.024, 0.013, 5.8, 6.5, 0.0];
/// 맑은 유리: 뒤가 그대로 비치고 가장자리에서 색이 갈라진다
const CLEAR: Material = [24.0, 18.0, 4.0, 4.0, 0.20, 0.5, 0.0, 20.0, 0.10, 1.0, 0.9, 0.04, 0.92, 0.88, 1.12, 0.85, 0.8, 0.34, 0.22, 0.0, 0.18, 0.12, 0.07, 0.16, 16.0, 6.0, 0.35];
/// 큰 판: 두껍고 더 뿌옇다
const THICK: Material = [34.0, 26.0, 4.0, 5.0, 0.10, 11.0, 0.0, 20.0, 0.49, 0.992, 0.34, 0.114, 0.44, 0.92, 1.2, 0.42, 0.8, 0.34, 0.74, 1.0, 0.0, 0.4, 0.024, 0.126, 24.0, 7.0, 0.35];

fn mix(a: Material, b: Material, t: f32) -> Material {
    std::array::from_fn(|i| egui::lerp(a[i]..=b[i], t))
}

/// 곡률이 이어지는 모서리: 반지름과 곡선의 지수.
fn corner(r: f32, half: Vec2) -> (f32, f32) {
    let (want, room) = (r * 1.35, half.min_elem());
    let k = ((room - r).max(0.0) / (want - r).max(0.01)).clamp(0.0, 1.0);
    (egui::lerp(r.min(room)..=want, k).max(0.01), egui::lerp(2.0..=2.83, k))
}

/// 셰이더에 넣을 값들. 좌표는 받아 온 그림의 픽셀이다.
fn values(l: &Look, area: screen::Rect, off: Vec2, tall: f32, s: f32) -> [Vec<f32>; 3] {
    // 물방울은 바탕 유리와 녹아 붙는 두 번째 모양이다
    let (c, half) = (l.shape.center(), l.shape.size() / 2.0);
    let big = ((l.shape.height() - 90.0) / 110.0).clamp(0.0, 1.0);
    let mut m = mix(mix(REGULAR, CLEAR, 0.55 * (1.0 - l.busy)), THICK, big);
    // 흐림 반지름과 뿌연 정도
    m[5] += 2.6 * l.busy * (1.0 - big);
    m[6] = (m[6] + 0.16 * l.busy).min(0.86);
    let [bend, deep, out_bend, out_deep, split, blur, haze, haze_r, ll, lh, ls, dl, dh, ds, sat, rim, rim_w, rim_b, edge, sides, spill, glow, inner, shadow, shadow_r, shadow_y, shadow_t] = m;
    let k = (half.min_elem() * 0.98 / deep).min(1.0);
    let at = |a: f32, b: f32| egui::lerp(a..=b, l.dark);
    let (lo, hi) = (at(ll, dl), at(lh, dh));
    let slope = at(ls, ds);
    let int = |n: u32| f32::from_bits(n);
    let (cx, cy) = (c.x * s + off.x, c.y * s + off.y);
    let (dx, dy) = (l.drop.0.x * s + off.x, l.drop.0.y * s + off.y);
    let wet = (l.drop.1 / 20.0).clamp(0.0, 1.0);
    let press = 0.45 * wet * (115.0 / l.shape.width()).min(1.0);
    let (w, h) = (area.w as f32, area.h as f32);
    let all = [w, h, w, h, -0.5547, -0.83205, l.time, s, 0.0, tall, off.x, off.y].to_vec();
    #[rustfmt::skip]
    let glass = vec![
        0.0, 0.0, w, h,   0.0, 0.0, w, h,
        0.0, 0.0, l.dark, 1.0,
        int(0), int(if l.drop.1 > 1.0 { 2 } else { 1 }), int(0), 16.0 * s,
        bend * k.max(0.35) * l.fade * s, deep * k * s, out_bend * k * l.fade * s, out_deep * k * s,
        split, blur * s, 1.0, l.fade,
        lo, hi, sat, 0.0,
        (rim * at(1.0, 0.72)).min(1.0), rim_w * s.max(1.0), edge, spill,
        glow * at(1.0, 0.6), inner, 0.0, rim_b,
        0.0, 20.0 * s, cx, cy,
        shadow * l.fade, shadow_r * s, shadow_y * s, shadow_t,
        dx, dy, press, 73.0 * s,
        sides, slope, 0.0, 0.0,
        0.0, 0.0, 0.0, 0.0,
        haze, haze_r * s, l.power * l.fade, 0.0,
    ];
    // 일하는 동안 유리에 색이 돈다
    let hue = |k: f32| 0.62 + 0.38 * (std::f32::consts::TAU * (l.time * 0.16 + k)).cos();
    let tint = [hue(0.0), hue(0.28), hue(0.62), 0.20 * l.power.min(1.0)];
    let mut shapes = vec![];
    for (x, y, half, r) in [(cx, cy, half, half.min_elem().min(28.0)), (dx, dy, Vec2::splat(l.drop.1.max(1.0)), l.drop.1.max(1.0))] {
        let (r, power) = corner(r, half);
        shapes.extend([x, y, half.x * s, half.y * s, r * s, r * s, power, int(0)]);
        shapes.extend(tint);
        shapes.extend([1.0, 1.0, 1.0, 0.0, dx, dy, press, 0.0]);
    }
    [all, glass, shapes]
}

struct Gl {
    program: glow::Program,
    vao: glow::VertexArray,
    tex: glow::Texture,
    /// 셰이더의 값 묶음 셋
    blocks: [glow::Buffer; 3],
    turn: u64,
}

impl Gl {
    unsafe fn new(gl: &glow::Context) -> Result<Self, String> {
        unsafe {
            // 그래픽 장치가 없는 가상 맥에서는 셰이더를 준비하는 데만 십몇 초를 멈춘다. 그때는 단색 바로 둔다
            if cfg!(target_os = "macos") && gl.get_parameter_string(glow::RENDERER).contains("Software") {
                return Err("그래픽 장치가 없어요".into());
            }
            let program = gl.create_program()?;
            let mut parts = vec![];
            for (kind, src) in [(glow::VERTEX_SHADER, VERTEX), (glow::FRAGMENT_SHADER, FRAGMENT)] {
                let s = gl.create_shader(kind)?;
                gl.shader_source(s, &dialect(src));
                gl.compile_shader(s);
                if !gl.get_shader_compile_status(s) {
                    return Err(gl.get_shader_info_log(s));
                }
                gl.attach_shader(program, s);
                parts.push(s);
            }
            gl.link_program(program);
            if !gl.get_program_link_status(program) {
                return Err(gl.get_program_info_log(program));
            }
            for s in parts {
                gl.detach_shader(program, s);
                gl.delete_shader(s);
            }
            let tex = gl.create_texture()?;
            gl.bind_texture(glow::TEXTURE_2D, Some(tex));
            for (k, v) in [(glow::TEXTURE_WRAP_S, glow::CLAMP_TO_EDGE), (glow::TEXTURE_WRAP_T, glow::CLAMP_TO_EDGE), (glow::TEXTURE_SWIZZLE_R, glow::BLUE), (glow::TEXTURE_SWIZZLE_B, glow::RED), (glow::TEXTURE_SWIZZLE_A, glow::ONE), (glow::TEXTURE_MAX_LEVEL, 5), (glow::TEXTURE_MIN_FILTER, glow::LINEAR_MIPMAP_LINEAR), (glow::TEXTURE_MAG_FILTER, glow::LINEAR)] {
                gl.tex_parameter_i32(glow::TEXTURE_2D, k, v as i32);
            }
            let blocks = [gl.create_buffer()?, gl.create_buffer()?, gl.create_buffer()?];
            for (i, name) in BLOCKS.iter().enumerate() {
                let at = gl.get_uniform_block_index(program, name).ok_or("셰이더에 값 묶음이 없어요")?;
                gl.uniform_block_binding(program, at, i as u32);
            }
            Ok(Self { program, blocks, vao: gl.create_vertex_array()?, tex, turn: 0 })
        }
    }

    unsafe fn draw(&mut self, gl: &glow::Context, b: &Back, o: screen::Rect, l: &Look, k: f32) {
        count!(3);
        if b.turn == 0 {
            return;
        }
        unsafe {
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.tex));
            if self.turn != b.turn {
                self.turn = b.turn;
                gl.pixel_store_i32(glow::UNPACK_ALIGNMENT, 4);
                gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, b.area.w, b.area.h, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(&b.bgra)));
                gl.generate_mipmap(glow::TEXTURE_2D);
            }
            let (w, h) = ((l.window.x * k).round(), (l.window.y * k).round());
            gl.viewport(0, 0, w as i32, h as i32);
            gl.enable(glow::BLEND);
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            gl.use_program(Some(self.program));
            gl.bind_vertex_array(Some(self.vao));
            gl.uniform_1_i32(gl.get_uniform_location(self.program, "_group_0_binding_5_fs").as_ref(), 0);
            let off = egui::vec2((o.x - b.area.x) as f32, (o.y - b.area.y) as f32);
            for (i, v) in values(l, b.area, off, h, k).iter().enumerate() {
                let bytes: Vec<u8> = v.iter().flat_map(|f| f.to_ne_bytes()).collect();
                gl.bind_buffer(glow::UNIFORM_BUFFER, Some(self.blocks[i]));
                gl.buffer_data_u8_slice(glow::UNIFORM_BUFFER, &bytes, glow::STREAM_DRAW);
                gl.bind_buffer_base(glow::UNIFORM_BUFFER, i as u32, Some(self.blocks[i]));
            }
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
            gl.bind_vertex_array(None);
            gl.bind_buffer(glow::UNIFORM_BUFFER, None);
        }
    }
}

/// 바 뒤의 화면이 바뀔 때만 새 그림을 넣고 다시 그리게 한다.
fn watch(back: &Mutex<Back>, need: &AtomicI32, ctx: &egui::Context) {
    // 확인용: 화면 대신 정한 그림을 뒤에 둔다
    #[cfg(debug_assertions)]
    if let Some(img) = std::env::var("WING_BACK").ok().and_then(|p| image::open(p).ok()) {
        loop {
            let r = place().unwrap_or_default();
            let bgra = img.to_rgba8().pixels().flat_map(|p| [p[2], p[1], p[0], 255]).collect();
            let turn = hold(back).turn + 1;
            *hold(back) = Back { bgra, area: screen::Rect { x: r.x - MARGIN, y: r.y - MARGIN, w: img.width() as i32, h: img.height() as i32 }, turn };
            ctx.request_repaint();
            std::thread::sleep(Duration::from_millis(if turn < 4 { 400 } else { 3_600_000 }));
        }
    }
    let mut source: Option<sys::Source> = None;
    let mut retry = Instant::now();
    let mut last = screen::Rect::default();
    loop {
        if !sys::visible() {
            source = None;
            std::thread::sleep(Duration::from_millis(40));
            continue;
        }
        let mon = sys::monitor_of_bar();
        if source.as_ref().is_some_and(|s| s.mon != mon) {
            source = None;
            retry = Instant::now();
        }
        if source.is_none() && Instant::now() >= retry {
            source = sys::Source::open(mon).ok();
            retry = Instant::now() + Duration::from_secs(2);
        }
        // 막 뜨는 중이면 아직 자리가 없다
        let Some(r) = place() else {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        };
        let want = screen::Rect { x: r.x - MARGIN, y: r.y - MARGIN, w: r.w + MARGIN * 2, h: r.h.min(need.load(Relaxed)) + MARGIN * 2 };
        let moved = want != last;
        let got = match &mut source {
            Some(s) => match s.next(want, moved) {
                Ok(got) => got,
                Err(_) => {
                    // 해상도가 바뀌거나 전체 화면 앱이 뜨면 끊긴다. 곧 다시 연다
                    source = None;
                    retry = Instant::now() + Duration::from_millis(200);
                    None
                }
            },
            None => {
                std::thread::sleep(Duration::from_millis(100));
                None
            }
        };
        // 화면은 그대로인데 창만 옮겼거나, 이어받기가 안 될 때는 직접 찍는다
        let got = match got {
            None if cfg!(windows) && (moved || source.is_none()) => {
                let m = screen::monitors().into_iter().find(|m| r.x + r.w / 2 >= m.x && r.x + r.w / 2 < m.x + m.w && r.y + r.h / 2 >= m.y && r.y + r.h / 2 < m.y + m.h);
                m.and_then(|m| cross(want, m)).and_then(|a| screen::grab(a, a.w, a.h).ok().map(|p| (a, p)))
            }
            got => got,
        };
        let Some((area, bgra)) = got else { continue };
        count!(1);
        last = want;
        let mut b = hold(back);
        if b.area == area && b.bgra == bgra {
            continue;
        }
        count!(2);
        let turn = b.turn + 1;
        *b = Back { bgra, area, turn };
        drop(b);
        // 바로 그리라고 하면 egui가 두 번 그리므로 한 장면 뒤로 부탁한다. 뒤의 영상은 1초에 30장이면 매끄럽다
        ctx.request_repaint_after(Duration::from_millis(17));
        std::thread::sleep(Duration::from_millis(20));
    }
}

pub fn cross(a: screen::Rect, b: screen::Rect) -> Option<screen::Rect> {
    let (x, y) = (a.x.max(b.x), a.y.max(b.y));
    let (w, h) = ((a.x + a.w).min(b.x + b.w) - x, (a.y + a.h).min(b.y + b.h) - y);
    (w > 0 && h > 0).then_some(screen::Rect { x, y, w, h })
}

