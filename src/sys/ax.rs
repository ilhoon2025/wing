//! 맥 앱의 단추와 입력칸 (손쉬운 사용 API).
use super::{CGPoint, CGRect};
use crate::screen::Rect;
use crate::uia::{Element, Spot};
use core_foundation::array::CFArray;
use core_foundation::base::{CFType, CFTypeID, TCFType};
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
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
        "AXButton" | "AXMenuButton" | "AXDisclosureTriangle" => "단추",
        "AXTextField" | "AXTextArea" | "AXSearchField" => "입력칸",
        "AXLink" => "링크",
        "AXTab" => "탭",
        "AXMenuItem" | "AXMenuBarItem" | "AXRow" | "AXCell" | "AXImage" => "항목",
        "AXCheckBox" | "AXSwitch" => "체크",
        "AXRadioButton" | "AXPopUpButton" | "AXComboBox" => "선택",
        "AXSlider" | "AXIncrementor" => "조절",
        _ => return None,
    })
}

fn window(app: &CFType, title: &str, at: Rect) -> Option<CFType> {
    let all = kids(app, "AXWindows");
    let same = |w: &&CFType| area(w).is_some_and(|a| (a.x - at.x).abs() < 4 && (a.y - at.y).abs() < 4);
    all.iter().find(same).or_else(|| all.iter().find(|w| !title.is_empty() && text(w, "AXTitle") == title)).or(all.first()).cloned()
}

fn walk(e: &CFType, all: Rect, max: usize, depth: u32, end: Instant, out: &mut Vec<Element>) {
    if out.len() >= max || depth > 60 || Instant::now() >= end {
        return;
    }
    if let Some(kind) = kind(&text(e, "AXRole"))
        && let Some(a) = area(e)
        && a.w > 3
        && a.h > 3
        && crate::glass::cross(a, all).is_some()
        && get(e, "AXEnabled").and_then(|v| v.downcast::<CFBoolean>()).is_none_or(bool::from)
    {
        let name = label(e);
        if !name.is_empty() || kind == "입력칸" {
            out.push(Element { kind, name, area: a });
        }
    }
    for k in kids(e, "AXChildren") {
        walk(&k, all, max, depth + 1, end, out);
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
                walk(&w, at, max, 0, end, &mut out);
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
