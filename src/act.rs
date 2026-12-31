//! AI가 보내는 한 줄 명령을 읽고 실행한다. 명령은 `> `로 시작하고, 나머지 줄은 사용자에게 하는 말이다.
use crate::config::{Ask, Speed};
use crate::input::{self, Button};
use crate::screen::{Rect, Shot};
use crate::sys;
use crate::uia::{self, Element};
use anyhow::{Result, anyhow, bail};
use std::path::{Path, PathBuf};

#[derive(Clone, PartialEq, Debug)]
pub enum Act {
    Click { x: f32, y: f32, button: Button, count: u32 },
    /// 단추 목록의 번호
    Tap { id: usize, count: u32 },
    Move(f32, f32),
    Drag(Vec<(f32, f32)>),
    Scroll { x: f32, y: f32, dy: i32, dx: i32 },
    Type(String),
    Key(String, u32),
    /// 꾹 누르기 (밀리초)
    Hold(String, u64),
    Down(String),
    Up(String),
    /// 글자를 진짜 자판 키로 치기
    Keys(String),
    Wait(u64),
    Open(String),
    Window(String),
    Draw(Shape, Vec<(f32, f32)>, String),
    Clear,
    Screen(usize),
    Zoom(f32, f32, f32, f32),
    Remember(String),
    Helper(String, String),
    Look,
    Done,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape {
    Circle,
    Box,
    Line,
    Arrow,
    Note,
}

#[derive(Debug, PartialEq)]
pub enum Line {
    Say(String),
    Do(Act),
    Bad(String),
}

#[cfg(target_os = "android")]
pub const GUIDE: &str = r#"> tap N                [단추] 목록의 N번 누르기 (목록에 있으면 좌표보다 정확하니 이것을 우선)
> click X Y            그 자리 누르기
> double X Y           두 번 누르기
> right X Y            길게 누르기
> drag X1 Y1 X2 Y2 …   누른 채 끌기
> scroll X Y N         그 자리에서 N칸 밀기 (양수면 아래 내용, 음수면 위 내용)
> type 글자            지금 누른 칸에 입력 (줄바꿈은 \n)
> key 이름             back, home, recents, enter, erase, clear, hide, notifications, volumeup, volumedown
> open 대상            앱 이름이나 웹 주소(https://…) 열기
> wait 1000            밀리초 기다리기
> look                 다른 동작 없이 새 화면만 받기
> zoom X Y W H         그 부분을 크게 다시 보기
> circle X Y R 글      화면에 동그라미를 그려 알려주기 (누르지 않음)
> arrow X1 Y1 X2 Y2 글 / > line X1 Y1 X2 Y2 / > box X Y W H 글 / > note X Y 글
> clear                그린 것 지우기
> remember 내용        다음에도 기억할 사실 저장
> done                 끝났음"#;

#[cfg(not(target_os = "android"))]
pub const GUIDE: &str = r#"> click X Y            왼쪽 클릭
> double X Y           두 번 클릭
> right X Y            오른쪽 클릭
> tap N                [단추] 목록의 N번 클릭 (목록에 있으면 좌표보다 정확하니 이것을 우선)
> move X Y             마우스 올리기
> drag X1 Y1 X2 Y2 …   누른 채 끌기
> scroll X Y N         그 자리에서 N칸 (양수 아래, 음수 위)
> type 글자            지금 커서 위치에 입력 (줄바꿈은 \n)
> key ctrl+s           키 누르기. 뒤에 횟수 가능: key down 3. 띄어 쓰면 차례로: key ctrl+k ctrl+s
> hold w 1500          키를 밀리초 동안 꾹 누르기 (게임 이동, 음량 등). 함께: hold shift+w 1500
> down ctrl            키를 누른 채로 두기. 그동안 click, drag, key를 하고 끝나면 > up ctrl (화면을 새로 받을 때는 저절로 떼어짐)
> keys 글자            글자를 진짜 자판 키로 하나씩 치기. type이 안 먹는 게임이나 원격 화면에서만
> open 대상            앱 이름, 웹 주소(https://…), 파일·폴더 경로 열기
> window 제목일부      그 창을 앞으로
> wait 1000            밀리초 기다리기
> look                 다른 동작 없이 새 화면만 받기
> zoom X Y W H         그 부분을 크게 다시 보기
> screen N             N번 모니터 보기
> circle X Y R 글      화면에 동그라미를 그려 알려주기 (누르지 않음)
> arrow X1 Y1 X2 Y2 글 / > line X1 Y1 X2 Y2 / > box X Y W H 글 / > note X Y 글
> clear                그린 것 지우기
> remember 내용        다음에도 기억할 사실 저장
> helper 이름 | 할 일  다른 AI(claude, codex)에게 코딩 같은 긴 일을 맡기고 계속하기
> done                 끝났음"#;

fn nums(s: &str, n: usize) -> Option<(Vec<f32>, String)> {
    let mut rest = s.trim_start();
    let mut out = Vec::new();
    while out.len() < n {
        let end = rest.find(|c: char| c.is_whitespace() || c == ',').unwrap_or(rest.len());
        let v: f32 = rest[..end].trim_matches(|c| matches!(c, '(' | ')' | '[' | ']')).parse().ok()?;
        if !v.is_finite() {
            return None;
        }
        out.push(v);
        rest = rest[end..].trim_start_matches(|c: char| c.is_whitespace() || c == ',');
    }
    Some((out, rest.trim().trim_matches('"').to_string()))
}

pub fn parse(line: &str) -> Option<Line> {
    let line = line.trim();
    if line.is_empty() || line.starts_with("```") {
        return None;
    }
    let Some(cmd) = line.trim_start_matches('`').strip_prefix('>') else {
        return Some(Line::Say(line.to_string()));
    };
    let cmd = cmd.trim().trim_end_matches('`');
    let (name, arg) = cmd.split_once(char::is_whitespace).unwrap_or((cmd, ""));
    Some(command(&name.to_lowercase(), arg).map(Line::Do).unwrap_or_else(|| Line::Bad(cmd.to_string())))
}

fn command(name: &str, arg: &str) -> Option<Act> {
    let text = arg.trim();
    let some = |s: &str| (!s.is_empty()).then(|| s.trim_matches('"').to_string());
    let click = |button, count| nums(arg, 2).map(|(n, _)| Act::Click { x: n[0], y: n[1], button, count });
    let shape = |s, pairs: usize| nums(arg, pairs * 2).map(|(n, t)| Act::Draw(s, n.chunks(2).map(|c| (c[0], c[1])).collect(), t));
    Some(match name {
        "click" => click(Button::Left, 1)?,
        "double" => click(Button::Left, 2)?,
        "triple" => click(Button::Left, 3)?,
        "right" => click(Button::Right, 1)?,
        "middle" => click(Button::Middle, 1)?,
        "tap" => {
            let mut p = text.split_whitespace();
            Act::Tap { id: p.next()?.trim_matches(|c: char| !c.is_ascii_digit()).parse().ok()?, count: p.next().and_then(|c| c.parse().ok()).unwrap_or(1) }
        }
        "move" => nums(arg, 2).map(|(n, _)| Act::Move(n[0], n[1]))?,
        "drag" => {
            let n: Vec<f32> = text.split(|c: char| c.is_whitespace() || c == ',').filter(|s| !s.is_empty()).map_while(|s| s.parse().ok()).collect();
            if n.len() < 4 || n.len() % 2 == 1 {
                return None;
            }
            Act::Drag(n.chunks(2).map(|c| (c[0], c[1])).collect())
        }
        "scroll" => {
            // 칸 수를 빠뜨리면 다섯 칸 내린다
            let (n, rest) = nums(arg, 3).or_else(|| nums(arg, 2).filter(|(_, r)| r.is_empty()).map(|(n, r)| (vec![n[0], n[1], 5.0], r)))?;
            Act::Scroll { x: n[0], y: n[1], dy: n[2] as i32, dx: rest.parse().unwrap_or(0) }
        }
        "type" => Act::Type(unescape(arg.strip_prefix(' ').unwrap_or(arg)).filter(|t| !t.is_empty())?),
        "key" => {
            let mut p: Vec<&str> = text.split_whitespace().collect();
            let times = if p.len() > 1 { p.last().and_then(|n| n.trim_start_matches('x').parse().ok()) } else { None };
            if times.is_some() {
                p.pop();
            }
            // 뒤에 붙인 설명은 버린다. 첫 키부터 모르면 잘못된 명령이다
            let known = p.iter().take_while(|k| input::parse_keys(k).is_ok()).count();
            if known == 0 {
                return None;
            }
            Act::Key(p[..known].join(" "), times.unwrap_or(1))
        }
        "hold" => {
            let (keys, ms) = text.rsplit_once(char::is_whitespace)?;
            input::parse_keys(keys).ok()?;
            Act::Hold(keys.trim().into(), ms.trim_end_matches("ms").parse::<u64>().ok()?.clamp(30, 20_000))
        }
        "down" | "up" => {
            input::parse_keys(text).ok()?;
            if name == "down" { Act::Down(text.into()) } else { Act::Up(text.into()) }
        }
        "keys" => Act::Keys(some(text)?),
        "wait" => Act::Wait(text.trim_end_matches("ms").trim().parse::<u64>().ok()?.min(20_000)),
        "open" => Act::Open(some(text)?),
        "window" => Act::Window(some(text)?),
        "circle" => {
            let (n, t) = nums(arg, 3)?;
            Act::Draw(Shape::Circle, vec![(n[0], n[1]), (n[2], 0.0)], t)
        }
        "box" => shape(Shape::Box, 2)?,
        "line" => shape(Shape::Line, 2)?,
        "arrow" => shape(Shape::Arrow, 2)?,
        "note" => shape(Shape::Note, 1)?,
        "clear" => Act::Clear,
        "screen" => Act::Screen(text.parse().ok()?),
        "zoom" => nums(arg, 4).map(|(n, _)| Act::Zoom(n[0], n[1], n[2], n[3]))?,
        "remember" => Act::Remember(some(text)?),
        "helper" => {
            let (who, what) = text.split_once('|')?;
            Act::Helper(who.trim().to_lowercase(), some(what.trim())?)
        }
        "look" => Act::Look,
        "done" => Act::Done,
        _ => return None,
    })
}

fn unescape(s: &str) -> Option<String> {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        match (c, c == '\\') {
            (_, true) => match it.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('\\') | None => out.push('\\'),
                Some(o) => out.extend(['\\', o]),
            },
            _ => out.push(c),
        }
    }
    Some(out)
}

/// 그림 좌표를 실제 화면 좌표로.
#[derive(Clone)]
pub struct Map {
    pub area: Rect,
    pub w: f32,
    pub h: f32,
}

impl Map {
    /// `norm`이면 AI가 0~1000 좌표를 쓴다 (Gemini, Qwen).
    pub fn new(shot: &Shot, norm: bool) -> Self {
        let (w, h) = if norm { (1000.0, 1000.0) } else { (shot.w as f32, shot.h as f32) };
        Self { area: shot.area, w, h }
    }

    pub fn point(&self, x: f32, y: f32) -> Result<(i32, i32)> {
        // 살짝 넘친 값은 가장자리로 당기고, 많이 벗어나면 잘못 본 것이다
        if x < -5.0 || y < -5.0 || x > self.w + 5.0 || y > self.h + 5.0 {
            bail!("좌표 ({x}, {y})가 그림({}×{}) 밖이에요", self.w, self.h);
        }
        let fit = |v: f32, max: f32, start: i32, size: i32| start + ((v / max * size as f32) as i32).clamp(0, size - 1);
        Ok((fit(x, self.w, self.area.x, self.area.w), fit(y, self.h, self.area.y, self.area.h)))
    }

    pub fn len(&self, v: f32) -> f32 {
        v / self.w * self.area.w as f32
    }
}

pub struct Scene<'a> {
    pub map: &'a Map,
    pub elements: &'a [Element],
    pub speed: Speed,
}

impl Scene<'_> {
    pub fn target(&self, act: &Act) -> Result<Option<(i32, i32)>> {
        Ok(Some(match act {
            Act::Click { x, y, .. } | Act::Move(x, y) | Act::Scroll { x, y, .. } => self.map.point(*x, *y)?,
            Act::Tap { id, .. } => {
                let e = id.checked_sub(1).and_then(|i| self.elements.get(i)).ok_or_else(|| anyhow!("{id}번은 목록에 없어요"))?;
                (e.area.x + e.area.w / 2, e.area.y + e.area.h / 2)
            }
            Act::Drag(p) => self.map.point(p[0].0, p[0].1)?,
            _ => return Ok(None),
        }))
    }

    /// 마우스·키보드·열기만 처리한다. 그림 그리기나 기억은 엔진이 맡는다.
    pub fn run(&self, act: &Act) -> Result<Option<String>> {
        let glide = self.speed.timing().1;
        let at = self.target(act)?;
        match act {
            Act::Click { button, count, .. } => {
                let (x, y) = at.unwrap_or_default();
                input::move_to(x, y, glide)?;
                input::click(*button, *count)?;
            }
            Act::Tap { count, .. } => {
                let (x, y) = at.unwrap_or_default();
                input::move_to(x, y, glide)?;
                input::click(Button::Left, *count)?;
            }
            Act::Move(..) => {
                let (x, y) = at.unwrap_or_default();
                input::move_to(x, y, glide)?;
            }
            Act::Drag(points) => {
                let path = points.iter().map(|p| self.map.point(p.0, p.1)).collect::<Result<Vec<_>>>()?;
                input::drag(&path, glide.max(150))?;
            }
            Act::Scroll { dx, dy, .. } => {
                let (x, y) = at.unwrap_or_default();
                input::move_to(x, y, glide / 2)?;
                input::scroll(*dx, *dy)?;
            }
            Act::Type(text) => input::type_text(text)?,
            Act::Key(keys, n) => input::press(keys, *n)?,
            Act::Hold(keys, ms) => input::hold(keys, *ms)?,
            Act::Down(keys) => input::down(keys)?,
            Act::Up(keys) => input::up(keys)?,
            Act::Keys(text) => input::tap_out(text)?,
            Act::Wait(ms) => input::sleep(*ms),
            Act::Open(what) => return open(what).map(Some),
            Act::Window(name) => return uia::focus(name).map(|t| Some(format!("앞으로 가져온 창: {t}"))).ok_or_else(|| anyhow!("'{name}' 창이 없어요")),
            _ => {}
        }
        Ok(None)
    }
}

fn is_url(s: &str) -> bool {
    let l = s.to_lowercase();
    l.starts_with("https://") || l.starts_with("http://")
}

/// 실행 파일이나 스크립트처럼 열면 코드가 도는 것.
fn runs_code(what: &str) -> bool {
    #[cfg(unix)]
    if std::fs::metadata(what).is_ok_and(|m| m.is_file() && std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o111 != 0) {
        return true;
    }
    let ext = Path::new(what).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    !is_url(what) && ["exe", "bat", "cmd", "ps1", "vbs", "js", "jse", "wsf", "msi", "scr", "com", "reg", "hta", "jar", "py", "lnk", "url", "sh", "bash", "command", "app", "run", "appimage", "desktop", "scpt", "applescript", "workflow", "pkg", "deb", "rpm", "pl", "rb"].contains(&ext.as_str())
}

pub fn open(what: &str) -> Result<String> {
    let path = PathBuf::from(what);
    if is_url(what) || (path.is_absolute() && path.exists()) {
        sys::shell(what)?;
        return Ok(format!("열었음: {what}"));
    }
    if let Some(link) = sys::find_app(what) {
        sys::shell(&link.0)?;
        return Ok(format!("앱 실행: {}", link.1));
    }
    let Some(known) = sys::known(&what.to_lowercase()) else { bail!("'{what}' 앱을 찾지 못했어요. {}", sys::NO_APP) };
    sys::shell(known)?;
    Ok(format!("앱 실행: {what}"))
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

/// 실행 직전에 실제로 눌릴 것과 앞에 있는 앱을 보고 판단한다. AI의 설명은 믿지 않는다.
pub fn judge(act: &Act, scene: &Scene, ask: Ask) -> Verdict {
    if ask == Ask::Never {
        return Verdict::Go;
    }
    let touches = matches!(act, Act::Click { .. } | Act::Tap { .. } | Act::Drag(_) | Act::Type(_) | Act::Key(..) | Act::Hold(..) | Act::Down(_) | Act::Keys(_));
    let front = uia::front();
    let app = front.app;
    if touches && SECRET.contains(&app.as_str()) {
        return Verdict::No("비밀번호 관리 앱과 시스템 보안 창은 조작하지 않아요. 사용자에게 직접 해 달라고 하세요.".into());
    }
    match act {
        Act::Click { .. } | Act::Tap { .. } => {
            if let Ok(Some((x, y))) = scene.target(act) {
                let named = if let Act::Tap { id, .. } = act { scene.elements.get(id.wrapping_sub(1)).map(|e| e.name.clone()) } else { None };
                let name = named.or_else(|| uia::at(x, y).map(|s| s.name)).unwrap_or_default();
                if name.chars().count() < 40 && risky_name(&name) {
                    return Verdict::Ask(format!("'{name}' 누르기"));
                }
            }
        }
        Act::Type(text) | Act::Keys(text) => {
            if uia::focused().is_some_and(|s| s.password) {
                return Verdict::No("비밀번호 칸에는 입력하지 않아요. 사용자에게 직접 입력해 달라고 하세요.".into());
            }
            if text.contains('\n') && (CHAT.contains(&app.as_str()) || TERMINAL.contains(&app.as_str())) {
                return Verdict::Ask(format!("{app}에 입력하고 바로 보내기: {}", short(text)));
            }
        }
        Act::Key(keys, _) | Act::Hold(keys, _) | Act::Down(keys) => {
            let on = uia::focused();
            // 한 글자씩 눌러서 비밀번호를 치는 것도 막는다
            let letters = keys.split_whitespace().filter_map(|k| input::parse_keys(k).ok()).any(|k| k.iter().all(|v| matches!(v, 0x10 | 0x20 | 0x30..=0x5A | 0x60..=0x6F | 0xBA..=0xDE)));
            if letters && on.as_ref().is_some_and(|s| s.password) {
                return Verdict::No("비밀번호 칸에는 입력하지 않아요. 사용자에게 직접 입력해 달라고 하세요.".into());
            }
            let run_box = app == "explorer" && ["실행", "Run"].contains(&front.title.as_str());
            if let Some(why) = risky_key(keys, if run_box { "cmd" } else { &app }, input::holding(0x11), input::holding(0x10), on.is_some_and(|s| risky_name(&s.name))) {
                return Verdict::Ask(why);
            }
        }
        Act::Open(what) if runs_code(what) => return Verdict::Ask(format!("실행: {what}")),
        Act::Helper(who, what) => return Verdict::Ask(format!("{who}에게 맡기기: {}", short(what))),
        _ => {}
    }
    if ask == Ask::Always && touches { Verdict::Ask(describe(act)) } else { Verdict::Go }
}

fn short(s: &str) -> String {
    let t: String = s.trim().chars().take(60).collect();
    if s.trim().chars().count() > 60 { t + "…" } else { t }
}

pub fn describe(act: &Act) -> String {
    match act {
        Act::Click { count: 2, .. } => "두 번 클릭".into(),
        Act::Click { button: Button::Right, .. } => "오른쪽 클릭".into(),
        Act::Click { .. } | Act::Tap { .. } => "클릭".into(),
        Act::Move(..) => "마우스 올리기".into(),
        Act::Drag(_) => "끌기".into(),
        Act::Scroll { .. } => "스크롤".into(),
        Act::Type(t) | Act::Keys(t) => format!("입력: {}", short(t)),
        Act::Key(k, _) | Act::Down(k) => format!("키: {k}"),
        Act::Up(k) => format!("키 떼기: {k}"),
        Act::Hold(k, ms) => format!("키 꾹 누르기: {k} {:.1}초", *ms as f32 / 1000.0),
        Act::Wait(_) => "기다리기".into(),
        Act::Open(w) => format!("열기: {}", short(w)),
        Act::Window(w) => format!("창 바꾸기: {w}"),
        Act::Draw(..) => "화면에 표시".into(),
        Act::Clear => "표시 지우기".into(),
        Act::Screen(n) => format!("{n}번 화면 보기"),
        Act::Zoom(..) => "자세히 보기".into(),
        Act::Remember(_) => "기억하기".into(),
        Act::Helper(w, _) => format!("{w}에게 맡기기"),
        Act::Look => "화면 보기".into(),
        Act::Done => "끝".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(s: &str) -> Act {
        match parse(s) {
            Some(Line::Do(a)) => a,
            o => panic!("{s}: {o:?}"),
        }
    }

    #[test]
    fn commands() {
        assert_eq!(act("> click 512 300 저장"), Act::Click { x: 512.0, y: 300.0, button: Button::Left, count: 1 });
        assert_eq!(act(">click (512, 300)"), Act::Click { x: 512.0, y: 300.0, button: Button::Left, count: 1 });
        assert_eq!(act("> tap 7"), Act::Tap { id: 7, count: 1 });
        assert_eq!(act(r"> type 안녕\n반가워"), Act::Type("안녕\n반가워".into()));
        assert_eq!(act(r"> type C:\Users"), Act::Type(r"C:\Users".into()));
        assert_eq!(act("> key down 3"), Act::Key("down".into(), 3));
        assert_eq!(act("> key ctrl+k ctrl+s"), Act::Key("ctrl+k ctrl+s".into(), 1));
        assert_eq!(act("> key tab enter 2"), Act::Key("tab enter".into(), 2));
        assert_eq!(act("> key enter 확인"), Act::Key("enter".into(), 1));
        assert_eq!(act("> key 5"), Act::Key("5".into(), 1));
        assert_eq!(act("> hold shift+w 1500"), Act::Hold("shift+w".into(), 1500));
        assert_eq!(act("> down ctrl"), Act::Down("ctrl".into()));
        assert_eq!(act("> up ctrl"), Act::Up("ctrl".into()));
        assert_eq!(act("> keys /help"), Act::Keys("/help".into()));
        assert_eq!(act("> scroll 500 500"), Act::Scroll { x: 500.0, y: 500.0, dy: 5, dx: 0 });
        assert_eq!(act("> scroll 10 20 -5"), Act::Scroll { x: 10.0, y: 20.0, dy: -5, dx: 0 });
        assert_eq!(act("> drag 1 2 3 4"), Act::Drag(vec![(1.0, 2.0), (3.0, 4.0)]));
        assert_eq!(act("> circle 5 6 40 여기"), Act::Draw(Shape::Circle, vec![(5.0, 6.0), (40.0, 0.0)], "여기".into()));
        assert_eq!(act("> helper codex | 버그 고쳐"), Act::Helper("codex".into(), "버그 고쳐".into()));
    }

    #[test]
    fn talk_and_mistakes() {
        assert_eq!(parse("click 하면 돼요"), Some(Line::Say("click 하면 돼요".into())));
        assert_eq!(parse("```"), None);
        for bad in ["> click 저장", "> drag 1 2 3", "> key ctrl+없음", "> hold w", "> hold 없음 100", "> down", "> fly 1", "> click NaN 3", "> type"] {
            assert!(matches!(parse(bad), Some(Line::Bad(_))), "{bad}");
        }
    }

    #[test]
    fn coordinates() {
        let m = Map { area: Rect { x: -1920, y: 100, w: 1920, h: 1080 }, w: 1000.0, h: 1000.0 };
        assert_eq!(m.point(0.0, 0.0).unwrap(), (-1920, 100));
        assert_eq!(m.point(500.0, 500.0).unwrap(), (-960, 640));
        assert_eq!(m.point(1000.0, 1000.0).unwrap(), (-1, 1179));
        assert!(m.point(1200.0, 10.0).is_err());
    }

    #[test]
    fn full_access() {
        let map = Map { area: Rect { x: 0, y: 0, w: 100, h: 100 }, w: 100.0, h: 100.0 };
        let scene = Scene { map: &map, elements: &[], speed: Speed::Fast };
        let risky = Act::Helper("claude".into(), "정리".into());
        assert!(matches!(judge(&risky, &scene, Ask::Risky), Verdict::Ask(_)));
        assert!(matches!(judge(&risky, &scene, Ask::Never), Verdict::Go));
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
