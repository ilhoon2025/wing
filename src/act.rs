//! AI가 고른 한 단계를 읽고 실행한다. 되도록 마우스를 움직이지 않고 앱에 직접 부탁한다.
use crate::config::{Ask, Speed};
use crate::input::{self, Button};
use crate::scene::{Map, Node, Scene};
use crate::uia::{self, Touch};
use crate::{files, sys};
use anyhow::{Result, anyhow, bail};
use serde_json::Value;
use std::path::Path;

/// 어디를: 목록의 번호, 적힌 이름, 좌표
#[derive(Clone, PartialEq, Debug)]
pub enum Aim {
    Id(u32),
    Name(String),
    At(f32, f32),
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Until {
    pub shows: Option<String>,
    pub gone: Option<String>,
    /// 무엇이든 바뀌면
    pub change: bool,
    pub ms: u64,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Act {
    /// `mouse`면 꼭 진짜 마우스로 누른다
    Click { at: Aim, button: Button, count: u32, mouse: bool },
    Toggle(Aim),
    Select(Aim),
    Expand(Aim, bool),
    Type { at: Option<Aim>, text: String, clear: bool, enter: bool },
    Move(Aim),
    Drag { path: Vec<Aim>, button: Button, with: String, ms: u64 },
    /// 그림 그리기: 획 여러 개
    Strokes(Vec<Vec<(f32, f32)>>),
    Scroll { at: Option<Aim>, dy: i32, dx: i32 },
    Key(String, u32),
    Hold(String, u64),
    Down(String),
    Up(String),
    /// 글자를 진짜 자판 키로 치기
    Keys(String),
    Wait(Until),
    OpenUrl(String),
    OpenApp(String),
    OpenPath(String),
    /// 열려 있는 탭이나 창으로. 없으면 뒤의 주소나 앱을 연다
    Switch { to: String, url: String, app: String },
    Window(String, String),
    Files { dir: String, find: String, by_name: bool },
    ReadFile(String),
    ReadPage(String),
    Copied,
    Copy { text: String, paste: bool },
    CopyFiles { paths: Vec<String>, paste: bool },
    Draw(Vec<Sketch>, bool),
    Clear,
    Screen(usize),
    /// 그림으로 보기. 부분이면 그곳만 크게
    Picture(Option<(f32, f32, f32, f32)>),
    Look,
    Save { kind: String, key: String, text: String },
    Recall(String),
    Notes(String),
    /// Wing 자신에게 하는 일
    Own(String),
    Helper(String, String),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape {
    Circle,
    Box,
    Line,
    Arrow,
    Note,
}

/// 화면에 짚어 줄 것 하나.
#[derive(Clone, PartialEq, Debug)]
pub struct Sketch {
    pub shape: Shape,
    /// 목록에 있는 것을 짚으면 자리를 따로 적지 않는다
    pub on: Option<Aim>,
    pub points: Vec<(f32, f32)>,
    pub radius: f32,
    pub text: String,
}

// ── 읽기 ──

fn num(v: &Value) -> Option<f32> {
    v.as_f64().map(|n| n as f32).or_else(|| v.as_str()?.trim().parse().ok()).filter(|n| n.is_finite())
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// 여러 이름으로 적힌 값 중 처음 있는 것.
fn pick<'a>(a: &'a Value, keys: &[&str]) -> &'a Value {
    keys.iter().map(|k| &a[*k]).find(|v| !v.is_null()).unwrap_or(&Value::Null)
}

fn words(a: &Value, keys: &[&str]) -> String {
    text(pick(a, keys)).trim().to_string()
}

fn id(v: &Value) -> Option<Aim> {
    let s = text(v);
    s.trim().trim_start_matches('e').parse().ok().map(Aim::Id)
}

fn aim(a: &Value, pre: &str) -> Option<Aim> {
    let k = |n: &str| &a[format!("{pre}{n}")];
    if let Some(i) = id(k("id")) {
        return Some(i);
    }
    let name = text(k("name"));
    if !name.trim().is_empty() {
        return Some(Aim::Name(name));
    }
    // 번호 자리에 이름을 적는 일이 있다
    let odd = text(k("id"));
    if !odd.trim().is_empty() {
        return Some(Aim::Name(odd));
    }
    Some(Aim::At(num(k("x"))?, num(k("y"))?))
}

fn pairs(v: &Value) -> Vec<(f32, f32)> {
    v.as_array().into_iter().flatten().filter_map(|p| Some((num(p.get(0).unwrap_or(&p["x"]))?, num(p.get(1).unwrap_or(&p["y"]))?))).collect()
}

fn curve(s: &Value) -> Vec<Vec<(f32, f32)>> {
    let n = |k: &str, or: f32| num(&s[k]).unwrap_or(or);
    let (cx, cy, rx) = (n("cx", 0.0), n("cy", 0.0), num(&s["rx"]).or(num(&s["r"])).unwrap_or(40.0));
    let ry = n("ry", rx);
    match s["type"].as_str().unwrap_or_default() {
        "circle" | "ellipse" | "arc" => {
            let (from, to) = (n("start_deg", 0.0), n("end_deg", 360.0));
            let count = 48;
            vec![(0..=count).map(|i| (from + (to - from) * i as f32 / count as f32).to_radians()).map(|t| (cx + rx * t.cos(), cy + ry * t.sin())).collect()]
        }
        "rect" | "box" => {
            let (x, y) = (n("x", cx - rx), n("y", cy - ry));
            let (w, h) = (n("width", rx * 2.0), n("height", ry * 2.0));
            vec![vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y)]]
        }
        "star" => {
            let (tips, out) = (n("tips", 5.0).clamp(3.0, 24.0) as usize, n("r_outer", rx));
            let inner = n("r_inner", out * 0.45);
            vec![(0..=tips * 2).map(|i| (i as f32 * std::f32::consts::PI / tips as f32 - std::f32::consts::FRAC_PI_2, if i % 2 == 0 { out } else { inner })).map(|(t, r)| (cx + r * t.cos(), cy + r * t.sin())).collect()]
        }
        "polygon" => {
            let mut p = pairs(&s["points"]);
            if let Some(f) = p.first().copied() {
                p.push(f);
            }
            vec![p]
        }
        _ => vec![pairs(&s["points"])],
    }
}

fn sketch(i: &Value) -> Option<Sketch> {
    let n = |k: &str| num(&i[k]);
    let text = words(i, &["label", "text"]);
    let on = || aim(i, "").filter(|a| !matches!(a, Aim::At(..)));
    let s = |shape, points, radius| Some(Sketch { shape, on: None, points, radius, text: text.clone() });
    match i["type"].as_str().unwrap_or("box") {
        "circle" => match n("cx").or(n("x")).zip(n("cy").or(n("y"))) {
            Some(c) => s(Shape::Circle, vec![c], n("rx").or(n("r")).or(n("radius")).unwrap_or(40.0)),
            None => Some(Sketch { shape: Shape::Circle, on: Some(on()?), points: vec![], radius: 0.0, text }),
        },
        "arrow" => s(Shape::Arrow, vec![(n("from_x")?, n("from_y")?), (n("to_x")?, n("to_y")?)], 0.0),
        "line" => {
            let p = pairs(&i["points"]);
            if p.len() > 1 { s(Shape::Line, p, 0.0) } else { s(Shape::Line, vec![(n("from_x")?, n("from_y")?), (n("to_x")?, n("to_y")?)], 0.0) }
        }
        "label" | "note" | "text" => s(Shape::Note, vec![(n("x")?, n("y")?)], 0.0),
        _ => match (n("x"), n("y"), n("width").or(n("w")), n("height").or(n("h"))) {
            (Some(x), Some(y), Some(w), Some(h)) => s(Shape::Box, vec![(x, y), (w, h)], 0.0),
            _ => Some(Sketch { shape: Shape::Box, on: Some(on()?), points: vec![], radius: 0.0, text }),
        },
    }
}

fn keys(k: &str) -> Result<String, String> {
    let k = k.trim().to_string();
    let bad = k.split_whitespace().find_map(|k| input::parse_keys(k).err());
    match bad {
        Some(e) => Err(e.to_string()),
        None if k.is_empty() => Err("hotkey needs keys".into()),
        None => Ok(k),
    }
}

/// `{"tool": …, "args": {…}}` 하나를 읽는다.
pub fn read(v: &Value) -> Result<Act, String> {
    let tool = v["tool"].as_str().or(v["name"].as_str()).unwrap_or_default();
    // args를 빼고 바로 적는 모델도 있다
    let a = if v["args"].is_object() { &v["args"] } else { v };
    let at = |pre: &str| aim(if v["args"].is_object() || pre != "" { a } else { v }, pre);
    let need = |x: Option<Aim>| x.ok_or_else(|| format!("{tool} needs id, name or x,y"));
    let yes = |k: &str| a[k] == true || a[k] == "true";
    let some = |s: String, k: &str| if s.is_empty() { Err(format!("{tool} needs {k}")) } else { Ok(s) };
    let button = |s: &str| match s {
        "right" => Button::Right,
        "middle" => Button::Middle,
        _ => Button::Left,
    };
    Ok(match tool {
        "click" | "double_click" | "right_click" => {
            let count = if yes("double") || tool == "double_click" { 2 } else { num(&a["count"]).unwrap_or(1.0).clamp(1.0, 3.0) as u32 };
            let b = if yes("right") || tool == "right_click" { Button::Right } else { button(a["button"].as_str().unwrap_or_default()) };
            Act::Click { at: need(at(""))?, button: b, count, mouse: yes("mouse") }
        }
        "toggle" => Act::Toggle(need(at(""))?),
        "select" => Act::Select(need(at(""))?),
        "expand" => Act::Expand(need(at(""))?, a["expand"] != false),
        "type_text" | "type" => {
            let t = text(&a["text"]);
            let clear = yes("clear");
            if t.is_empty() && !clear {
                return Err("type_text needs text".into());
            }
            Act::Type { at: at(""), text: t, clear, enter: yes("press_enter") || yes("enter") }
        }
        "move" | "hover" => Act::Move(need(at(""))?),
        "drag" | "drag_drop" => {
            let line = pairs(&a["points"]);
            let path = if line.len() > 1 {
                line.into_iter().map(|p| Aim::At(p.0, p.1)).collect()
            } else {
                let from = need(at("from_"))?;
                let to = match (at("to_"), &from, num(&a["dx"]), num(&a["dy"])) {
                    (Some(t), ..) => t,
                    (None, Aim::At(x, y), dx, dy) if dx.is_some() || dy.is_some() => Aim::At(x + dx.unwrap_or(0.0), y + dy.unwrap_or(0.0)),
                    _ => return Err(format!("{tool} needs to_id, to_name or to_x,to_y")),
                };
                vec![from, to]
            };
            let with = words(a, &["modifiers"]);
            Act::Drag { path, button: button(a["button"].as_str().unwrap_or_default()), with: if with.is_empty() { with } else { keys(&with)? }, ms: num(&a["duration_ms"]).unwrap_or(240.0).clamp(60.0, 5000.0) as u64 }
        }
        "draw_strokes" => {
            let mut all: Vec<Vec<(f32, f32)>> = a["strokes"].as_array().into_iter().flatten().map(pairs).collect();
            all.extend(a["shapes"].as_array().into_iter().flatten().flat_map(curve));
            all.retain(|s| !s.is_empty());
            if all.is_empty() {
                return Err("draw_strokes needs strokes or shapes".into());
            }
            Act::Strokes(all)
        }
        "scroll" => {
            let n = num(&a["amount"]).unwrap_or(3.0).abs().clamp(1.0, 60.0) as i32;
            let (dy, dx) = match a["direction"].as_str().unwrap_or("down") {
                "up" => (-n, 0),
                "left" => (0, -n),
                "right" => (0, n),
                _ => (n, 0),
            };
            Act::Scroll { at: at(""), dy, dx }
        }
        "hotkey" | "key" | "press" => Act::Key(keys(&words(a, &["keys", "key"]))?, num(&a["times"]).unwrap_or(1.0).clamp(1.0, 50.0) as u32),
        "hold_key" => Act::Hold(keys(&words(a, &["key", "keys"]))?, num(pick(a, &["duration_ms", "ms"])).unwrap_or(500.0).clamp(30.0, 20_000.0) as u64),
        "key_down" => Act::Down(keys(&words(a, &["key", "keys"]))?),
        "key_up" => Act::Up(keys(&words(a, &["key", "keys"]))?),
        "type_keys" => Act::Keys(some(text(&a["text"]), "text")?),
        "wait" => {
            let t = |k: &str| Some(words(a, &[k])).filter(|s| !s.is_empty());
            let u = Until { shows: t("wait_for"), gone: t("wait_gone"), change: yes("until_change"), ms: 0 };
            let aware = u.shows.is_some() || u.gone.is_some() || u.change;
            Act::Wait(Until { ms: num(&a["ms"]).unwrap_or(if aware { 8000.0 } else { 800.0 }).clamp(0.0, 60_000.0) as u64, ..u })
        }
        "open_url" => {
            let u = some(words(a, &["url"]), "url")?;
            Act::OpenUrl(if u.contains(':') { u } else { format!("https://{u}") })
        }
        "open_app" => Act::OpenApp(some(words(a, &["app", "name"]), "app")?),
        "open_path" => Act::OpenPath(some(words(a, &["path"]), "path")?),
        "switch_tab" | "switch" => Act::Switch { to: some(words(a, &["target", "name"]), "target")?, url: words(a, &["fallback_url"]), app: words(a, &["fallback_app"]) },
        "window_control" => {
            let what = words(a, &["action"]);
            if !["focus", "minimize", "maximize", "restore", "close"].contains(&what.as_str()) {
                return Err("action must be focus, minimize, maximize, restore or close".into());
            }
            Act::Window(what, words(a, &["title"]))
        }
        "list_files" => Act::Files { dir: words(a, &["path"]), find: words(a, &["query"]), by_name: a["sort"] == "name" },
        "read_file" => Act::ReadFile(some(words(a, &["path"]), "path")?),
        "read_page" => Act::ReadPage(words(a, &["find", "query"])),
        "clipboard_read" => Act::Copied,
        "clipboard_write" => Act::Copy { text: some(text(&a["text"]), "text")?, paste: yes("paste") },
        "clipboard_copy_files" => {
            let paths: Vec<String> = a["paths"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(String::from)).collect();
            if paths.is_empty() {
                return Err("clipboard_copy_files needs paths".into());
            }
            Act::CopyFiles { paths, paste: yes("paste") }
        }
        "annotate_screen" | "highlight" => {
            let list: Vec<&Value> = a["items"].as_array().map(|i| i.iter().collect()).unwrap_or_else(|| vec![a]);
            let all: Vec<Sketch> = list.into_iter().filter_map(sketch).collect();
            if all.is_empty() {
                return Err("annotate_screen needs id, name, or items with coordinates".into());
            }
            Act::Draw(all, yes("append"))
        }
        "clear_annotations" => Act::Clear,
        "screen" => Act::Screen(num(&a["number"]).unwrap_or(1.0) as usize),
        "screenshot" => {
            let r: Vec<f32> = a["region"].as_array().into_iter().flatten().filter_map(num).collect();
            Act::Picture((r.len() == 4).then(|| (r[0], r[1], r[2], r[3])))
        }
        "inspect" | "list_windows" => Act::Look,
        "memory_save" => Act::Save { kind: words(a, &["kind"]), key: words(a, &["key"]), text: some(text(pick(a, &["content", "text"])), "content")? },
        "memory_search" => Act::Recall(some(words(a, &["query"]), "query")?),
        "memory_read" => Act::Notes(words(a, &["file"])),
        "app_control" => Act::Own(some(words(a, &["action"]), "action")?),
        "helper" => Act::Helper(some(words(a, &["who"]), "who")?.to_lowercase(), some(words(a, &["task"]), "task")?),
        "" => return Err("step without \"tool\"".into()),
        o => return Err(format!("unknown tool \"{o}\"")),
    })
}

/// 작은 로컬 모델이 쓰는 한 줄 명령. `> `로 시작하지 않는 줄은 사용자에게 하는 말이다.
#[derive(Debug, PartialEq)]
pub enum Line {
    Say(String),
    Do(Act),
    Done,
    Bad(String),
}

pub fn line(s: &str) -> Option<Line> {
    let s = s.trim();
    if s.is_empty() || s.starts_with("```") {
        return None;
    }
    let Some(cmd) = s.trim_start_matches('`').strip_prefix('>') else { return Some(Line::Say(s.into())) };
    let cmd = cmd.trim().trim_end_matches('`');
    let (name, arg) = cmd.split_once(char::is_whitespace).unwrap_or((cmd, ""));
    let arg = arg.trim();
    let n: Vec<f32> = arg.split([' ', ',', '(', ')', '[', ']']).filter_map(|x| x.parse().ok()).filter(|x: &f32| x.is_finite()).collect();
    let spot = || (n.len() >= 2).then(|| Aim::At(n[0], n[1]));
    let click = |at: Option<Aim>, button, count| at.map(|at| Act::Click { at, button, count, mouse: false });
    let name = name.to_lowercase();
    let a = match name.as_str() {
        "done" => return Some(Line::Done),
        "tap" => click(arg.split_whitespace().next().and_then(|a| a.trim_matches(|c: char| !c.is_ascii_digit()).parse().ok()).map(Aim::Id), Button::Left, 1),
        "click" => click(spot(), Button::Left, 1),
        "double" => click(spot(), Button::Left, 2),
        "right" => click(spot(), Button::Right, 1),
        "type" if !arg.is_empty() => Some(Act::Type { at: None, text: arg.replace("\\n", "\n"), clear: false, enter: false }),
        "key" => keys(arg.split_whitespace().next().unwrap_or_default()).ok().map(|k| Act::Key(k, 1)),
        // 칸 수를 빠뜨리면 다섯 칸 내린다
        "scroll" => spot().map(|at| Act::Scroll { at: Some(at), dy: n.get(2).copied().unwrap_or(5.0) as i32, dx: 0 }),
        "open" if arg.contains("://") => Some(Act::OpenUrl(arg.into())),
        "open" if !arg.is_empty() => Some(Act::OpenApp(arg.trim_matches('"').into())),
        "window" if !arg.is_empty() => Some(Act::Window("focus".into(), arg.trim_matches('"').into())),
        "wait" => Some(Act::Wait(Until { ms: n.first().map_or(800, |m| *m as u64).min(20_000), ..Default::default() })),
        "look" => Some(Act::Look),
        _ => None,
    };
    Some(a.map(Line::Do).unwrap_or_else(|| Line::Bad(cmd.into())))
}

// ── 실행 ──

/// 지금 화면과 좌표, 사용자가 고른 방식.
pub struct Hand<'a> {
    pub map: &'a Map,
    pub scene: &'a Scene,
    pub speed: Speed,
    /// 마우스를 사용자에게 남겨 둔다
    pub free: bool,
}

impl Hand<'_> {
    pub fn node(&self, a: &Aim) -> Option<&Node> {
        match a {
            Aim::Id(i) => self.scene.id(*i),
            Aim::Name(n) => self.scene.named(n),
            Aim::At(..) => None,
        }
    }

    pub fn spot(&self, a: &Aim) -> Result<(i32, i32)> {
        match a {
            Aim::At(x, y) => self.map.point(*x, *y),
            Aim::Id(i) => self.node(a).map(Node::center).ok_or_else(|| anyhow!("e{i} is not on the screen now")),
            Aim::Name(n) => self.node(a).map(Node::center).ok_or_else(|| anyhow!("nothing named \"{n}\" on the screen now")),
        }
    }

    /// 진짜 마우스를 처음 댈 자리.
    pub fn first(act: &Act) -> Option<&Aim> {
        match act {
            Act::Click { at, .. } | Act::Toggle(at) | Act::Select(at) | Act::Expand(at, _) | Act::Move(at) | Act::Type { at: Some(at), .. } | Act::Scroll { at: Some(at), .. } => Some(at),
            Act::Drag { path, .. } => path.first(),
            _ => None,
        }
    }

    /// 마우스를 쓰지 않고 해 본다. 됐으면 true.
    pub fn quietly(&self, act: &Act) -> bool {
        let go = |at: &Aim, t: Touch| self.node(at).is_some_and(|n| uia::touch(&n.e.grip, &t));
        match act {
            Act::Click { at, button: Button::Left, count: 1, mouse: false } if self.free => {
                // 창이 뒤에 있으면 눌러도 앞으로 나오지 않으니 먼저 부른다
                go(at, Touch::Press)
            }
            Act::Toggle(at) => go(at, Touch::Toggle),
            Act::Select(at) => go(at, Touch::Select),
            Act::Expand(at, open) => self.node(at).is_some_and(|n| n.e.state == if *open { "open" } else { "closed" }) || go(at, Touch::Expand(*open)),
            _ => false,
        }
    }

    fn click(&self, at: &Aim, button: Button, count: u32) -> Result<()> {
        let (x, y) = self.spot(at)?;
        input::move_to(x, y, self.speed.timing().1)?;
        input::click(button, count)
    }

    pub fn run(&self, act: &Act) -> Result<Option<String>> {
        let glide = self.speed.timing().1;
        match act {
            Act::Click { at, button, count, .. } => self.click(at, *button, *count)?,
            Act::Toggle(at) | Act::Select(at) | Act::Expand(at, _) => self.click(at, Button::Left, 1)?,
            Act::Move(at) => {
                let (x, y) = self.spot(at)?;
                input::move_to(x, y, glide)?;
            }
            Act::Type { at, text, clear, enter } => {
                if let Some(at) = at {
                    let node = self.node(at);
                    if !node.is_some_and(|n| n.e.focus) && !(self.free && node.is_some_and(|n| n.e.kind == "edit" && n.hwnd == self.scene.front.hwnd && uia::touch(&n.e.grip, &Touch::Focus))) {
                        self.click(at, Button::Left, 1)?;
                    }
                    input::sleep(60);
                }
                if *clear {
                    input::press(sys::ALL, 1)?;
                    if text.is_empty() {
                        input::press("backspace", 1)?;
                    }
                }
                // 긴 글은 붙여 넣는 편이 훨씬 빠르다
                if text.chars().count() > 120 && paste(text).is_ok() {
                } else if !text.is_empty() {
                    input::type_text(text)?;
                }
                if *enter {
                    input::sleep(40);
                    input::press("enter", 1)?;
                }
            }
            Act::Drag { path, button, with, ms } => {
                let path = path.iter().map(|p| self.spot(p)).collect::<Result<Vec<_>>>()?;
                if !with.is_empty() {
                    input::down(with)?;
                }
                let r = input::drag(&path, *button, *ms);
                if !with.is_empty() {
                    input::up(with)?;
                }
                r?;
            }
            Act::Strokes(all) => {
                for s in all {
                    let path = s.iter().map(|p| self.map.point(p.0, p.1)).collect::<Result<Vec<_>>>()?;
                    input::stroke(&path)?;
                }
            }
            Act::Scroll { at, dx, dy } => {
                let (x, y) = match at {
                    Some(a) => self.spot(a)?,
                    None => middle(self.scene),
                };
                input::move_to(x, y, glide / 2)?;
                input::scroll(*dx, *dy)?;
            }
            Act::Key(k, n) => input::press(k, *n)?,
            Act::Hold(k, ms) => input::hold(k, *ms)?,
            Act::Down(k) => input::down(k)?,
            Act::Up(k) => input::up(k)?,
            Act::Keys(t) => input::tap_out(t)?,
            Act::OpenUrl(u) => {
                sys::shell(u)?;
                return Ok(Some(format!("opened {u}")));
            }
            Act::OpenApp(a) => return open_app(a, self.scene).map(Some),
            Act::OpenPath(p) => {
                let at = files::place(p)?;
                sys::shell(&at.to_string_lossy())?;
                return Ok(Some(format!("opened {}", at.display())));
            }
            Act::Switch { to, url, app } => return switch(self.scene, to, url, app).map(Some),
            Act::Window(what, title) => return window(self.scene, what, title).map(Some),
            Act::Files { dir, find, by_name } => return files::list(dir, find, *by_name).map(Some),
            Act::ReadFile(p) => return files::read(p).map(Some),
            Act::ReadPage(find) => {
                let t = uia::page(self.scene.front.hwnd, 200_000);
                if t.trim().is_empty() {
                    bail!("this window has no readable page text; use screenshot or scroll");
                }
                return Ok(Some(files::excerpt(&t, find, 6000)));
            }
            Act::Copied => return Ok(Some(format!("clipboard: {}", files::excerpt(&clip::get()?, "", 4000)))),
            Act::Copy { text, paste: p } => {
                if *p {
                    paste(text)?;
                } else {
                    clip::set(text)?;
                }
            }
            Act::CopyFiles { paths, paste: p } => {
                let all = paths.iter().map(|p| files::place(p)).collect::<Result<Vec<_>>>()?;
                clip::files(&all)?;
                if *p {
                    input::press(sys::PASTE, 1)?;
                }
            }
            _ => {}
        }
        Ok(None)
    }
}

fn middle(s: &Scene) -> (i32, i32) {
    uia::place(s.front.hwnd).map(|r| (r.x + r.w / 2, r.y + r.h / 2)).unwrap_or_else(|| {
        let c = input::cursor();
        (c.x, c.y)
    })
}

/// 사용자가 복사해 둔 것을 되돌려 놓으며 붙여 넣는다.
fn paste(text: &str) -> Result<()> {
    let old = clip::get().ok();
    clip::set(text)?;
    input::press(sys::PASTE, 1)?;
    // 앱이 가져간 뒤에 되돌려야 한다
    input::sleep(250);
    if let Some(o) = old {
        let _ = clip::set(&o);
    }
    Ok(())
}

#[cfg(not(target_os = "android"))]
pub mod clip {
    use anyhow::{Context, Result};
    use std::path::PathBuf;

    fn open() -> Result<arboard::Clipboard> {
        arboard::Clipboard::new().context("the clipboard is busy")
    }

    /// 리눅스에서는 복사한 프로그램이 글을 쥐고 있어야 해서 한 번 열면 닫지 않는다.
    fn with<T>(f: impl FnOnce(&mut arboard::Clipboard) -> Result<T>) -> Result<T> {
        static KEEP: std::sync::Mutex<Option<arboard::Clipboard>> = std::sync::Mutex::new(None);
        let mut k = KEEP.lock().unwrap_or_else(|e| e.into_inner());
        if k.is_none() {
            *k = Some(open()?);
        }
        let r = f(k.as_mut().unwrap());
        if !cfg!(target_os = "linux") {
            *k = None;
        }
        r
    }

    pub fn get() -> Result<String> {
        with(|c| c.get_text().context("no text on the clipboard"))
    }

    pub fn set(t: &str) -> Result<()> {
        with(|c| c.set_text(t).context("could not copy"))
    }

    pub fn files(all: &[PathBuf]) -> Result<()> {
        with(|c| c.set().file_list(all).context("could not copy the files"))
    }
}

#[cfg(target_os = "android")]
pub mod clip {
    use anyhow::{Result, bail};
    use std::path::PathBuf;

    pub fn get() -> Result<String> {
        bail!("reading the clipboard is not possible on a phone")
    }

    pub fn set(t: &str) -> Result<()> {
        crate::sys::call("copy", t).map(|_| ())
    }

    pub fn files(_: &[PathBuf]) -> Result<()> {
        bail!("copying files is not possible on a phone")
    }
}

/// 이미 켜져 있으면 그 창을 부르고, 아니면 켠다.
pub fn open_app(what: &str, s: &Scene) -> Result<String> {
    if is_url(what) {
        sys::shell(what)?;
        return Ok(format!("opened {what}"));
    }
    if let Some(link) = sys::find_app(what) {
        // 창 제목 끝의 프로그램 이름이 같아야 그 앱이다. 글 제목에 우연히 든 것은 아니다
        let name = crate::scene::plain(&link.1);
        let have = s.open.iter().map(|w| &w.0).find(|w| crate::scene::plain(&w.title).ends_with(&name) && name.chars().count() > 1);
        if let Some(w) = have.and_then(|w| uia::focus(&w.title)) {
            return Ok(format!("it was already open: \"{w}\""));
        }
        sys::shell(&link.0)?;
        return Ok(format!("started {}", link.1));
    }
    let Some(known) = sys::known(&what.to_lowercase()) else { bail!("no app named \"{what}\". {}", sys::NO_APP) };
    sys::shell(known)?;
    Ok(format!("started {what}"))
}

const BROWSERS: &[&str] = &["chrome", "msedge", "firefox", "whale", "brave", "opera", "arc", "dia", "vivaldi", "safari", "google chrome", "microsoft edge", "zen", "chromium", "naver whale", "google-chrome", "microsoft-edge", "brave-browser"];

pub fn browser(app: &str) -> bool {
    BROWSERS.contains(&app.to_lowercase().as_str())
}

/// 탭 → 창 → 주소 → 앱 순서로 찾아간다. 같은 것을 또 열지 않는다.
fn switch(s: &Scene, to: &str, url: &str, app: &str) -> Result<String> {
    let want: Vec<String> = to.split('|').map(crate::scene::plain).filter(|w| !w.is_empty()).collect();
    let hit = |t: &str| want.iter().any(|w| crate::scene::plain(t).contains(w));
    let tab = s.nodes.iter().filter(|n| n.e.kind == "tab" && hit(&n.e.name)).min_by_key(|n| n.hwnd != s.front.hwnd);
    if let Some(n) = tab {
        if n.hwnd != s.front.hwnd && let Some((w, _)) = s.open.iter().find(|w| w.0.hwnd == n.hwnd) {
            uia::focus(&w.title);
        }
        if uia::touch(&n.e.grip, &Touch::Select) || uia::touch(&n.e.grip, &Touch::Press) {
            return Ok(format!("switched to the tab \"{}\"", n.e.name));
        }
        let (x, y) = n.center();
        input::move_to(x, y, 60)?;
        input::click(Button::Left, 1)?;
        return Ok(format!("switched to the tab \"{}\"", n.e.name));
    }
    if hit(&s.front.title) {
        return Ok(format!("already at \"{}\"", s.front.title));
    }
    if let Some((w, _)) = s.open.iter().find(|w| hit(&w.0.title)) {
        uia::focus(&w.title).ok_or_else(|| anyhow!("could not bring \"{}\" forward", w.title))?;
        return Ok(format!("switched to the window \"{}\"", w.title));
    }
    if !url.is_empty() {
        sys::shell(url)?;
        return Ok(format!("no open tab or window matched, so opened {url}"));
    }
    if !app.is_empty() {
        return open_app(app, s);
    }
    bail!("no open tab or window matches \"{to}\"")
}

fn window(s: &Scene, what: &str, title: &str) -> Result<String> {
    let w = if title.is_empty() {
        s.front.clone()
    } else {
        let want = crate::scene::plain(title);
        let hit = |w: &&uia::Window| crate::scene::plain(&w.title).contains(&want);
        // "browser"라고만 하면 아무 브라우저나
        let any = |w: &&uia::Window| ["browser", "브라우저"].contains(&want.as_str()) && BROWSERS.iter().any(|b| w.title.to_lowercase().ends_with(b));
        std::iter::once(&s.front).chain(s.open.iter().map(|w| &w.0)).find(|w| hit(w) || any(w)).cloned().ok_or_else(|| anyhow!("no window titled \"{title}\""))?
    };
    if what == "focus" {
        return uia::focus(&w.title).map(|t| format!("brought forward \"{t}\"")).ok_or_else(|| anyhow!("could not bring \"{}\" forward", w.title));
    }
    if !sys::window(w.hwnd, what) {
        uia::focus(&w.title);
        input::press(sys::window_key(what).ok_or_else(|| anyhow!("cannot {what} a window on this device"))?, 1)?;
    }
    Ok(format!("{what}: \"{}\"", w.title))
}

pub fn is_url(s: &str) -> bool {
    let l = s.to_lowercase();
    l.starts_with("https://") || l.starts_with("http://")
}

/// 실행 파일이나 스크립트처럼 열면 코드가 도는 것.
pub fn runs_code(what: &str) -> bool {
    #[cfg(unix)]
    if std::fs::metadata(what).is_ok_and(|m| m.is_file() && std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0) {
        return true;
    }
    let ext = Path::new(what).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    !is_url(what) && ["exe", "bat", "cmd", "ps1", "vbs", "js", "jse", "wsf", "msi", "scr", "com", "reg", "hta", "jar", "py", "lnk", "url", "sh", "bash", "command", "app", "run", "appimage", "desktop", "scpt", "applescript", "workflow", "pkg", "deb", "rpm", "pl", "rb"].contains(&ext.as_str())
}

const RISKY: &[&str] = &[
    "보내기", "전송", "송신", "발송", "삭제", "지우기", "비우기", "결제", "구매", "주문", "송금", "이체", "게시", "올리기", "업로드", "공유", "탈퇴", "초기화", "포맷", "제거", "동의", "설치", "승인", "제출", "예약하기",
    "send", "delete", "remove", "pay", "buy", "purchase", "order", "checkout", "transfer", "post", "publish", "upload", "share", "submit", "uninstall", "install", "format", "reset", "erase", "agree", "confirm", "empty recycle",
];
const CHAT: &[&str] = &["kakaotalk", "discord", "slack", "telegram", "whatsapp", "whatsapp.root", "line", "teams", "ms-teams", "messenger", "outlook", "olk"];
const TERMINAL: &[&str] = &["windowsterminal", "cmd", "powershell", "pwsh", "conhost", "openconsole", "wezterm-gui", "alacritty", "wt", "terminal", "iterm2", "ghostty", "kitty", "warp", "gnome-terminal", "gnome-terminal-server", "org.gnome.ptyxis", "ptyxis", "konsole", "xterm", "xfce4-terminal", "foot", "tilix"];
pub const SECRET: &[&str] = &["1password", "bitwarden", "keepass", "keepassxc", "dashlane", "nordpass", "protonpass", "proton pass", "lastpass", "credentialuibroker", "consent", "logonui", "passwords", "암호", "keychain access", "키체인 접근", "securityagent", "seahorse", "secrets", "gcr-prompter", "polkit-gnome-authentication-agent-1", "com.x8bit.bitwarden", "com.agilebits.onepassword", "com.onepassword.android", "com.dashlane", "com.lastpass.lpandroid", "com.nordpass.android.app.password.manager", "proton.android.pass"];

fn risky_name(name: &str) -> bool {
    let n = name.to_lowercase();
    RISKY.iter().any(|w| if w.is_ascii() { n.split(|c: char| !c.is_ascii_alphanumeric()).any(|p| p == *w) || (w.contains(' ') && n.contains(w)) } else { n.contains(w) })
}

pub enum Verdict {
    Go,
    /// 사용자에게 먼저 묻는다
    Ask(String),
    No(String),
}

/// 먼저 물어볼 키인지. `ctrl`, `shift`는 이미 누른 채로 둔 키다.
fn risky_key(keys: &str, app: &str, ctrl: bool, shift: bool, on_risky: bool) -> Option<String> {
    keys.split_whitespace().filter_map(|k| input::parse_keys(k).ok()).find_map(|k| {
        let has = |v: &[u16]| k.iter().any(|x| v.contains(x));
        let (ctrl, shift) = (ctrl || has(&[0x11, 0xA2, 0xA3]), shift || has(&[0x10, 0xA0, 0xA1]));
        if has(&[0x0D]) {
            if CHAT.contains(&app) {
                return Some(format!("{app}에서 메시지 보내기"));
            }
            if TERMINAL.contains(&app) {
                return Some("터미널 명령 실행".into());
            }
            if ctrl {
                return Some("보내기(Ctrl+Enter)".into());
            }
            if on_risky {
                return Some("선택된 단추 누르기".into());
            }
        }
        (has(&[0x2E]) && (app == "explorer" || shift)).then(|| "선택한 것 삭제".into())
    })
}

/// 그 단계가 화면이나 앱을 건드리는지.
pub fn touches(a: &Act) -> bool {
    matches!(a, Act::Click { .. } | Act::Toggle(_) | Act::Select(_) | Act::Expand(..) | Act::Drag { .. } | Act::Strokes(_) | Act::Type { .. } | Act::Key(..) | Act::Hold(..) | Act::Down(_) | Act::Keys(_) | Act::Copy { paste: true, .. } | Act::CopyFiles { paste: true, .. })
}

/// 실행 직전에 실제로 눌릴 것과 앞에 있는 앱을 보고 판단한다. AI의 설명은 믿지 않는다.
/// `early`: 사용자가 아직 말하는 중이면 되돌리기 어려운 일은 묻지도 않고 미룬다.
pub fn judge(act: &Act, hand: &Hand, ask: Ask, early: bool) -> Verdict {
    let v = weigh(act, hand, ask, early);
    match v {
        Verdict::Ask(w) if early => Verdict::No(format!("the user is still speaking; wait for the whole sentence before: {w}")),
        v => v,
    }
}

fn weigh(act: &Act, hand: &Hand, ask: Ask, early: bool) -> Verdict {
    if ask == Ask::Never && !early {
        return Verdict::Go;
    }
    let touches = touches(act);
    let front = uia::front();
    let app = front.app;
    let refuse = |w: &str| if ask == Ask::Never { Verdict::Go } else { Verdict::No(w.into()) };
    // 다른 창의 것을 바로 누를 수도 있으므로 눌릴 것이 든 창도 본다
    let node = Hand::first(act).and_then(|a| hand.node(a));
    if touches && SECRET.contains(&app.as_str()) {
        return refuse("password managers and system security windows are off limits. Ask the user to do it.");
    }
    let chatty = CHAT.contains(&app.as_str()) || TERMINAL.contains(&app.as_str());
    let secret = || node.is_some_and(|n| n.e.password) || (Hand::first(act).is_none() && uia::focused().is_some_and(|s| s.password));
    const NO_PASSWORD: &str = "password fields are typed by the user, never by you. Ask them.";
    match act {
        Act::Click { at, .. } | Act::Toggle(at) | Act::Select(at) | Act::Expand(at, _) => {
            let name = match node {
                Some(n) => n.e.name.clone(),
                None => hand.spot(at).ok().and_then(|(x, y)| uia::at(x, y)).map(|s| s.name).unwrap_or_default(),
            };
            if name.chars().count() < 40 && risky_name(&name) {
                return Verdict::Ask(format!("'{name}' 누르기"));
            }
        }
        Act::Type { text, enter, .. } => {
            if secret() {
                return refuse(NO_PASSWORD);
            }
            if (*enter || text.contains('\n')) && chatty {
                return Verdict::Ask(format!("{app}에 입력하고 바로 보내기: {}", short(text)));
            }
        }
        Act::Keys(text) | Act::Copy { text, paste: true } => {
            if secret() {
                return refuse(NO_PASSWORD);
            }
            if text.contains('\n') && TERMINAL.contains(&app.as_str()) {
                return Verdict::Ask(format!("{app}에서 실행: {}", short(text)));
            }
        }
        Act::Key(keys, _) | Act::Hold(keys, _) | Act::Down(keys) => {
            let on = uia::focused();
            // 한 글자씩 눌러서 비밀번호를 치는 것도 막는다
            let letters = keys.split_whitespace().filter_map(|k| input::parse_keys(k).ok()).any(|k| k.iter().all(|v| matches!(v, 0x10 | 0x20 | 0x30..=0x5A | 0x60..=0x6F | 0xBA..=0xDE)));
            if letters && on.as_ref().is_some_and(|s| s.password) {
                return refuse(NO_PASSWORD);
            }
            let run_box = app == "explorer" && ["실행", "Run"].contains(&front.title.as_str());
            if let Some(why) = risky_key(keys, if run_box { "cmd" } else { &app }, input::holding(0x11), input::holding(0x10), on.is_some_and(|s| risky_name(&s.name))) {
                return Verdict::Ask(why);
            }
        }
        Act::OpenPath(p) if runs_code(p) => return Verdict::Ask(format!("실행: {p}")),
        Act::OpenApp(a) if TERMINAL.contains(&a.to_lowercase().as_str()) || runs_code(a) => return Verdict::Ask(format!("실행: {a}")),
        Act::OpenUrl(u) if !is_url(u) => return Verdict::Ask(format!("웹이 아닌 주소 열기: {}", short(u))),
        Act::ReadFile(p) if files::private(p) => return Verdict::Ask(format!("파일 읽기: {p}")),
        Act::CopyFiles { paths, .. } if paths.iter().any(|p| files::private(p)) => return Verdict::Ask("비밀 정보가 들어 있을 수 있는 파일 복사".into()),
        Act::Copied => return Verdict::Ask("복사해 둔 글 읽기".into()),
        Act::Helper(who, what) => return Verdict::Ask(format!("{who}에게 맡기기: {}", short(what))),
        _ => {}
    }
    if ask == Ask::Always && touches { Verdict::Ask(describe(act, Some(hand))) } else { Verdict::Go }
}

fn short(s: &str) -> String {
    let s = &s.split_whitespace().collect::<Vec<_>>().join(" ");
    let t: String = s.trim().chars().take(60).collect();
    if s.trim().chars().count() > 60 { t + "…" } else { t }
}

/// 사용자에게 보여 줄 한마디.
pub fn describe(act: &Act, hand: Option<&Hand>) -> String {
    let name = |a: &Aim| match a {
        Aim::Name(n) => n.split('|').next().unwrap_or_default().to_string(),
        a => hand.and_then(|h| h.node(a)).map(|n| n.e.name.clone()).unwrap_or_default(),
    };
    let on = |a: &Aim, verb: &str| {
        let n = short(&name(a));
        if n.is_empty() { verb.to_string() } else { format!("'{n}' {verb}") }
    };
    match act {
        Act::Click { at, count: 2, .. } => on(at, "두 번 누르기"),
        Act::Click { at, button: Button::Right, .. } => on(at, "오른쪽 클릭"),
        Act::Click { at, .. } => on(at, "누르기"),
        Act::Toggle(at) => on(at, "켜고 끄기"),
        Act::Select(at) => on(at, "고르기"),
        Act::Expand(at, o) => on(at, if *o { "펼치기" } else { "접기" }),
        Act::Type { text, .. } if text.is_empty() => "칸 비우기".into(),
        Act::Type { at: Some(a), .. } if hand.and_then(|h| h.node(a)).is_some_and(|n| n.e.password) => "비밀번호 입력".into(),
        Act::Type { text, .. } | Act::Keys(text) => format!("입력: {}", short(text)),
        Act::Move(..) => "마우스 올리기".into(),
        Act::Drag { .. } => "끌기".into(),
        Act::Strokes(_) => "그리기".into(),
        Act::Scroll { .. } => "스크롤".into(),
        Act::Key(k, _) | Act::Down(k) => format!("키: {k}"),
        Act::Up(k) => format!("키 떼기: {k}"),
        Act::Hold(k, ms) => format!("키 꾹 누르기: {k} {:.1}초", *ms as f32 / 1000.0),
        Act::Wait(Until { shows: Some(t), .. }) => format!("'{}' 기다리기", short(t)),
        Act::Wait(Until { gone: Some(t), .. }) => format!("'{}' 끝나기를 기다리기", short(t)),
        Act::Wait(_) => "기다리기".into(),
        Act::OpenUrl(w) | Act::OpenApp(w) | Act::OpenPath(w) => format!("열기: {}", short(w)),
        Act::Switch { to, .. } => format!("{}(으)로 바꾸기", short(to)),
        Act::Window(w, t) => format!("창 {}{}", match w.as_str() { "minimize" => "내리기", "maximize" => "크게 하기", "close" => "닫기", "restore" => "되돌리기", _ => "부르기" }, if t.is_empty() { String::new() } else { format!(": {}", short(t)) }),
        Act::Files { .. } => "파일 찾기".into(),
        Act::ReadFile(_) | Act::ReadPage(_) => "읽기".into(),
        Act::Copied => "복사해 둔 글 읽기".into(),
        Act::Copy { paste: true, .. } | Act::CopyFiles { paste: true, .. } => "붙여넣기".into(),
        Act::Copy { .. } | Act::CopyFiles { .. } => "복사".into(),
        Act::Draw(..) => "화면에 표시".into(),
        Act::Clear => "표시 지우기".into(),
        Act::Screen(n) => format!("{n}번 화면 보기"),
        Act::Picture(Some(_)) => "자세히 보기".into(),
        Act::Picture(None) | Act::Look => "화면 보기".into(),
        Act::Save { .. } => "기억하기".into(),
        Act::Recall(_) | Act::Notes(_) => "기억 찾기".into(),
        Act::Own(_) => "Wing 설정".into(),
        Act::Helper(w, _) => format!("{w}에게 맡기기"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::tests::{node, scene};
    use crate::screen::Rect;
    use serde_json::json;

    fn act(tool: &str, args: Value) -> Act {
        read(&json!({"tool": tool, "args": args})).unwrap()
    }

    fn map() -> Map {
        Map { area: Rect { x: 0, y: 0, w: 1000, h: 1000 }, w: 1000.0, h: 1000.0 }
    }

    #[test]
    fn steps() {
        let click = |at| Act::Click { at, button: Button::Left, count: 1, mouse: false };
        assert_eq!(act("click", json!({"id": "e12"})), click(Aim::Id(12)));
        assert_eq!(act("click", json!({"id": 12})), click(Aim::Id(12)));
        assert_eq!(act("click", json!({"name": "저장"})), click(Aim::Name("저장".into())));
        assert_eq!(act("click", json!({"x": "512", "y": 300})), click(Aim::At(512.0, 300.0)));
        assert_eq!(read(&json!({"tool": "click", "id": "e3"})).unwrap(), click(Aim::Id(3)));
        assert_eq!(act("type_text", json!({"text": "안녕", "id": "e2", "press_enter": true})), Act::Type { at: Some(Aim::Id(2)), text: "안녕".into(), clear: false, enter: true });
        assert_eq!(act("hotkey", json!({"keys": "ctrl+k ctrl+s"})), Act::Key("ctrl+k ctrl+s".into(), 1));
        assert_eq!(act("scroll", json!({"direction": "up", "amount": 5})), Act::Scroll { at: None, dy: -5, dx: 0 });
        assert_eq!(act("wait", json!({"wait_for": "완료"})), Act::Wait(Until { shows: Some("완료".into()), ms: 8000, ..Default::default() }));
        assert_eq!(act("open_url", json!({"url": "naver.com"})), Act::OpenUrl("https://naver.com".into()));
        assert!(matches!(act("drag", json!({"from_x": 1, "from_y": 2, "dx": 10})), Act::Drag { path, .. } if path == [Aim::At(1.0, 2.0), Aim::At(11.0, 2.0)]));
        assert!(matches!(act("annotate_screen", json!({"id": "e4", "label": "여기"})), Act::Draw(s, false) if s[0].on == Some(Aim::Id(4))));
        assert!(matches!(act("draw_strokes", json!({"strokes": [[[1, 2], [3, 4]]], "shapes": [{"type": "circle", "cx": 5, "cy": 5, "rx": 3}]})), Act::Strokes(s) if s.len() == 2 && s[1].len() == 49));
        for (t, a) in [("click", json!({})), ("hotkey", json!({"keys": "ctrl+없음"})), ("type_text", json!({})), ("fly", json!({})), ("window_control", json!({"action": "explode"}))] {
            assert!(read(&json!({"tool": t, "args": a})).is_err(), "{t}");
        }
    }

    #[test]
    fn lines_for_small_models() {
        assert_eq!(line("> tap 7"), Some(Line::Do(Act::Click { at: Aim::Id(7), button: Button::Left, count: 1, mouse: false })));
        assert_eq!(line(">click (512, 300)"), Some(Line::Do(Act::Click { at: Aim::At(512.0, 300.0), button: Button::Left, count: 1, mouse: false })));
        assert_eq!(line(r"> type 안녕\n반가워"), Some(Line::Do(Act::Type { at: None, text: "안녕\n반가워".into(), clear: false, enter: false })));
        assert_eq!(line("> key enter 확인"), Some(Line::Do(Act::Key("enter".into(), 1))));
        assert_eq!(line("> done"), Some(Line::Done));
        assert_eq!(line("click 하면 돼요"), Some(Line::Say("click 하면 돼요".into())));
        assert_eq!(line("```"), None);
        for bad in ["> click 저장", "> key ctrl+없음", "> fly 1", "> type"] {
            assert!(matches!(line(bad), Some(Line::Bad(_))), "{bad}");
        }
    }

    #[test]
    fn coordinates() {
        let m = Map { area: Rect { x: -1920, y: 100, w: 1920, h: 1080 }, w: 1000.0, h: 1000.0 };
        assert_eq!(m.point(500.0, 500.0).unwrap(), (-960, 640));
        assert_eq!(m.back(-960, 640), (500.0, 500.0));
        assert!(m.point(1200.0, 10.0).is_err());
    }

    #[test]
    fn asks_by_what_will_really_be_pressed() {
        let (m, s) = (map(), scene(vec![node(1, "button", "보내기"), node(2, "button", "다음")]));
        let h = Hand { map: &m, scene: &s, speed: Speed::Fast, free: true };
        let (send, next) = (act("click", json!({"id": "e1"})), act("click", json!({"id": "e2"})));
        assert!(matches!(judge(&send, &h, Ask::Risky, false), Verdict::Ask(w) if w.contains("보내기")));
        assert!(matches!(judge(&next, &h, Ask::Risky, false), Verdict::Go));
        assert!(matches!(judge(&send, &h, Ask::Never, false), Verdict::Go));
        // 말이 끝나기 전에는 전체 허용이어도 보내지 않는다
        assert!(matches!(judge(&send, &h, Ask::Never, true), Verdict::No(_)));
        assert!(matches!(judge(&Act::Helper("claude".into(), "정리".into()), &h, Ask::Risky, false), Verdict::Ask(_)));
        // 고르기 전에는 꺼져 있다
        assert!(crate::config::Config::default().ask == Ask::Risky);
    }

    #[test]
    fn risky_keys() {
        let ask = |k: &str, app: &str| risky_key(k, app, false, false, false);
        assert!(ask("enter", "kakaotalk").is_some() && ask("return", "cmd").is_some());
        // 차례로 누르기, 누른 채 누르기로도 돌아갈 수 없다
        assert!(ask("ctrl+a delete", "explorer").is_some() && ask("tab ctrl+enter", "chrome").is_some());
        assert!(risky_key("enter", "chrome", true, false, false).is_some());
        assert!(risky_key("del", "chrome", false, true, false).is_some());
        assert!(ask("enter+ctrl", "chrome").is_some() && ask("ctrl+s", "explorer").is_none() && ask("enter", "notepad").is_none());
    }

    #[test]
    fn risk_words() {
        for n in ["보내기", "Send now", "휴지통 비우기", "Buy", "결제하기"] {
            assert!(risky_name(n), "{n}");
        }
        for n in ["Sender list", "다음", "Postal code", "검색", "Ordered list"] {
            assert!(!risky_name(n), "{n}");
        }
        assert!(runs_code(r"C:\a\b.ps1") && !runs_code("https://a.com/x.exe") && !runs_code(r"C:\a.txt"));
    }
}
