//! 리눅스 앱의 단추와 입력칸 (AT-SPI).
use crate::screen::Rect;
use crate::uia::{Element, Spot};
use anyhow::Result;
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};
use zbus::blocking::{Connection, Proxy, connection};
use zbus::zvariant::OwnedObjectPath;

type Ref = (String, OwnedObjectPath);
/// (프로그램 번호, 창 제목, 창 자리)
type Look = (u32, String, Rect);

const ACCESSIBLE: &str = "org.a11y.atspi.Accessible";
const COMPONENT: &str = "org.a11y.atspi.Component";
const PASSWORD: u32 = 40;

/// 앱들이 단추 정보를 내놓게 켠다.
pub fn wake() {
    let on = || -> Result<()> {
        let bus = Connection::session()?;
        Proxy::new(&bus, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Status")?.set_property("IsEnabled", true)?;
        Ok(())
    };
    let _ = on();
}

struct Tree {
    bus: Connection,
    end: Instant,
}

impl Tree {
    fn open(wait: Duration) -> Result<Self> {
        let session = Connection::session()?;
        let at: String = Proxy::new(&session, "org.a11y.Bus", "/org/a11y/bus", "org.a11y.Bus")?.call("GetAddress", &())?;
        let bus = connection::Builder::address(at.as_str())?.method_timeout(Duration::from_millis(400)).build()?;
        Ok(Self { bus, end: Instant::now() + wait })
    }

    fn late(&self) -> bool {
        Instant::now() >= self.end
    }

    fn on<'a>(&'a self, r: &'a Ref, kind: &'a str) -> Result<Proxy<'a>> {
        Ok(zbus::blocking::proxy::Builder::new(&self.bus).destination(r.0.as_str())?.path(&r.1)?.interface(kind)?.cache_properties(zbus::proxy::CacheProperties::No).build()?)
    }

    fn kids(&self, r: &Ref) -> Vec<Ref> {
        self.on(r, ACCESSIBLE).and_then(|p| Ok(p.call("GetChildren", &())?)).unwrap_or_default()
    }

    fn name(&self, r: &Ref) -> String {
        let s: String = self.on(r, ACCESSIBLE).and_then(|p| Ok(p.get_property("Name")?)).unwrap_or_default();
        s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect()
    }

    fn role(&self, r: &Ref) -> u32 {
        self.on(r, ACCESSIBLE).and_then(|p| Ok(p.call("GetRole", &())?)).unwrap_or(0)
    }

    fn state(&self, r: &Ref) -> u64 {
        let v: Vec<u32> = self.on(r, ACCESSIBLE).and_then(|p| Ok(p.call("GetState", &())?)).unwrap_or_default();
        v.first().copied().unwrap_or(0) as u64 | (v.get(1).copied().unwrap_or(0) as u64) << 32
    }

    /// 창 안에서의 자리. 화면 자리는 창 자리를 더해 구한다: 화면 자리를 틀리게 말하는 앱이 많다.
    fn area(&self, r: &Ref) -> Option<Rect> {
        let (x, y, w, h): (i32, i32, i32, i32) = self.on(r, COMPONENT).and_then(|p| Ok(p.call_method("GetExtents", &(1u32))?.body().deserialize::<((i32, i32, i32, i32),)>()?.0)).ok()?;
        (w > 0 && h > 0).then_some(Rect { x, y, w, h })
    }

    fn window(&self, (pid, title, area): &Look) -> Option<Ref> {
        let root = ("org.a11y.atspi.Registry".to_string(), OwnedObjectPath::try_from("/org/a11y/atspi/accessible/root").ok()?);
        let dbus = Proxy::new(&self.bus, "org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus").ok()?;
        for app in self.kids(&root) {
            let has: u32 = dbus.call("GetConnectionUnixProcessID", &(app.0.as_str())).unwrap_or(0);
            if has != *pid || *pid == 0 {
                continue;
            }
            let all = self.kids(&app);
            let same = all.iter().find(|w| self.name(w) == *title && self.area(w).is_none_or(|a| (a.w - area.w).abs() < 80));
            return same.or_else(|| all.iter().find(|w| self.state(w) & 1 << ACTIVE != 0)).or(all.first()).cloned();
        }
        None
    }

    fn walk(&self, r: &Ref, look: &Look, max: usize, depth: u32, out: &mut Vec<Element>) {
        if out.len() >= max || depth > 60 || self.late() {
            return;
        }
        let state = self.state(r);
        if depth > 0 && state & 1 << SHOWING == 0 {
            return;
        }
        if let Some(kind) = kind(self.role(r), state)
            && state & 1 << SENSITIVE != 0
            && let Some(a) = self.area(r)
        {
            let name = self.label(r);
            if !name.is_empty() || kind == "입력칸" {
                out.push(Element { kind, name, area: Rect { x: a.x + look.2.x, y: a.y + look.2.y, ..a } });
            }
        }
        for k in self.kids(r) {
            self.walk(&k, look, max, depth + 1, out);
        }
    }

    /// 이름이 없는 단추는 안에 든 글이 이름이다.
    fn label(&self, r: &Ref) -> String {
        let n = self.name(r);
        if n.is_empty() { self.kids(r).iter().take(4).map(|k| self.name(k)).find(|n| !n.is_empty()).unwrap_or_default() } else { n }
    }

    fn focus(&self, r: &Ref, depth: u32) -> Option<Ref> {
        if depth > 60 || self.late() {
            return None;
        }
        let s = self.state(r);
        if s & 1 << FOCUSED != 0 && depth > 0 {
            // 안쪽에 더 정확한 것이 있으면 그것
            return self.kids(r).iter().find_map(|k| self.focus(k, depth + 1)).or(Some(r.clone()));
        }
        if depth > 0 && s & 1 << SHOWING == 0 {
            return None;
        }
        self.kids(r).iter().find_map(|k| self.focus(k, depth + 1))
    }

    fn spot(&self, r: &Ref) -> Spot {
        Spot { name: self.label(r), password: self.role(r) == PASSWORD }
    }
}

const ACTIVE: u32 = 1;
const EDITABLE: u32 = 7;
const FOCUSED: u32 = 12;
const SENSITIVE: u32 = 24;
const SHOWING: u32 = 25;

fn kind(role: u32, state: u64) -> Option<&'static str> {
    Some(match role {
        43 | 62 | 129 => "단추",
        PASSWORD | 79 | 60 => "입력칸",
        61 | 73 if state & 1 << EDITABLE != 0 => "입력칸",
        88 => "링크",
        37 => "탭",
        32 | 33 | 35 | 56 | 91 => "항목",
        7 | 8 => "체크",
        44 | 45 => "선택",
        11 => "선택",
        51 | 52 => "조절",
        _ => return None,
    })
}

/// 여러 창의 단추를 동시에 읽는다. 제때 읽은 데까지만 돌려준다.
pub fn elements(windows: Vec<(u32, String, Rect, usize)>, wait: Duration) -> Vec<Vec<Element>> {
    let (tx, rx) = channel();
    let n = windows.len();
    for (i, (pid, title, area, max)) in windows.into_iter().enumerate() {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut out = Vec::new();
            if let Ok(t) = Tree::open(wait.mul_f32(0.8)) {
                let look = (pid, title, area);
                if let Some(w) = t.window(&look) {
                    t.walk(&w, &look, max, 0, &mut out);
                }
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

fn soon(f: impl FnOnce(Tree) -> Option<Spot> + Send + 'static) -> Option<Spot> {
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let _ = tx.send(Tree::open(Duration::from_millis(450)).ok().and_then(f));
    });
    rx.recv_timeout(Duration::from_millis(500)).ok()?
}

pub fn at(look: Look, x: i32, y: i32) -> Option<Spot> {
    soon(move |t| {
        let mut now = t.window(&look)?;
        for _ in 0..60 {
            let next = t.on(&now, COMPONENT).and_then(|p| Ok(p.call_method("GetAccessibleAtPoint", &(x - look.2.x, y - look.2.y, 1u32))?.body().deserialize::<(Ref,)>()?.0));
            match next {
                Ok(n) if n != now && n.1.as_str() != "/org/a11y/atspi/null" && !t.late() => now = n,
                _ => break,
            }
        }
        Some(t.spot(&now))
    })
}

pub fn focused(look: Look) -> Option<Spot> {
    soon(move |t| {
        let w = t.window(&look)?;
        t.focus(&w, 0).map(|r| t.spot(&r))
    })
}
