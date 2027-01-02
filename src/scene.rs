//! 화면을 글로 옮긴 것. 그림보다 먼저 이것을 AI에게 주고, 무엇이 바뀌었는지도 이것으로 안다.
use crate::config::Kind;
use crate::screen::{Rect, Shot};
use crate::uia::{self, Element, Window};
use anyhow::{Result, bail};
use std::collections::HashMap;
use std::time::Duration;

/// 그림 좌표를 실제 화면 좌표로.
#[derive(Clone, Debug)]
pub struct Map {
    pub area: Rect,
    pub w: f32,
    pub h: f32,
}

/// 그림의 긴 변
pub const SIDE: u32 = 1280;

impl Map {
    /// `norm`이면 AI가 0~1000 좌표를 쓴다 (Gemini, Qwen).
    pub fn new(area: Rect, norm: bool) -> Self {
        let scale = (SIDE as f32 / area.w.max(area.h).max(1) as f32).min(1.0);
        let (w, h) = if norm { (1000.0, 1000.0) } else { ((area.w as f32 * scale).floor().max(1.0), (area.h as f32 * scale).floor().max(1.0)) };
        Self { area, w, h }
    }

    pub fn of(shot: &Shot, norm: bool) -> Self {
        let (w, h) = if norm { (1000.0, 1000.0) } else { (shot.w as f32, shot.h as f32) };
        Self { area: shot.area, w, h }
    }

    pub fn point(&self, x: f32, y: f32) -> Result<(i32, i32)> {
        // 살짝 넘친 값은 가장자리로 당기고, 많이 벗어나면 잘못 본 것이다
        if x < -5.0 || y < -5.0 || x > self.w + 5.0 || y > self.h + 5.0 {
            bail!("({x}, {y}) is outside the screen {}x{}", self.w, self.h);
        }
        let fit = |v: f32, max: f32, start: i32, size: i32| start + ((v / max * size as f32) as i32).clamp(0, size - 1);
        Ok((fit(x, self.w, self.area.x, self.area.w), fit(y, self.h, self.area.y, self.area.h)))
    }

    pub fn len(&self, v: f32) -> f32 {
        v / self.w * self.area.w as f32
    }

    pub fn tall(&self, v: f32) -> f32 {
        v / self.h * self.area.h as f32
    }

    /// 실제 좌표를 그림 좌표로
    pub fn back(&self, x: i32, y: i32) -> (f32, f32) {
        ((x - self.area.x) as f32 / self.area.w.max(1) as f32 * self.w, (y - self.area.y) as f32 / self.area.h.max(1) as f32 * self.h)
    }
}

#[derive(Clone, Debug)]
pub struct Node {
    pub id: u32,
    pub hwnd: isize,
    pub e: Element,
}

impl Node {
    pub fn center(&self) -> (i32, i32) {
        (self.e.area.x + self.e.area.w / 2, self.e.area.y + self.e.area.h / 2)
    }

    fn line(&self, map: &Map) -> String {
        let (c, e) = (self.center(), &self.e);
        let (x, y) = map.back(c.0, c.1);
        let mut s = format!("e{} {} \"{}\"", self.id, e.kind, e.name);
        if e.password {
            s += " [secret]";
        } else if !e.value.is_empty() && e.value != e.name {
            s += &format!(" =\"{}\"", e.value);
        }
        if !e.state.is_empty() {
            s += &format!(" ({})", e.state);
        }
        if e.focus {
            s += " *focus*";
        }
        s + &format!(" @{x:.0},{y:.0}")
    }

    /// 무엇이 바뀌었는지 견줄 때 쓰는 글. 시계는 늘 바뀌므로 뺀다.
    fn sign(&self) -> (isize, &'static str, String) {
        (self.hwnd, self.e.kind, still(&self.e.name))
    }
}

/// "12:34"나 "1:02:03"처럼 저절로 흐르는 것을 지운다.
pub fn still(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    while i < c.len() {
        let run = c[i..].iter().take_while(|c| c.is_ascii_digit() || **c == ':').count();
        let word = &c[i..i + run];
        if run > 2 && word[0] != ':' && word.contains(&':') {
            out.push('~');
        } else {
            out.extend(word);
        }
        i += run;
        if let Some(x) = c.get(i) {
            out.push(*x);
            i += 1;
        }
    }
    out
}

/// 견주기 쉽게: 소문자로, 띄어쓰기 없이.
pub fn plain(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect()
}

#[derive(Clone, Debug, Default)]
pub struct Scene {
    pub front: Window,
    /// 다른 창과 최소화되었는지
    pub open: Vec<(Window, bool)>,
    pub nodes: Vec<Node>,
    next: u32,
}

impl Scene {
    /// 지금 보이는 창들을 읽는다. 앞에 본 것과 같은 것은 번호도 그대로다.
    pub fn read(area: Rect, before: &Scene) -> Self {
        let front = uia::front();
        let open = uia::windows();
        let inside = |x: i32, y: i32| x >= area.x && y >= area.y && x < area.x + area.w && y < area.y + area.h;
        // 완전히 가려진 창은 읽지 않는다. 창 위의 25곳 중 하나라도 보이면 읽는다.
        let shown = |w: &&Window| {
            w.hwnd != front.hwnd
                && uia::place(w.hwnd).is_some_and(|r| {
                    (0..25).any(|i| {
                        let (x, y) = (r.x + r.w * (i % 5 * 2 + 1) / 10, r.y + r.h * (i / 5 * 2 + 1) / 10);
                        inside(x, y) && uia::window_at(x, y) == w.hwnd
                    })
                })
        };
        let mut ask = vec![(front.hwnd, 180)];
        ask.extend(open.iter().filter(shown).take(6).map(|w| (w.hwnd, 30)));
        let found = uia::elements(&ask, Duration::from_millis(700));
        let mut old: HashMap<(isize, &'static str, String), Vec<u32>> = HashMap::new();
        for n in before.nodes.iter().rev() {
            old.entry(n.sign()).or_default().push(n.id);
        }
        let mut next = before.next;
        let mut nodes = Vec::new();
        for (&(hwnd, _), list) in ask.iter().zip(found) {
            let first = hwnd == front.hwnd;
            let mut names: Vec<(Rect, String)> = Vec::new();
            for e in list {
                let (x, y) = (e.area.x + e.area.w / 2, e.area.y + e.area.h / 2);
                // 앞 창의 메뉴는 따로 뜬 창이라 가림 검사를 하지 않는다
                if !inside(x, y) || (!first && (!e.live() || uia::window_at(x, y) != hwnd)) {
                    continue;
                }
                if e.live() {
                    names.push((e.area, plain(&e.name)));
                } else if names.iter().rev().take(40).any(|(r, n)| x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h && n.contains(&plain(&e.name))) {
                    // 단추 안에 적힌 글은 단추 이름과 같은 말이다
                    continue;
                }
                let mut n = Node { id: 0, hwnd, e };
                n.id = old.get_mut(&n.sign()).and_then(Vec::pop).unwrap_or_else(|| {
                    next += 1;
                    next
                });
                nodes.push(n);
            }
        }
        let open = open.into_iter().filter(|w| w.hwnd != front.hwnd).map(|w| { let small = uia::place(w.hwnd).is_none(); (w, small) }).collect();
        Self { front, open, nodes, next }
    }

    /// 누를 것이 거의 없어 그림을 봐야 하는 화면인지 (게임, 그림판, 영상).
    pub fn sparse(&self) -> bool {
        self.nodes.iter().filter(|n| n.hwnd == self.front.hwnd).count() < 8
    }

    fn head(&self) -> String {
        let mut t = format!("WINDOW \"{}\" ({})", self.front.title, self.front.app);
        let more: Vec<String> = self.open.iter().take(16).map(|(w, small)| format!("\"{}\"{}", w.title.chars().take(50).collect::<String>(), if *small { " (minimized)" } else { "" })).collect();
        if !more.is_empty() {
            t += &format!("\nOPEN {}", more.join(", "));
        }
        t
    }

    pub fn text(&self, map: &Map) -> String {
        let mut t = self.head();
        let mut hwnd = self.front.hwnd;
        t += "\nUI";
        for n in &self.nodes {
            if n.hwnd != hwnd {
                hwnd = n.hwnd;
                let title = self.open.iter().find(|w| w.0.hwnd == hwnd).map(|w| w.0.title.as_str()).unwrap_or_default();
                t += &format!("\nUI of \"{}\"", title.chars().take(50).collect::<String>());
            }
            t += &format!("\n{}", n.line(map));
        }
        if self.sparse() {
            t += "\n(few readable controls here; use the picture)";
        }
        t
    }

    /// 앞 화면과 달라진 줄. 똑같으면 None.
    pub fn changes(&self, before: &Scene, map: &Map) -> Option<Vec<String>> {
        let mut out = Vec::new();
        if still(&self.front.title) != still(&before.front.title) || self.front.hwnd != before.front.hwnd {
            out.push(format!("~ window is now \"{}\" ({})", self.front.title, self.front.app));
        }
        let old: HashMap<u32, &Node> = before.nodes.iter().map(|n| (n.id, n)).collect();
        let mut kept = 0;
        for n in &self.nodes {
            match old.get(&n.id) {
                None => out.push(format!("+ {}", n.line(map))),
                Some(o) => {
                    kept += 1;
                    if o.e.value != n.e.value || o.e.state != n.e.state || (n.e.focus && !o.e.focus) {
                        out.push(format!("~ {}", n.line(map)));
                    } else if (o.e.area.y - n.e.area.y).abs() > 3 || (o.e.area.x - n.e.area.x).abs() > 3 {
                        let c = n.center();
                        let (x, y) = map.back(c.0, c.1);
                        out.push(format!("> e{} @{x:.0},{y:.0}", n.id));
                    }
                }
            }
        }
        let gone: Vec<String> = before.nodes.iter().filter(|o| !self.nodes.iter().any(|n| n.id == o.id)).map(|o| format!("e{}", o.id)).collect();
        if !gone.is_empty() && kept > 0 {
            out.push(format!("- gone: {}", gone.join(" ")));
        } else if !gone.is_empty() {
            out.push("- everything else is gone".into());
        }
        (!out.is_empty()).then_some(out)
    }

    /// 화면이 움직였는지만 빠르게 본다.
    pub fn same(&self, other: &Scene) -> bool {
        let key = |s: &Scene| -> Vec<_> { s.nodes.iter().map(|n| (n.id, n.e.value.clone(), n.e.state, n.e.area.x, n.e.area.y)).collect() };
        self.front.hwnd == other.front.hwnd && still(&self.front.title) == still(&other.front.title) && key(self) == key(other)
    }

    pub fn id(&self, id: u32) -> Option<&Node> {
        self.nodes.iter().find(|n| n.id == id)
    }

    /// 이름으로 찾기: 똑같은 것, 그렇게 시작하는 것, 들어 있는 것 순서. 누를 수 있는 것과 앞 창이 먼저다.
    pub fn named(&self, name: &str) -> Option<&Node> {
        name.split('|').map(plain).filter(|w| !w.is_empty()).find_map(|want| {
            self.nodes.iter().filter_map(|n| {
                let have = plain(&n.e.name);
                let fit = if have == want { 0 } else if have.starts_with(&want) { 1 } else if have.contains(&want) { 2 } else { return None };
                Some(((fit, !n.e.live(), n.hwnd != self.front.hwnd, have.len()), n))
            }).min_by_key(|(k, _)| *k).map(|(_, n)| n)
        })
    }

    /// 이 글이 지금 화면에 있는지. `|`로 여럿을 적으면 하나라도 있으면 된다.
    pub fn shows(&self, text: &str) -> Option<String> {
        text.split('|').map(str::trim).filter(|w| !w.is_empty()).find(|w| {
            let want = plain(w);
            plain(&self.front.title).contains(&want) || self.nodes.iter().any(|n| plain(&n.e.name).contains(&want) || plain(&n.e.value).contains(&want))
        }).map(String::from)
    }

    /// 이 자리에 있는 것 가운데 가장 작은 것.
    pub fn at(&self, x: i32, y: i32) -> Option<&Node> {
        self.nodes.iter().filter(|n| { let r = n.e.area; x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h }).min_by_key(|n| n.e.area.w as i64 * n.e.area.h as i64)
    }
}

/// 이 PC에서 도는 작은 모델에게 주는 목록. 누를 수 있는 것만 우리말로 짧게.
pub fn small(s: &Scene, map: &Map) -> String {
    let mut t = format!("[앞 창] {} ({})\n[단추]", s.front.title, s.front.app);
    for n in s.nodes.iter().filter(|n| n.e.live() && n.hwnd == s.front.hwnd).take(90) {
        let kind = match n.e.kind {
            "button" => "단추",
            "edit" => "입력칸",
            "link" => "링크",
            "menu" => "메뉴",
            "tab" => "탭",
            "check" => "체크",
            "radio" => "선택",
            "combo" => "펼침",
            "slider" => "조절",
            _ => "항목",
        };
        let (c, name) = (n.center(), n.e.name.chars().take(50).collect::<String>());
        let (x, y) = map.back(c.0, c.1);
        t += &format!("\n{} {kind} {name} ({x:.0} {y:.0})", n.id);
    }
    t
}

/// 작은 모델은 그림이 있어야 잘하고, 나머지는 글이 먼저다.
pub fn picture_first(k: Kind) -> bool {
    k == Kind::Local
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn node(id: u32, kind: &'static str, name: &str) -> Node {
        Node { id, hwnd: 1, e: Element { kind, name: name.into(), area: Rect { x: id as i32 * 20, y: 10, w: 10, h: 10 }, ..Default::default() } }
    }

    pub fn scene(nodes: Vec<Node>) -> Scene {
        Scene { front: Window { hwnd: 1, title: "시험".into(), app: "test".into() }, open: vec![], next: nodes.len() as u32, nodes }
    }

    #[test]
    fn clocks_are_not_changes() {
        assert_eq!(still("남은 시간 0:54"), "남은 시간 ~");
        assert_eq!(still("12개 중 3"), "12개 중 3");
        let m = Map { area: Rect { x: 0, y: 0, w: 100, h: 100 }, w: 100.0, h: 100.0 };
        let a = scene(vec![node(1, "button", "저장"), node(2, "text", "0:10")]);
        let mut b = a.clone();
        b.nodes[1].e.name = "0:11".into();
        assert!(b.changes(&a, &m).is_none());
        b.nodes[0].e.state = "on";
        b.nodes.push(node(3, "button", "닫기"));
        let c = b.changes(&a, &m).unwrap();
        assert_eq!(c.len(), 2, "{c:?}");
    }

    #[test]
    fn finds_by_name() {
        let s = scene(vec![node(1, "text", "저장"), node(2, "button", "다른 이름으로 저장"), node(3, "button", "저 장")]);
        assert_eq!(s.named("저장").unwrap().id, 3);
        assert_eq!(s.named("없는 것|다른 이름").unwrap().id, 2);
        assert!(s.named("").is_none());
        assert_eq!(s.shows("완료|이름으로").as_deref(), Some("이름으로"));
    }
}
