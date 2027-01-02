//! 안드로이드. 실제 조작은 자바 쪽 접근성 서비스(Host)가 하고, 여기서는 부탁만 한다.
use crate::config::Hotkey;
use crate::input::Button;
use crate::screen::{Point, Rect};
use crate::uia::{Element, Spot, Touch, Window};
use anyhow::{Context as _, Result, anyhow, bail};
use jni::objects::{GlobalRef, JByteArray, JObject, JString, JValue};
use jni::{JNIEnv, JavaVM};
use serde_json::{Value, json};
use std::ffi::{CStr, c_char, c_void};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

pub const DEVICE: &str = "안드로이드 휴대폰";
pub const KIND: &str = "Android phone";
pub const HINTS: &str = "Android phone: open apps with open_app. hotkey back, home, recents and enter exist; hotkey hide closes the keyboard, hotkey clear empties the field. There is no mouse: right click is a long press. Scroll to see more of a list.";
pub const NO_APP: &str = "Press home and look through the app list";
/// 단축키의 으뜸 키와 자주 쓰는 것들
pub const MAIN: &str = "ctrl";
pub const ALL: &str = "ctrl+a";
pub const PASTE: &str = "ctrl+v";
pub const BACK: &str = "back";
/// 화면을 자주 찍을 수 없어서(1초에 세 번까지) 지나간 장면은 모으지 않는다
pub const FILM: bool = false;
pub const SYSTEM: &str = "시스템";

struct Java {
    vm: JavaVM,
    host: GlobalRef,
}

static JAVA: OnceLock<Java> = OnceLock::new();
static DIR: OnceLock<PathBuf> = OnceLock::new();
static LOCALE: OnceLock<String> = OnceLock::new();

pub fn begin(env: &mut JNIEnv, host: &JObject, dir: String, locale: String) -> Result<()> {
    let java = Java { vm: env.get_java_vm()?, host: env.new_global_ref(host)? };
    let _ = JAVA.set(java);
    let _ = DIR.set(dir.into());
    let _ = LOCALE.set(locale);
    Ok(())
}

fn java<T>(f: impl FnOnce(&mut JNIEnv, &JObject) -> jni::errors::Result<T>) -> Result<T> {
    let j = JAVA.get().context("앱이 아직 준비되지 않았어요")?;
    let mut env = j.vm.attach_current_thread_as_daemon()?;
    // 오래 사는 스레드에서도 자바 쪽 임시 물건이 쌓이지 않게 한 번 부를 때마다 치운다
    env.push_local_frame(16)?;
    let r = f(&mut env, j.host.as_obj());
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_describe();
        let _ = env.exception_clear();
    }
    let _ = unsafe { env.pop_local_frame(&JObject::null()) };
    Ok(r?)
}

/// 부탁 하나. 답이 `!`로 시작하면 사람이 읽을 오류다.
pub fn call(op: &str, arg: &str) -> Result<String> {
    let s = java(|env, host| {
        let (a, b) = (env.new_string(op)?, env.new_string(arg)?);
        let r = env.call_method(host, "call", "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;", &[JValue::Object(&a), JValue::Object(&b)])?.l()?;
        if r.is_null() {
            return Ok(String::new());
        }
        let r = JString::from(r);
        let s = env.get_string(&r)?.into();
        Ok(s)
    })?;
    match s.strip_prefix('!') {
        Some(e) => Err(anyhow!("{e}")),
        None => Ok(s),
    }
}

fn ask(op: &str, arg: &str) -> Value {
    call(op, arg).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

pub fn home() -> PathBuf {
    config_dir()
}

pub fn config_dir() -> PathBuf {
    DIR.get().cloned().unwrap_or_default()
}

pub fn locale() -> String {
    LOCALE.get().cloned().unwrap_or_default()
}

/// 키는 안드로이드 키 저장소로 잠가 둔다.
pub fn key(id: &str) -> Option<String> {
    call("secret", id).ok().filter(|k| !k.is_empty())
}

pub fn set_key(id: &str, value: &str) -> Result<()> {
    call("keep", &json!({"id": id, "value": value.trim()}).to_string()).map(|_| ())
}

pub fn speak(text: String) {
    let _ = call("speak", &text);
}

// ── 화면 ──

pub fn monitors() -> Vec<Rect> {
    let v = ask("size", "");
    let n = |k: &str| v[k].as_i64().unwrap_or(0) as i32;
    vec![Rect { x: 0, y: 0, w: n("w").max(1), h: n("h").max(1) }]
}

pub fn grab(area: Rect, w: i32, h: i32) -> Result<Vec<u8>> {
    let mut rgba = java(|env, host| {
        let a: Vec<JValue> = [area.x, area.y, area.w, area.h, w, h].into_iter().map(JValue::Int).collect();
        let r = env.call_method(host, "shot", "(IIIIII)[B", &a)?.l()?;
        if r.is_null() { Ok(vec![]) } else { env.convert_byte_array(JByteArray::from(r)) }
    })?;
    if rgba.len() != (w * h * 4) as usize {
        bail!("화면을 찍지 못했어요. 설정 > 접근성에서 Wing이 켜져 있는지 봐 주세요.");
    }
    for p in rgba.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    Ok(rgba)
}

fn rect(v: &Value) -> Rect {
    let n = |i: usize| v[i].as_i64().unwrap_or(0) as i32;
    Rect { x: n(0), y: n(1), w: n(2), h: n(3) }
}

const KINDS: [&str; 11] = ["button", "edit", "link", "menu", "tab", "item", "check", "radio", "combo", "slider", "text"];
const STATES: [&str; 5] = ["on", "off", "open", "closed", "selected"];

/// 자바가 붙잡아 둔 것의 번호. 0이면 없다.
#[derive(Clone, Debug, Default)]
pub struct Grip(u32);

pub fn elements(windows: &[(isize, usize)], _wait: Duration) -> Vec<Vec<Element>> {
    windows.iter().map(|(_, max)| {
        ask("nodes", &max.to_string()).as_array().into_iter().flatten().map(|e| {
            let text = |k: &str| e[k].as_str().unwrap_or_default().to_string();
            Element {
                kind: KINDS.iter().find(|k| e["kind"] == **k).copied().unwrap_or("item"),
                name: text("name"),
                area: rect(&e["area"]),
                value: text("value"),
                state: STATES.iter().find(|k| e["state"] == **k).copied().unwrap_or(""),
                focus: e["focus"] == true,
                password: e["password"] == true,
                grip: Grip(e["id"].as_u64().unwrap_or(0) as u32),
            }
        }).collect()
    }).collect()
}

/// 손가락 대신 앱에 직접 부탁한다. 앱이 그 방법을 모르면 false.
pub fn touch(g: &Grip, what: &Touch) -> bool {
    let what = match what {
        Touch::Press | Touch::Toggle => "press",
        Touch::Select => "select",
        Touch::Expand(true) => "open",
        Touch::Expand(false) => "close",
        Touch::Focus => "focus",
    };
    g.0 > 0 && call("press", &format!("{} {what}", g.0)).is_ok_and(|s| s == "1")
}

pub fn page(_: isize, max: usize) -> String {
    call("page", &max.to_string()).unwrap_or_default()
}

pub fn window(_: isize, what: &str) -> bool {
    matches!(what, "minimize" | "close") && call("key", "home").is_ok()
}

pub fn window_key(_: &str) -> Option<&'static str> {
    None
}

/// 화면이 다 그려져 잠잠해질 때까지 기다린다.
pub fn settle(ms: u64) -> u8 {
    call("settle", &ms.to_string()).ok().and_then(|s| s.parse().ok()).unwrap_or(1)
}

pub fn window_at(_: i32, _: i32) -> isize {
    1
}

pub fn place(_: isize) -> Option<Rect> {
    monitors().first().copied()
}

fn spot(v: Value) -> Option<Spot> {
    v.is_object().then(|| Spot { name: v["name"].as_str().unwrap_or_default().into(), password: v["password"] == true })
}

pub fn at(x: i32, y: i32) -> Option<Spot> {
    spot(ask("at", &format!("{x} {y}")))
}

pub fn focused() -> Option<Spot> {
    spot(ask("focused", ""))
}

pub fn front() -> Window {
    let v = ask("front", "");
    let s = |k: &str| v[k].as_str().unwrap_or_default().to_string();
    Window { hwnd: 1, title: s("title"), app: s("app") }
}

pub fn windows() -> Vec<Window> {
    vec![]
}

pub fn focus(name: &str) -> Option<String> {
    find_app(name).and_then(|(id, title)| call("app", &id).ok().map(|_| title))
}

/// 우리 바는 글을 쓸 때만 포커스를 가지므로 놓게만 하면 된다.
pub fn leave_own() {
    let _ = call("leave", "");
}

/// 누를 자리에 우리 바가 있으면 잠깐 비켜 준다.
pub struct Through;

impl Through {
    pub fn at(x: i32, y: i32) -> Self {
        let _ = call("dodge", &format!("{x} {y}"));
        Self
    }
}

impl Drop for Through {
    fn drop(&mut self) {
        let _ = call("undodge", "");
    }
}

// ── 앱 ──

pub fn shell(what: &str) -> Result<()> {
    call(if what.contains("://") { "url" } else { "app" }, what).map(|_| ())
}

/// (패키지, 이름)
pub fn find_app(name: &str) -> Option<(String, String)> {
    let v = ask("find", name);
    Some((v["id"].as_str()?.into(), v["name"].as_str()?.into()))
}

pub fn known(_: &str) -> Option<&'static str> {
    None
}

// ── 누르기 ── 손가락은 뗄 때 한 번에 보낸다

struct Finger {
    at: Point,
    /// 누르고 있는 동안 지나간 자리
    path: Vec<Point>,
    since: Option<Instant>,
}

static FINGER: Mutex<Finger> = Mutex::new(Finger { at: Point { x: 0, y: 0 }, path: Vec::new(), since: None });

fn finger() -> std::sync::MutexGuard<'static, Finger> {
    FINGER.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn cursor() -> Point {
    finger().at
}

pub fn put(x: i32, y: i32) -> Result<()> {
    let mut f = finger();
    f.at = Point { x, y };
    if f.since.is_some() {
        let p = f.at;
        f.path.push(p);
    }
    Ok(())
}

pub fn button(b: Button, down: bool) -> Result<()> {
    let (path, ms) = {
        let mut f = finger();
        if down {
            f.path = vec![f.at];
            f.since = Some(Instant::now());
            return Ok(());
        }
        let Some(from) = f.since.take() else { return Ok(()) };
        (std::mem::take(&mut f.path), from.elapsed().as_millis() as u64)
    };
    // 오른쪽 단추는 길게 누르기다
    let ms = if b == Button::Right { 700 } else if path.len() == 1 { 60 } else { ms.clamp(200, 5000) };
    swipe(&path, ms)
}

fn swipe(path: &[Point], ms: u64) -> Result<()> {
    let step = (path.len() / 60).max(1);
    let mut p: Vec<[i32; 2]> = path.iter().step_by(step).map(|p| [p.x, p.y]).collect();
    if let Some(l) = path.last() && p.len() > 1 {
        p.push([l.x, l.y]);
    }
    call("touch", &json!({"path": p, "ms": ms}).to_string()).map(|_| ())
}

/// 한 칸은 화면의 1/12. 여러 칸도 한 번에 민다.
pub fn scroll(dx: i32, dy: i32) -> Result<()> {
    let (at, m) = (cursor(), monitors()[0]);
    let far = |n: i32, size: i32| (n * size / 12).clamp(-size * 6 / 10, size * 6 / 10);
    let (mx, my) = (far(dx, m.w), far(dy, m.h));
    let fit = |v: i32, size: i32| v.clamp(size / 10, size * 9 / 10);
    // 밀 자리가 모자라면 시작점을 안쪽으로 옮긴다
    let from = |v: i32, d: i32, size: i32| fit(fit(v, size) - d, size) + d;
    let a = Point { x: from(at.x, mx, m.w), y: from(at.y, my, m.h) };
    let path: Vec<Point> = (0..=8).map(|i| Point { x: a.x - mx * i / 8, y: a.y - my * i / 8 }).collect();
    swipe(&path, 350)
}

pub fn wheel(n: i32, side: bool) -> Result<()> {
    if side { scroll(n, 0) } else { scroll(0, n) }
}

// ── 자판 ──

pub fn text(t: &str) -> Result<()> {
    call("type", t).map(|_| ())
}

pub fn letter(c: char) -> Result<()> {
    text(c.encode_utf8(&mut [0; 4]))
}

/// 이름 붙은 키만 된다. 가상 키 코드는 PC와 같은 것을 빌려 쓴다.
pub fn keys(list: &[(u16, bool)]) -> Result<()> {
    let down: Vec<u16> = list.iter().filter(|k| !k.1).map(|k| k.0).collect();
    let ctrl = down.contains(&0x11);
    let Some(&k) = down.iter().find(|k| !matches!(k, 0x10..=0x12)) else { return Ok(()) };
    let name = match (k, ctrl) {
        (0x1B | 0xA6, _) => "back",
        (0x5B | 0x24, _) => "home",
        (0x5D, _) => "recents",
        (0x0D, _) => "enter",
        (0x08 | 0x2E, _) => "erase",
        (0x0C, _) => "clear",
        (0x28, _) => "hide",
        (0x2C, _) => "notifications",
        (0xAF, _) => "volumeup",
        (0xAE, _) => "volumedown",
        (0xAD, _) => "mute",
        (0x41, true) => "all",
        (0x43, true) => "copy",
        (0x56, true) => "paste",
        (0x58, true) => "cut",
        _ => bail!("휴대폰에 없는 키예요. 화면의 단추를 누르거나 type을 쓰세요"),
    };
    call("key", name).map(|_| ())
}

pub fn on_board(c: char) -> Option<Vec<u16>> {
    c.is_ascii_alphanumeric().then(|| vec![c.to_ascii_uppercase() as u16])
}

pub fn unstick() {
    finger().since = None;
}

pub fn watch(_: Hotkey) {}

// ── 바 ── 창은 자바가 띄우고, 여기서는 있는지와 어디인지만 안다

static VISIBLE: AtomicBool = AtomicBool::new(false);
/// 접근성 서비스가 켜져 있는지
pub static ON: AtomicBool = AtomicBool::new(false);
/// 바를 그리는 창이 화면에서 차지하는 자리(픽셀)
pub static PLACE: Mutex<Option<Rect>> = Mutex::new(None);

pub fn on() -> bool {
    ON.load(Relaxed)
}

pub fn visible() -> bool {
    VISIBLE.load(Relaxed)
}

pub fn show(_: bool) {
    if on() && !VISIBLE.swap(true, Relaxed) {
        let _ = call("show", "");
    }
}

pub fn hide() {
    if VISIBLE.swap(false, Relaxed) {
        let _ = call("hide", "");
    }
}

pub fn place_of_bar() -> Option<Rect> {
    // 창이 생기기 전에는 빈 자리로 둔다. None이면 유리가 아예 멈춘다
    Some(PLACE.lock().unwrap_or_else(|e| e.into_inner()).unwrap_or_default())
}

pub fn monitor_of_bar() -> i32 {
    0
}

/// 만질 수 있는 자리는 장면마다 자바에 돌려준다.
pub fn clip(_: [i32; 4]) {}

pub fn unit(scale: f32) -> f32 {
    scale
}

/// 애니메이션을 꺼 둔 사람인지.
pub fn calm() -> bool {
    call("calm", "").is_ok_and(|s| s == "1")
}

/// 바 뒤의 화면. 자바가 바로 아래 앱의 창만 찍어 주므로 우리 바는 들어 있지 않다.
pub struct Source {
    pub mon: i32,
}

impl Source {
    pub fn open(mon: i32) -> Result<Self> {
        Ok(Self { mon })
    }

    pub fn next(&mut self, want: Rect, moved: bool) -> Result<Option<(Rect, Vec<u8>)>> {
        let Some(a) = monitors().first().and_then(|m| crate::glass::cross(want, *m)) else {
            std::thread::sleep(Duration::from_millis(100));
            return Ok(None);
        };
        let mut rgba = java(|env, host| {
            let v: Vec<JValue> = [a.x, a.y, a.w, a.h].into_iter().map(JValue::Int).chain([JValue::Bool(moved as u8)]).collect();
            let r = env.call_method(host, "behind", "(IIIIZ)[B", &v)?.l()?;
            if r.is_null() { Ok(vec![]) } else { env.convert_byte_array(JByteArray::from(r)) }
        })?;
        if rgba.len() != (a.w * a.h * 4) as usize {
            return Ok(None);
        }
        for p in rgba.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        Ok(Some((a, rgba)))
    }
}

// ── 글꼴 ──

#[link(name = "android")]
unsafe extern "C" {
    fn AFontMatcher_create() -> *mut c_void;
    fn AFontMatcher_destroy(m: *mut c_void);
    fn AFontMatcher_setLocales(m: *mut c_void, tags: *const c_char);
    fn AFontMatcher_match(m: *const c_void, family: *const c_char, text: *const u16, len: u32, run: *mut u32) -> *mut c_void;
    fn AFont_getFontFilePath(f: *const c_void) -> *const c_char;
    fn AFont_getCollectionIndex(f: *const c_void) -> usize;
    fn AFont_close(f: *mut c_void);
}

/// 이 휴대폰에서 한글을 그리는 글꼴. 바와 설정이 한 벌을 같이 쓴다.
pub fn font() -> Option<(&'static [u8], u32)> {
    static FONT: OnceLock<Option<(Vec<u8>, u32)>> = OnceLock::new();
    let f = FONT.get_or_init(|| {
        let word: Vec<u16> = "한글".encode_utf16().collect();
        // SAFETY: 모두 살아 있는 글과 방금 받은 포인터이고, 길은 닫기 전에 옮겨 적는다.
        let (path, index) = unsafe {
            let m = AFontMatcher_create();
            AFontMatcher_setLocales(m, c"ko-KR".as_ptr());
            let f = AFontMatcher_match(m, c"sans-serif".as_ptr(), word.as_ptr(), word.len() as u32, std::ptr::null_mut());
            AFontMatcher_destroy(m);
            if f.is_null() {
                return None;
            }
            let path = CStr::from_ptr(AFont_getFontFilePath(f)).to_string_lossy().into_owned();
            let index = AFont_getCollectionIndex(f) as u32;
            AFont_close(f);
            (path, index)
        };
        std::fs::read(path).ok().map(|b| (b, index))
    });
    f.as_ref().map(|(b, i)| (b.as_slice(), *i))
}
