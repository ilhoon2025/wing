//! 맥 앱의 단추와 입력칸 (손쉬운 사용 API).
use super::{CGPoint, CGRect};
use crate::screen::Rect;
use crate::uia::{Element, Spot, Touch};
use core_foundation::array::CFArray;
use core_foundation::base::{CFType, CFTypeID, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::number::CFNumber;
use core_foundation::string::CFString;
use std::ffi::c_void;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

type Ref = *const c_void;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(o: Ref) -> bool;
    fn AXUIElementCreateApplication(pid: i32) -> Ref;
    fn AXUIElementCopyAttributeValue(e: Ref, name: Ref, out: *mut Ref) -> i32;
    fn AXUIElementSetAttributeValue(e: Ref, name: Ref, v: Ref) -> i32;
    fn AXUIElementCopyElementAtPosition(e: Ref, x: f32, y: f32, out: *mut Ref) -> i32;
    fn AXUIElementPerformAction(e: Ref, name: Ref) -> i32;
    fn AXUIElementSetMessagingTimeout(e: Ref, seconds: f32) -> i32;
    fn AXUIElementGetTypeID() -> CFTypeID;
    fn AXValueGetValue(v: Ref, kind: u32, out: *mut c_void) -> bool;
}

pub fn trusted() -> bool {
    unsafe { AXIsProcessTrusted() }
}

/// 처음 한 번 허락을 부탁하는 창을 띄운다.
pub fn ask() {
    let o = CFDictionary::from_CFType_pairs(&[(CFString::from_static_string("AXTrustedCheckOptionPrompt"), CFBoolean::true_value())]);
    unsafe { AXIsProcessTrustedWithOptions(o.as_CFTypeRef()) };
}

fn app(pid: i32) -> Option<CFType> {
    // SAFETY: Create로 받은 것은 CFType이 놓아준다.
    unsafe {
        let e = AXUIElementCreateApplication(pid);
        if e.is_null() {
            return None;
        }
        AXUIElementSetMessagingTimeout(e, 0.4);
        Some(CFType::wrap_under_create_rule(e))
    }
}

fn get(e: &CFType, name: &'static str) -> Option<CFType> {
    let mut out = std::ptr::null();
    // SAFETY: 성공했을 때만 Copy로 받은 것을 감싼다.
    unsafe {
        let r = AXUIElementCopyAttributeValue(e.as_CFTypeRef(), CFString::from_static_string(name).as_CFTypeRef(), &mut out);
        (r == 0 && !out.is_null()).then(|| CFType::wrap_under_create_rule(out))
    }
}

fn element(v: CFType) -> Option<CFType> {
    (v.type_of() == unsafe { AXUIElementGetTypeID() }).then_some(v)
}

fn text(e: &CFType, name: &'static str) -> String {
    let s = get(e, name).and_then(|v| v.downcast::<CFString>()).map(|s| s.to_string()).unwrap_or_default();
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect()
}

fn kids(e: &CFType, name: &'static str) -> Vec<CFType> {
    let Some(v) = get(e, name).filter(|v| v.instance_of::<CFArray>()) else { return vec![] };
    // SAFETY: 배열인 것을 확인했고 배열이 사는 동안 하나씩 붙잡아 둔다.
    let l: CFArray<CFType> = unsafe { CFArray::wrap_under_get_rule(v.as_CFTypeRef() as _) };
    l.iter().map(|c| c.clone()).filter_map(element).collect()
}

fn area(e: &CFType) -> Option<Rect> {
    let (p, s) = (get(e, "AXPosition")?, get(e, "AXSize")?);
    let (mut at, mut size) = (CGPoint::default(), CGPoint::default());
    // SAFETY: 1은 점, 2는 크기. 둘 다 f64 두 개다. 자료형이 다르면 false가 온다.
    unsafe {
        if !AXValueGetValue(p.as_CFTypeRef(), 1, &mut at as *mut _ as _) || !AXValueGetValue(s.as_CFTypeRef(), 2, &mut size as *mut _ as _) {
            return None;
        }
    }
    Some(CGRect { o: at, w: size.x, h: size.y }.into())
}

fn label(e: &CFType) -> String {
    for n in ["AXTitle", "AXDescription", "AXPlaceholderValue", "AXHelp"] {
        let t = text(e, n);
        if !t.is_empty() {
            return t;
        }
    }
    kids(e, "AXChildren").iter().take(4).map(|k| [text(k, "AXTitle"), text(k, "AXValue")].concat()).find(|t| !t.is_empty()).unwrap_or_default()
}

fn secret(e: &CFType) -> bool {
    text(e, "AXSubrole") == "AXSecureTextField"
}

fn spot(e: &CFType) -> Spot {
    Spot { name: label(e), password: secret(e) }
}

fn kind(role: &str) -> Option<&'static str> {
    Some(match role {
        "AXButton" | "AXMenuButton" | "AXDisclosureTriangle" => "button",
        "AXTextField" | "AXTextArea" | "AXSearchField" => "edit",
        "AXLink" => "link",
        "AXTab" => "tab",
        "AXMenuItem" | "AXMenuBarItem" => "menu",
        "AXRow" | "AXCell" | "AXImage" => "item",
        "AXCheckBox" | "AXSwitch" => "check",
        "AXRadioButton" => "radio",
        "AXPopUpButton" | "AXComboBox" => "combo",
        "AXSlider" | "AXIncrementor" => "slider",
        "AXStaticText" | "AXHeading" => "text",
        _ => return None,
    })
}

/// 앱 안의 것 하나를 붙잡아 둔 손잡이.
#[derive(Clone, Debug, Default)]
pub struct Grip(Option<CFType>);

// SAFETY: AXUIElement는 바뀌지 않는 표시일 뿐이고, 붙잡고 놓는 일은 어느 스레드에서 해도 된다.
unsafe impl Send for Grip {}
// SAFETY: 위와 같다.
unsafe impl Sync for Grip {}

fn yes(e: &CFType, name: &'static str) -> Option<bool> {
    get(e, name)?.downcast::<CFBoolean>().map(bool::from)
}

fn put(e: &CFType, name: &'static str, v: &CFType) -> bool {
    // SAFETY: 살아 있는 요소와 값을 상수 이름으로 넘긴다.
    unsafe { AXUIElementSetAttributeValue(e.as_CFTypeRef(), CFString::from_static_string(name).as_CFTypeRef(), v.as_CFTypeRef()) == 0 }
}

fn press(e: &CFType) -> bool {
    // SAFETY: 살아 있는 요소에 상수 이름으로 부탁한다.
    unsafe { AXUIElementPerformAction(e.as_CFTypeRef(), CFString::from_static_string("AXPress").as_CFTypeRef()) == 0 }
}

fn flag(on: bool) -> CFType {
    if on { CFBoolean::true_value() } else { CFBoolean::false_value() }.as_CFType()
}

fn reach(e: &CFType, what: &Touch) -> bool {
    match what {
        Touch::Press if kind(&text(e, "AXRole")) == Some("edit") => put(e, "AXFocused", &flag(true)),
        Touch::Press | Touch::Toggle => press(e),
        Touch::Select => put(e, "AXSelected", &flag(true)) || press(e),
        Touch::Expand(open) => put(e, "AXExpanded", &flag(*open)) || press(e),
        Touch::Focus => put(e, "AXFocused", &flag(true)),
    }
}

/// 마우스를 움직이지 않고 누르거나 쓴다. 앱이 그 방법을 모르면 false.
pub fn touch(g: &Grip, what: &Touch) -> bool {
    if g.0.is_none() {
        return false;
    }
    let (g, what) = (g.clone(), what.clone());
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let g = g;
        let _ = tx.send(g.0.as_ref().is_some_and(|e| reach(e, &what)));
    });
    // 답이 늦는 것은 누른 일로 창이 떠서 앱이 바쁜 것이다
    !matches!(rx.recv_timeout(Duration::from_millis(900)), Ok(false))
}

/// 창을 내리거나 키우거나 닫는다.
pub fn change((pid, title, at, _): Look, what: &str) -> bool {
    let Some(w) = app(pid).and_then(|a| window(&a, &title, at)) else { return false };
    let button = |n| get(&w, n).and_then(element).is_some_and(|b| press(&b));
    match what {
        "minimize" => put(&w, "AXMinimized", &flag(true)),
        "restore" => put(&w, "AXMinimized", &flag(false)),
        "maximize" => button("AXZoomButton"),
        "close" => button("AXCloseButton"),
        _ => false,
    }
}

fn words(e: &CFType, max: usize, depth: u32, end: Instant, out: &mut String) {
    if out.len() >= max || depth > 60 || Instant::now() >= end || secret(e) {
        return;
    }
    if matches!(text(e, "AXRole").as_str(), "AXStaticText" | "AXTextArea")
        && let Some(t) = get(e, "AXValue").and_then(|v| v.downcast::<CFString>())
    {
        out.push_str(&t.to_string());
        out.push('\n');
        return;
    }
    for k in kids(e, "AXChildren") {
        words(&k, max, depth + 1, end, out);
    }
}

/// 창 안의 글 전부. 화면 밖으로 밀려난 것까지 읽는다.
pub fn page((pid, title, at, max): Look) -> String {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut out = String::new();
        if let Some(w) = app(pid).and_then(|a| window(&a, &title, at)) {
            words(&w, max, 0, Instant::now() + Duration::from_millis(3500), &mut out);
        }
        let _ = tx.send(out);
    });
    rx.recv_timeout(Duration::from_secs(4)).unwrap_or_default()
}

fn window(app: &CFType, title: &str, at: Rect) -> Option<CFType> {
    let all = kids(app, "AXWindows");
    let same = |w: &&CFType| area(w).is_some_and(|a| (a.x - at.x).abs() < 4 && (a.y - at.y).abs() < 4);
    all.iter().find(same).or_else(|| all.iter().find(|w| !title.is_empty() && text(w, "AXTitle") == title)).or(all.first()).cloned()
}

/// `count`는 지금까지 찾은 (누를 것, 글)의 수
fn walk(e: &CFType, all: Rect, max: usize, depth: u32, end: Instant, count: &mut (usize, usize), out: &mut Vec<Element>) {
    if count.0 >= max || depth > 60 || Instant::now() >= end {
        return;
    }
    if let Some(kind) = kind(&text(e, "AXRole"))
        && (kind != "text" || count.1 < max)
        && let Some(a) = area(e)
        && a.w > 3
        && a.h > 3
        && crate::glass::cross(a, all).is_some()
        && yes(e, "AXEnabled").unwrap_or(true)
    {
        let name = if kind == "text" { text(e, "AXValue") } else { label(e) };
        if !name.is_empty() || kind == "edit" {
            if kind == "text" { count.1 += 1 } else { count.0 += 1 }
            let password = secret(e);
            let value = if password || !matches!(kind, "edit" | "combo" | "slider") { String::new() } else { text(e, "AXValue") };
            let on = || get(e, "AXValue").and_then(|v| v.downcast::<CFNumber>()).and_then(|n| n.to_i64()).unwrap_or(0) != 0;
            let state = match kind {
                "check" => if on() { "on" } else { "off" },
                "radio" | "tab" if on() => "selected",
                "item" if yes(e, "AXSelected") == Some(true) => "selected",
                "menu" | "combo" | "item" | "button" => match yes(e, "AXExpanded") {
                    Some(true) => "open",
                    Some(false) => "closed",
                    None => "",
                },
                _ => "",
            };
            let focus = kind != "text" && yes(e, "AXFocused") == Some(true);
            out.push(Element { kind, name, area: a, value, state, focus, password, grip: Grip(Some(e.clone())) });
        }
    }
    for k in kids(e, "AXChildren") {
        walk(&k, all, max, depth + 1, end, count, out);
    }
}

type Look = (i32, String, Rect, usize);

/// 여러 창의 단추를 동시에 읽는다. 제때 읽은 데까지만 돌려준다.
pub fn elements(windows: Vec<Option<Look>>, wait: Duration) -> Vec<Vec<Element>> {
    let (tx, rx) = channel();
    let n = windows.len();
    for (i, w) in windows.into_iter().enumerate() {
        let Some((pid, title, at, max)) = w else { continue };
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut out = vec![];
            let end = Instant::now() + wait.mul_f32(0.8);
            if let Some(w) = app(pid).and_then(|a| window(&a, &title, at)) {
                walk(&w, at, max, 0, end, &mut (0, 0), &mut out);
            }
            let _ = tx.send((i, out));
        });
    }
    drop(tx);
    let mut out = vec![Vec::new(); n];
    let end = Instant::now() + wait;
    while let Ok((i, found)) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
        out[i] = found;
    }
    out
}

fn soon(f: impl FnOnce() -> Option<Spot> + Send + 'static) -> Option<Spot> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(Duration::from_millis(500)).ok()?
}

pub fn at(pid: i32, x: i32, y: i32) -> Option<Spot> {
    soon(move || {
        let a = app(pid)?;
        let mut out = std::ptr::null();
        // SAFETY: 성공했을 때만 Copy로 받은 것을 감싼다.
        let e = unsafe { (AXUIElementCopyElementAtPosition(a.as_CFTypeRef(), x as f32, y as f32, &mut out) == 0 && !out.is_null()).then(|| CFType::wrap_under_create_rule(out)) }?;
        Some(spot(&e))
    })
}

pub fn focused(pid: i32) -> Option<Spot> {
    soon(move || get(&app(pid)?, "AXFocusedUIElement").and_then(element).map(|e| spot(&e)))
}

/// 앱을 앞으로 부르고 그 창을 맨 위로 올린다.
pub fn raise(pid: i32, title: &str) {
    let Some(a) = app(pid) else { return };
    // SAFETY: 살아 있는 요소에 상수 이름으로 부탁한다.
    unsafe {
        AXUIElementSetAttributeValue(a.as_CFTypeRef(), CFString::from_static_string("AXFrontmost").as_CFTypeRef(), CFBoolean::true_value().as_CFTypeRef());
        if !title.is_empty()
            && let Some(w) = kids(&a, "AXWindows").iter().find(|w| text(w, "AXTitle") == title)
        {
            AXUIElementPerformAction(w.as_CFTypeRef(), CFString::from_static_string("AXRaise").as_CFTypeRef());
        }
    }
}
