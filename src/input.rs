//! 마우스·키보드를 보내고, 사용자가 직접 움직이면 양보한다.
use crate::config::Hotkey;
pub use crate::sys::cursor;
use crate::sys;
use anyhow::{Result, bail};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};

static START: LazyLock<Instant> = LazyLock::new(Instant::now);
/// 사용자가 마지막으로 직접 만진 시각(ms)
static TOUCHED: AtomicU64 = AtomicU64::new(0);
/// 모두 멈추기. 새 작업을 시작할 때 풀린다.
pub static STOP: AtomicBool = AtomicBool::new(false);
/// AI가 조작하는 중일 때만 사용자 입력과 Esc 두 번을 본다.
pub static WORKING: AtomicBool = AtomicBool::new(false);
/// AI가 누른 채로 둔 키
static HELD: Mutex<Vec<u16>> = Mutex::new(Vec::new());
static NOTIFY: OnceLock<Box<dyn Fn(Event) + Send + Sync>> = OnceLock::new();

pub enum Event {
    Hotkey,
    Lens,
    Stop,
    HotkeyTaken,
}

fn now() -> u64 {
    START.elapsed().as_millis() as u64
}

pub fn stopped() -> bool {
    STOP.load(Relaxed)
}

/// 손을 뗄 때까지 기다린다. 그동안 사용자가 만졌으면 true.
pub fn yield_to_user() -> bool {
    let mut waited = false;
    while !stopped() {
        let t = TOUCHED.load(Relaxed);
        if t == 0 || now().saturating_sub(t) > 900 {
            break;
        }
        waited = true;
        std::thread::sleep(Duration::from_millis(40));
    }
    waited
}

pub fn sleep(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    while !stopped() {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        std::thread::sleep(left.min(Duration::from_millis(20)));
    }
}

/// `ms` 동안 부드럽게 옮긴다.
pub fn move_to(x: i32, y: i32, ms: u64) -> Result<()> {
    let from = cursor();
    let steps = (ms / 10).max(1);
    for i in 1..=steps {
        if stopped() {
            bail!("멈췄어요");
        }
        let t = i as f32 / steps as f32;
        let t = t * t * (3.0 - 2.0 * t);
        let (px, py) = (from.x + ((x - from.x) as f32 * t).round() as i32, from.y + ((y - from.y) as f32 * t).round() as i32);
        sys::put(px, py)?;
        if i < steps {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Button {
    Left,
    Right,
    Middle,
}

pub fn click(button: Button, count: u32) -> Result<()> {
    for i in 0..count.clamp(1, 3) {
        if i > 0 {
            std::thread::sleep(Duration::from_millis(50));
        }
        sys::button(button, true)?;
        std::thread::sleep(Duration::from_millis(20));
        sys::button(button, false)?;
    }
    Ok(())
}

pub fn drag(path: &[(i32, i32)], button: Button, ms: u64) -> Result<()> {
    let Some(&(x, y)) = path.first() else { return Ok(()) };
    move_to(x, y, ms.min(250))?;
    sys::button(button, true)?;
    std::thread::sleep(Duration::from_millis(60));
    let each = (ms.max(150) / (path.len() as u64 - 1).max(1)).max(8);
    let moved = path[1..].iter().try_for_each(|&(x, y)| move_to(x, y, each));
    std::thread::sleep(Duration::from_millis(60));
    // 중간에 멈춰도 단추는 꼭 뗀다
    sys::button(button, false)?;
    moved
}

/// 그림의 획 하나. 점이 촘촘하니 빠르게 잇는다.
pub fn stroke(path: &[(i32, i32)]) -> Result<()> {
    drag(path, Button::Left, path.len() as u64 * 9)
}

/// 양수면 아래·오른쪽으로 `n`칸.
pub fn scroll(dx: i32, dy: i32) -> Result<()> {
    #[cfg(target_os = "android")]
    return sys::scroll(dx, dy);
    #[cfg(not(target_os = "android"))]
    {
    for (n, side) in [(dy, false), (dx, true)] {
        for _ in 0..n.unsigned_abs().min(60) {
            if stopped() {
                bail!("멈췄어요");
            }
            sys::wheel(n.signum(), side)?;
            std::thread::sleep(Duration::from_millis(12));
        }
    }
    Ok(())
    }
}

/// 한글도 자판 상태와 상관없이 그대로 들어간다.
pub fn type_text(text: &str) -> Result<()> {
    #[cfg(target_os = "android")]
    return sys::text(text);
    #[cfg(not(target_os = "android"))]
    {
    for c in text.replace("\r\n", "\n").chars() {
        if stopped() {
            bail!("멈췄어요");
        }
        match c {
            '\n' => press("enter", 1)?,
            '\t' => press("tab", 1)?,
            _ => {
                sys::letter(c)?;
            }
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    Ok(())
    }
}

pub fn parse_keys(keys: &str) -> Result<Vec<u16>> {
    let text = keys.trim().to_lowercase();
    let mut parts: Vec<&str> = text.split('+').map(str::trim).filter(|p| !p.is_empty()).collect();
    if text == "+" || text.ends_with("++") {
        parts.push("plus");
    }
    let mut list = Vec::new();
    for p in parts {
        if let Some(v) = vk(p) {
            list.push(v);
        } else {
            // ?나 ! 같은 글자는 자판에서 shift와 함께 찾는다
            let mut c = p.chars();
            let (Some(ch), None) = (c.next(), c.next()) else { bail!("모르는 키: {p}") };
            list.extend(sys::on_board(ch).ok_or_else(|| anyhow::anyhow!("모르는 키: {p}"))?);
        }
    }
    if list.is_empty() {
        bail!("누를 키가 없어요");
    }
    Ok(list)
}

fn vk(name: &str) -> Option<u16> {
    #[cfg(target_os = "android")]
    if let Some(v) = [("back", 0x1B), ("recents", 0x5D), ("home", 0x24), ("erase", 0x08), ("clear", 0x0C), ("hide", 0x28), ("notifications", 0x2C)].iter().find(|k| k.0 == name) {
        return Some(v.1);
    }
    Some(match name {
        "ctrl" | "control" => 0x11,
        "alt" | "option" => 0x12,
        "shift" => 0x10,
        "win" | "super" | "meta" | "cmd" | "windows" => 0x5B,
        "enter" | "return" => 0x0D,
        "tab" => 0x09,
        "esc" | "escape" => 0x1B,
        "space" => 0x20,
        "backspace" => 0x08,
        "delete" | "del" => 0x2E,
        "insert" => 0x2D,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" | "page_up" | "pgup" => 0x21,
        "pagedown" | "page_down" | "pgdn" => 0x22,
        "left" | "arrowleft" => 0x25,
        "up" | "arrowup" => 0x26,
        "right" | "arrowright" => 0x27,
        "down" | "arrowdown" => 0x28,
        "printscreen" => 0x2C,
        "capslock" => 0x14,
        "hangul" | "한영" => 0x15,
        "hanja" | "한자" => 0x19,
        "menu" | "apps" | "contextmenu" => 0x5D,
        "numlock" => 0x90,
        "scrolllock" => 0x91,
        "pause" => 0x13,
        "lshift" => 0xA0,
        "rshift" => 0xA1,
        "lctrl" => 0xA2,
        "rctrl" => 0xA3,
        "lalt" => 0xA4,
        "ralt" => 0xA5,
        "browserback" => 0xA6,
        "browserforward" => 0xA7,
        "num*" => 0x6A,
        "num+" | "numplus" => 0x6B,
        "num-" | "numminus" => 0x6D,
        "num." => 0x6E,
        "num/" => 0x6F,
        "stopmedia" => 0xB2,
        "volumeup" => 0xAF,
        "volumedown" => 0xAE,
        "mute" | "volumemute" => 0xAD,
        "playpause" => 0xB3,
        "nexttrack" => 0xB0,
        "prevtrack" => 0xB1,
        "plus" | "=" => 0xBB,
        "-" | "minus" => 0xBD,
        "," => 0xBC,
        "." => 0xBE,
        "/" => 0xBF,
        ";" => 0xBA,
        "`" => 0xC0,
        "[" => 0xDB,
        "\\" => 0xDC,
        "]" => 0xDD,
        "'" => 0xDE,
        _ => {
            if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()).filter(|n| (1..=24).contains(n)) {
                return Some(0x6F + n);
            }
            if let Some(n) = name.strip_prefix("num").and_then(|n| n.parse::<u16>().ok()).filter(|n| *n <= 9) {
                return Some(0x60 + n);
            }
            let mut c = name.chars();
            match (c.next(), c.next()) {
                (Some(ch), None) if ch.is_ascii_alphanumeric() => ch.to_ascii_uppercase() as u16,
                _ => return None,
            }
        }
    })
}

fn held() -> std::sync::MutexGuard<'static, Vec<u16>> {
    HELD.lock().unwrap_or_else(|e| e.into_inner())
}

/// 누른 채로 둔다. `up`이나 `release_all`까지 눌려 있다.
pub fn down(keys: &str) -> Result<()> {
    for v in parse_keys(keys)? {
        // 먼저 적어 두어야 중간에 막혀도 꼭 떼어진다
        held().push(v);
        sys::keys(&[(v, false)])?;
    }
    Ok(())
}

pub fn up(keys: &str) -> Result<()> {
    for v in parse_keys(keys)?.into_iter().rev() {
        held().retain(|h| *h != v);
        sys::keys(&[(v, true)])?;
    }
    Ok(())
}

/// 지금 누른 채로 둔 키가 들어 있는지.
pub fn holding(vk: u16) -> bool {
    held().contains(&vk)
}

/// `ms` 동안 꾹 누른다. 진짜 자판처럼 잠시 뒤부터 되풀이해서 눌린다.
pub fn hold(keys: &str, ms: u64) -> Result<()> {
    let last = parse_keys(keys)?.pop();
    let end = Instant::now() + Duration::from_millis(ms);
    let mut r = down(keys);
    sleep(ms.min(400));
    while r.is_ok() && !stopped() && Instant::now() < end {
        if let Some(v) = last.filter(|v| !matches!(v, 0x10..=0x12 | 0x5B | 0xA0..=0xA5)) {
            r = sys::keys(&[(v, false)]);
        }
        sleep(33.min(end.saturating_duration_since(Instant::now()).as_millis() as u64));
    }
    up(keys)?;
    r
}

/// 글자를 진짜 자판 키로 친다. 게임처럼 글자 입력을 받지 않는 프로그램에 쓴다.
pub fn tap_out(text: &str) -> Result<()> {
    // 치기 전에 모두 확인해서 반만 들어가는 일이 없게 한다
    let all = text.chars().map(|c| sys::on_board(c).ok_or_else(|| anyhow::anyhow!("'{c}'는 자판에 없어요. type을 쓰세요"))).collect::<Result<Vec<_>>>()?;
    for keys in all {
        if stopped() {
            bail!("멈췄어요");
        }
        let pressed = sys::keys(&keys.iter().map(|&v| (v, false)).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(30));
        sys::keys(&keys.iter().rev().map(|&v| (v, true)).collect::<Vec<_>>())?;
        pressed?;
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

/// `ctrl+k ctrl+s`처럼 띄어 쓰면 차례로 누른다.
pub fn press(keys: &str, times: u32) -> Result<()> {
    let all = keys.split_whitespace().map(parse_keys).collect::<Result<Vec<_>>>()?;
    for list in (0..times.clamp(1, 50)).flat_map(|_| &all) {
        if stopped() {
            bail!("멈췄어요");
        }
        let down: Vec<_> = list.iter().map(|&v| (v, false)).collect();
        // 누른 채로 두기로 한 키는 떼지 않는다
        let up: Vec<_> = list.iter().rev().filter(|v| !holding(**v)).map(|&v| (v, true)).collect();
        let pressed = sys::keys(&down);
        std::thread::sleep(Duration::from_millis(25));
        sys::keys(&up)?;
        pressed?;
        std::thread::sleep(Duration::from_millis(15));
    }
    Ok(())
}

/// 눌린 채로 남은 단추와 조합 키를 뗀다.
pub fn release_all() {
    for v in std::mem::take(&mut *held()).into_iter().rev() {
        let _ = sys::keys(&[(v, true)]);
    }
    sys::unstick();
}

/// 단축키와 사용자 입력을 지켜보는 스레드.
pub fn watch(hotkey: Hotkey, notify: impl Fn(Event) + Send + Sync + 'static) {
    let _ = NOTIFY.set(Box::new(notify));
    sys::watch(hotkey);
}

/// 사용자가 직접 자판이나 마우스를 만졌다. Esc를 1초 안에 두 번 누르면 멈춘다.
pub fn touched(esc: bool) {
    static LAST_ESC: AtomicU64 = AtomicU64::new(0);
    if !WORKING.load(Relaxed) {
        return;
    }
    let t = now();
    TOUCHED.store(t.max(1), Relaxed);
    if esc && t.saturating_sub(LAST_ESC.swap(t, Relaxed)) < 1000 && t > 1000 {
        STOP.store(true, Relaxed);
        tell(Event::Stop);
    }
}

pub fn tell(e: Event) {
    if let Some(f) = NOTIFY.get() {
        f(e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys() {
        assert_eq!(parse_keys("Ctrl+Shift+S").unwrap(), [0x11, 0x10, 0x53]);
        assert_eq!(parse_keys("ctrl++").unwrap(), [0x11, 0xBB]);
        assert_eq!(parse_keys("F5").unwrap(), [0x74]);
        assert_eq!(parse_keys("f").unwrap(), [0x46]);
        assert!(parse_keys("ctrl+없는키").is_err());
        assert!(parse_keys("").is_err());
    }
}
