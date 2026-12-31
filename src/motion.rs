//! 움직임: 스프링, 등장, 흐르는 빛. 움직이는 동안에만 화면을 다시 그린다.
use crate::app::{ACCENT, ON_ACCENT};
use crate::gui::egui::{self, Color32, CornerRadius, Id, Rect, Sense, Shape, Stroke, TextStyle, Ui, Vec2, emath::TSTransform, epaint::RectShape, lerp, pos2, text::LayoutJob, text::TextFormat, vec2};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::OnceLock;
use std::time::Duration;

/// 시스템에서 애니메이션을 꺼 둔 사람에게는 움직이지 않는다.
pub fn calm() -> bool {
    static CALM: OnceLock<bool> = OnceLock::new();
    *CALM.get_or_init(crate::sys::calm)
}

/// 다음 장면. 그래픽 드라이버가 화면 주기를 기다리며 CPU를 태우지 않게 직접 간격을 둔다.
pub fn tick(ctx: &egui::Context) {
    // egui는 한 장면 시간(16ms)을 미리 빼므로 그만큼 더한다. 1초에 100번쯤 그린다
    ctx.request_repaint_after(Duration::from_millis(25));
}

fn now(ctx: &egui::Context) -> f64 {
    ctx.input(|i| i.time)
}

/// 목표로 튕기듯 따라가는 값. 처음에는 `start`에서 출발한다.
pub fn spring(ctx: &egui::Context, id: Id, to: f32, start: f32, stiff: f32, damp: f32) -> f32 {
    if calm() {
        return to;
    }
    let t = now(ctx);
    let (mut x, mut v, last) = ctx.data(|d| d.get_temp::<(f32, f32, f64)>(id)).unwrap_or((start, 0.0, t));
    let dt = ((t - last) as f32).clamp(0.0, 0.034) / 4.0;
    for _ in 0..4 {
        v += ((to - x) * stiff - v * damp) * dt;
        x += v * dt;
    }
    let near = to.abs().max(1.0) * 0.001;
    if (x - to).abs() < near && v.abs() < near * 30.0 {
        (x, v) = (to, 0.0);
    } else {
        tick(ctx);
    }
    ctx.data_mut(|d| d.insert_temp(id, (x, v, t)));
    x
}

/// `value`가 바뀐 뒤 흐른 시간(초).
pub fn since(ctx: &egui::Context, id: Id, value: impl Hash) -> f32 {
    let mut h = DefaultHasher::new();
    value.hash(&mut h);
    let (h, t) = (h.finish(), now(ctx));
    let from = ctx.data_mut(|d| {
        let s = d.get_temp_mut_or(id, (h, t));
        if s.0 != h {
            *s = (h, t);
        }
        s.1
    });
    (t - from) as f32
}

/// `value`가 바뀔 때마다 0에서 1로 간다.
pub fn enter(ctx: &egui::Context, id: Id, value: impl Hash, delay: f32, secs: f32) -> f32 {
    let p = ((since(ctx, id, value) - delay) / secs).clamp(0.0, 1.0);
    if calm() {
        return 1.0;
    }
    if p < 1.0 {
        tick(ctx);
    }
    p
}

pub fn ease(p: f32) -> f32 {
    1.0 - (1.0 - p).powi(3)
}

/// 살짝 지나쳤다가 돌아온다.
pub fn back(p: f32) -> f32 {
    let q = p - 1.0;
    1.0 + 2.7 * q * q * q + 1.7 * q * q
}

/// `from`만큼 떨어진 곳에서 스며들며 제자리로 온다.
pub fn rise<R>(ui: &mut Ui, p: f32, from: Vec2, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.with_visual_transform(TSTransform::from_translation(from * (1.0 - back(p))), |ui| {
        ui.multiply_opacity(ease(p));
        add(ui)
    })
    .inner
}

/// 계속 흐르는 그림을 위해 다음 장면을 부탁한다.
pub fn flow(ctx: &egui::Context) {
    if !calm() {
        ctx.request_repaint_after(Duration::from_millis(45));
    }
}

/// 글자가 한 자씩 나타난다. 많이 밀리면 빨라진다.
pub fn reveal(ctx: &egui::Context, id: Id, total: usize) -> f32 {
    let (total, t) = (total as f32, now(ctx));
    if calm() {
        return total;
    }
    let (mut n, last) = ctx.data(|d| d.get_temp::<(f32, f64)>(id)).unwrap_or((0.0, t));
    n = n.min(total);
    if n < total {
        n = (n + ((total - n) * 5.0).max(70.0) * ((t - last) as f32).min(0.034)).min(total);
        tick(ctx);
    }
    ctx.data_mut(|d| d.insert_temp(id, (n, t)));
    n
}

/// 앞에서부터 `n`자까지. 끝의 몇 글자는 옅게 스며든다.
pub fn typed(ui: &Ui, text: &str, n: f32) -> LayoutJob {
    let font = TextStyle::Body.resolve(ui.style());
    let ink = ui.visuals().text_color();
    let mut job = LayoutJob::default();
    let all = text.chars().count() as f32;
    if n >= all {
        job.append(text, 0.0, TextFormat::simple(font, ink));
        return job;
    }
    let solid = (n - 7.0).max(0.0) as usize;
    let cut = text.char_indices().nth(solid).map_or(text.len(), |c| c.0);
    job.append(&text[..cut], 0.0, TextFormat::simple(font.clone(), ink));
    for (i, c) in text[cut..].chars().take(n as usize - solid).enumerate() {
        let a = ((n - (solid + i) as f32) / 7.0).clamp(0.0, 1.0);
        job.append(c.encode_utf8(&mut [0; 4]), 0.0, TextFormat::simple(font.clone(), ink.gamma_multiply(a)));
    }
    job
}

/// 빛이 글자 위를 훑고 지나간다.
pub fn shimmer(ui: &Ui, text: &str) -> LayoutJob {
    let font = TextStyle::Body.resolve(ui.style());
    let (dim, lit) = (ui.visuals().weak_text_color(), ACCENT);
    let mut job = LayoutJob::default();
    if calm() {
        job.append(text, 0.0, TextFormat::simple(font, dim));
        return job;
    }
    let span = text.chars().count() as f32 + 14.0;
    let head = (now(ui.ctx()) as f32 * 16.0) % span - 4.0;
    for (i, c) in text.chars().enumerate() {
        let k = (1.0 - (i as f32 - head).abs() / 4.0).max(0.0);
        job.append(c.encode_utf8(&mut [0; 4]), 0.0, TextFormat::simple(font.clone(), dim.lerp_to_gamma(lit, k)));
    }
    flow(ui.ctx());
    job
}

/// 통통 튀는 점 세 개.
pub fn dots(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(26.0, 18.0), Sense::hover());
    let t = if calm() { 0.0 } else { now(ui.ctx()) as f32 };
    for i in 0..3 {
        let hop = (t * 6.0 - i as f32 * 0.7).sin().max(0.0);
        ui.painter().circle_filled(pos2(r.left() + 5.0 + i as f32 * 8.0, r.center().y + 2.0 - hop * 5.0), 2.4 + hop * 0.6, ACCENT);
    }
    flow(ui.ctx());
}

fn blob(at: egui::Pos2, half: Vec2, blur: f32, c: Color32) -> Shape {
    RectShape::filled(Rect::from_center_size(at, half * 2.0), CornerRadius::same(half.min_elem() as u8), c).with_blur_width(blur).into()
}

/// 보낼 때 바를 훑고 지나가는 빛.
pub fn sweep(r: Rect, p: f32) -> Shape {
    let x = lerp(r.left() - 30.0..=r.right() + 30.0, ease(p));
    blob(pos2(x, r.top() + 30.0), vec2(34.0, 9.0), 30.0, ACCENT.gamma_multiply(0.75 * (p * std::f32::consts::PI).sin()))
}

/// 고른 자리로 알약이 미끄러지는 고르기.
pub fn segments<T: PartialEq + Clone>(ui: &mut Ui, id: &str, now: &mut T, all: &[(T, &str)]) -> bool {
    let id = Id::unique(("segments", id));
    let font = TextStyle::Button.resolve(ui.style());
    let names: Vec<_> = all.iter().map(|a| ui.painter().layout_no_wrap(a.1.into(), font.clone(), Color32::PLACEHOLDER)).collect();
    // 좁은 화면에서는 칸 사이를 줄여 한 줄에 담는다
    let words: f32 = names.iter().map(|g| g.size().x).sum();
    let gap = ((ui.available_width() - 6.0 - words) / names.len() as f32).clamp(6.0, 28.0);
    let wide = words + gap * names.len() as f32;
    let (r, _) = ui.allocate_exact_size(vec2(wide + 6.0, 36.0), Sense::hover());
    let back = ui.painter().add(Shape::Noop);
    let (mut x, mut changed, mut on) = (r.left() + 3.0, false, r);
    let mut cells = vec![];
    for (i, g) in names.into_iter().enumerate() {
        let cell = Rect::from_min_size(pos2(x, r.top() + 3.0), vec2(g.size().x + gap, 30.0));
        x = cell.right();
        let res = ui.interact(cell, id.with(i), Sense::click());
        if res.clicked() && *now != all[i].0 {
            *now = all[i].0.clone();
            changed = true;
        }
        let picked = *now == all[i].0;
        res.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, picked, all[i].1));
        cells.push((cell, g, picked, res));
    }
    for c in &cells {
        // 뒤쪽을 누르면 앞서 본 칸의 표시가 옛것이므로 다시 고른다
        if c.2 {
            on = c.0;
        }
    }
    let c = ui.ctx().clone();
    let l = spring(&c, id.with("l"), on.left() - r.left(), on.left() - r.left(), 420.0, 30.0) + r.left();
    let w = spring(&c, id.with("w"), on.width(), on.width(), 420.0, 30.0);
    let pill = Rect::from_min_size(pos2(l, on.top()), vec2(w, on.height()));
    ui.painter().set(back, Shape::Vec(vec![Shape::rect_filled(r, 12.0, ui.visuals().faint_bg_color), Shape::rect_filled(pill, 9.0, ACCENT)]));
    for (cell, g, _, res) in cells {
        let over = (cell.intersect(pill).width() / cell.width()).clamp(0.0, 1.0);
        let ink = ui.visuals().text_color().lerp_to_gamma(ON_ACCENT, over);
        let k = spring(&c, res.id.with("k"), if res.is_pointer_button_down_on() { 1.5 } else { 0.0 }, 0.0, 700.0, 22.0);
        ui.painter().galley(cell.center() - g.size() / 2.0 + vec2(0.0, k), g, ink);
        if res.has_focus() {
            ui.painter().rect_stroke(cell.shrink(2.0), 8.0, Stroke::new(1.5, ink), egui::StrokeKind::Inside);
        }
    }
    changed
}

/// 손잡이가 튕기며 넘어가는 스위치.
pub fn switch(ui: &mut Ui, on: &mut bool, text: &str) -> bool {
    let font = TextStyle::Body.resolve(ui.style());
    let g = ui.painter().layout(text.into(), font, ui.visuals().text_color(), (ui.max_rect().width() - 52.0).max(80.0));
    let (r, mut res) = ui.allocate_exact_size(vec2(52.0 + g.size().x, g.size().y.max(32.0)), Sense::click());
    if res.clicked() {
        *on = !*on;
        res.mark_changed();
    }
    res.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, text));
    let to = *on as u8 as f32;
    let k = spring(ui.ctx(), res.id.with("k"), to, to, 480.0, 24.0);
    let fat = spring(ui.ctx(), res.id.with("fat"), if res.is_pointer_button_down_on() { 5.0 } else { 0.0 }, 0.0, 600.0, 26.0);
    let track = Rect::from_center_size(pos2(r.left() + 21.0, r.center().y), vec2(42.0, 24.0));
    let off = ui.visuals().widgets.hovered.weak_bg_fill;
    let p = ui.painter();
    p.rect_filled(track, 12.0, off.lerp_to_gamma(ACCENT, k.clamp(0.0, 1.0)));
    let x = lerp(track.left() + 12.0 + fat / 2.0..=track.right() - 12.0 - fat / 2.0, k);
    p.rect_filled(Rect::from_center_size(pos2(x, track.center().y), vec2(18.0 + fat, 18.0)), 9.0, Color32::WHITE);
    p.galley(pos2(r.left() + 52.0, r.center().y - g.size().y / 2.0), g, ui.visuals().text_color());
    if res.has_focus() {
        p.rect_stroke(track.expand(2.0), 14.0, Stroke::new(1.5, ui.visuals().text_color()), egui::StrokeKind::Outside);
    }
    res.changed()
}
