//! 리눅스. 조작은 X11, 단추 읽기는 AT-SPI, 키 보관은 Secret Service.
#[path = "keysym.rs"]
mod keysym;
#[path = "secret.rs"]
mod secret;
#[path = "atspi.rs"]
mod tree;
#[path = "unix.rs"]
mod unix;

use crate::config::Hotkey;
use crate::input::{Button, Event, tell, touched};
use crate::local::File;
use crate::screen::{Point, Rect};
use crate::uia::{Element, Spot, Window};
use anyhow::{Context as _, Result, anyhow, bail};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
pub use secret::{key, set_key};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};
pub use unix::{Job, find, free, home, on_board, quiet, single, unpack};
use x11rb::connection::Connection as _;
use x11rb::protocol::Event as XEvent;
use x11rb::protocol::composite::ConnectionExt as _;
use x11rb::protocol::randr::ConnectionExt as _;
use x11rb::protocol::shape::{self, ConnectionExt as _};
use x11rb::protocol::xinput::{self, ConnectionExt as _};
use x11rb::protocol::xproto::*;
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

pub const DEVICE: &str = "리눅스 PC";
pub const KIND: &str = "Linux PC";
pub const HINTS: &str = "Linux desktop: ctrl+l is the address bar, ctrl+f find, alt+tab switches windows. In a terminal copy is ctrl+shift+c and paste ctrl+shift+v.";
pub const NO_APP: &str = "Press the win key to open the app menu and type its name";
/// 단축키의 으뜸 키와 자주 쓰는 것들
pub const MAIN: &str = "ctrl";
pub const ALL: &str = "ctrl+a";
pub const PASTE: &str = "ctrl+v";
pub const BACK: &str = "alt+left";
pub const SYSTEM: &str = "시스템";
pub const MODS: [&str; 3] = ["Ctrl", "Alt", "Shift"];
pub const ENGINE_EXE: &str = "llama-server";
pub const FILM: bool = true;

#[cfg(target_arch = "x86_64")]
pub const ENGINE: File = File {
    url: "https://github.com/ggml-org/llama.cpp/releases/download/b13815/llama-b13815-bin-ubuntu-vulkan-x64.tar.gz",
    name: "engine.tar.gz",
    size: 33_069_179,
    hash: "715a5c621501890590ccc23770e27d3538c2d058800d3d6482eb9d7d74c041a4",
};
#[cfg(target_arch = "aarch64")]
pub const ENGINE: File = File {
    url: "https://github.com/ggml-org/llama.cpp/releases/download/b13815/llama-b13815-bin-ubuntu-vulkan-arm64.tar.gz",
    name: "engine.tar.gz",
    size: 28_483_534,
    hash: "9577d9c33948e3392237e5cbbd84d5be9abcbe403a40957feb5d0bf0105f4b1b",
};

fn xdg(var: &str, or: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(or))
}

pub fn config_dir() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("wing")
}

pub fn data_dir() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share").join("wing")
}

pub fn locale() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|v| std::env::var(v).ok().filter(|s| !s.is_empty())).unwrap_or_default().replace('_', "-")
}

fn output(cmd: &str, args: &[&str]) -> Option<String> {
    let o = Command::new(cmd).args(args).stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

pub fn font() -> Option<(Vec<u8>, u32)> {
    let s = output("fc-match", &["-f", "%{file}\n%{index}", "sans:lang=ko"])?;
    let (file, index) = s.split_once('\n')?;
    // 위쪽 16비트는 굵기 같은 변형 번호다
    Some((std::fs::read(file).ok()?, index.parse::<u32>().unwrap_or(0) & 0xFFFF))
}

/// 애니메이션을 꺼 둔 사람인지.
pub fn calm() -> bool {
    output("gsettings", &["get", "org.gnome.desktop.interface", "enable-animations"]).is_some_and(|s| s == "false")
}

pub fn speak(text: String) {
    let text = text.trim().to_string();
    if text.is_empty() {
        return unix::say_with(None);
    }
    let ko = text.chars().any(|c| ('가'..='힣').contains(&c));
    let has = |n: &str| find(n).is_some();
    let mut c;
    if has("spd-say") {
        c = Command::new("spd-say");
        c.arg("--wait");
    } else if has("espeak-ng") {
        c = Command::new("espeak-ng");
    } else {
        return;
    }
    if ko {
        c.args(if has("spd-say") { ["-l", "ko"] } else { ["-v", "ko"] });
    }
    c.arg("--").arg(text);
    unix::say_with(Some(c));
}

// ── X 서버 ──

struct X {
    c: RustConnection,
    root: u32,
    atoms: Mutex<HashMap<&'static str, u32>>,
    keys: Mutex<Keys>,
}

/// 글자를 치려고 빌려 쓰는 빈 키 자리.
#[derive(Default)]
struct Keys {
    map: HashMap<u32, (u8, bool)>,
    spare: Vec<(u8, u32)>,
    per: usize,
    turn: usize,
}

static X11: LazyLock<Option<X>> = LazyLock::new(|| {
    let (c, screen) = x11rb::connect(None).ok()?;
    let root = c.setup().roots[screen].root;
    let x = X { c, root, atoms: Mutex::default(), keys: Mutex::default() };
    let _ = x.c.composite_query_version(0, 4);
    let _ = x.c.xtest_get_version(2, 2);
    Some(x)
});
static BAR: AtomicU32 = AtomicU32::new(0);
static BAR_SPOT: Mutex<Option<(i32, i32)>> = Mutex::new(None);

/// 웨일랜드는 다른 앱의 화면과 입력을 막는다.
fn wayland() -> bool {
    std::env::var_os("WAYLAND_DISPLAY").is_some() && std::env::var("XDG_SESSION_TYPE").is_ok_and(|t| t == "wayland")
}

fn x() -> Result<&'static X> {
    if wayland() {
        bail!("Wayland에서는 아직 화면을 보거나 조작할 수 없어요. 로그인 화면에서 Xorg(X11) 세션을 고른 다음 다시 켜 주세요.");
    }
    X11.as_ref().context("X11 화면에 연결하지 못했어요")
}

impl X {
    fn atom(&self, name: &'static str) -> u32 {
        let mut a = self.atoms.lock().unwrap_or_else(|e| e.into_inner());
        *a.entry(name).or_insert_with(|| self.c.intern_atom(false, name.as_bytes()).ok().and_then(|r| r.reply().ok()).map_or(0, |r| r.atom))
    }

    fn list(&self, w: u32, name: &'static str) -> Vec<u32> {
        self.c.get_property(false, w, self.atom(name), AtomEnum::ANY, 0, 4096).ok().and_then(|r| r.reply().ok()).and_then(|r| r.value32().map(|v| v.collect())).unwrap_or_default()
    }

    fn text(&self, w: u32, name: u32) -> Option<String> {
        let r = self.c.get_property(false, w, name, AtomEnum::ANY, 0, 1024).ok()?.reply().ok()?;
        (!r.value.is_empty()).then(|| String::from_utf8_lossy(&r.value).trim_end_matches('\0').to_string())
    }

    fn title(&self, w: u32) -> String {
        self.text(w, self.atom("_NET_WM_NAME")).or_else(|| self.text(w, AtomEnum::WM_NAME.into())).unwrap_or_default()
    }

    fn pid(&self, w: u32) -> u32 {
        self.list(w, "_NET_WM_PID").first().copied().unwrap_or(0)
    }

    fn own(&self, w: u32) -> bool {
        w != 0 && (w == BAR.load(Relaxed) || self.pid(w) == std::process::id())
    }

    /// 앱 이름. 소문자.
    fn app(&self, w: u32) -> String {
        let class = self.text(w, AtomEnum::WM_CLASS.into()).unwrap_or_default();
        class.rsplit('\0').next().unwrap_or_default().rsplit('.').next().unwrap_or_default().to_lowercase()
    }

    /// 보이는 순서대로, 맨 위부터.
    fn stack(&self) -> Vec<u32> {
        let mut l = self.list(self.root, "_NET_CLIENT_LIST_STACKING");
        if l.is_empty() {
            l = self.list(self.root, "_NET_CLIENT_LIST");
        }
        if l.is_empty() {
            l = self.c.query_tree(self.root).ok().and_then(|r| r.reply().ok()).map(|r| r.children).unwrap_or_default();
        }
        l.reverse();
        l
    }

    fn shown(&self, w: u32) -> bool {
        self.c.get_window_attributes(w).ok().and_then(|r| r.reply().ok()).is_some_and(|a| a.map_state == MapState::VIEWABLE)
    }

    fn area(&self, w: u32) -> Option<Rect> {
        let g = self.c.get_geometry(w).ok()?.reply().ok()?;
        let p = self.c.translate_coordinates(w, self.root, 0, 0).ok()?.reply().ok()?;
        Some(Rect { x: p.dst_x as i32, y: p.dst_y as i32, w: g.width as i32, h: g.height as i32 })
    }

    fn active(&self) -> u32 {
        self.list(self.root, "_NET_ACTIVE_WINDOW").first().copied().unwrap_or(0)
    }

    fn activate(&self, w: u32) {
        self.tell(w, "_NET_ACTIVE_WINDOW", [2, 0, 0, 0, 0]);
    }

    /// 창 관리자에게 부탁한다.
    fn tell(&self, w: u32, what: &'static str, data: [u32; 5]) {
        let e = ClientMessageEvent::new(32, w, self.atom(what), data);
        let _ = self.c.send_event(false, self.root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, e);
        let _ = self.c.sync();
    }

    /// 창 관리자가 씌운 틀까지 올라간 맨 바깥 창.
    fn outer(&self, mut w: u32) -> u32 {
        while let Some(r) = self.c.query_tree(w).ok().and_then(|r| r.reply().ok()) {
            if r.parent == r.root || r.parent == 0 {
                break;
            }
            w = r.parent;
        }
        w
    }

    fn fake(&self, kind: u8, detail: u8, x: i32, y: i32) -> Result<()> {
        self.c.xtest_fake_input(kind, detail, 0, self.root, x as i16, y as i16, 0)?.check().map_err(|e| anyhow!("입력을 보내지 못했어요: {e}"))
    }

    /// 지금 자판의 키 자리를 읽는다.
    fn read_keys(&self, k: &mut Keys) -> Result<()> {
        let s = self.c.setup();
        let (min, max) = (s.min_keycode, s.max_keycode);
        let m = self.c.get_keyboard_mapping(min, max - min + 1)?.reply()?;
        k.per = m.keysyms_per_keycode as usize;
        for (i, syms) in m.keysyms.chunks(k.per.max(1)).enumerate() {
            let code = min + i as u8;
            if syms.iter().all(|s| *s == 0) {
                if k.spare.len() < 24 {
                    k.spare.push((code, 0));
                }
                continue;
            }
            for (shift, s) in [(false, syms[0]), (true, syms.get(1).copied().unwrap_or(0))] {
                if s != 0 {
                    k.map.entry(s).or_insert((code, shift));
                }
            }
        }
        Ok(())
    }

    /// 이 이름표의 키 자리. 자판에 없으면 빈 자리에 잠시 붙인다.
    fn code(&self, sym: u32) -> Result<(u8, bool)> {
        let mut k = self.keys.lock().unwrap_or_else(|e| e.into_inner());
        if k.per == 0 {
            self.read_keys(&mut k)?;
        }
        if let Some(c) = k.map.get(&sym) {
            return Ok(*c);
        }
        if let Some(s) = k.spare.iter().find(|s| s.1 == sym) {
            return Ok((s.0, false));
        }
        if k.spare.is_empty() {
            bail!("이 글자를 칠 자리가 없어요");
        }
        k.turn = (k.turn + 1) % k.spare.len();
        let (turn, per) = (k.turn, k.per);
        let code = k.spare[turn].0;
        self.c.change_keyboard_mapping(1, code, per as u8, &vec![sym; per])?.check()?;
        self.c.sync()?;
        k.spare[turn].1 = sym;
        drop(k);
        // 앱들이 바뀐 자판을 읽을 틈
        std::thread::sleep(Duration::from_millis(18));
        Ok((code, false))
    }
}

// ── 바 ──

pub fn attach(cc: &eframe::CreationContext<'_>) {
    if let Ok(h) = cc.window_handle() {
        let id = match h.as_raw() {
            RawWindowHandle::Xlib(h) => h.window as u32,
            RawWindowHandle::Xcb(h) => h.window.get(),
            _ => 0,
        };
        BAR.store(id, Relaxed);
        std::thread::spawn(stay_above);
    }
    // 도구 모음들이 접근성 정보를 내놓게 한다
    std::thread::spawn(tree::wake);
    if wayland() {
        eprintln!("{}", x().err().map(|e| e.to_string()).unwrap_or_default());
    }
}

/// 창 관리자는 아직 뜨지 않은 창의 부탁을 흘려듣는다. 뜬 다음에 한 번 더 부탁한다.
fn stay_above() {
    let Some((x, w)) = bar() else { return };
    for _ in 0..100 {
        std::thread::sleep(Duration::from_millis(100));
        if x.shown(w) {
            break;
        }
    }
    let above = x.atom("_NET_WM_STATE_ABOVE");
    let e = ClientMessageEvent::new(32, w, x.atom("_NET_WM_STATE"), [1, above, 0, 1, 0]);
    let _ = x.c.send_event(false, x.root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, e);
    let _ = x.c.sync();
}

fn bar() -> Option<(&'static X, u32)> {
    let w = BAR.load(Relaxed);
    X11.as_ref().filter(|_| w != 0).map(|x| (x, w))
}

pub fn visible() -> bool {
    bar().is_none_or(|(x, w)| x.shown(w))
}

pub fn is_front() -> bool {
    bar().is_some_and(|(x, w)| x.active() == w)
}

pub fn show(activate: bool) {
    let Some((x, w)) = bar() else { return };
    if !x.shown(w) {
        // 숨기면 창 관리자가 잊어버리므로 다시 적어 준다
        let state = ["_NET_WM_STATE_ABOVE", "_NET_WM_STATE_SKIP_TASKBAR", "_NET_WM_STATE_SKIP_PAGER"].map(|a| x.atom(a));
        let _ = x.c.change_property32(PropMode::REPLACE, w, x.atom("_NET_WM_STATE"), AtomEnum::ATOM, &state);
        if !activate {
            let _ = x.c.change_property32(PropMode::REPLACE, w, x.atom("_NET_WM_USER_TIME"), AtomEnum::CARDINAL, &[0]);
        } else {
            let _ = x.c.delete_property(w, x.atom("_NET_WM_USER_TIME"));
        }
        let _ = x.c.map_window(w);
        if let Some((px, py)) = *BAR_SPOT.lock().unwrap_or_else(|e| e.into_inner()) {
            let _ = x.c.configure_window(w, &ConfigureWindowAux::new().x(px).y(py));
        }
        let _ = x.c.sync();
    }
    if activate {
        x.activate(w);
    }
}

pub fn hide() {
    let Some((x, w)) = bar() else { return };
    *BAR_SPOT.lock().unwrap_or_else(|e| e.into_inner()) = x.area(w).map(|r| (r.x, r.y));
    // 창 관리자에게도 알리는 정식 숨기기(ICCCM)
    let _ = x.c.unmap_window(w);
    let e = UnmapNotifyEvent { response_type: UNMAP_NOTIFY_EVENT, sequence: 0, event: x.root, window: w, from_configure: false };
    let _ = x.c.send_event(false, x.root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, e);
    let _ = x.c.sync();
}

pub fn place_of_bar() -> Option<Rect> {
    bar().and_then(|(x, w)| x.area(w))
}

pub fn monitor_of_bar() -> i32 {
    0
}

static SCALE: AtomicU32 = AtomicU32::new(100);
static CLIP: Mutex<[i32; 4]> = Mutex::new([0; 4]);

/// 창 크기는 그대로 두고 보이는 자리만 남긴다. 나머지 자리는 뒤에 있는 앱이 눌린다.
pub fn clip(r: [i32; 4]) {
    *CLIP.lock().unwrap_or_else(|e| e.into_inner()) = r;
    let Some((x, w)) = bar() else { return };
    let r = if flat() { rounded(clipped(r)) } else { vec![clipped(r)] };
    let _ = x.c.shape_rectangles(shape::SO::SET, shape::SK::BOUNDING, ClipOrdering::UNSORTED, w, 0, 0, &r);
    let _ = x.c.shape_rectangles(shape::SO::SET, shape::SK::INPUT, ClipOrdering::UNSORTED, w, 0, 0, &r);
    let _ = x.c.flush();
}

/// 화면 효과 관리자가 없어 비치는 창을 그릴 수 없는지.
pub fn flat() -> bool {
    static FLAT: LazyLock<bool> = LazyLock::new(|| {
        let Some(x) = X11.as_ref() else { return false };
        x.c.get_selection_owner(x.atom("_NET_WM_CM_S0")).ok().and_then(|r| r.reply().ok()).is_some_and(|r| r.owner == 0)
    });
    *FLAT
}

/// 모서리가 둥근 자리를 한 줄씩 잘라 만든다.
fn rounded(r: Rectangle) -> Vec<Rectangle> {
    let k = SCALE.load(Relaxed) as f32 / 100.0;
    let round = (20.0 * k).min(r.height as f32 / 2.0).min(r.width as f32 / 2.0);
    let cut = |y: f32| if y < round { round - (round * round - (round - y).powi(2)).sqrt() } else { 0.0 };
    (0..r.height)
        .map(|y| {
            let at = y as f32 + 0.5;
            let c = cut(at.min(r.height as f32 - at)).round() as u16;
            Rectangle { x: r.x + c as i16, y: r.y + y as i16, width: (r.width - 2 * c).max(1), height: 1 }
        })
        .collect()
}

fn clipped([l, t, r, b]: [i32; 4]) -> Rectangle {
    Rectangle { x: l.max(0) as i16, y: t.max(0) as i16, width: (r - l.max(0)).max(1) as u16, height: (b - t.max(0)).max(1) as u16 }
}

/// 화면 좌표의 한 칸이 egui의 몇 점인지. 화면 좌표는 실제 픽셀이다.
pub fn unit(scale: f32) -> f32 {
    SCALE.store((scale * 100.0) as u32, Relaxed);
    scale
}

pub fn no_border(_: &str) {}

pub fn round(_: &str) {}

/// 유리 뒤의 화면. 창마다 따로 그려 둔 그림을 바 아래까지만 쌓아서 얻는다.
pub struct Source {
    pub mon: i32,
    still: unix::Still,
}

impl Source {
    pub fn open(mon: i32) -> Result<Self> {
        x()?;
        if flat() {
            bail!("화면 효과가 꺼져 있어요");
        }
        Ok(Self { mon, still: Default::default() })
    }

    pub fn next(&mut self, want: Rect, moved: bool) -> Result<Option<(Rect, Vec<u8>)>> {
        self.still.wait(moved);
        let (x, w) = bar().context("창이 없어요")?;
        let whole = x.area(x.root).context("화면 크기를 읽지 못했어요")?;
        let Some(a) = crate::glass::cross(want, whole) else { return Ok(None) };
        let px = under(x, &[x.outer(w)], true, a).context("뒤의 창을 읽지 못했어요")?;
        Ok(self.still.changed(px, moved).map(|px| (a, px)))
    }
}

// ── 화면 ──

/// 주 모니터가 항상 맨 앞이다.
pub fn monitors() -> Vec<Rect> {
    let Some(x) = X11.as_ref() else { return vec![Rect { x: 0, y: 0, w: 1920, h: 1080 }] };
    let mut l: Vec<(bool, Rect)> = x.c.randr_get_monitors(x.root, true).ok().and_then(|r| r.reply().ok()).map(|r| r.monitors.iter().map(|m| (m.primary, Rect { x: m.x as i32, y: m.y as i32, w: m.width as i32, h: m.height as i32 })).collect()).unwrap_or_default();
    l.retain(|(_, r)| r.w > 0 && r.h > 0);
    l.sort_by_key(|(p, _)| !p);
    if l.is_empty() && let Some(r) = x.area(x.root) {
        l.push((true, r));
    }
    l.into_iter().map(|m| m.1).collect()
}

/// `area`를 `w`×`h` 크기의 BGRA로 찍는다. 우리 창이 있던 자리는 그 뒤의 창으로 메운다.
pub fn grab(area: Rect, w: i32, h: i32) -> Result<Vec<u8>> {
    let x = x()?;
    let whole = x.area(x.root).context("화면 크기를 읽지 못했어요")?;
    let a = crate::glass::cross(area, whole).context("화면 밖이에요")?;
    let mut px = image(x, x.root, a.x, a.y, a.w, a.h).context("화면을 찍지 못했어요")?;
    let own: Vec<(u32, Rect)> = x.stack().into_iter().filter(|w| x.own(*w) && x.shown(*w)).filter_map(|w| Some((x.outer(w), seen(x, w)?))).collect();
    for (_, r) in &own {
        if let Some(hole) = crate::glass::cross(*r, a) {
            let skip: Vec<u32> = own.iter().map(|o| o.0).collect();
            let Some(fill) = under(x, &skip, false, hole) else { continue };
            for y in 0..hole.h {
                let (s, d) = ((y * hole.w * 4) as usize, (((y + hole.y - a.y) * a.w + hole.x - a.x) * 4) as usize);
                px[d..d + (hole.w * 4) as usize].copy_from_slice(&fill[s..s + (hole.w * 4) as usize]);
            }
        }
    }
    // 화면 밖으로 나간 부분은 검게 둔다
    if a != area {
        let mut all = vec![0; (area.w * area.h * 4) as usize];
        for y in 0..a.h {
            let (from, to) = ((y * a.w * 4) as usize, (((y + a.y - area.y) * area.w + a.x - area.x) * 4) as usize);
            all[to..to + (a.w * 4) as usize].copy_from_slice(&px[from..from + (a.w * 4) as usize]);
        }
        px = all;
    }
    for p in px.as_chunks_mut::<4>().0 {
        p[3] = 255;
    }
    if (w, h) == (area.w, area.h) {
        return Ok(px);
    }
    let img: image::ImageBuffer<image::Rgba<u8>, _> = image::ImageBuffer::from_raw(area.w as u32, area.h as u32, px).context("그림 크기")?;
    Ok(if w < area.w { image::imageops::thumbnail(&img, w as u32, h as u32) } else { image::imageops::resize(&img, w as u32, h as u32, image::imageops::FilterType::Triangle) }.into_raw())
}

/// 우리 창이 실제로 보이는 자리.
fn seen(x: &X, w: u32) -> Option<Rect> {
    let r = x.area(w)?;
    if w != BAR.load(Relaxed) {
        return Some(r);
    }
    let c = clipped(*CLIP.lock().unwrap_or_else(|e| e.into_inner()));
    crate::glass::cross(r, Rect { x: r.x + c.x as i32, y: r.y + c.y as i32, w: c.width as i32, h: c.height as i32 })
}

/// 24·32비트 화면의 점을 그대로 읽는다.
fn image(x: &X, d: u32, l: i32, t: i32, w: i32, h: i32) -> Option<Vec<u8>> {
    let r = x.c.get_image(ImageFormat::Z_PIXMAP, d, l as i16, t as i16, w as u16, h as u16, !0).ok()?.reply().ok()?;
    (r.data.len() >= (w * h * 4) as usize && r.depth >= 24).then_some(r.data)
}

/// 화면 효과 관리자가 창마다 따로 그려 둔 그림으로 `hole`을 다시 쌓는다. `skip`의 창은 뺀다.
/// `below`면 그 창보다 위에 있는 창도 뺀다. 관리자가 없으면 None.
fn under(x: &X, skip: &[u32], below: bool, hole: Rect) -> Option<Vec<u8>> {
    let mut tree = x.c.query_tree(x.root).ok()?.reply().ok()?.children;
    if below && let Some(i) = tree.iter().position(|w| skip.contains(w)) {
        tree.truncate(i);
    }
    tree.retain(|w| !skip.contains(w));
    // 묻기를 한꺼번에 보내고 대답을 모아 받는다
    let asked: Vec<_> = tree.iter().filter_map(|w| Some((*w, x.c.get_window_attributes(*w).ok()?, x.c.get_geometry(*w).ok()?))).collect();
    let mut wins = vec![];
    for (w, a, g) in asked {
        let (Ok(a), Ok(g)) = (a.reply(), g.reply()) else { continue };
        let r = Rect { x: g.x as i32, y: g.y as i32, w: g.width as i32, h: g.height as i32 };
        if a.map_state == MapState::VIEWABLE
            && a.class == WindowClass::INPUT_OUTPUT
            && let Some(part) = crate::glass::cross(r, hole)
        {
            wins.push((w, r, g.depth, part));
        }
    }
    // 자리를 다 덮는 불투명한 창보다 아래는 볼 필요가 없다
    let from = wins.iter().rposition(|w| w.2 != 32 && w.3 == hole);
    let mut fill = from.is_none().then(|| wallpaper(x, hole)).flatten().unwrap_or_else(|| vec![40; (hole.w * hole.h * 4) as usize]);
    let mut any = false;
    for (w, r, depth, part) in wins.drain(from.unwrap_or(0)..) {
        let id = x.c.generate_id().ok()?;
        if x.c.composite_name_window_pixmap(w, id).ok().and_then(|c| c.check().ok()).is_none() {
            continue;
        }
        let got = image(x, id, part.x - r.x, part.y - r.y, part.w, part.h);
        let _ = x.c.free_pixmap(id);
        let Some(got) = got else { continue };
        any = true;
        let row = (part.w * 4) as usize;
        for y in 0..part.h {
            let s = &got[y as usize * row..][..row];
            let d = (((y + part.y - hole.y) * hole.w + part.x - hole.x) * 4) as usize;
            let d = &mut fill[d..d + row];
            if depth != 32 {
                d.copy_from_slice(s);
                continue;
            }
            // 32비트 창은 투명한 만큼 뒤가 비친다
            for (d, s) in d.as_chunks_mut::<4>().0.iter_mut().zip(s.as_chunks::<4>().0) {
                let left = 255 - s[3] as u32;
                for k in 0..3 {
                    d[k] = (s[k] as u32 + d[k] as u32 * left / 255).min(255) as u8;
                }
            }
        }
    }
    any.then_some(fill)
}

/// 창이 하나도 없는 자리의 바탕 그림.
fn wallpaper(x: &X, a: Rect) -> Option<Vec<u8>> {
    let id = *x.list(x.root, "_XROOTPMAP_ID").first()?;
    image(x, id, a.x, a.y, a.w, a.h)
}

// ── 창 ──

pub fn elements(windows: &[(isize, usize)], wait: Duration) -> Vec<Vec<Element>> {
    let Ok(x) = x() else { return vec![Vec::new(); windows.len()] };
    let list: Vec<_> = windows.iter().map(|&(w, max)| (x.pid(w as u32), x.title(w as u32), x.area(w as u32).unwrap_or_default(), max)).collect();
    tree::elements(list, wait)
}

pub use tree::{Grip, touch};

pub fn page(w: isize, max: usize) -> String {
    let Ok(x) = x() else { return String::new() };
    tree::page(look(x, w as u32), max)
}

/// 창을 내리거나 키우거나 닫는다.
pub fn window(w: isize, what: &str) -> bool {
    let Ok(x) = x() else { return false };
    let (w, max) = (w as u32, [x.atom("_NET_WM_STATE_MAXIMIZED_VERT"), x.atom("_NET_WM_STATE_MAXIMIZED_HORZ")]);
    match what {
        "minimize" => x.tell(w, "WM_CHANGE_STATE", [3, 0, 0, 0, 0]),
        "maximize" => x.tell(w, "_NET_WM_STATE", [1, max[0], max[1], 2, 0]),
        "restore" => {
            x.tell(w, "_NET_WM_STATE", [0, max[0], max[1], 2, 0]);
            x.activate(w);
        }
        "close" => x.tell(w, "_NET_CLOSE_WINDOW", [0, 2, 0, 0, 0]),
        _ => return false,
    }
    true
}

pub fn window_key(_: &str) -> Option<&'static str> {
    None
}

pub fn window_at(px: i32, py: i32) -> isize {
    let Ok(x) = x() else { return 0 };
    let hit = |w: &u32| {
        let r = if x.own(*w) { seen(x, *w) } else { x.area(*w) };
        r.is_some_and(|r| px >= r.x && py >= r.y && px < r.x + r.w && py < r.y + r.h) && x.shown(*w)
    };
    x.stack().into_iter().find(hit).unwrap_or(0) as isize
}

pub fn place(w: isize) -> Option<Rect> {
    let x = x().ok()?;
    x.shown(w as u32).then(|| x.area(w as u32))?
}

fn look(x: &X, w: u32) -> (u32, String, Rect) {
    (x.pid(w), x.title(w), x.area(w).unwrap_or_default())
}

pub fn at(px: i32, py: i32) -> Option<Spot> {
    let x = x().ok()?;
    tree::at(look(x, window_at(px, py) as u32), px, py)
}

pub fn focused() -> Option<Spot> {
    let x = x().ok()?;
    tree::focused(look(x, x.active()))
}

pub fn front() -> Window {
    let Ok(x) = x() else { return Window { hwnd: 0, title: String::new(), app: String::new() } };
    let w = x.active();
    if w == 0 {
        return Window { hwnd: 0, title: String::new(), app: String::new() };
    }
    Window { hwnd: w as isize, title: x.title(w), app: x.app(w) }
}

/// 보이는 창들, 위에서부터.
pub fn windows() -> Vec<Window> {
    let Ok(x) = x() else { return vec![] };
    let skip = [x.atom("_NET_WM_WINDOW_TYPE_DESKTOP"), x.atom("_NET_WM_WINDOW_TYPE_DOCK")];
    let list = x.stack().into_iter().filter(|w| !x.own(*w) && !x.list(*w, "_NET_WM_WINDOW_TYPE").iter().any(|t| skip.contains(t)));
    list.map(|w| Window { hwnd: w as isize, title: x.title(w), app: String::new() }).filter(|w| !w.title.is_empty()).collect()
}

pub fn focus(name: &str) -> Option<String> {
    let x = x().ok()?;
    let want = name.to_lowercase();
    let found = windows().into_iter().find(|w| w.title.to_lowercase().contains(&want))?;
    x.activate(found.hwnd as u32);
    Some(found.title)
}

/// 우리 창이 앞에 있으면 사용자가 쓰던 창으로 돌려준다. 보안 창은 건너뛴다. 안 그러면 글자가 우리 입력칸에 들어간다.
pub fn leave_own() {
    let Ok(x) = x() else { return };
    if !x.own(x.active()) {
        return;
    }
    if let Some(w) = windows().into_iter().map(|w| w.hwnd as u32).find(|w| x.shown(*w) && !crate::act::SECRET.contains(&x.app(*w).as_str())) {
        x.activate(w);
        std::thread::sleep(Duration::from_millis(80));
    }
}

/// AI가 누를 자리에 우리 창이 있으면 살아 있는 동안 클릭이 뒤로 통과하게 한다. AI가 자기 확인 단추를 누르는 일도 막는다.
pub struct Through(Option<u32>);

impl Through {
    pub fn at(px: i32, py: i32) -> Self {
        let Ok(x) = x() else { return Self(None) };
        let w = window_at(px, py) as u32;
        if !x.own(w) {
            return Self(None);
        }
        let _ = x.c.shape_rectangles(shape::SO::SET, shape::SK::INPUT, ClipOrdering::UNSORTED, w, 0, 0, &[]);
        let _ = x.c.sync();
        Self(Some(w))
    }
}

impl Drop for Through {
    fn drop(&mut self) {
        let (Some(w), Some(x)) = (self.0, X11.as_ref()) else { return };
        std::thread::sleep(Duration::from_millis(30));
        if w == BAR.load(Relaxed) {
            clip(*CLIP.lock().unwrap_or_else(|e| e.into_inner()));
        } else {
            let _ = x.c.shape_mask(shape::SO::SET, shape::SK::INPUT, w, 0, 0, x11rb::NONE);
            let _ = x.c.flush();
        }
    }
}

// ── 입력 ──

pub fn cursor() -> Point {
    let p = X11.as_ref().and_then(|x| x.c.query_pointer(x.root).ok()?.reply().ok());
    p.map_or(Point { x: 0, y: 0 }, |p| Point { x: p.root_x as i32, y: p.root_y as i32 })
}

pub fn put(px: i32, py: i32) -> Result<()> {
    x()?.fake(MOTION_NOTIFY_EVENT, 0, px, py)
}

pub fn button(b: Button, down: bool) -> Result<()> {
    let n = match b {
        Button::Left => 1,
        Button::Middle => 2,
        Button::Right => 3,
    };
    x()?.fake(if down { BUTTON_PRESS_EVENT } else { BUTTON_RELEASE_EVENT }, n, 0, 0)
}

/// 한 칸. 양수면 아래(`side`면 오른쪽).
pub fn wheel(n: i32, side: bool) -> Result<()> {
    let b = 4 + (n > 0) as u8 + if side { 2 } else { 0 };
    let x = x()?;
    x.fake(BUTTON_PRESS_EVENT, b, 0, 0)?;
    x.fake(BUTTON_RELEASE_EVENT, b, 0, 0)
}

/// (가상 키, 떼기)
pub fn keys(list: &[(u16, bool)]) -> Result<()> {
    let x = x()?;
    for &(vk, up) in list {
        let sym = keysym::keysym(vk).with_context(|| format!("이 자판에 없는 키예요 ({vk:#x})"))?;
        x.fake(if up { KEY_RELEASE_EVENT } else { KEY_PRESS_EVENT }, x.code(sym)?.0, 0, 0)?;
    }
    Ok(())
}

pub fn letter(c: char) -> Result<()> {
    let x = x()?;
    let (code, shift) = x.code(keysym::letter(c))?;
    let left = if shift { Some(x.code(0xFFE1)?.0) } else { None };
    if let Some(s) = left {
        x.fake(KEY_PRESS_EVENT, s, 0, 0)?;
    }
    let r = x.fake(KEY_PRESS_EVENT, code, 0, 0).and_then(|_| x.fake(KEY_RELEASE_EVENT, code, 0, 0));
    if let Some(s) = left {
        x.fake(KEY_RELEASE_EVENT, s, 0, 0)?;
    }
    r
}

/// 눌린 채로 남은 조합 키와 왼쪽 단추를 뗀다.
pub fn unstick() {
    let Ok(x) = x() else { return };
    let down = x.c.query_keymap().ok().and_then(|r| r.reply().ok()).map(|r| r.keys).unwrap_or_default();
    for sym in [0xFFE1, 0xFFE3, 0xFFE9, 0xFFEB] {
        if let Ok((c, _)) = x.code(sym)
            && down[c as usize / 8] & (1 << (c % 8)) != 0
        {
            let _ = x.fake(KEY_RELEASE_EVENT, c, 0, 0);
        }
    }
    let p = x.c.query_pointer(x.root).ok().and_then(|r| r.reply().ok());
    if p.is_some_and(|p| p.mask.contains(KeyButMask::BUTTON1)) {
        let _ = x.fake(BUTTON_RELEASE_EVENT, 1, 0, 0);
    }
}

fn down(c: &impl x11rb::connection::Connection, code: u8) -> bool {
    c.query_keymap().ok().and_then(|r| r.reply().ok()).is_some_and(|r| r.keys[code as usize / 8] >> (code % 8) & 1 == 1)
}

/// 사용자가 이 키를 지금 누르고 있는지.
pub fn pressed(vk: u16) -> bool {
    X11.as_ref().is_some_and(|x| keysym::keysym(vk).and_then(|s| x.code(s).ok()).is_some_and(|k| down(&x.c, k.0)))
}

/// 컴퓨터를 켤 때 함께 켤지 정하거나 알아본다.
pub fn at_login(set: Option<bool>) -> bool {
    let dir = std::env::var_os("XDG_CONFIG_HOME").map_or_else(|| home().join(".config"), PathBuf::from).join("autostart");
    let file = dir.join("wing.desktop");
    // AppImage로 켰으면 풀린 자리가 아니라 원래 파일을 켜야 한다
    let me = std::env::var_os("APPIMAGE").map(PathBuf::from).or_else(|| std::env::current_exe().ok());
    match (set, me) {
        (Some(true), Some(me)) => {
            let _ = std::fs::create_dir_all(&dir);
            let _ = std::fs::write(&file, format!("[Desktop Entry]\nType=Application\nName=Wing\nExec=\"{}\"\n", me.display()));
        }
        (Some(_), _) => drop(std::fs::remove_file(&file)),
        _ => {}
    }
    file.exists()
}

/// 창 없이 돌 때 사용자에게 묻는다.
pub fn sure(text: &str) -> bool {
    let ok = |cmd: &str, args: &[&str]| Command::new(cmd).args(args).status().is_ok_and(|s| s.success());
    if find("zenity").is_some() { ok("zenity", &["--question", "--no-markup", "--title", "Wing", "--text", text]) } else { ok("kdialog", &["--title", "Wing", "--yesno", text]) }
}

pub fn console() {}

/// 단축키와 사용자 입력을 지켜보는 스레드.
pub fn watch(hotkey: Hotkey) {
    std::thread::spawn(move || {
        if let Err(e) = listen(hotkey) {
            eprintln!("입력을 지켜보지 못해요: {e:#}");
        }
    });
}

fn listen(hotkey: Hotkey) -> Result<()> {
    let (c, screen) = x11rb::connect(None)?;
    let root = c.setup().roots[screen].root;
    let shared = X11.as_ref().context("X11")?;
    let key = if hotkey.vk == 0 { 0 } else { shared.code(keysym::keysym(hotkey.vk).context("단축키")?)?.0 };
    let lens = shared.code(0x6C)?.0;
    let esc = shared.code(0xFF1B)?.0;
    let mut mods = ModMask::default();
    for (on, m) in [(hotkey.ctrl, ModMask::CONTROL), (hotkey.alt, ModMask::M1), (hotkey.shift, ModMask::SHIFT)] {
        if on {
            mods |= m;
        }
    }
    let mut free = true;
    // Num Lock과 Caps Lock이 켜져 있어도 듣는다
    for extra in [ModMask::default(), ModMask::LOCK, ModMask::M2, ModMask::LOCK | ModMask::M2] {
        if key == 0 {
            break;
        }
        let _ = c.grab_key(false, root, ModMask::M1 | ModMask::SHIFT | extra, lens, GrabMode::ASYNC, GrabMode::ASYNC)?.check();
        free &= c.grab_key(false, root, mods | extra, key, GrabMode::ASYNC, GrabMode::ASYNC)?.check().is_ok();
    }
    if !free {
        tell(Event::HotkeyTaken);
    }
    c.xinput_xi_query_version(2, 2)?.reply()?;
    // 우리가 보내는 가짜 입력은 XTEST 장치에서 나온다
    let fake: Vec<u16> = c.xinput_xi_query_device(xinput::Device::ALL)?.reply()?.infos.iter().filter(|d| String::from_utf8_lossy(&d.name).contains("XTEST")).map(|d| d.deviceid).collect();
    let mask = xinput::XIEventMask::RAW_KEY_PRESS | xinput::XIEventMask::RAW_BUTTON_PRESS | xinput::XIEventMask::RAW_MOTION;
    c.xinput_xi_select_events(root, &[xinput::EventMask { deviceid: xinput::Device::ALL_MASTER.into(), mask: vec![mask] }])?.check()?;
    c.flush()?;
    static HELD: AtomicBool = AtomicBool::new(false);
    loop {
        match c.wait_for_event()? {
            XEvent::KeyPress(e) if e.detail == key => {
                // 누르고 있으면 되풀이해서 온다
                if !HELD.swap(true, Relaxed) {
                    tell(Event::Hotkey);
                }
            }
            // 꾹 누르고 있어도 뗐다 누른 것처럼 되풀이해서 오므로 정말 뗐는지 본다
            XEvent::KeyRelease(e) if e.detail == key => HELD.store(down(&c, key), Relaxed),
            XEvent::KeyPress(e) if e.detail == lens => tell(Event::Lens),
            XEvent::XinputRawKeyPress(e) if !fake.contains(&e.sourceid) => touched(e.detail == esc as u32),
            XEvent::XinputRawButtonPress(e) if !fake.contains(&e.sourceid) => touched(false),
            XEvent::XinputRawMotion(e) if !fake.contains(&e.sourceid) => touched(false),
            _ => {}
        }
    }
}

// ── 앱 ──

/// 모델 파일을 고르는 창. 따로 만든 스레드에서 부른다.
pub fn pick() -> Option<PathBuf> {
    let title = "모델 파일 고르기";
    let kde = std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.contains("KDE"));
    let zenity = || output("zenity", &["--file-selection", "--title", title, "--file-filter", "AI 모델 | *.gguf"]);
    let kdialog = || output("kdialog", &["--title", title, "--getopenfilename", ".", "AI 모델 (*.gguf)"]);
    let first = if kde { find("kdialog") } else { find("zenity") };
    let s = match (kde, first.is_some()) {
        (true, true) | (false, false) => kdialog(),
        _ => zenity(),
    };
    s.filter(|s| !s.is_empty()).map(PathBuf::from)
}

struct Entry {
    names: Vec<String>,
    exec: String,
    terminal: bool,
}

/// .desktop 파일의 첫 묶음만 읽는다.
fn entry(text: &str) -> Option<Entry> {
    let mut e = Entry { names: vec![], exec: String::new(), terminal: false };
    let lines = text.lines().map(str::trim).skip_while(|l| *l != "[Desktop Entry]").skip(1).take_while(|l| !l.starts_with('['));
    for (k, v) in lines.filter_map(|l| l.split_once('=')).map(|(k, v)| (k.trim(), v.trim())) {
        match k {
            "NoDisplay" | "Hidden" if v == "true" => return None,
            "Type" if v != "Application" => return None,
            "Terminal" => e.terminal = v == "true",
            "Exec" => e.exec = v.into(),
            "Name" | "GenericName" | "Name[ko]" | "GenericName[ko]" => e.names.push(v.into()),
            _ => {}
        }
    }
    (!e.exec.is_empty() && !e.names.is_empty()).then_some(e)
}

/// 실행 줄을 낱말로. 파일을 받는 %f 같은 자리는 뺀다.
fn words(exec: &str) -> Vec<String> {
    let (mut out, mut now, mut quoted, mut any) = (vec![], String::new(), false, false);
    let mut it = exec.chars();
    while let Some(c) = it.next() {
        match c {
            '"' => (quoted, any) = (!quoted, true),
            '\\' => now.extend(it.next()),
            '%' => match it.next() {
                Some('%') => now.push('%'),
                _ => continue,
            },
            c if c.is_whitespace() && !quoted => {
                if any || !now.is_empty() {
                    out.push(std::mem::take(&mut now));
                }
                any = false;
            }
            c => now.push(c),
        }
    }
    if any || !now.is_empty() {
        out.push(now);
    }
    out
}

/// 앱 메뉴에서 이름이 가장 비슷한 앱.
pub fn find_app(name: &str) -> Option<(String, String)> {
    let share = std::env::var("XDG_DATA_DIRS").ok().filter(|s| !s.is_empty()).unwrap_or("/usr/local/share:/usr/share".into());
    let mut dirs = vec![xdg("XDG_DATA_HOME", ".local/share")];
    dirs.extend(share.split(':').map(PathBuf::from));
    dirs.extend(["/var/lib/flatpak/exports/share", "/var/lib/snapd/desktop"].map(PathBuf::from));
    dirs.push(home().join(".local/share/flatpak/exports/share"));
    let files = dirs.iter().flat_map(|d| std::fs::read_dir(d.join("applications")).into_iter().flatten().flatten()).map(|e| e.path());
    files
        .filter(|p| p.extension().is_some_and(|x| x == "desktop"))
        .filter_map(|p| {
            let e = entry(&std::fs::read_to_string(&p).ok()?)?;
            let score = e.names.iter().map(String::as_str).chain(p.file_stem()?.to_str()).filter_map(|n| unix::close(n, name)).min()?;
            Some((score, p, e.names[0].clone()))
        })
        .min_by_key(|f| f.0)
        .map(|(_, p, n)| (p.to_string_lossy().into_owned(), n))
}

pub fn shell(what: &str) -> Result<()> {
    let mut c;
    if what.ends_with(".desktop") {
        let e = std::fs::read_to_string(what).ok().and_then(|t| entry(&t)).with_context(|| format!("열지 못했어요: {what}"))?;
        let mut all = words(&e.exec);
        if e.terminal {
            all.splice(0..0, ["x-terminal-emulator".into(), "-e".into()]);
        }
        if all.is_empty() {
            bail!("열지 못했어요: {what}");
        }
        c = Command::new(all.remove(0));
        c.args(all);
    } else {
        c = Command::new("xdg-open");
        c.arg(what);
    }
    let mut child = quiet(&mut c).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).current_dir(home()).spawn().with_context(|| format!("열지 못했어요: {what}"))?;
    // 바로 실패하면 알려 주고, 아니면 끝날 때까지 뒤에서 기다려 준다
    let end = Instant::now() + Duration::from_millis(300);
    while Instant::now() < end {
        if let Some(s) = child.try_wait()? {
            if !s.success() {
                bail!("열지 못했어요: {what}");
            }
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// 이름으로 찾지 못했을 때 아는 앱.
pub fn known(name: &str) -> Option<&'static str> {
    match name {
        "탐색기" | "파일 탐색기" | "파일" | "files" | "file explorer" | "file manager" => Some("."),
        _ => None,
    }
}

pub fn sharp() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop() {
        let e = entry("[Desktop Entry]\nType=Application\nName=Files\nName[ko]=파일\nExec=nautilus --new-window %U\n[Desktop Action x]\nExec=no").unwrap();
        assert_eq!(e.names, ["Files", "파일"]);
        assert_eq!(words(&e.exec), ["nautilus", "--new-window"]);
        assert_eq!(words(r#""/opt/My App/run" --x="a b" %f"#), ["/opt/My App/run", "--x=a b"]);
        assert!(entry("[Desktop Entry]\nName=x\nExec=x\nNoDisplay=true").is_none());
    }
}
