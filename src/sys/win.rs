//! 윈도우에서만 되는 일을 모두 여기에 둔다.
#![allow(non_upper_case_globals)]
use crate::audio::TALKING;
use crate::config::Hotkey;
use crate::glass::cross;
use crate::input::{Button, Event, tell, touched};
use crate::screen::{Point, Rect};
use crate::uia::{Element, Spot, Touch, Window};
use anyhow::{Context as _, Result, bail};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
use windows::Foundation::TypedEventHandler;
use windows::Media::Core::MediaSource;
use windows::Media::Playback::MediaPlayer;
use windows::Media::SpeechSynthesis::SpeechSynthesizer;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::Credentials::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, BSTR, HSTRING, Interface, PWSTR, w};
use crate::local::File;

/// AI에게 알려 주는 기기 이름과 이 기기만의 요령
pub const DEVICE: &str = "윈도우 PC";
pub const KIND: &str = "Windows PC";
pub const HINTS: &str = "Windows: the win key opens the start search, ctrl+l the address bar, ctrl+f find, alt+tab switches windows. Saving and opening files goes fastest by typing the full path into the file dialog.";
pub const NO_APP: &str = "Press the win key and type its name to search";
/// 단축키의 으뜸 키와 자주 쓰는 것들
pub const MAIN: &str = "ctrl";
pub const ALL: &str = "ctrl+a";
pub const PASTE: &str = "ctrl+v";
pub const BACK: &str = "alt+left";
pub const SYSTEM: &str = "윈도우";
pub const MODS: [&str; 3] = ["Ctrl", "Alt", "Shift"];
pub const ENGINE_EXE: &str = "llama-server.exe";
/// 일하는 동안 지나간 장면을 모은다
pub const FILM: bool = true;
/// 바 뒤의 화면을 받아 와 유리로 그릴 수 있다

const NO_WINDOW: u32 = 0x0800_0000;
static BAR: AtomicIsize = AtomicIsize::new(0);

pub fn home() -> PathBuf {
    std::env::var_os("USERPROFILE").unwrap_or_default().into()
}

pub fn config_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Wing")
}

pub fn data_dir() -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("Wing")
}

/// 뒤에서 도는 프로그램의 검은 창이 뜨지 않게 한다.
pub fn quiet(c: &mut Command) -> &mut Command {
    c.creation_flags(NO_WINDOW)
}

pub fn free(at: &Path) -> Result<u64> {
    let mut free = 0;
    unsafe { windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(&HSTRING::from(at.as_os_str()), Some(&mut free), None, None)? };
    Ok(free)
}

pub fn unpack(file: &Path, to: &Path) -> Result<()> {
    let tar = PathBuf::from(std::env::var_os("WINDIR").unwrap_or("C:\\Windows".into())).join(r"System32\tar.exe");
    if !quiet(&mut Command::new(tar)).arg("-xf").arg(file).arg("-C").arg(to).status()?.success() {
        bail!("tar");
    }
    Ok(())
}

pub fn locale() -> String {
    let mut buf = [0u16; 85];
    let n = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut buf) };
    String::from_utf16_lossy(&buf[..n.max(1) as usize - 1])
}

pub fn font() -> Option<(Vec<u8>, u32)> {
    let windir = std::env::var("WINDIR").unwrap_or(r"C:\Windows".into());
    Some((std::fs::read(format!(r"{windir}\Fonts\malgun.ttf")).ok()?, 0))
}

/// 애니메이션을 꺼 둔 사람인지.
pub fn calm() -> bool {
    let mut on = BOOL(1);
    let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as _), Default::default()) };
    ok.is_ok() && !on.as_bool()
}

/// 배율과 상관없이 실제 픽셀로 다룬다.
pub fn sharp() {
    let _ = unsafe { windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

/// 이미 켜져 있으면 그 창을 앞으로 부르고 true.
pub fn single() -> bool {
    unsafe {
        let m = CreateMutexW(None, false, w!("Wing-single"));
        if windows::Win32::Foundation::GetLastError() != windows::Win32::Foundation::ERROR_ALREADY_EXISTS {
            std::mem::forget(m);
            return false;
        }
        if let Ok(h) = FindWindowW(None, &HSTRING::from(crate::app::TITLE)) {
            let _ = ShowWindow(h, SW_SHOW);
            let _ = SetForegroundWindow(h);
        }
        true
    }
}

pub fn attach(cc: &eframe::CreationContext<'_>) {
    if let Ok(h) = cc.window_handle()
        && let RawWindowHandle::Win32(h) = h.as_raw()
    {
        BAR.store(h.hwnd.get(), Relaxed);
        plain(bar());
    }
}

fn bar() -> HWND {
    HWND(BAR.load(Relaxed) as _)
}

pub fn visible() -> bool {
    unsafe { IsWindowVisible(bar()) }.as_bool()
}

pub fn is_front() -> bool {
    unsafe { GetForegroundWindow() == bar() }
}

pub fn show(activate: bool) {
    unsafe {
        let _ = ShowWindow(bar(), if activate { SW_SHOW } else { SW_SHOWNOACTIVATE });
        if activate {
            let _ = SetForegroundWindow(bar());
        }
    }
}

pub fn hide() {
    let _ = unsafe { ShowWindow(bar(), SW_HIDE) };
}

pub fn place_of_bar() -> Option<Rect> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(bar(), &mut r) }.ok()?;
    Some(r.into())
}

pub fn monitor_of_bar() -> HMONITOR {
    unsafe { MonitorFromWindow(bar(), MONITOR_DEFAULTTONEAREST) }
}

/// 창 크기는 그대로 두고 보이는 자리만 남긴다. 나머지 자리는 뒤에 있는 앱이 눌린다.
pub fn clip([l, t, r, b]: [i32; 4]) {
    unsafe {
        SetWindowRgn(bar(), Some(CreateRectRgn(l, t, r, b)), true);
    }
}

/// 화면 좌표의 한 칸이 egui의 몇 점인지. 화면 좌표는 실제 픽셀이다.
pub fn unit(scale: f32) -> f32 {
    scale
}

/// 윈도우 11이 창 둘레에 긋는 얇은 선을 없앤다.
fn plain(h: HWND) {
    use windows::Win32::Graphics::Dwm::{DWMWA_BORDER_COLOR, DwmSetWindowAttribute};
    const NONE: u32 = 0xFFFF_FFFE;
    unsafe {
        let _ = DwmSetWindowAttribute(h, DWMWA_BORDER_COLOR, &NONE as *const u32 as _, 4);
    }
}

pub fn no_border(title: &str) {
    if let Ok(h) = unsafe { FindWindowW(None, &HSTRING::from(title)) } {
        plain(h);
    }
}

/// 제목줄 없는 창의 모서리를 윈도우 11 방식으로 둥글리고 선을 없앤다.
pub fn round(title: &str) {
    use windows::Win32::Graphics::Dwm::{DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute};
    if let Ok(h) = unsafe { FindWindowW(None, &HSTRING::from(title)) } {
        plain(h);
        unsafe {
            let _ = DwmSetWindowAttribute(h, DWMWA_WINDOW_CORNER_PREFERENCE, &DWMWCP_ROUND as *const _ as _, 4);
        }
    }
}

impl From<RECT> for Rect {
    fn from(r: RECT) -> Self {
        Self { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top }
    }
}

/// 주 모니터가 항상 맨 앞이다.
pub fn monitors() -> Vec<Rect> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        // SAFETY: out은 아래 호출이 넘긴 Vec이고 호출 동안만 쓰인다.
        unsafe {
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(m, &mut info).as_bool() {
                (*(out.0 as *mut Vec<Rect>)).push(info.rcMonitor.into());
            }
        }
        true.into()
    }
    let mut list: Vec<Rect> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut list as *mut _ as isize));
    }
    list.sort_by_key(|r| (r.x != 0 || r.y != 0, r.x, r.y));
    list
}

/// `area`를 `w`×`h` 크기의 BGRA로 찍는다.
pub fn grab(area: Rect, w: i32, h: i32) -> Result<Vec<u8>> {
    let mut bgra = vec![0u8; (w * h * 4) as usize];
    // SAFETY: 만든 GDI 객체는 모든 경로에서 풀고, 버퍼 크기는 헤더와 같다.
    let ok = unsafe {
        let screen = GetDC(None);
        let mem = CreateCompatibleDC(Some(screen));
        let bmp = CreateCompatibleBitmap(screen, w, h);
        let old = SelectObject(mem, bmp.into());
        SetStretchBltMode(mem, HALFTONE);
        let _ = SetBrushOrgEx(mem, 0, 0, None);
        let drawn = StretchBlt(mem, 0, 0, w, h, Some(screen), area.x, area.y, area.w, area.h, SRCCOPY).as_bool();
        SelectObject(mem, old);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() },
            ..Default::default()
        };
        let lines = GetDIBits(mem, bmp, 0, h as u32, Some(bgra.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, screen);
        drawn && lines == h
    };
    if !ok {
        bail!("화면을 찍지 못했어요 (잠금 화면이거나 관리자 확인 창이 떠 있을 수 있어요)");
    }
    Ok(bgra)
}

enum Ask {
    At(POINT, Sender<Spot>),
    Focus(Sender<Spot>),
}

static WORKER: LazyLock<Mutex<Sender<Ask>>> = LazyLock::new(|| Mutex::new(start()));

fn start() -> Sender<Ask> {
    let (tx, rx) = channel();
    std::thread::spawn(move || work(rx));
    tx
}

fn ask<T: Send + 'static>(make: impl FnOnce(Sender<T>) -> Ask, wait: u64) -> Option<T> {
    let (tx, rx) = channel();
    let mut worker = WORKER.lock().unwrap_or_else(|e| e.into_inner());
    worker.send(make(tx)).ok()?;
    match rx.recv_timeout(Duration::from_millis(wait)) {
        Ok(v) => Some(v),
        Err(_) => {
            // 앱이 답하지 않으면 그 스레드는 버리고 새로 시작한다
            *worker = start();
            None
        }
    }
}

/// 여러 창의 단추를 동시에 읽는다. (창, 최대 개수) 순서대로 돌려주고, 제때 답하지 않은 창은 비운다.
pub fn elements(windows: &[(isize, usize)], wait: Duration) -> Vec<Vec<Element>> {
    let (tx, rx) = channel();
    for (i, &(hwnd, max)) in windows.iter().enumerate() {
        let tx = tx.clone();
        std::thread::spawn(move || {
            // SAFETY: COM을 이 스레드에서 초기화하고 객체도 여기서만 쓴다.
            let found = unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER).and_then(|uia| list(&uia, HWND(hwnd as _), max))
            };
            let _ = tx.send((i, found.unwrap_or_default()));
        });
    }
    drop(tx);
    let mut out = vec![Vec::new(); windows.len()];
    let end = Instant::now() + wait;
    while let Ok((i, found)) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
        out[i] = found;
    }
    out
}

/// 그 자리에 실제로 보이는 창. 다른 창에 가린 단추를 걸러낸다.
pub fn window_at(x: i32, y: i32) -> isize {
    unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT).0 as isize }
}

/// 창의 자리. 최소화되어 있으면 None.
pub fn place(hwnd: isize) -> Option<Rect> {
    let h = HWND(hwnd as _);
    let mut r = Default::default();
    unsafe {
        if IsIconic(h).as_bool() || GetWindowRect(h, &mut r).is_err() {
            return None;
        }
    }
    Some(r.into())
}

pub fn at(x: i32, y: i32) -> Option<Spot> {
    ask(|tx| Ask::At(POINT { x, y }, tx), 500)
}

pub fn focused() -> Option<Spot> {
    ask(Ask::Focus, 500)
}

fn work(rx: Receiver<Ask>) {
    // SAFETY: COM을 이 스레드에서 초기화하고 객체도 이 스레드에서만 쓴다.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let Ok(uia) = CoCreateInstance::<_, IUIAutomation>(&CUIAutomation, None, CLSCTX_INPROC_SERVER) else { return };
        while let Ok(job) = rx.recv() {
            match job {
                Ask::At(p, tx) => {
                    let _ = tx.send(uia.ElementFromPoint(p).map(|e| spot(&e)).unwrap_or_default());
                }
                Ask::Focus(tx) => {
                    let _ = tx.send(uia.GetFocusedElement().map(|e| spot(&e)).unwrap_or_default());
                }
            }
        }
    }
}

unsafe fn spot(e: &IUIAutomationElement) -> Spot {
    unsafe { Spot { name: e.CurrentName().map(|n| String::from_utf16_lossy(&n)).unwrap_or_default(), password: e.CurrentIsPassword().is_ok_and(|b| b.as_bool()) } }
}

const KINDS: [UIA_CONTROLTYPE_ID; 13] = [
    UIA_SplitButtonControlTypeId, UIA_EditControlTypeId, UIA_HyperlinkControlTypeId, UIA_MenuItemControlTypeId, UIA_TabItemControlTypeId, UIA_ListItemControlTypeId, UIA_TreeItemControlTypeId,
    UIA_DataItemControlTypeId, UIA_CheckBoxControlTypeId, UIA_RadioButtonControlTypeId, UIA_ComboBoxControlTypeId, UIA_SliderControlTypeId, UIA_TextControlTypeId,
];

/// 앱 안의 것 하나를 붙잡아 둔 손잡이.
#[derive(Clone, Debug, Default)]
pub struct Grip(Option<IUIAutomationElement>);

// SAFETY: 이 객체는 MTA에서 만들었고, 쓸 때도 MTA에 들어간 스레드에서만 부른다.
unsafe impl Send for Grip {}
// SAFETY: 위와 같다. MTA 객체는 여러 스레드에서 함께 불러도 된다.
unsafe impl Sync for Grip {}

/// 마우스를 움직이지 않고 누르거나 쓴다. 앱이 그 방법을 모르면 false.
pub fn touch(g: &Grip, what: &Touch) -> bool {
    if g.0.is_none() {
        return false;
    }
    let (g, what) = (g.clone(), what.clone());
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        // SAFETY: COM을 이 스레드에서 초기화한 뒤에만 부른다.
        let r = unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let g = g;
            g.0.as_ref().is_some_and(|e| reach(e, &what).is_ok())
        };
        let _ = tx.send(r);
    });
    // 누르자마자 창이 뜨면 앱이 그 창이 닫힐 때까지 답하지 않는다. 이미 눌린 것이다
    !matches!(rx.recv_timeout(Duration::from_millis(900)), Ok(false))
}

unsafe fn reach(e: &IUIAutomationElement, what: &Touch) -> windows::core::Result<()> {
    unsafe {
        let select = || e.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId).and_then(|p| p.Select());
        let toggle = || e.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId).and_then(|p| p.Toggle());
        let unfold = |open: bool| e.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId).and_then(|p| if open { p.Expand() } else { p.Collapse() });
        match what {
            Touch::Press if e.CurrentControlType()? == UIA_EditControlTypeId => e.SetFocus(),
            Touch::Press => e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId).and_then(|p| p.Invoke()).or_else(|_| toggle()).or_else(|_| select()).or_else(|_| {
                let p = e.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)?;
                if p.CurrentExpandCollapseState()? == ExpandCollapseState_Expanded { p.Collapse() } else { p.Expand() }
            }),
            Touch::Toggle => toggle(),
            Touch::Select => select(),
            Touch::Expand(open) => unfold(*open),
            Touch::Focus => e.SetFocus(),
        }
    }
}

/// 창 안의 글 전부. 화면 밖으로 밀려난 것까지 읽는다.
pub fn page(hwnd: isize, max: usize) -> String {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        // SAFETY: COM을 이 스레드에서 초기화하고 객체도 여기서만 쓴다.
        let t = unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            read_page(HWND(hwnd as _), max)
        };
        let _ = tx.send(t.unwrap_or_default());
    });
    rx.recv_timeout(Duration::from_secs(4)).unwrap_or_default()
}

unsafe fn read_page(h: HWND, max: usize) -> windows::core::Result<String> {
    unsafe {
        let uia: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER)?;
        let root = uia.ElementFromHandle(h)?;
        let doc = uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_DocumentControlTypeId.0))?;
        let seen = uia.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))?;
        for e in [root.FindFirst(TreeScope_Descendants, &uia.CreateAndCondition(&doc, &seen)?), uia.GetFocusedElement()].into_iter().flatten() {
            if let Ok(p) = e.GetCurrentPatternAs::<IUIAutomationTextPattern>(UIA_TextPatternId) {
                let t = p.DocumentRange()?.GetText(max as i32)?;
                if t.len() > 1 && !e.CurrentIsPassword()?.as_bool() {
                    return Ok(String::from_utf16_lossy(&t));
                }
            }
        }
        Ok(String::new())
    }
}

unsafe fn list(uia: &IUIAutomation, window: HWND, max: usize) -> windows::core::Result<Vec<Element>> {
    unsafe {
        let cache = uia.CreateCacheRequest()?;
        for p in [
            UIA_NamePropertyId, UIA_ControlTypePropertyId, UIA_BoundingRectanglePropertyId, UIA_IsOffscreenPropertyId, UIA_IsEnabledPropertyId, UIA_HasKeyboardFocusPropertyId, UIA_IsPasswordPropertyId,
            UIA_HelpTextPropertyId, UIA_ValueValuePropertyId, UIA_ToggleToggleStatePropertyId, UIA_ExpandCollapseExpandCollapseStatePropertyId, UIA_SelectionItemIsSelectedPropertyId,
        ] {
            cache.AddProperty(p)?;
        }
        // 쓸모 있는 종류만 앱 쪽에서 골라 보내게 한다. 다 받아서 거르면 웹 페이지에서 몇 배 느리다.
        let mut want = uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_ButtonControlTypeId.0))?;
        for kind in KINDS {
            want = uia.CreateOrCondition(&want, &uia.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(kind.0))?)?;
        }
        let seen = uia.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))?;
        let all = uia.ElementFromHandle(window)?.FindAllBuildCache(TreeScope_Descendants, &uia.CreateAndCondition(&seen, &want)?, &cache)?;
        let neat = |s: &[u16], n: usize| -> String { String::from_utf16_lossy(s).split_whitespace().collect::<Vec<_>>().join(" ").chars().take(n).collect() };
        let mut out: Vec<Element> = Vec::new();
        let (mut live, mut words) = (0, 0);
        for i in 0..all.Length()?.min(3000) {
            let e = all.GetElement(i)?;
            let kind = match e.CachedControlType()? {
                UIA_ButtonControlTypeId | UIA_SplitButtonControlTypeId => "button",
                UIA_EditControlTypeId => "edit",
                UIA_HyperlinkControlTypeId => "link",
                UIA_MenuItemControlTypeId => "menu",
                UIA_TabItemControlTypeId => "tab",
                UIA_ListItemControlTypeId | UIA_TreeItemControlTypeId | UIA_DataItemControlTypeId => "item",
                UIA_CheckBoxControlTypeId => "check",
                UIA_RadioButtonControlTypeId => "radio",
                UIA_ComboBoxControlTypeId => "combo",
                UIA_SliderControlTypeId => "slider",
                _ => "text",
            };
            let count = if kind == "text" { &mut words } else { &mut live };
            if *count >= max || e.CachedIsOffscreen()?.as_bool() || !e.CachedIsEnabled()?.as_bool() {
                continue;
            }
            let area: Rect = e.CachedBoundingRectangle()?.into();
            let mut name = neat(&e.CachedName()?, 120);
            if name.is_empty() {
                name = neat(&e.CachedHelpText()?, 60);
            }
            if area.w < 4 || area.h < 4 || (name.is_empty() && kind != "edit") {
                continue;
            }
            let num = |p| e.GetCachedPropertyValue(p).ok().and_then(|v| i32::try_from(&v).ok());
            let password = e.CachedIsPassword()?.as_bool();
            let value = if password || !matches!(kind, "edit" | "combo" | "slider") { String::new() } else { e.GetCachedPropertyValue(UIA_ValueValuePropertyId).ok().and_then(|v| BSTR::try_from(&v).ok()).map(|b| neat(&b, 120)).unwrap_or_default() };
            let state = match kind {
                "check" | "button" => match num(UIA_ToggleToggleStatePropertyId) {
                    Some(1) => "on",
                    Some(0) if kind == "check" => "off",
                    _ => "",
                },
                "tab" | "radio" | "item" if e.GetCachedPropertyValue(UIA_SelectionItemIsSelectedPropertyId).ok().is_some_and(|v| bool::try_from(&v).unwrap_or(false)) => "selected",
                "menu" | "combo" | "item" => match num(UIA_ExpandCollapseExpandCollapseStatePropertyId) {
                    Some(1) => "open",
                    Some(0) => "closed",
                    _ => "",
                },
                _ => "",
            };
            *count += 1;
            out.push(Element { kind, name, area, value, state, focus: e.CachedHasKeyboardFocus()?.as_bool(), password, grip: Grip(Some(e)) });
        }
        Ok(out)
    }
}

pub fn app_of(hwnd: HWND) -> String {
    let mut pid = 0;
    // SAFETY: 핸들은 바로 닫고 버퍼 길이를 함께 넘긴다.
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return String::new() };
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(p);
        if !ok {
            return String::new();
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        Path::new(&path).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default()
    }
}

pub fn front() -> Window {
    let hwnd = unsafe { GetForegroundWindow() };
    Window { hwnd: hwnd.0 as isize, title: title(hwnd), app: app_of(hwnd) }
}

fn title(hwnd: HWND) -> String {
    let mut buf = [0u16; 256];
    let n = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

/// 보이는 창들, 위에서부터.
pub fn windows() -> Vec<Window> {
    unsafe extern "system" fn each(hwnd: HWND, out: LPARAM) -> BOOL {
        // SAFETY: out은 아래 호출이 넘긴 Vec이다.
        unsafe {
            if IsWindowVisible(hwnd).as_bool() && GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0 {
                let title = title(hwnd);
                let mut pid = 0;
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                if !title.is_empty() && title != "Program Manager" && pid != std::process::id() {
                    (*(out.0 as *mut Vec<Window>)).push(Window { hwnd: hwnd.0 as isize, title, app: String::new() });
                }
            }
        }
        true.into()
    }
    let mut list: Vec<Window> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut list as *mut _ as isize));
    }
    list
}

/// 창을 내리거나 키우거나 닫는다.
pub fn window(hwnd: isize, what: &str) -> bool {
    let h = HWND(hwnd as _);
    unsafe {
        match what {
            "minimize" => ShowWindowAsync(h, SW_MINIMIZE).as_bool(),
            "maximize" => ShowWindowAsync(h, SW_MAXIMIZE).as_bool(),
            "restore" => ShowWindowAsync(h, SW_RESTORE).as_bool(),
            "close" => PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)).is_ok(),
            _ => false,
        }
    }
}

/// 위의 방법이 안 통할 때 쓰는 키
pub fn window_key(what: &str) -> Option<&'static str> {
    Some(match what {
        "minimize" => "win+down",
        "maximize" => "win+up",
        "close" => "alt+f4",
        _ => return None,
    })
}

pub fn focus(name: &str) -> Option<String> {
    let want = name.to_lowercase();
    let found = windows().into_iter().find(|w| w.title.to_lowercase().contains(&want))?;
    let hwnd = HWND(found.hwnd as _);
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        // 다른 앱이 앞에 있을 때도 앞으로 올 수 있게 Alt를 한 번 눌러 준다
        let _ = crate::input::press("alt", 1);
        let _ = SetForegroundWindow(hwnd);
    }
    Some(found.title)
}

fn own(hwnd: HWND) -> bool {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    pid == std::process::id()
}

/// 우리 창이 앞에 있으면 사용자가 쓰던 창으로 돌려준다. 보안 창은 건너뛴다. 안 그러면 글자가 우리 입력칸에 들어간다.
pub fn leave_own() {
    unsafe {
        if !own(GetForegroundWindow()) {
            return;
        }
        if let Some(w) = windows().into_iter().map(|w| HWND(w.hwnd as _)).find(|w| !IsIconic(*w).as_bool() && !crate::act::SECRET.contains(&app_of(*w).as_str())) {
            let _ = SetForegroundWindow(w);
            std::thread::sleep(Duration::from_millis(60));
        }
    }
}

/// AI가 누를 자리에 우리 창이 있으면 살아 있는 동안 클릭이 뒤로 통과하게 한다. AI가 자기 확인 단추를 누르는 일도 막는다.
pub struct Through(Option<(HWND, isize)>);

impl Through {
    pub fn at(x: i32, y: i32) -> Self {
        unsafe {
            let hwnd = GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT);
            if hwnd.is_invalid() || !own(hwnd) {
                return Self(None);
            }
            let old = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, old | (WS_EX_TRANSPARENT | WS_EX_LAYERED).0 as isize);
            Self(Some((hwnd, old)))
        }
    }
}

impl Drop for Through {
    fn drop(&mut self) {
        if let Some((hwnd, old)) = self.0 {
            // 창이 클릭을 처리할 틈을 준 뒤 되돌린다
            std::thread::sleep(Duration::from_millis(30));
            unsafe {
                SetWindowLongPtrW(hwnd, GWL_EXSTYLE, old);
            }
        }
    }
}
pub fn cursor() -> Point {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    Point { x: p.x, y: p.y }
}

fn send(list: &[INPUT]) -> Result<()> {
    let n = unsafe { SendInput(list, size_of::<INPUT>() as i32) };
    if n as usize != list.len() {
        bail!("윈도우가 입력을 막았어요. 관리자 권한으로 실행한 앱은 조작할 수 없어요.");
    }
    Ok(())
}

fn mouse(flags: MOUSE_EVENT_FLAGS, data: i32) -> INPUT {
    INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: flags, mouseData: data as u32, ..Default::default() } } }
}

pub fn put(x: i32, y: i32) -> Result<()> {
    let (vx, vy, vw, vh) = unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN)) };
    // 픽셀 가운데를 가리키게 반 칸 더한다
    let abs = |v: i32, o: i32, size: i32| (((v - o) as i64 * 65536 + 32768) / size.max(1) as i64) as i32;
    let mut i = mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, 0);
    i.Anonymous.mi.dx = abs(x, vx, vw);
    i.Anonymous.mi.dy = abs(y, vy, vh);
    send(&[i])
}

fn press(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: flags, ..Default::default() } } }
}

/// 지금 자판에서 이 글자를 치는 키들 (shift가 필요하면 함께).
pub fn on_board(c: char) -> Option<Vec<u16>> {
    let code = u16::try_from(c as u32).ok().filter(|_| c.is_ascii())?;
    let r = unsafe { VkKeyScanW(code) };
    if r == -1 {
        return None;
    }
    let mut out = Vec::new();
    for (bit, vk) in [(1, 0x10), (2, 0x11), (4, 0x12)] {
        if (r >> 8) & bit != 0 {
            out.push(vk);
        }
    }
    out.push((r & 0xFF) as u16);
    Some(out)
}

fn extended(vk: u16) -> KEYBD_EVENT_FLAGS {
    if matches!(vk, 0x21..=0x28 | 0x2C..=0x2E | 0x5B | 0x5D | 0x6F | 0x90 | 0xA3 | 0xA5..=0xB7) { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) }
}

fn stroke(vk: u16, up: bool) -> INPUT {
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) as u16 };
    press(vk, scan, extended(vk) | if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) })
}

/// 눌린 채로 남은 조합 키와 왼쪽 단추를 뗀다.
pub fn unstick() {
    unsafe {
        for vk in [0x10u16, 0x11, 0x12, 0x5B] {
            if GetAsyncKeyState(vk as i32) < 0 {
                let _ = send(&[press(vk, 0, extended(vk) | KEYEVENTF_KEYUP)]);
            }
        }
        if GetAsyncKeyState(1) < 0 {
            let _ = send(&[mouse(MOUSEEVENTF_LEFTUP, 0)]);
        }
    }
}

/// 사용자가 이 키를 지금 누르고 있는지.
pub fn pressed(vk: u16) -> bool {
    unsafe { GetAsyncKeyState(vk as i32) < 0 }
}

/// 컴퓨터를 켤 때 함께 켤지 정하거나 알아본다.
pub fn at_login(set: Option<bool>) -> bool {
    const RUN: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    let reg = |args: &[&str]| quiet(Command::new("reg").args(args)).output().is_ok_and(|o| o.status.success());
    match (set, std::env::current_exe()) {
        (Some(true), Ok(me)) => reg(&["add", RUN, "/v", "Wing", "/t", "REG_SZ", "/d", &format!("\"{}\"", me.display()), "/f"]),
        (Some(_), _) => {
            reg(&["delete", RUN, "/v", "Wing", "/f"]);
            false
        }
        _ => reg(&["query", RUN, "/v", "Wing"]),
    }
}

/// 창 없이 돌 때 사용자에게 묻는다.
pub fn sure(text: &str) -> bool {
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Wing"), MB_YESNO | MB_ICONQUESTION | MB_TOPMOST | MB_SETFOREGROUND) == IDYES }
}

/// 명령창에서 불렀으면 그 창에 글을 쓴다.
pub fn console() {
    use windows::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole, GetStdHandle, STD_OUTPUT_HANDLE};
    unsafe {
        // 다른 프로그램이 넘겨준 통로가 있으면 그대로 쓴다
        if GetStdHandle(STD_OUTPUT_HANDLE).is_ok_and(|h| !h.is_invalid() && !h.0.is_null()) {
            return;
        }
        let _ = AttachConsole(ATTACH_PARENT_PROCESS);
    }
}

/// 단축키와 사용자 입력을 지켜보는 스레드.
pub fn watch(hotkey: Hotkey) {
    std::thread::spawn(move || unsafe {
        let mut mods = MOD_NOREPEAT;
        for (on, m) in [(hotkey.ctrl, MOD_CONTROL), (hotkey.alt, MOD_ALT), (hotkey.shift, MOD_SHIFT)] {
            if on {
                mods |= m;
            }
        }
        if hotkey.vk != 0 {
            let _ = RegisterHotKey(None, 2, MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, 0x4C);
        }
        if hotkey.vk != 0 && RegisterHotKey(None, 1, mods, hotkey.vk as u32).is_err() {
            tell(Event::HotkeyTaken);
        }
        let _keys = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0);
        let _mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), None, 0);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_HOTKEY {
                tell(if msg.wParam.0 == 2 { Event::Lens } else { Event::Hotkey });
            }
        }
    });
}

unsafe extern "system" fn on_key(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 && matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN) {
        // SAFETY: WH_KEYBOARD_LL의 lparam은 KBDLLHOOKSTRUCT다.
        let k = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        if !k.flags.contains(LLKHF_INJECTED) {
            touched(k.vkCode == 0x1B);
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

unsafe extern "system" fn on_mouse(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: WH_MOUSE_LL의 lparam은 MSLLHOOKSTRUCT다.
        let m = unsafe { &*(lp.0 as *const MSLLHOOKSTRUCT) };
        if m.flags & LLMHF_INJECTED == 0 {
            touched(false);
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

pub fn button(b: Button, down: bool) -> Result<()> {
    send(&[mouse(
        match (b, down) {
            (Button::Left, true) => MOUSEEVENTF_LEFTDOWN,
            (Button::Left, false) => MOUSEEVENTF_LEFTUP,
            (Button::Right, true) => MOUSEEVENTF_RIGHTDOWN,
            (Button::Right, false) => MOUSEEVENTF_RIGHTUP,
            (Button::Middle, true) => MOUSEEVENTF_MIDDLEDOWN,
            (Button::Middle, false) => MOUSEEVENTF_MIDDLEUP,
        },
        0,
    )])
}

/// 한 칸. 양수면 아래(`side`면 오른쪽).
pub fn wheel(n: i32, side: bool) -> Result<()> {
    send(&[if side { mouse(MOUSEEVENTF_HWHEEL, 120 * n) } else { mouse(MOUSEEVENTF_WHEEL, -120 * n) }])
}

/// (가상 키, 떼기)
pub fn keys(list: &[(u16, bool)]) -> Result<()> {
    send(&list.iter().map(|&(v, up)| stroke(v, up)).collect::<Vec<_>>())
}

pub fn letter(c: char) -> Result<()> {
    let mut buf = [0u16; 2];
    for u in c.encode_utf16(&mut buf) {
        send(&[press(0, *u, KEYEVENTF_UNICODE), press(0, *u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)])?;
    }
    Ok(())
}

fn target(id: &str) -> HSTRING {
    HSTRING::from(format!("Wing/{id}"))
}

pub fn key(id: &str) -> Option<String> {
    let mut found = std::ptr::null_mut();
    // SAFETY: 성공하면 found는 CredFree로 풀 때까지 유효하다.
    unsafe {
        CredReadW(&target(id), CRED_TYPE_GENERIC, None, &mut found).ok()?;
        let c = &*found;
        let blob = if c.CredentialBlobSize == 0 { &[][..] } else { std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize) };
        let text = String::from_utf8_lossy(blob).into_owned();
        CredFree(found as _);
        Some(text).filter(|t| !t.is_empty())
    }
}

pub fn set_key(id: &str, value: &str) -> anyhow::Result<()> {
    let value = value.trim();
    let name = target(id);
    // SAFETY: 구조체가 가리키는 버퍼는 호출이 끝날 때까지 살아 있다.
    unsafe {
        if value.is_empty() {
            let _ = CredDeleteW(&name, CRED_TYPE_GENERIC, None);
            return Ok(());
        }
        let mut blob = value.as_bytes().to_vec();
        let cred = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: PWSTR(name.as_ptr() as *mut u16),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        CredWriteW(&cred, 0)?;
    }
    Ok(())
}

/// 글을 읽어 준다. 읽는 동안은 받아쓰기가 자기 목소리를 듣지 않게 한다.
pub fn speak(text: String) {
    static NOW: Mutex<Option<MediaPlayer>> = Mutex::new(None);
    hush_with(&NOW);
    if text.trim().is_empty() {
        return;
    }
    std::thread::spawn(move || {
        let run = || -> windows::core::Result<MediaPlayer> {
            let s = SpeechSynthesizer::new()?;
            if let Some(v) = SpeechSynthesizer::AllVoices()?.into_iter().find(|v| v.Language().is_ok_and(|l| l.to_string_lossy().starts_with("ko"))) {
                s.SetVoice(&v)?;
            }
            let stream = s.SynthesizeTextToStreamAsync(&HSTRING::from(text))?.join()?;
            let p = MediaPlayer::new()?;
            p.SetSource(&MediaSource::CreateFromStream(&stream, &stream.ContentType()?)?)?;
            p.MediaEnded(&TypedEventHandler::new(|_, _| {
                TALKING.store(false, Relaxed);
                Ok(())
            }))?;
            TALKING.store(true, Relaxed);
            p.Play()?;
            Ok(p)
        };
        match run() {
            Ok(p) => *NOW.lock().unwrap() = Some(p),
            Err(_) => TALKING.store(false, Relaxed),
        }
    });
}

fn hush_with(now: &Mutex<Option<MediaPlayer>>) {
    if let Some(p) = now.lock().unwrap().take() {
        let _ = p.Close();
    }
    TALKING.store(false, Relaxed);
}

/// 우리가 꺼지면 CLI와 그 자식까지 함께 꺼지게 한다.
pub struct Job(HANDLE);
// SAFETY: 핸들은 어느 스레드에서 닫아도 된다.
unsafe impl Send for Job {}

impl Job {
    pub fn holding(child: &Child) -> Option<Self> {
        // SAFETY: 구조체 크기를 함께 넘기고, 핸들은 Drop에서 한 번만 닫는다.
        unsafe {
            let job = Job(CreateJobObjectW(None, None).ok()?);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, &info as *const _ as _, size_of_val(&info) as u32).ok()?;
            AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle())).ok()?;
            Some(job)
        }
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

/// 실행 파일을 찾는다. npm이 만든 .cmd는 그 안의 진짜 프로그램을 꺼내 쓴다(.cmd는 긴 인자를 못 받는다).
pub fn find(name: &str) -> Option<(PathBuf, Vec<String>)> {
    let given = Path::new(name);
    let home = PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default());
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    for d in [r"AppData\Roaming\npm", r"AppData\Local\Programs\OpenAI\Codex\bin", r"AppData\Local\agy\bin", r".local\bin", r".bun\bin", r"AppData\Local\cursor-agent"] {
        dirs.push(home.join(d));
    }
    if given.is_absolute() {
        dirs = vec![given.parent()?.into()];
    }
    let file = given.file_name()?.to_string_lossy().into_owned();
    for dir in dirs {
        for ext in ["", ".exe", ".cmd"] {
            let p = dir.join(format!("{file}{ext}"));
            let kind = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if !p.is_file() || !["exe", "cmd", "bat"].contains(&kind.as_str()) {
                continue;
            }
            if kind == "exe" {
                return Some((p, vec![]));
            }
            if let Some(real) = std::fs::read_to_string(&p).ok().and_then(|t| unshim(&t, &dir)) {
                return Some(real);
            }
            return Some((p, vec![]));
        }
    }
    None
}

pub fn unshim(text: &str, dir: &Path) -> Option<(PathBuf, Vec<String>)> {
    let line = text.lines().rev().find(|l| l.contains("%*") && l.contains("node_modules"))?;
    let inner = line.split('"').find(|s| s.contains("node_modules"))?;
    let real = dir.join(inner.trim_start_matches("%~dp0").trim_start_matches("%dp0%").trim_start_matches('\\'));
    if real.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
        return Some((real, vec![]));
    }
    let node = find("node")?.0;
    Some((node, vec![real.to_string_lossy().into_owned()]))
}

pub const ENGINE: File = File {
    url: "https://github.com/ggml-org/llama.cpp/releases/download/b13815/llama-b13815-bin-win-vulkan-x64.zip",
    name: "engine.zip",
    size: 31_229_020,
    hash: "c030a95651ca5daf5d8a56636f00d94f67fc97779bd26741fb53b320a956a07b",
};

/// 모델 파일을 고르는 창. 따로 만든 스레드에서 부른다.
pub fn pick() -> Option<PathBuf> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::*;
    use windows::core::w;
    // SAFETY: COM은 이 스레드에서만 쓰고, 받은 문자열은 바로 옮긴 뒤 푼다.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        d.SetFileTypes(&[COMDLG_FILTERSPEC { pszName: w!("AI 모델 (*.gguf)"), pszSpec: w!("*.gguf") }]).ok()?;
        d.SetTitle(w!("모델 파일 고르기")).ok()?;
        d.Show(None).ok()?;
        let name = d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok();
        CoTaskMemFree(Some(name.0 as _));
        path.map(PathBuf::from)
    }
}

/// 시작 메뉴 바로가기에서 이름이 가장 비슷한 앱.
pub fn find_app(name: &str) -> Option<(String, String)> {
    fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() && depth > 0 {
                walk(&p, depth - 1, out);
            } else if p.extension().is_some_and(|x| x.eq_ignore_ascii_case("lnk")) {
                out.push(p);
            }
        }
    }
    let mut links = Vec::new();
    for var in ["APPDATA", "ProgramData"] {
        if let Some(base) = std::env::var_os(var) {
            walk(&Path::new(&base).join(r"Microsoft\Windows\Start Menu\Programs"), 3, &mut links);
        }
    }
    let plain = |s: &str| s.to_lowercase().replace([' ', '-', '_'], "");
    let want = plain(name);
    links
        .into_iter()
        .filter_map(|p| {
            let have = plain(&p.file_stem()?.to_string_lossy());
            let bad = ["uninstall", "제거", "readme", "help"].iter().any(|w| have.contains(w));
            let score = if have == want { 0 } else if have.starts_with(&want) { have.len() } else if have.contains(&want) { 100 + have.len() } else { return None };
            (!bad).then_some((score, p))
        })
        .min_by_key(|(s, _)| *s)
        .map(|(_, p)| (p.to_string_lossy().into_owned(), p.file_stem().unwrap_or_default().to_string_lossy().into_owned()))
}

pub fn shell(what: &str) -> Result<()> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};
    let r = unsafe { ShellExecuteW(None, w!("open"), &HSTRING::from(what), None, None, SW_SHOWNORMAL) };
    if r.0 as isize <= 32 {
        bail!("열지 못했어요: {what}");
    }
    Ok(())
}

/// 이름으로 찾지 못했을 때 아는 앱.
pub fn known(name: &str) -> Option<&'static str> {
    Some(match name {
        "메모장" | "notepad" => "notepad.exe",
        "계산기" | "calculator" | "calc" => "calc.exe",
        "그림판" | "paint" | "mspaint" => "mspaint.exe",
        "탐색기" | "파일 탐색기" | "explorer" | "file explorer" => "explorer.exe",
        "설정" | "settings" => "ms-settings:",
        "작업 관리자" | "task manager" => "taskmgr.exe",
        _ => return None,
    })
}

/// 모니터 한 대의 화면을 바뀔 때마다 이어받는다. 가만히 있으면 일하지 않는다.
pub struct Source {
    pub mon: HMONITOR,
    full: Rect,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    dup: IDXGIOutputDuplication,
    stage: Option<(ID3D11Texture2D, i32, i32)>,
}

impl Source {
    pub fn open(mon: HMONITOR) -> Result<Self> {
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
            let mut a = 0;
            while let Ok(adapter) = factory.EnumAdapters1(a) {
                a += 1;
                let mut o = 0;
                while let Ok(output) = adapter.EnumOutputs(o) {
                    o += 1;
                    let desc = output.GetDesc()?;
                    if desc.Monitor != mon {
                        continue;
                    }
                    if desc.Rotation != DXGI_MODE_ROTATION_IDENTITY {
                        bail!("돌려 놓은 모니터");
                    }
                    let (mut device, mut context) = (None, None);
                    D3D11CreateDevice(&adapter.cast::<IDXGIAdapter>()?, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut context))?;
                    let device = device.context("그래픽 장치 없음")?;
                    let dup = output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device)?;
                    return Ok(Self { mon, full: desc.DesktopCoordinates.into(), device, context: context.context("그래픽 장치 없음")?, dup, stage: None });
                }
            }
            bail!("모니터를 찾지 못했어요")
        }
    }

    pub fn next(&mut self, want: Rect, moved: bool) -> Result<Option<(Rect, Vec<u8>)>> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut res = None;
        unsafe {
            match self.dup.AcquireNextFrame(if moved { 0 } else { 60 }, &mut info, &mut res) {
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok(None),
                r => r?,
            }
            // 커서만 움직였으면 화면은 그대로다
            let got = if info.LastPresentTime == 0 || !(moved || self.touched(&info, want)) { Ok(None) } else { self.read(want, res) };
            self.dup.ReleaseFrame()?;
            // 신호가 몰려 와도 한 번에 처리한다
            std::thread::sleep(Duration::from_millis(8));
            got
        }
    }

    /// 이번에 바뀐 곳이 유리 뒤와 겹치는지.
    unsafe fn touched(&self, info: &DXGI_OUTDUPL_FRAME_INFO, want: Rect) -> bool {
        let size = info.TotalMetadataBufferSize;
        if size == 0 {
            return true;
        }
        let want = Rect { x: want.x - self.full.x, y: want.y - self.full.y, ..want };
        let mut used = 0;
        unsafe {
            let mut moves = vec![DXGI_OUTDUPL_MOVE_RECT::default(); size as usize / size_of::<DXGI_OUTDUPL_MOVE_RECT>() + 1];
            if self.dup.GetFrameMoveRects(size, moves.as_mut_ptr(), &mut used).is_err() || used > 0 {
                return true;
            }
            let mut dirty = vec![RECT::default(); size as usize / size_of::<RECT>() + 1];
            if self.dup.GetFrameDirtyRects(size, dirty.as_mut_ptr(), &mut used).is_err() {
                return true;
            }
            dirty[..used as usize / size_of::<RECT>()].iter().any(|r| cross((*r).into(), want).is_some())
        }
    }

    unsafe fn read(&mut self, want: Rect, res: Option<IDXGIResource>) -> Result<Option<(Rect, Vec<u8>)>> {
        let Some(area) = cross(want, self.full) else { return Ok(None) };
        let src: ID3D11Texture2D = res.context("빈 화면")?.cast()?;
        unsafe {
            if self.stage.as_ref().is_none_or(|s| (s.1, s.2) != (area.w, area.h)) {
                let desc = D3D11_TEXTURE2D_DESC {
                    Width: area.w as u32,
                    Height: area.h as u32,
                    MipLevels: 1,
                    ArraySize: 1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Usage: D3D11_USAGE_STAGING,
                    CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
                    ..Default::default()
                };
                let mut t = None;
                self.device.CreateTexture2D(&desc, None, Some(&mut t))?;
                self.stage = Some((t.context("그림을 받을 곳 없음")?, area.w, area.h));
            }
            let stage = &self.stage.as_ref().context("그림을 받을 곳 없음")?.0;
            let (x, y) = ((area.x - self.full.x) as u32, (area.y - self.full.y) as u32);
            let cut = D3D11_BOX { left: x, top: y, front: 0, right: x + area.w as u32, bottom: y + area.h as u32, back: 1 };
            self.context.CopySubresourceRegion(stage, 0, 0, 0, 0, &src, 0, Some(&cut));
            let mut map = D3D11_MAPPED_SUBRESOURCE::default();
            self.context.Map(stage, 0, D3D11_MAP_READ, 0, Some(&mut map))?;
            let row = area.w as usize * 4;
            let mut out = Vec::with_capacity(row * area.h as usize);
            for i in 0..area.h as usize {
                // SAFETY: Map이 준 메모리는 Unmap 전까지 RowPitch * 높이만큼 읽을 수 있다.
                out.extend_from_slice(std::slice::from_raw_parts((map.pData as *const u8).add(i * map.RowPitch as usize), row));
            }
            self.context.Unmap(stage, 0);
            Ok(Some((area, out)))
        }
    }
}
