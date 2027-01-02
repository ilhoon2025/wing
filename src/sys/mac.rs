//! 맥. 조작은 CGEvent, 단추 읽기는 손쉬운 사용(AX), 키 보관은 키체인.
#[path = "ax.rs"]
mod ax;
#[path = "unix.rs"]
mod unix;

use crate::config::Hotkey;
use crate::input::{Button, Event, tell, touched};
use crate::local::File;
use crate::screen::{Point, Rect};
use crate::uia::{Element, Spot, Window};
use anyhow::{Context as _, Result, anyhow, bail};
use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{class, msg_send};
use objc2_foundation::NSString;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::ffi::c_void;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::time::Duration;
pub use unix::{Job, find, free, home, on_board, quiet, single, unpack};

pub const DEVICE: &str = "맥";
pub const KIND: &str = "Mac";
pub const HINTS: &str = "Mac: shortcuts use cmd, not ctrl: cmd+c, cmd+v, cmd+a, cmd+l address bar, cmd+f find, cmd+w close, cmd+tab switches apps, cmd+space finds and opens things.";
pub const NO_APP: &str = "Press cmd+space and type its name";
/// 단축키의 으뜸 키와 자주 쓰는 것들
pub const MAIN: &str = "cmd";
pub const ALL: &str = "cmd+a";
pub const PASTE: &str = "cmd+v";
pub const BACK: &str = "cmd+[";
pub const SYSTEM: &str = "맥";
pub const MODS: [&str; 3] = ["Control", "Option", "Shift"];
pub const ENGINE_EXE: &str = "llama-server";
pub const FILM: bool = true;

#[cfg(target_arch = "aarch64")]
pub const ENGINE: File = File {
    url: "https://github.com/ggml-org/llama.cpp/releases/download/b13815/llama-b13815-bin-macos-arm64.tar.gz",
    name: "engine.tar.gz",
    size: 17_971_710,
    hash: "85c001c5f5dd957c597183fc436972e905a36fdd80bf6c7cf28655ac91af54c0",
};
/// 인텔 맥용 엔진은 나오지 않는다
#[cfg(not(target_arch = "aarch64"))]
pub const ENGINE: File = File { url: "", name: "", size: 0, hash: "" };

type Ref = *const c_void;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct CGPoint {
    pub x: f64,
    pub y: f64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct CGRect {
    pub o: CGPoint,
    pub w: f64,
    pub h: f64,
}

impl From<CGRect> for Rect {
    fn from(r: CGRect) -> Self {
        Self { x: r.o.x.round() as i32, y: r.o.y.round() as i32, w: r.w.round() as i32, h: r.h.round() as i32 }
    }
}

impl From<Rect> for CGRect {
    fn from(r: Rect) -> Self {
        Self { o: CGPoint { x: r.x as f64, y: r.y as f64 }, w: r.w as f64, h: r.h as f64 }
    }
}

type Tap = extern "C" fn(Ref, u32, Ref, *mut c_void) -> Ref;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
    fn CGEventCreate(source: Ref) -> Ref;
    fn CGEventGetLocation(e: Ref) -> CGPoint;
    fn CGEventCreateMouseEvent(source: Ref, kind: u32, at: CGPoint, button: u32) -> Ref;
    fn CGEventCreateKeyboardEvent(source: Ref, key: u16, down: bool) -> Ref;
    fn CGEventCreateScrollWheelEvent2(source: Ref, unit: u32, count: u32, a: i32, b: i32, c: i32) -> Ref;
    fn CGEventKeyboardSetUnicodeString(e: Ref, len: usize, text: *const u16);
    fn CGEventSetFlags(e: Ref, flags: u64);
    fn CGEventSetIntegerValueField(e: Ref, field: u32, v: i64);
    fn CGEventGetIntegerValueField(e: Ref, field: u32) -> i64;
    fn CGEventPost(tap: u32, e: Ref);
    fn CGEventSourceButtonState(state: i32, button: u32) -> bool;
    fn CGEventTapCreate(tap: u32, place: u32, options: u32, mask: u64, f: Tap, data: *mut c_void) -> Ref;
    fn CGEventTapEnable(tap: Ref, on: bool);
    fn CGGetActiveDisplayList(max: u32, out: *mut u32, n: *mut u32) -> i32;
    fn CGDisplayBounds(d: u32) -> CGRect;
    fn CGWindowListCopyWindowInfo(options: u32, to: u32) -> Ref;
    fn CGRectMakeWithDictionaryRepresentation(d: Ref, out: *mut CGRect) -> bool;
    fn CGPreflightScreenCaptureAccess() -> bool;
    fn CGRequestScreenCaptureAccess() -> bool;
    fn CGColorSpaceCreateDeviceRGB() -> Ref;
    fn CGColorSpaceRelease(c: Ref);
    fn CGBitmapContextCreate(data: *mut c_void, w: usize, h: usize, bits: usize, row: usize, space: Ref, info: u32) -> Ref;
    fn CGContextSetInterpolationQuality(c: Ref, q: i32);
    fn CGContextDrawImage(c: Ref, r: CGRect, i: Ref);
    fn CGContextRelease(c: Ref);
    fn CGImageRelease(i: Ref);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(r: Ref);
    fn CFMachPortCreateRunLoopSource(a: Ref, port: Ref, order: isize) -> Ref;
    fn CFRunLoopGetCurrent() -> Ref;
    fn CFRunLoopAddSource(l: Ref, s: Ref, mode: Ref);
    fn CFRunLoopRun();
    static kCFRunLoopCommonModes: Ref;
}

#[repr(C)]
struct HotKeyId {
    signature: u32,
    id: u32,
}

#[repr(C)]
struct EventKind {
    class: u32,
    kind: u32,
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn GetApplicationEventTarget() -> Ref;
    fn GetEventParameter(e: Ref, name: u32, kind: u32, got: *mut u32, size: usize, len: *mut usize, out: *mut c_void) -> i32;
    fn InstallEventHandler(target: Ref, f: extern "C" fn(Ref, Ref, *mut c_void) -> i32, n: usize, kinds: *const EventKind, data: *mut c_void, out: *mut Ref) -> i32;
    fn RegisterEventHotKey(code: u32, mods: u32, id: HotKeyId, target: Ref, options: u32, out: *mut Ref) -> i32;
}

unsafe extern "C" {
    static _dispatch_main_q: c_void;
    fn dispatch_async_f(q: *const c_void, data: *mut c_void, f: extern "C" fn(*mut c_void));
    fn dlsym(h: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void;
}

/// 창을 만지는 일은 첫 스레드에서만 할 수 있다.
fn on_main(f: impl FnOnce() + Send + 'static) {
    extern "C" fn run(p: *mut c_void) {
        // SAFETY: 아래에서 만든 상자를 한 번만 되찾는다.
        let f = unsafe { Box::from_raw(p as *mut Box<dyn FnOnce() + Send>) };
        f();
    }
    let f: Box<Box<dyn FnOnce() + Send>> = Box::new(Box::new(f));
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, Box::into_raw(f) as _, run) };
}

fn support() -> PathBuf {
    home().join("Library/Application Support/Wing")
}

pub fn config_dir() -> PathBuf {
    support()
}

pub fn data_dir() -> PathBuf {
    support()
}

fn output(cmd: &str, args: &[&str]) -> Option<String> {
    let o = Command::new(cmd).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

pub fn locale() -> String {
    output("/usr/bin/defaults", &["read", "-g", "AppleLocale"]).unwrap_or_default().replace('_', "-")
}

pub fn font() -> Option<(Vec<u8>, u32)> {
    Some((std::fs::read("/System/Library/Fonts/AppleSDGothicNeo.ttc").ok()?, 0))
}

fn workspace() -> Retained<AnyObject> {
    unsafe { msg_send![class!(NSWorkspace), sharedWorkspace] }
}

/// 애니메이션을 꺼 둔 사람인지.
pub fn calm() -> bool {
    let b: Bool = unsafe { msg_send![&*workspace(), accessibilityDisplayShouldReduceMotion] };
    b.as_bool()
}

pub fn speak(text: String) {
    let text = text.trim();
    if text.is_empty() {
        return unix::say_with(None);
    }
    let mut c = Command::new("/usr/bin/say");
    if text.chars().any(|c| ('가'..='힣').contains(&c)) {
        c.args(["-v", "Yuna"]);
    }
    c.arg("--").arg(text);
    unix::say_with(Some(c));
}

// ── 키 보관 ──

const SERVICE: &str = "Wing";

pub fn key(id: &str) -> Option<String> {
    let k = security_framework::passwords::get_generic_password(SERVICE, id).ok()?;
    Some(String::from_utf8_lossy(&k).into_owned()).filter(|k| !k.is_empty())
}

pub fn set_key(id: &str, value: &str) -> Result<()> {
    let value = value.trim();
    if value.is_empty() {
        let _ = security_framework::passwords::delete_generic_password(SERVICE, id);
        return Ok(());
    }
    Ok(security_framework::passwords::set_generic_password(SERVICE, id, value.as_bytes())?)
}

// ── 바 ──

/// 바의 NSWindow. 앱이 사는 동안 있다.
static BAR: AtomicUsize = AtomicUsize::new(0);
static SHOWN: AtomicBool = AtomicBool::new(true);
/// 바의 자리와 그중 눌리는 자리 (점 단위, 창 기준)
static CLIP: Mutex<[f64; 4]> = Mutex::new([0.0; 4]);
/// AI가 누르는 동안 우리 창을 통과시킨다
static PASS: AtomicBool = AtomicBool::new(false);
static SCALE: Mutex<f64> = Mutex::new(1.0);

fn bar() -> Option<*mut AnyObject> {
    let p = BAR.load(Relaxed);
    (p != 0).then_some(p as *mut AnyObject)
}

pub fn attach(cc: &eframe::CreationContext<'_>) {
    if let Ok(h) = cc.window_handle()
        && let RawWindowHandle::AppKit(h) = h.as_raw()
    {
        // SAFETY: 첫 스레드에서 불리고, 뷰와 창은 살아 있다.
        unsafe {
            let view = h.ns_view.as_ptr() as *mut AnyObject;
            let w: *mut AnyObject = msg_send![view, window];
            BAR.store(w as usize, Relaxed);
            // 모든 데스크탑과 전체 화면 앱 위에도 뜬다
            let _: () = msg_send![w, setCollectionBehavior: (1usize << 0) | (1usize << 8)];
            let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
            let _: Bool = msg_send![&*app, setActivationPolicy: 1isize];
        }
    }
    std::thread::spawn(through_glass);
    std::thread::spawn(|| {
        ax::ask();
        // SAFETY: 인자가 없는 함수다. 허락 창은 처음 한 번만 뜬다.
        unsafe {
            if !CGPreflightScreenCaptureAccess() {
                CGRequestScreenCaptureAccess();
            }
        }
    });
}

/// 맥에는 창의 일부만 누르게 하는 기능이 없다. 커서가 보이는 자리에 있을 때만 클릭을 받는다.
fn through_glass() {
    let mut last = None;
    loop {
        std::thread::sleep(Duration::from_millis(if SHOWN.load(Relaxed) { 25 } else { 200 }));
        let Some(w) = bar() else { continue };
        let pass = PASS.load(Relaxed) || !seen().is_some_and(|r| r.has(cursor()));
        // 끌고 있는 중에는 바꾸지 않는다
        if last == Some(pass) || unsafe { CGEventSourceButtonState(0, 0) } && !PASS.load(Relaxed) {
            continue;
        }
        last = Some(pass);
        let w = w as usize;
        on_main(move || unsafe {
            let _: () = msg_send![w as *mut AnyObject, setIgnoresMouseEvents: Bool::new(pass)];
        });
    }
}

trait Has {
    fn has(&self, p: Point) -> bool;
}

impl Has for Rect {
    fn has(&self, p: Point) -> bool {
        p.x >= self.x && p.y >= self.y && p.x < self.x + self.w && p.y < self.y + self.h
    }
}

fn seen() -> Option<Rect> {
    let r = place_of_bar()?;
    let [l, t, a, b] = *CLIP.lock().unwrap_or_else(|e| e.into_inner());
    SHOWN.load(Relaxed).then_some(Rect { x: r.x + l as i32, y: r.y + t as i32, w: (a - l) as i32, h: (b - t) as i32 })
}

pub fn visible() -> bool {
    SHOWN.load(Relaxed)
}

fn front_pid() -> i32 {
    // SAFETY: 없으면 null이 온다.
    unsafe {
        let a: Option<Retained<AnyObject>> = msg_send![&*workspace(), frontmostApplication];
        a.map_or(0, |a| msg_send![&*a, processIdentifier])
    }
}

pub fn is_front() -> bool {
    front_pid() == std::process::id() as i32
}

pub fn show(activate: bool) {
    let Some(w) = bar() else { return };
    SHOWN.store(true, Relaxed);
    let w = w as usize;
    on_main(move || unsafe {
        let w = w as *mut AnyObject;
        let _: () = msg_send![w, orderFrontRegardless];
        if activate {
            let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
            let _: () = msg_send![&*app, activateIgnoringOtherApps: Bool::YES];
            let _: () = msg_send![w, makeKeyAndOrderFront: std::ptr::null::<AnyObject>()];
        }
    });
}

pub fn hide() {
    let Some(w) = bar() else { return };
    SHOWN.store(false, Relaxed);
    let w = w as usize;
    on_main(move || unsafe {
        let _: () = msg_send![w as *mut AnyObject, orderOut: std::ptr::null::<AnyObject>()];
    });
    std::thread::spawn(leave_own);
}

pub fn place_of_bar() -> Option<Rect> {
    let w = bar()?;
    // SAFETY: 창 번호는 어느 스레드에서 읽어도 된다.
    let id: isize = unsafe { msg_send![w, windowNumber] };
    listed(1 | 1 << 3, id as u32).into_iter().find(|i| i.id == id as u32).map(|i| i.area)
}

/// 유리가 쓰는 바의 자리. 실제 픽셀이다.
pub fn glass_place() -> Option<Rect> {
    let k = scale();
    place_of_bar().map(|r| {
        let px = |v: i32| (v as f64 * k).round() as i32;
        Rect { x: px(r.x), y: px(r.y), w: px(r.w), h: px(r.h) }
    })
}

fn scale() -> f64 {
    SCALE.lock().unwrap_or_else(|e| e.into_inner()).max(0.5)
}

pub fn monitor_of_bar() -> i32 {
    0
}

/// 화면 좌표의 한 칸이 egui의 몇 점인지. 맥의 화면 좌표는 배율과 상관없는 점이다.
pub fn unit(scale: f32) -> f32 {
    *SCALE.lock().unwrap_or_else(|e| e.into_inner()) = scale as f64;
    1.0
}

pub fn clip(r: [i32; 4]) {
    let k = *SCALE.lock().unwrap_or_else(|e| e.into_inner());
    *CLIP.lock().unwrap_or_else(|e| e.into_inner()) = r.map(|v| v as f64 / k.max(0.5));
}

pub fn no_border(_: &str) {}

pub fn round(_: &str) {}

/// 유리 뒤의 화면. 바보다 아래에 있는 창만 찍는다. 자리는 실제 픽셀로 주고받는다.
pub struct Source {
    pub mon: i32,
    still: unix::Still,
}

impl Source {
    pub fn open(mon: i32) -> Result<Self> {
        // SAFETY: 인자가 없는 함수다.
        if !unsafe { CGPreflightScreenCaptureAccess() } {
            bail!("화면을 볼 수 있게 허락받지 못했어요");
        }
        Ok(Self { mon, still: Default::default() })
    }

    pub fn next(&mut self, want: Rect, moved: bool) -> Result<Option<(Rect, Vec<u8>)>> {
        self.still.wait(moved);
        let k = scale();
        let w = bar().context("창이 없어요")?;
        // SAFETY: 창 번호는 어느 스레드에서 읽어도 된다.
        let id: isize = unsafe { msg_send![w, windowNumber] };
        let at = CGRect { o: CGPoint { x: want.x as f64 / k, y: want.y as f64 / k }, w: want.w as f64 / k, h: want.h as f64 / k };
        let px = shoot(at, 1 << 2, id as u32, want.w, want.h).context("화면을 찍지 못했어요")?;
        Ok(self.still.changed(px, moved).map(|px| (want, px)))
    }
}

// ── 화면 ──

/// 주 모니터가 항상 맨 앞이다.
pub fn monitors() -> Vec<Rect> {
    let (mut ids, mut n) = ([0u32; 16], 0u32);
    // SAFETY: 배열 크기를 함께 넘긴다. 주 모니터가 맨 앞에 온다.
    unsafe {
        CGGetActiveDisplayList(16, ids.as_mut_ptr(), &mut n);
        ids[..n as usize].iter().map(|d| CGDisplayBounds(*d).into()).collect()
    }
}

/// `area`를 `w`×`h` 크기의 BGRA로 찍는다. 우리 창은 찍히지 않게 해 두었다.
pub fn grab(area: Rect, w: i32, h: i32) -> Result<Vec<u8>> {
    // SAFETY: 인자가 없는 함수다.
    if !unsafe { CGPreflightScreenCaptureAccess() } {
        bail!("시스템 설정 > 개인정보 보호 및 보안 > 화면 및 시스템 오디오 녹음에서 Wing을 켠 다음, Wing을 껐다 켜 주세요.");
    }
    shoot(area.into(), 1, 0, w, h).map_or_else(|| grab_file(area, w, h), Ok)
}

/// 창 목록 중 `which`에 드는 것만 찍는다.
fn shoot(area: CGRect, which: u32, window: u32, w: i32, h: i32) -> Option<Vec<u8>> {
    type Shot = unsafe extern "C" fn(CGRect, u32, u32, u32) -> Ref;
    // SAFETY: 새 개발 도구에서는 빠졌지만 시스템에는 남아 있는 함수라 이름으로 찾는다. 없으면 null이다.
    unsafe {
        let f = dlsym(-2isize as _, c"CGWindowListCreateImage".as_ptr());
        if f.is_null() {
            return None;
        }
        let f: Shot = std::mem::transmute(f);
        let img = f(area, which, window, 0);
        if img.is_null() {
            return None;
        }
        let mut px = vec![0u8; (w * h * 4) as usize];
        let space = CGColorSpaceCreateDeviceRGB();
        let c = CGBitmapContextCreate(px.as_mut_ptr() as _, w as usize, h as usize, 8, w as usize * 4, space, 6 | 2 << 12);
        CGColorSpaceRelease(space);
        if !c.is_null() {
            CGContextSetInterpolationQuality(c, 3);
            CGContextDrawImage(c, Rect { x: 0, y: 0, w, h }.into(), img);
            CGContextRelease(c);
        }
        CGImageRelease(img);
        for p in px.as_chunks_mut::<4>().0 {
            p[3] = 255;
        }
        Some(px)
    }
}

/// 위 함수가 사라진 맥에서는 기본 명령으로 찍는다.
fn grab_file(a: Rect, w: i32, h: i32) -> Result<Vec<u8>> {
    let at = std::env::temp_dir().join(format!("wing-{}-{:?}.png", std::process::id(), std::thread::current().id()).replace(['(', ')'], ""));
    let ok = Command::new("/usr/sbin/screencapture").args(["-x", "-R", &format!("{},{},{},{}", a.x, a.y, a.w, a.h)]).arg(&at).status()?.success();
    let img = image::open(&at);
    let _ = std::fs::remove_file(&at);
    if !ok {
        bail!("화면을 찍지 못했어요");
    }
    let mut px = image::imageops::thumbnail(&img?.to_rgba8(), w as u32, h as u32).into_raw();
    for p in px.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
        p[3] = 255;
    }
    Ok(px)
}

// ── 창 ──

struct Info {
    id: u32,
    pid: i32,
    layer: i32,
    title: String,
    app: String,
    area: Rect,
}

/// 창 목록, 위에서부터.
fn listed(options: u32, to: u32) -> Vec<Info> {
    // SAFETY: Copy로 받은 배열은 CFArray가 놓아준다.
    let list: CFArray<CFDictionary<CFString, CFType>> = unsafe {
        let p = CGWindowListCopyWindowInfo(options, to);
        if p.is_null() {
            return vec![];
        }
        CFArray::wrap_under_create_rule(p as _)
    };
    let mut out = vec![];
    for d in list.iter() {
        let get = |k: &'static str| d.find(CFString::from_static_string(k));
        let num = |k| get(k).and_then(|v| v.downcast::<CFNumber>()).and_then(|n| n.to_i64()).unwrap_or(0);
        let text = |k| get(k).and_then(|v| v.downcast::<CFString>()).map(|s| s.to_string()).unwrap_or_default();
        let mut r = CGRect::default();
        if let Some(b) = get("kCGWindowBounds") {
            // SAFETY: 이 자리에는 언제나 네모를 적은 사전이 있다.
            unsafe { CGRectMakeWithDictionaryRepresentation(b.as_CFTypeRef(), &mut r) };
        }
        out.push(Info { id: num("kCGWindowNumber") as u32, pid: num("kCGWindowOwnerPID") as i32, layer: num("kCGWindowLayer") as i32, title: text("kCGWindowName"), app: text("kCGWindowOwnerName"), area: r.into() });
    }
    out
}

/// 화면에 보이는 보통 창. 바탕화면은 뺀다.
fn on_screen() -> Vec<Info> {
    listed(1 | 1 << 4, 0).into_iter().filter(|i| i.area.w > 40 && i.area.h > 20).collect()
}

fn mine(i: &Info) -> bool {
    i.pid == std::process::id() as i32
}

fn one(id: isize) -> Option<Info> {
    listed(0, 0).into_iter().find(|i| i.id == id as u32)
}

pub fn elements(windows: &[(isize, usize)], wait: Duration) -> Vec<Vec<Element>> {
    let all = listed(0, 0);
    ax::elements(windows.iter().map(|&(w, max)| all.iter().find(|i| i.id == w as u32).map(|i| (i.pid, i.title.clone(), i.area, max))).collect(), wait)
}

pub use ax::{Grip, touch};

pub fn page(w: isize, max: usize) -> String {
    one(w).map(|i| ax::page((i.pid, i.title, i.area, max))).unwrap_or_default()
}

/// 창을 내리거나 키우거나 닫는다.
pub fn window(w: isize, what: &str) -> bool {
    one(w).is_some_and(|i| ax::change((i.pid, i.title, i.area, 0), what))
}

pub fn window_key(what: &str) -> Option<&'static str> {
    Some(match what {
        "minimize" => "cmd+m",
        "close" => "cmd+w",
        _ => return None,
    })
}

pub fn window_at(x: i32, y: i32) -> isize {
    let p = Point { x, y };
    let hit = |i: &Info| if mine(i) && i.layer != 0 { seen().is_some_and(|r| r.has(p)) } else { i.layer == 0 && i.area.has(p) };
    on_screen().iter().find(|i| hit(i)).map_or(0, |i| i.id as isize)
}

pub fn place(w: isize) -> Option<Rect> {
    on_screen().into_iter().find(|i| i.id == w as u32).map(|i| i.area)
}

pub fn at(x: i32, y: i32) -> Option<Spot> {
    let pid = one(window_at(x, y))?.pid;
    ax::at(pid, x, y)
}

pub fn focused() -> Option<Spot> {
    ax::focused(front_pid())
}

pub fn front() -> Window {
    let pid = front_pid();
    let i = on_screen().into_iter().find(|i| i.pid == pid && i.layer == 0);
    i.map_or(Window { hwnd: 0, title: String::new(), app: String::new() }, |i| Window { hwnd: i.id as isize, title: if i.title.is_empty() { i.app.clone() } else { i.title }, app: i.app.to_lowercase() })
}

/// 보이는 창들, 위에서부터.
pub fn windows() -> Vec<Window> {
    on_screen().into_iter().filter(|i| i.layer == 0 && !mine(i)).map(|i| Window { hwnd: i.id as isize, title: if i.title.is_empty() { i.app } else { format!("{} - {}", i.title, i.app) }, app: String::new() }).collect()
}

pub fn focus(name: &str) -> Option<String> {
    let want = name.to_lowercase();
    let found = windows().into_iter().find(|w| w.title.to_lowercase().contains(&want))?;
    let i = one(found.hwnd)?;
    ax::raise(i.pid, &i.title);
    Some(found.title)
}

/// 우리 창이 앞에 있으면 사용자가 쓰던 창으로 돌려준다. 보안 창은 건너뛴다. 안 그러면 글자가 우리 입력칸에 들어간다.
pub fn leave_own() {
    if !is_front() {
        return;
    }
    if let Some(i) = on_screen().into_iter().find(|i| i.layer == 0 && !mine(i) && !crate::act::SECRET.contains(&i.app.to_lowercase().as_str())) {
        ax::raise(i.pid, "");
        std::thread::sleep(Duration::from_millis(80));
    }
}

/// AI가 누를 자리에 우리 창이 있으면 살아 있는 동안 클릭이 뒤로 통과하게 한다. AI가 자기 확인 단추를 누르는 일도 막는다.
pub struct Through(bool);

fn pass_all(on: bool) {
    PASS.store(on, Relaxed);
    on_main(move || unsafe {
        let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
        let all: Retained<AnyObject> = msg_send![&*app, windows];
        let n: usize = msg_send![&*all, count];
        for i in 0..n {
            let w: *mut AnyObject = msg_send![&*all, objectAtIndex: i];
            let _: () = msg_send![w, setIgnoresMouseEvents: Bool::new(on)];
        }
    });
}

impl Through {
    pub fn at(x: i32, y: i32) -> Self {
        let own = one(window_at(x, y)).is_some_and(|i| mine(&i));
        if own {
            pass_all(true);
            std::thread::sleep(Duration::from_millis(40));
        }
        Self(own)
    }
}

impl Drop for Through {
    fn drop(&mut self) {
        if self.0 {
            std::thread::sleep(Duration::from_millis(40));
            pass_all(false);
        }
    }
}

// ── 입력 ──

/// 우리가 보낸 입력에 남기는 표시
const MARK: i64 = 0x5749_4E47;
const USER_DATA: u32 = 42;
const CLICKS: u32 = 1;
static FLAGS: AtomicU64 = AtomicU64::new(0);
static HELD: Mutex<Option<Button>> = Mutex::new(None);
/// 같은 자리를 이어 누르면 두 번 클릭이 된다
static LAST: Mutex<Option<(std::time::Instant, Point, i64)>> = Mutex::new(None);

fn post(e: Ref) -> Result<()> {
    if e.is_null() {
        bail!("입력을 만들지 못했어요");
    }
    if !ax::trusted() {
        unsafe { CFRelease(e) };
        bail!("시스템 설정 > 개인정보 보호 및 보안 > 손쉬운 사용에서 Wing을 켜 주세요.");
    }
    // SAFETY: 방금 만든 이벤트를 보내고 한 번 놓는다.
    unsafe {
        CGEventSetIntegerValueField(e, USER_DATA, MARK);
        CGEventPost(0, e);
        CFRelease(e);
    }
    Ok(())
}

pub fn cursor() -> Point {
    // SAFETY: 만든 것을 한 번 놓는다.
    unsafe {
        let e = CGEventCreate(std::ptr::null());
        if e.is_null() {
            return Point { x: 0, y: 0 };
        }
        let p = CGEventGetLocation(e);
        CFRelease(e);
        Point { x: p.x.floor() as i32, y: p.y.floor() as i32 }
    }
}

fn mouse(kind: u32, at: Point, button: u32, clicks: i64) -> Result<()> {
    unsafe {
        let e = CGEventCreateMouseEvent(std::ptr::null(), kind, CGPoint { x: at.x as f64 + 0.5, y: at.y as f64 + 0.5 }, button);
        if !e.is_null() {
            CGEventSetFlags(e, FLAGS.load(Relaxed));
            if clicks > 0 {
                CGEventSetIntegerValueField(e, CLICKS, clicks);
            }
        }
        post(e)
    }
}

/// 방금 옮겨 놓은 자리. 시스템이 알려 주는 커서 자리는 조금 늦어서 바로 누르면 어긋난다.
static PUT: Mutex<Option<(std::time::Instant, Point)>> = Mutex::new(None);

pub fn put(x: i32, y: i32) -> Result<()> {
    *PUT.lock().unwrap_or_else(|e| e.into_inner()) = Some((std::time::Instant::now(), Point { x, y }));
    let (kind, b) = match *HELD.lock().unwrap_or_else(|e| e.into_inner()) {
        None => (5, 0),
        Some(Button::Left) => (6, 0),
        Some(Button::Right) => (7, 1),
        Some(Button::Middle) => (27, 2),
    };
    mouse(kind, Point { x, y }, b, 0)
}

pub fn button(b: Button, down: bool) -> Result<()> {
    let put = PUT.lock().unwrap_or_else(|e| e.into_inner()).filter(|p| p.0.elapsed() < Duration::from_millis(400));
    let at = put.map_or_else(cursor, |p| p.1);
    let clicks = {
        let mut l = LAST.lock().unwrap_or_else(|e| e.into_inner());
        let same = l.filter(|(t, p, _)| t.elapsed() < Duration::from_millis(350) && (p.x - at.x).abs() < 4 && (p.y - at.y).abs() < 4);
        let n = same.map_or(1, |s| if down { (s.2 + 1).min(3) } else { s.2 });
        *l = Some((std::time::Instant::now(), at, n));
        n
    };
    let (kind, n) = match (b, down) {
        (Button::Left, true) => (1, 0),
        (Button::Left, false) => (2, 0),
        (Button::Right, true) => (3, 1),
        (Button::Right, false) => (4, 1),
        (Button::Middle, true) => (25, 2),
        (Button::Middle, false) => (26, 2),
    };
    *HELD.lock().unwrap_or_else(|e| e.into_inner()) = down.then_some(b);
    mouse(kind, at, n, clicks)
}

/// 한 칸. 양수면 아래(`side`면 오른쪽).
pub fn wheel(n: i32, side: bool) -> Result<()> {
    let (a, b) = if side { (0, -3 * n) } else { (-3 * n, 0) };
    post(unsafe { CGEventCreateScrollWheelEvent2(std::ptr::null(), 1, 2, a, b, 0) })
}

/// (맥의 키 번호, 조합 키면 그 표시)
fn code(vk: u16) -> Option<(u16, u64)> {
    const LETTERS: [u16; 26] = [0, 11, 8, 2, 14, 3, 5, 4, 34, 38, 40, 37, 46, 45, 31, 35, 12, 15, 1, 17, 32, 9, 13, 7, 16, 6];
    const DIGITS: [u16; 10] = [29, 18, 19, 20, 21, 23, 22, 26, 28, 25];
    const PAD: [u16; 10] = [82, 83, 84, 85, 86, 87, 88, 89, 91, 92];
    const F: [u16; 20] = [122, 120, 99, 118, 96, 97, 98, 100, 101, 109, 103, 111, 105, 107, 113, 106, 64, 79, 80, 90];
    let plain = match vk {
        0x41..=0x5A => LETTERS[(vk - 0x41) as usize],
        0x30..=0x39 => DIGITS[(vk - 0x30) as usize],
        0x60..=0x69 => PAD[(vk - 0x60) as usize],
        0x70..=0x83 => F[(vk - 0x70) as usize],
        0x10 | 0xA0 => return Some((56, 0x2_0000)),
        0xA1 => return Some((60, 0x2_0000)),
        0x11 | 0xA2 => return Some((59, 0x4_0000)),
        0xA3 => return Some((62, 0x4_0000)),
        0x12 | 0xA4 => return Some((58, 0x8_0000)),
        0xA5 => return Some((61, 0x8_0000)),
        0x5B => return Some((55, 0x10_0000)),
        0x08 => 51,
        0x09 => 48,
        0x0D => 36,
        0x1B => 53,
        0x20 => 49,
        0x21 => 116,
        0x22 => 121,
        0x23 => 119,
        0x24 => 115,
        0x25 => 123,
        0x26 => 126,
        0x27 => 124,
        0x28 => 125,
        0x2D => 114,
        0x2E => 117,
        0x14 => 57,
        0x15 => 102,
        0x6A => 67,
        0x6B => 69,
        0x6D => 78,
        0x6E => 65,
        0x6F => 75,
        0x90 => 71,
        0xAD => 74,
        0xAE => 73,
        0xAF => 72,
        0xBA => 41,
        0xBB => 24,
        0xBC => 43,
        0xBD => 27,
        0xBE => 47,
        0xBF => 44,
        0xC0 => 50,
        0xDB => 33,
        0xDC => 42,
        0xDD => 30,
        0xDE => 39,
        _ => return None,
    };
    Some((plain, 0))
}

/// (가상 키, 떼기)
pub fn keys(list: &[(u16, bool)]) -> Result<()> {
    for &(vk, up) in list {
        let (n, flag) = code(vk).ok_or_else(|| anyhow!("맥에 없는 키예요"))?;
        let now = if up { FLAGS.load(Relaxed) & !flag } else { FLAGS.load(Relaxed) | flag };
        FLAGS.store(now, Relaxed);
        // 방향키 같은 것은 기능 키 표시가 함께 온다
        let extra = if matches!(n, 114..=117 | 119 | 121 | 123..=126) { 0x80_0000 } else { 0 } | if matches!(n, 123..=126) { 0x20_0000 } else { 0 };
        unsafe {
            let e = CGEventCreateKeyboardEvent(std::ptr::null(), n, !up);
            if !e.is_null() {
                CGEventSetFlags(e, now | extra);
            }
            post(e)?;
        }
    }
    Ok(())
}

pub fn letter(c: char) -> Result<()> {
    let mut buf = [0u16; 2];
    let text = c.encode_utf16(&mut buf);
    for down in [true, false] {
        unsafe {
            let e = CGEventCreateKeyboardEvent(std::ptr::null(), 0, down);
            if !e.is_null() {
                CGEventSetFlags(e, 0);
                CGEventKeyboardSetUnicodeString(e, text.len(), text.as_ptr());
            }
            post(e)?;
        }
    }
    Ok(())
}

/// 눌린 채로 남은 조합 키와 왼쪽 단추를 뗀다.
pub fn unstick() {
    let left = FLAGS.load(Relaxed);
    for (vk, flag) in [(0x10u16, 0x2_0000u64), (0x11, 0x4_0000), (0x12, 0x8_0000), (0x5B, 0x10_0000)] {
        if left & flag != 0 {
            let _ = keys(&[(vk, true)]);
        }
    }
    let held = *HELD.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(b) = held {
        let _ = button(b, false);
    }
}

extern "C" fn on_hotkey(_: Ref, e: Ref, _: *mut c_void) -> i32 {
    let mut id = HotKeyId { signature: 0, id: 0 };
    // SAFETY: '----'에 든 'hkid'를 크기에 맞는 자리에 받는다.
    unsafe { GetEventParameter(e, 0x2D2D_2D2D, 0x686B_6964, std::ptr::null_mut(), size_of::<HotKeyId>(), std::ptr::null_mut(), (&raw mut id).cast()) };
    tell(if id.id == 2 { Event::Lens } else { Event::Hotkey });
    0
}

static TAP: AtomicUsize = AtomicUsize::new(0);

extern "C" fn on_event(_: Ref, kind: u32, e: Ref, _: *mut c_void) -> Ref {
    // 느리다고 시스템이 끄면 다시 켠다
    if kind >= 0xFFFF_FFFE {
        unsafe { CGEventTapEnable(TAP.load(Relaxed) as Ref, true) };
        return e;
    }
    // SAFETY: 시스템이 준 이벤트를 읽기만 한다. 9번은 키 번호 자리다.
    unsafe {
        if CGEventGetIntegerValueField(e, USER_DATA) != MARK {
            touched(kind == 10 && CGEventGetIntegerValueField(e, 9) == 53);
        }
    }
    e
}

/// 단축키와 사용자 입력을 지켜본다. 첫 스레드에서 불린다.
/// 사용자가 이 키를 지금 누르고 있는지.
pub fn pressed(vk: u16) -> bool {
    // SAFETY: 값만 읽는다. 1은 진짜 자판의 상태다.
    code(vk).is_some_and(|(n, _)| unsafe { CGEventSourceKeyState(1, n) })
}

/// 컴퓨터를 켤 때 함께 켤지 정하거나 알아본다.
pub fn at_login(set: Option<bool>) -> bool {
    let dir = home().join("Library/LaunchAgents");
    let file = dir.join("app.usewing.wing.plist");
    match (set, std::env::current_exe()) {
        (Some(true), Ok(me)) => {
            let me = me.display().to_string().replace('&', "&amp;").replace('<', "&lt;");
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(&file, format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict><key>Label</key><string>app.usewing.wing</string><key>ProgramArguments</key><array><string>{me}</string></array><key>RunAtLoad</key><true/></dict></plist>\n"));
        }
        (Some(_), _) => drop(std::fs::remove_file(&file)),
        _ => {}
    }
    file.exists()
}

/// 창 없이 돌 때 사용자에게 묻는다.
pub fn sure(text: &str) -> bool {
    let say = text.replace('\\', "\\\\").replace('"', "\\\"");
    output("/usr/bin/osascript", &["-e", &format!("button returned of (display dialog \"{say}\" with title \"Wing\" buttons {{\"아니요\", \"예\"}} default button \"아니요\")")]).is_some_and(|s| s.trim() == "예")
}

pub fn console() {}

pub fn watch(hotkey: Hotkey) {
    const PRESSED: EventKind = EventKind { class: 0x6B65_7962, kind: 5 };
    let mods = [(hotkey.ctrl, 0x1000), (hotkey.alt, 0x800), (hotkey.shift, 0x200)].iter().filter(|m| m.0).fold(0, |a, m| a | m.1);
    // SAFETY: 처리 함수와 상수는 앱이 끝날 때까지 산다.
    unsafe {
        let (mut a, mut b) = (std::ptr::null(), std::ptr::null());
        let to = GetApplicationEventTarget();
        InstallEventHandler(to, on_hotkey, 1, &PRESSED, std::ptr::null_mut(), &mut a);
        let mut l = std::ptr::null();
        if hotkey.vk != 0 {
            RegisterEventHotKey(37, 0x800 | 0x200, HotKeyId { signature: MARK as u32, id: 2 }, to, 0, &mut l);
        }
        let ok = hotkey.vk == 0 || code(hotkey.vk).is_some_and(|(n, _)| RegisterEventHotKey(n as u32, mods, HotKeyId { signature: MARK as u32, id: 1 }, to, 0, &mut b) == 0);
        if !ok {
            tell(Event::HotkeyTaken);
        }
    }
    std::thread::spawn(|| loop {
        // 누르기, 움직이기, 끌기, 자판, 휠
        const MASK: u64 = 1 << 1 | 1 << 3 | 1 << 5 | 1 << 6 | 1 << 7 | 1 << 10 | 1 << 22 | 1 << 25;
        // SAFETY: 이 스레드의 고리에 붙이고 계속 돈다.
        unsafe {
            let t = CGEventTapCreate(1, 0, 1, MASK, on_event, std::ptr::null_mut());
            if !t.is_null() {
                TAP.store(t as usize, Relaxed);
                let s = CFMachPortCreateRunLoopSource(std::ptr::null(), t, 0);
                CFRunLoopAddSource(CFRunLoopGetCurrent(), s, kCFRunLoopCommonModes);
                CGEventTapEnable(t, true);
                CFRunLoopRun();
            }
        }
        // 허락하기 전에는 만들어지지 않는다
        std::thread::sleep(Duration::from_secs(3));
    });
}

// ── 앱 ──

/// 모델 파일을 고르는 창. 따로 만든 스레드에서 부른다.
pub fn pick() -> Option<PathBuf> {
    output("/usr/bin/osascript", &["-e", "POSIX path of (choose file with prompt \"모델 파일 고르기 (.gguf)\")"]).filter(|s| !s.is_empty()).map(PathBuf::from)
}

/// Finder에 보이는 이름. 한국어 맥이면 한국어 이름이 나온다.
fn label(p: &str) -> String {
    unsafe {
        let m: Retained<AnyObject> = msg_send![class!(NSFileManager), defaultManager];
        let s: Retained<NSString> = msg_send![&*m, displayNameAtPath: &*NSString::from_str(p)];
        s.to_string().trim_end_matches(".app").to_string()
    }
}

pub fn find_app(name: &str) -> Option<(String, String)> {
    let mut dirs: Vec<PathBuf> = ["/Applications", "/Applications/Utilities", "/System/Applications", "/System/Applications/Utilities"].map(PathBuf::from).into();
    dirs.push(home().join("Applications"));
    dirs.iter()
        .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "app"))
        .filter_map(|p| {
            let at = p.to_string_lossy().into_owned();
            let shown = label(&at);
            let score = [shown.as_str(), p.file_stem()?.to_str()?].iter().filter_map(|n| unix::close(n, name)).min()?;
            Some((score, at, shown))
        })
        .min_by_key(|f| f.0)
        .map(|(_, p, n)| (p, n))
}

pub fn shell(what: &str) -> Result<()> {
    if !Command::new("/usr/bin/open").arg(what).stdin(Stdio::null()).status().context("open")?.success() {
        bail!("열지 못했어요: {what}");
    }
    Ok(())
}

/// 이름으로 찾지 못했을 때 아는 앱.
pub fn known(name: &str) -> Option<&'static str> {
    Some(match name {
        "탐색기" | "파일 탐색기" | "파인더" | "finder" | "files" | "file explorer" => "/System/Library/CoreServices/Finder.app",
        "메모장" | "텍스트 편집기" | "notepad" | "text editor" => "/System/Applications/TextEdit.app",
        "계산기" | "calc" => "/System/Applications/Calculator.app",
        "메모" => "/System/Applications/Notes.app",
        "사파리" | "브라우저" | "browser" => "/Applications/Safari.app",
        "설정" | "시스템 설정" | "settings" => "/System/Applications/System Settings.app",
        "터미널" => "/System/Applications/Utilities/Terminal.app",
        _ => return None,
    })
}

pub fn sharp() {}
