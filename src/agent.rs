//! 보고 → 판단 → 조작을 되풀이하는 엔진. 창과는 `View`와 `Cmd`로만 이야기한다.
//!
//! 화면은 먼저 글로 주고, AI가 한 단계를 다 적는 순간 바로 실행한다. 사용자가 말하는 중에도 시작하고,
//! 말이 바뀌면 하던 답을 끊고 따라간다.
use crate::act::{self, Act, Aim, Hand, Line, Shape, Sketch, Until, Verdict};
use crate::ai::{self, Brain};
use crate::audio::{self, Mic, Speaker};
use crate::config::{Ask, Config, Speed};
use crate::live::{In, Link, Out};
use crate::plan::{self, Reader};
use crate::scene::{self, Map, SIDE, Scene};
use crate::screen::{self, Rect, Shot};
use crate::talk::{self, Ear, Said};
use crate::uia;
use crate::voice::{self, Listen, Voice};
use crate::{cli, input, memory, prompt, quick, sys};
use anyhow::{Result, anyhow, bail};
use serde_json::Value;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub enum Cmd {
    Setup(Box<Config>),
    Say(String),
    /// 받아쓰는 중인 말
    Hearing(String),
    Answer(bool),
    Stop,
    Mic(bool),
    /// 누르고 말하다가 손을 뗐다
    MicEnd,
    /// 부르는 말과 그 뒤에 이어진 말을 들었다
    Called(String),
    /// 마우스가 가리키는 곳을 찍어 둔다
    Lens,
    Reset,
    Voice(u32, Voice),
    Level(f32),
    Live(u32, Out),
    Helper(String, Result<String, String>),
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Mode {
    #[default]
    Idle,
    Thinking,
    Acting,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Who {
    Me,
    Ai,
    Error,
    /// 실제로 한 단계
    Did,
}

#[derive(Clone, Debug)]
pub struct Mark {
    pub shape: Shape,
    /// 실제 화면 좌표
    pub points: Vec<(i32, i32)>,
    pub radius: f32,
    pub text: String,
}

#[derive(Default)]
pub struct View {
    pub mode: Mode,
    pub doing: String,
    pub log: Vec<(Who, String)>,
    pub confirm: Option<String>,
    pub marks: Vec<Mark>,
    pub screen: Rect,
    /// Wing이 마우스 없이 누른 자리와 몇 번째인지
    pub hand: Option<(i32, i32, u32)>,
    pub hearing: String,
    pub mic: bool,
    pub level: f32,
    pub connecting: bool,
    pub helpers: usize,
    /// 설정을 열어 달라
    #[cfg(not(target_os = "android"))]
    pub settings: bool,
    /// 기억이 바뀌면 설정 화면이 다시 읽는다
    pub memory: Option<Vec<String>>,
}

pub type Shared = Arc<Mutex<View>>;
type Wake = Arc<dyn Fn() + Send + Sync>;

const STEPS: u32 = 60;

#[cfg(not(target_os = "android"))]
#[path = "serve.rs"]
pub mod serve;

pub fn start(cfg: Config, view: Shared, wake: Wake) -> Sender<Cmd> {
    let (tx, rx) = channel();
    let me = tx.clone();
    std::thread::spawn(move || Engine::new(cfg, view, wake, me, rx).run());
    tx
}

impl Engine {
    fn new(cfg: Config, view: Shared, wake: Wake, tx: Sender<Cmd>, rx: Receiver<Cmd>) -> Self {
        Engine {
            cfg,
            view,
            wake,
            tx,
            rx,
            stash: VecDeque::new(),
            later: VecDeque::new(),
            brain: None,
            monitor: 0,
            map: Map { area: Rect::default(), w: 1.0, h: 1.0 },
            scene: Scene::default(),
            told: None,
            turns: 0,
            picture: None,
            near: false,
            results: vec![],
            local: vec![],
            skip: false,
            done: None,
            touched: false,
            failed: false,
            acted: 0,
            hold: false,
            early: false,
            ear: Ear::default(),
            last: None,
            link: None,
            link_no: 0,
            speaker: None,
            mic: None,
            listen: None,
            listen_no: 0,
            last_voice: Instant::now(),
            last_frame: Instant::now(),
            frame: None,
            tape: Tape::default(),
            asleep: Arc::new(AtomicBool::new(false)),
            sleep_at: None,
            pin: None,
        }
    }
}

struct Engine {
    cfg: Config,
    view: Shared,
    wake: Wake,
    tx: Sender<Cmd>,
    rx: Receiver<Cmd>,
    /// 조작 중에 들어온 말. 다음 차례에 전한다.
    stash: VecDeque<Cmd>,
    /// "끝나면 이것도"
    later: VecDeque<String>,
    brain: Option<Box<dyn Brain>>,
    monitor: usize,
    map: Map,
    /// 지금 화면
    scene: Scene,
    /// AI에게 마지막으로 알려 준 화면. 바뀐 것만 보내려고 견준다
    told: Option<Scene>,
    turns: u32,
    /// 다음 차례에 그림도 보낸다. 부분이면 그곳만 크게
    picture: Option<Option<Rect>>,
    /// 그 그림은 둘레를 보여 줄 뿐이고 좌표는 전체 화면 것이다
    near: bool,
    results: Vec<String>,
    /// AI 없이 바로 한 일. 다음에 AI에게 알려 준다
    local: Vec<String>,
    /// 이번 차례의 남은 단계를 버린다
    skip: bool,
    /// AI가 끝났다고 한 말
    done: Option<String>,
    /// 이번 차례에 화면을 건드렸다
    touched: bool,
    failed: bool,
    /// 이 일에서 지금까지 실행한 단계 수
    acted: u32,
    /// 사용자가 잠깐 기다리라고 했다
    hold: bool,
    /// 사용자가 아직 말하는 중인데 먼저 시작했다
    early: bool,
    ear: Ear,
    /// 마지막으로 누른 것. 아무 일이 없었는데 똑같이 또 누르는 것을 막는다
    last: Option<(Act, Scene)>,
    link: Option<Link>,
    link_no: u32,
    speaker: Option<Speaker>,
    mic: Option<Mic>,
    listen: Option<Listen>,
    listen_no: u32,
    last_voice: Instant,
    last_frame: Instant,
    frame: Option<Shot>,
    tape: Tape,
    /// 부르는 말만 기다리는 중
    asleep: Arc<AtomicBool>,
    /// 누르고 말하기가 끝나 다시 잠들 때
    sleep_at: Option<Instant>,
    /// 사용자가 찍어 둔 자리
    pin: Option<((i32, i32), Instant)>,
}

impl Engine {
    fn see(&self) -> MutexGuard<'_, View> {
        self.view.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn show(&self, f: impl FnOnce(&mut View)) {
        f(&mut self.see());
        (self.wake)();
    }

    fn log(&self, who: Who, text: impl Into<String>) {
        let text = text.into();
        match who {
            Who::Me => memory::log("USER", &text),
            Who::Ai => memory::log("WING", &text),
            Who::Error | Who::Did => {}
        }
        self.show(|v| {
            v.log.push((who, text));
            let n = v.log.len();
            if n > 200 {
                v.log.drain(..n - 200);
            }
        });
    }

    fn norm(&self) -> bool {
        self.cfg.current().is_some_and(ai::normalized)
    }

    fn live(&self) -> bool {
        self.cfg.current().is_some_and(|c| c.kind.live())
    }

    /// 이 기기에서 도는 작은 모델. 그림을 꼭 주고 우리말 줄 명령을 쓴다.
    fn small(&self) -> bool {
        self.cfg.current().is_some_and(|c| scene::picture_first(c.kind))
    }

    fn system(&self) -> String {
        if self.small() { prompt::small(&self.cfg.instructions, &self.cfg.memory, self.full()) } else { prompt::full(&self.cfg.instructions, &self.cfg.memory, self.norm(), self.full()) }
    }

    /// 전체 허용
    fn full(&self) -> bool {
        self.cfg.ask == Ask::Never
    }

    fn run(mut self) {
        self.prepare();
        if self.cfg.wake {
            self.set_mic(false);
        }
        loop {
            let cmd = match self.stash.pop_front() {
                Some(c) => c,
                None => match self.rx.recv_timeout(Duration::from_millis(250)) {
                    Ok(c) => c,
                    Err(RecvTimeoutError::Timeout) => {
                        self.tick();
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                },
            };
            self.handle(cmd);
        }
    }

    fn handle(&mut self, cmd: Cmd) {
        match cmd {
            Cmd::Setup(cfg) => {
                // 기억은 이미 대화 속에 있으므로 그것만 늘었으면 다시 켜지 않는다
                let same = cfg.current() == self.cfg.current() && cfg.instructions == self.cfg.instructions && cfg.memory == self.cfg.memory && cfg.speak == self.cfg.speak && cfg.voice_lang == self.cfg.voice_lang && cfg.raw_voice == self.cfg.raw_voice && (cfg.ask == Ask::Never) == self.full();
                let woke = cfg.wake != self.cfg.wake;
                let mic = self.hearing();
                self.cfg = *cfg;
                if same && woke && !mic {
                    self.set_mic(false);
                }
                if !same {
                    self.set_mic(false);
                    self.close_link();
                    self.brain = None;
                    self.prepare();
                    if mic {
                        self.set_mic(true);
                    }
                }
            }
            Cmd::Say(text) => {
                self.last_voice = Instant::now();
                self.show(|v| v.hearing.clear());
                match talk::sort(&text, false) {
                    Said::Stop => self.handle(Cmd::Stop),
                    Said::Quiet => self.hush(),
                    _ if self.live() => {
                        self.log(Who::Me, text.clone());
                        self.live_say(&text);
                    }
                    _ => {
                        self.log(Who::Me, text.clone());
                        self.ask(text, false);
                    }
                }
            }
            Cmd::Hearing(t) => {
                self.last_voice = Instant::now();
                self.show(|v| v.hearing = t);
            }
            Cmd::Mic(on) => self.set_mic(on),
            Cmd::MicEnd => match &self.listen {
                Some(_) if self.cfg.wake => self.sleep_at = Some(Instant::now() + Duration::from_millis(1200)),
                Some(l) => l.finish(),
                None => self.set_mic(false),
            },
            Cmd::Called(rest) => {
                self.set_mic(true);
                if !rest.is_empty() {
                    self.handle(Cmd::Say(rest));
                }
            }
            Cmd::Lens => self.lens(),
            Cmd::Voice(no, v) if no == self.listen_no => match v {
                Voice::Status(t) => {
                    self.last_voice = Instant::now();
                    self.show(|v| v.hearing = t);
                }
                Voice::Ready => self.show(|v| v.hearing.clear()),
                Voice::Level(l) => self.handle(Cmd::Level(l)),
                Voice::Part(t) => {
                    self.handle(Cmd::Hearing(t.clone()));
                    // 말이 끝나기 전에 분명해진 일부터 시작한다
                    if let Some(firm) = self.part(&t) {
                        self.ask(firm, true);
                    }
                }
                Voice::Done(t) => {
                    self.ear = Ear::default();
                    self.handle(Cmd::Say(t));
                }
                Voice::Ended => self.set_mic(false),
                Voice::Failed(e) => {
                    // 다시 기다리게 하면 같은 까닭으로 되풀이해 실패한다
                    (self.listen, self.mic) = (None, None);
                    self.show(|v| (v.mic, v.level) = (false, 0.0));
                    self.log(Who::Error, e);
                }
            },
            Cmd::Voice(..) => {}
            Cmd::Level(l) => {
                if l > 0.02 {
                    self.last_voice = Instant::now();
                }
                self.show(|v| v.level = l);
            }
            Cmd::Stop => {
                // 하던 일이 없을 때의 정지는 화면 표시와 목소리를 치운다
                if let Some(l) = &self.link {
                    l.send(In::Cancel);
                }
                self.hush();
                self.later.clear();
                input::STOP.store(false, Relaxed);
                self.rest();
                self.show(|v| v.marks.clear());
            }
            Cmd::Reset => {
                self.brain = None;
                self.close_link();
                self.later.clear();
                self.local.clear();
                memory::forget_session();
                self.show(|v| {
                    v.log.clear();
                    v.marks.clear();
                });
                self.prepare();
            }
            Cmd::Answer(_) => {}
            Cmd::Helper(who, r) => {
                self.show(|v| v.helpers = v.helpers.saturating_sub(1));
                match r {
                    Ok(t) => {
                        self.local.push(format!("{who} finished the handed-over work: {}", t.chars().take(600).collect::<String>()));
                        self.log(Who::Ai, format!("{who}에게 맡긴 일이 끝났어요.\n{t}"));
                    }
                    Err(e) => self.log(Who::Error, e),
                }
            }
            Cmd::Live(no, out) if no == self.link_no => self.on_live(out),
            Cmd::Live(..) => {}
        }
    }

    fn hush(&self) {
        if let Some(s) = &self.speaker {
            s.clear();
        }
        audio::speak(String::new());
    }

    /// 말하는 중에 굳은 앞부분. 먼저 시작할 수 없는 AI면 None.
    fn part(&mut self, t: &str) -> Option<String> {
        if !self.cfg.early || self.small() || self.live() {
            return None;
        }
        self.ear.part(t)
    }

    /// CLI는 켜는 데 몇 초 걸려서 말하기 전에 미리 켜 둔다.
    fn prepare(&mut self) {
        let Some(c) = self.cfg.current().cloned() else { return };
        if c.kind.live() || self.brain.is_some() {
            return;
        }
        self.show(|v| v.connecting = true);
        let r = ai::connect(&c, &self.system()).and_then(|mut b| b.warm().map(|_| b));
        self.show(|v| v.connecting = false);
        match r {
            Ok(b) => self.brain = Some(b),
            Err(e) => self.log(Who::Error, format!("{}: {e:#}", c.name)),
        }
    }

    fn begin(&mut self) {
        input::STOP.store(false, Relaxed);
        input::WORKING.store(true, Relaxed);
        self.monitor = screen::at(input::cursor());
        (self.picture, self.hold, self.failed, self.last, self.acted) = (None, false, false, None, 0);
        self.results.clear();
        self.show(|v| v.marks.clear());
        uia::leave_own();
        self.film();
    }

    fn film(&self) {
        if !sys::FILM {
            return;
        }
        if let Some(m) = screen::monitors().get(self.monitor) {
            self.tape.start(*m);
        }
    }

    fn rest(&mut self) {
        self.tape.stop();
        input::WORKING.store(false, Relaxed);
        input::release_all();
        self.show(|v| {
            v.mode = Mode::Idle;
            v.doing.clear();
            v.confirm = None;
        });
    }

    // ── 보기 ──

    fn area(&mut self) -> Result<Rect> {
        let all = screen::monitors();
        self.monitor = self.monitor.min(all.len().saturating_sub(1));
        all.get(self.monitor).copied().ok_or_else(|| anyhow!("화면을 찾지 못했어요"))
    }

    /// 화면을 글로 다시 읽는다.
    fn read(&mut self) -> Result<()> {
        let area = self.area()?;
        self.scene = Scene::read(area, &self.scene);
        Ok(())
    }

    /// AI에게 줄 화면: 글이 먼저고, 달라고 했거나 글로는 알 수 없을 때만 그림도 준다.
    /// `all`이면 바뀐 것만이 아니라 전부 준다.
    fn look(&mut self, all: bool) -> Result<(Vec<Shot>, String)> {
        let full = self.area()?;
        let count = screen::monitors().len();
        let small = self.small();
        let asked = self.picture.take();
        let near = std::mem::take(&mut self.near);
        let (_, shot) = {
            let (before, want) = (self.scene.clone(), asked.is_some() || small);
            let zoom = asked.flatten().unwrap_or(full);
            // 읽는 동안 화면을 함께 찍어 기다리는 시간을 줄인다
            let (scene, shot) = std::thread::scope(|s| {
                let shot = want.then(|| s.spawn(move || screen::capture(zoom, SIDE)));
                (Scene::read(full, &before), shot.map(|t| t.join()))
            });
            self.scene = scene;
            ((), shot)
        };
        self.show(|v| v.screen = full);
        let mut shots = Vec::new();
        match shot {
            Some(Ok(s)) => shots.push(s?),
            Some(Err(_)) => bail!("화면을 찍지 못했어요"),
            None if self.scene.sparse() => shots.push(screen::capture(full, SIDE)?),
            None => {}
        }
        let zoomed = asked.flatten().is_some() && !near;
        self.map = match shots.first() {
            Some(s) if !near => Map::of(s, self.norm()),
            _ => Map::new(full, self.norm()),
        };
        if small {
            let t = format!("[화면] {}×{}\n{}", self.map.w, self.map.h, scene::small(&self.scene, &self.map));
            self.told = Some(self.scene.clone());
            return Ok((shots, t));
        }
        let mut t = format!("[SCREEN {}x{}", self.map.w, self.map.h);
        if count > 1 {
            t += &format!(", monitor {} of {count}", self.monitor + 1);
        }
        let c = input::cursor();
        let (x, y) = self.map.back(c.x, c.y);
        if x >= 0.0 && y >= 0.0 && x <= self.map.w && y <= self.map.h {
            t += &format!(", pointer at {x:.0},{y:.0}");
        }
        t += "]";
        if zoomed {
            // 목록의 좌표는 전체 화면 기준이라 함께 주면 헷갈린다
            t += "\nThe picture is the zoomed region; x,y now count inside it. Ids still work.";
            return Ok((shots, t));
        }
        if near {
            t += " The picture is only a close-up around the pointer; x,y still count on the full screen.";
        } else if !shots.is_empty() {
            t += " A picture is attached; x,y are the same in both.";
            for (ago, s) in self.tape.take(&shots[0]) {
                shots.push(s);
                t += &format!("\nPicture {} passed by {ago:.1} s ago; do not use it for coordinates.", shots.len());
            }
        }
        let some = self.told.as_ref().filter(|old| !all && old.front.hwnd == self.scene.front.hwnd).map(|old| self.scene.changes(old, &self.map));
        match some {
            Some(None) => t += "\nNothing changed on the screen.",
            // 반 넘게 바뀌었으면 처음부터 다시 주는 편이 짧다
            Some(Some(c)) if c.len() * 2 < self.scene.nodes.len().max(12) => t += &format!("\nCHANGED\n{}", c.join("\n")),
            _ => t += &format!("\n{}", self.scene.text(&self.map)),
        }
        self.told = Some(self.scene.clone());
        Ok((shots, t))
    }

    /// 화면이 잠잠해질 때까지만 기다린다.
    fn settle(&self) {
        if !self.touched {
            return;
        }
        let first = self.cfg.speed.timing().0;
        input::sleep(first);
        #[cfg(target_os = "android")]
        {
            // 앱이 켜지는 중이라 창이 아직 없으면 더 오래 기다린다
            let (t, short) = (Instant::now(), Duration::from_millis((first * 8).clamp(1500, 5000)));
            while !input::stopped() {
                match sys::settle(450) {
                    2 => break,
                    0 if t.elapsed() < Duration::from_secs(10) => {}
                    _ if t.elapsed() < short => {}
                    _ => break,
                }
            }
        }
        #[cfg(not(target_os = "android"))]
        self.quiet_screen(first);
    }

    #[cfg(not(target_os = "android"))]
    fn quiet_screen(&self, first: u64) {
        let area = self.map.area;
        let end = Instant::now() + Duration::from_millis(first * 4);
        let mut before = screen::capture(area, 320).ok();
        while Instant::now() < end && !input::stopped() {
            input::sleep(70);
            let now = screen::capture(area, 320).ok();
            if let (Some(a), Some(b)) = (&before, &now)
                && !a.differs(b)
            {
                return;
            }
            before = now;
        }
    }

    // ── 듣기 ──

    /// 조작 도중에 들어온 말과 정지를 본다. true면 하던 답을 끊는다.
    fn poll(&mut self) -> bool {
        loop {
            while let Ok(c) = self.rx.try_recv() {
                self.hear(c);
            }
            if !self.hold || input::stopped() || self.skip {
                break;
            }
            // 잠깐 기다리라고 한 동안
            std::thread::sleep(Duration::from_millis(40));
        }
        input::stopped() || self.skip
    }

    fn hear(&mut self, c: Cmd) {
        match c {
            Cmd::Stop => self.halt(),
            Cmd::Voice(no, Voice::Part(t)) if no == self.listen_no => {
                // 멈추라는 말은 끝까지 듣지 않고 바로 따른다
                match talk::sort(&t, true) {
                    Said::Stop => self.halt(),
                    Said::Hold => self.wait_here(),
                    _ => {
                        if let Some(firm) = self.part(&t).filter(|_| self.early) {
                            self.results.push(format!("[LIVE PARTIAL SPEECH] {firm}"));
                        }
                    }
                }
                self.handle(Cmd::Hearing(t));
            }
            Cmd::Voice(no, Voice::Done(t)) if no == self.listen_no => {
                let new = self.ear.end(&t);
                self.said(t, new);
            }
            Cmd::Say(t) => self.said(t, true),
            Cmd::Voice(..) | Cmd::Level(_) | Cmd::Hearing(_) | Cmd::Helper(..) | Cmd::Live(_, Out::Audio(_) | Out::Say(_) | Out::Heard(_)) => self.handle(c),
            Cmd::Answer(_) => {}
            Cmd::Mic(_) | Cmd::MicEnd | Cmd::Lens => self.handle(c),
            Cmd::Called(rest) => {
                self.set_mic(true);
                if !rest.is_empty() {
                    self.said(rest, true);
                }
            }
            Cmd::Setup(_) | Cmd::Reset | Cmd::Live(_, Out::Interrupted | Out::Closed(_)) => {
                self.skip = true;
                self.hold = false;
                self.stash.push_back(c);
            }
            c => self.stash.push_back(c),
        }
    }

    fn halt(&mut self) {
        input::STOP.store(true, Relaxed);
        self.hold = false;
        self.early = false;
        self.later.clear();
    }

    fn wait_here(&mut self) {
        self.hold = true;
        self.show(|v| v.doing = "기다리는 중. '계속'이라고 하면 이어서 해요".into());
    }

    /// 일하는 중에 끝까지 들은 한마디.
    fn said(&mut self, t: String, new: bool) {
        self.last_voice = Instant::now();
        self.show(|v| v.hearing.clear());
        match talk::sort(&t, true) {
            Said::Stop => self.halt(),
            Said::Hold => self.wait_here(),
            Said::Go => self.hold = false,
            Said::Quiet => self.hush(),
            Said::Later(w) => {
                self.log(Who::Me, t);
                self.later.push_back(w);
            }
            Said::Words(w) => {
                self.hold = false;
                if self.early && !new {
                    // 먼저 시작한 말 그대로 끝났다. 하던 대로 간다
                    self.early = false;
                    self.log(Who::Me, w);
                    self.results.push("[USER] The sentence is complete, exactly as you heard it. Finish the job.".into());
                } else {
                    self.skip = true;
                    self.stash.push_back(Cmd::Say(w));
                }
            }
        }
    }

    fn confirm(&mut self, what: &str) -> bool {
        self.show(|v| v.confirm = Some(what.into()));
        let ok = loop {
            if input::stopped() {
                break false;
            }
            let got = match self.rx.recv_timeout(Duration::from_millis(50)) {
                Ok(Cmd::Voice(no, Voice::Done(t))) if no == self.listen_no => Ok(Cmd::Say(t)),
                c => c,
            };
            match got {
                Ok(Cmd::Answer(a)) => break a,
                Ok(Cmd::Stop) => self.halt(),
                Ok(Cmd::Say(t)) => match talk::yes(&t) {
                    Some(a) => {
                        self.log(Who::Me, t);
                        break a;
                    }
                    None => {
                        self.stash.push_back(Cmd::Say(t));
                        self.skip = true;
                        break false;
                    }
                },
                Ok(Cmd::Voice(no, Voice::Part(t))) if no == self.listen_no => self.handle(Cmd::Hearing(t)),
                Ok(c @ (Cmd::Voice(..) | Cmd::Level(_) | Cmd::Hearing(_))) => self.handle(c),
                Ok(c) => self.stash.push_back(c),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break false,
            }
        };
        self.show(|v| {
            v.confirm = None;
            v.hearing.clear();
        });
        // 확인 단추를 누른 손과 포커스를 치운다
        input::yield_to_user();
        uia::leave_own();
        ok
    }

    // ── 조작 ──

    /// AI의 답에서 방금 다 읽힌 것 하나.
    fn take(&mut self, o: plan::Out) {
        match o {
            plan::Out::Plan(t) => self.show(|v| v.doing = t),
            plan::Out::Done(t) => self.done = Some(t),
            plan::Out::Bad(t) => {
                self.failed = true;
                self.results.push(format!("could not read this step: {t}"));
            }
            plan::Out::Step(v) => self.step(act::read(&v), &v),
        }
    }

    fn step(&mut self, a: Result<Act, String>, raw: &Value) {
        if self.poll() {
            return;
        }
        let a = match a {
            Ok(a) => a,
            Err(e) => {
                self.failed = true;
                self.skip = true;
                self.results.push(format!("{e}: {}", raw.to_string().chars().take(160).collect::<String>()));
                return;
            }
        };
        let name = act::describe(&a, Some(&Hand { map: &self.map, scene: &self.scene, speed: self.cfg.speed, free: true }));
        self.show(|v| {
            v.mode = Mode::Acting;
            v.doing = name.clone();
        });
        let r = self.apply(&a);
        if r.is_ok() && !self.skip && act::touches(&a) {
            self.log(Who::Did, name.clone());
        }
        match r {
            Ok(None) => self.acted += 1,
            Ok(Some(t)) => {
                self.acted += 1;
                self.results.push(t);
            }
            Err(e) => {
                // 하나가 틀어지면 뒤의 것도 틀린 화면을 보고 정한 것이다
                self.skip = true;
                self.failed = true;
                self.results.push(format!("FAILED {}: {e:#}", raw["tool"].as_str().unwrap_or(&name)));
            }
        }
    }

    /// 작은 모델이 쓰는 한 줄.
    fn line(&mut self, l: &str) {
        match act::line(l) {
            None => {}
            Some(Line::Say(t)) => {
                let d = self.done.get_or_insert_default();
                if !d.is_empty() {
                    d.push('\n');
                }
                d.push_str(&t);
            }
            Some(Line::Done) => {
                self.done.get_or_insert_default();
            }
            Some(Line::Bad(t)) => self.results.push(format!("알 수 없는 명령: {t}")),
            Some(Line::Do(a)) => self.step(Ok(a), &Value::Null),
        }
    }

    /// 누를 것이 나타날 때까지 잠깐 기다리며 새로 읽는다.
    fn reach(&mut self, a: &Act) -> Result<()> {
        let aims: Vec<Aim> = match a {
            Act::Drag { path, .. } => path.clone(),
            a => Hand::first(a).cloned().into_iter().collect(),
        };
        let aims: Vec<Aim> = aims.into_iter().filter(|a| !matches!(a, Aim::At(..))).collect();
        if aims.is_empty() {
            return Ok(());
        }
        let end = Instant::now() + Duration::from_millis(2500);
        // 앞 단계가 화면을 바꿨으면 지금 목록은 옛것이다
        let mut stale = self.touched;
        loop {
            if stale {
                self.read()?;
            }
            stale = true;
            let lost = {
                let hand = Hand { map: &self.map, scene: &self.scene, speed: self.cfg.speed, free: true };
                let Some(lost) = aims.iter().find(|a| hand.node(a).is_none()) else { return Ok(()) };
                hand.spot(lost).map(|_| ())
            };
            if Instant::now() > end || self.poll() {
                return lost;
            }
            input::sleep(120);
        }
    }

    fn apply(&mut self, a: &Act) -> Result<Option<String>> {
        match a {
            Act::Look => {
                self.told = None;
                return Ok(Some("full screen text follows".into()));
            }
            Act::Picture(None) => {
                self.picture = Some(None);
                return Ok(Some("picture attached".into()));
            }
            Act::Picture(Some((x, y, w, h))) => {
                let (l, t) = self.map.point(*x, *y)?;
                let (r, b) = self.map.point((x + w).min(self.map.w), (y + h).min(self.map.h))?;
                if r - l < 8 || b - t < 8 {
                    bail!("that region is too small");
                }
                self.picture = Some(Some(Rect { x: l, y: t, w: r - l, h: b - t }));
                self.skip = true;
                return Ok(Some("zoomed picture attached".into()));
            }
            #[cfg(target_os = "linux")]
            Act::Draw(..) if crate::sys::flat() => bail!("this desktop cannot show marks on the screen; tell the user in words where it is"),
            Act::Draw(all, more) => {
                self.reach(&Act::Drag { path: all.iter().filter_map(|s| s.on.clone()).collect(), button: input::Button::Left, with: String::new(), ms: 0 })?;
                let marks = all.iter().map(|s| self.mark(s)).collect::<Result<Vec<_>>>()?;
                self.show(|v| {
                    if !more {
                        v.marks.clear();
                    }
                    v.marks.extend(marks);
                });
                return Ok(Some("marked on the screen for the user".into()));
            }
            Act::Clear => {
                self.show(|v| v.marks.clear());
                return Ok(None);
            }
            Act::Screen(n) => {
                let count = screen::monitors().len();
                if *n == 0 || *n > count {
                    bail!("there are {count} monitors");
                }
                self.monitor = n - 1;
                self.told = None;
                self.film();
                self.skip = true;
                return Ok(Some(format!("now looking at monitor {n}")));
            }
            Act::Save { kind, key, text } => return self.save(kind, key, text).map(Some),
            Act::Recall(q) => {
                let found = memory::search(q, 8);
                return Ok(Some(if found.is_empty() { "nothing in memory about that".into() } else { format!("memory:\n- {}", found.join("\n- ")) }));
            }
            Act::Notes(f) => return memory::read(f).map(Some),
            Act::Own(what) => return self.own(what).map(Some),
            Act::Wait(u) => return self.wait(u),
            _ => {}
        }
        self.reach(a)?;
        let again = matches!(a, Act::Click { at: Aim::Id(_) | Aim::Name(_), .. } | Act::Toggle(_)) && self.last.as_ref().is_some_and(|(l, s)| l == a && s.same(&self.scene));
        if again {
            self.last = None;
            bail!("you just did exactly this and nothing on the screen changed. Look closer or use another way (mouse:true, keyboard, screenshot)");
        }
        let speed = self.cfg.speed;
        let free = self.cfg.free_mouse;
        macro_rules! hand {
            () => {
                Hand { map: &self.map, scene: &self.scene, speed, free }
            };
        }
        match act::judge(a, &hand!(), self.cfg.ask, self.early) {
            Verdict::Go => {}
            Verdict::No(why) => bail!(why),
            Verdict::Ask(what) => {
                if !self.confirm(&what) {
                    self.skip = true;
                    return Ok(Some(format!("the user said no to: {what}. Do not do it another way.")));
                }
            }
        }
        if let Act::Helper(who, what) = a {
            self.help(who.clone(), what.clone());
            return Ok(Some(format!("handed to {who}; the user is told when it is finished")));
        }
        let touches = act::touches(a);
        if touches {
            self.last = Some((a.clone(), self.scene.clone()));
        }
        // 앱에 직접 부탁하면 사용자가 쓰던 마우스를 건드리지 않는다
        if hand!().quietly(a) {
            self.touched = true;
            let at = Hand::first(a).and_then(|t| hand!().spot(t).ok());
            self.show(|v| {
                let n = v.hand.map_or(0, |h| h.2);
                v.hand = at.map(|(x, y)| (x, y, n + 1)).or(v.hand);
            });
            input::sleep(speed.timing().0 / 4);
            return Ok(None);
        }
        let hands = touches || matches!(a, Act::Scroll { .. } | Act::Move(_) | Act::Up(_));
        if hands {
            if input::yield_to_user() {
                input::release_all();
                self.skip = true;
                return Ok(Some("the user took the mouse or keyboard for a moment, so this step was not done. Look at the new screen and go on.".into()));
            }
            uia::leave_own();
        }
        let pass = match Hand::first(a) {
            Some(t) => hand!().spot(t).ok().map(|(x, y)| uia::Through::at(x, y)),
            None => None,
        };
        let r = hand!().run(a);
        drop(pass);
        let r = r?;
        if hands || matches!(a, Act::OpenUrl(_) | Act::OpenApp(_) | Act::OpenPath(_) | Act::Switch { .. } | Act::Window(..)) {
            self.touched = true;
            // 한 단계씩 이어지는 동작 사이의 짧은 틈
            input::sleep(speed.timing().0 / 4);
        }
        Ok(r)
    }

    fn mark(&self, s: &Sketch) -> Result<Mark> {
        let hand = Hand { map: &self.map, scene: &self.scene, speed: self.cfg.speed, free: true };
        if let Some(on) = &s.on {
            let n = hand.node(on).ok_or_else(|| anyhow!("that is not on the screen now"))?;
            let r = n.e.area;
            return Ok(match s.shape {
                Shape::Circle => Mark { shape: Shape::Circle, points: vec![n.center()], radius: (r.w.max(r.h) / 2 + 12) as f32, text: s.text.clone() },
                _ => Mark { shape: Shape::Box, points: vec![(r.x - 5, r.y - 5), (r.w + 10, r.h + 10)], radius: 0.0, text: s.text.clone() },
            });
        }
        let points = s.points.iter().enumerate().map(|(i, p)| {
            // box는 두 번째 쌍이 크기다
            if s.shape == Shape::Box && i == 1 { Ok((self.map.len(p.0) as i32, self.map.tall(p.1) as i32)) } else { self.map.point(p.0, p.1) }
        }).collect::<Result<Vec<_>>>()?;
        Ok(Mark { shape: s.shape, points, radius: self.map.len(s.radius), text: s.text.clone() })
    }

    fn save(&mut self, kind: &str, key: &str, text: &str) -> Result<String> {
        match kind {
            "note" => memory::note(key, text),
            "scratch" => memory::scratch(text),
            _ => {
                if memory::secret(text) {
                    bail!("passwords, card numbers and codes are not saved");
                }
                let t = text.trim().to_string();
                if !self.cfg.memory.contains(&t) {
                    self.cfg.memory.push(t);
                    let m = self.cfg.memory.clone();
                    self.show(|v| v.memory = Some(m));
                }
                Ok("remembered".into())
            }
        }
    }

    fn own(&mut self, what: &str) -> Result<String> {
        match what {
            "mic_off" => self.set_mic(false),
            "quiet" => self.hush(),
            "hide" => sys::hide(),
            #[cfg(target_os = "android")]
            "settings" => drop(sys::call("open", "settings")),
            #[cfg(not(target_os = "android"))]
            "settings" => self.show(|v| v.settings = true),
            o => bail!("unknown action {o}"),
        }
        Ok(format!("{what}: ok"))
    }

    /// 정한 시간이 아니라 기다리던 것이 나타날 때까지.
    fn wait(&mut self, u: &Until) -> Result<Option<String>> {
        let (t, end) = (Instant::now(), Duration::from_millis(u.ms));
        if u.shows.is_none() && u.gone.is_none() && !u.change {
            while t.elapsed() < end && !self.poll() {
                input::sleep(40);
            }
            self.touched = true;
            return Ok(None);
        }
        self.read()?;
        let first = self.scene.clone();
        loop {
            let found = match (&u.shows, &u.gone) {
                (Some(w), _) => self.scene.shows(w).map(|w| format!("\"{w}\" is on the screen")),
                (None, Some(w)) => self.scene.shows(w).is_none().then(|| format!("\"{w}\" is gone")),
                _ => (!self.scene.same(&first)).then(|| "the screen changed".to_string()),
            };
            if let Some(f) = found {
                return Ok(Some(format!("{f} after {:.1} s", t.elapsed().as_secs_f32())));
            }
            if t.elapsed() > end {
                bail!("waited {:.0} s and it did not happen", end.as_secs_f32());
            }
            if self.poll() {
                return Ok(None);
            }
            input::sleep(200);
            self.read()?;
        }
    }

    fn help(&mut self, who: String, what: String) {
        self.show(|v| v.helpers += 1);
        let (tx, full) = (self.tx.clone(), self.full());
        let dir = crate::sys::home().join("Documents").join("Wing");
        std::thread::spawn(move || {
            let r = cli::helper(&who, &what, &dir, full).map_err(|e| e.to_string());
            let _ = tx.send(Cmd::Helper(who, r));
        });
    }

    // ── 일 ──

    /// 쉬운 말이면 바로 하고, 아니면 AI에게 맡긴다.
    fn ask(&mut self, text: String, early: bool) {
        self.early = early;
        if !early && self.quick(&text) {
            return;
        }
        self.task(text);
        while let Some(next) = self.later.pop_front() {
            if self.stash.iter().any(|c| matches!(c, Cmd::Say(_))) {
                self.later.push_front(next);
                break;
            }
            self.log(Who::Ai, format!("이어서 할게요: {next}"));
            self.early = false;
            if !self.quick(&next) {
                self.task(next);
            }
        }
        self.renew();
    }

    fn quick(&mut self, text: &str) -> bool {
        // 목록까지 읽지 않아도 되는 말이 대부분이지만, 이름으로 누르려면 읽어야 한다
        if text.chars().count() > 40 {
            return false;
        }
        self.begin();
        let Some(a) = self.read().ok().and_then(|_| quick::find(text, &self.scene)) else { return false };
        let name = act::describe(&a, Some(&Hand { map: &self.map, scene: &self.scene, speed: self.cfg.speed, free: true }));
        self.show(|v| {
            v.mode = Mode::Acting;
            v.doing = name.clone();
        });
        (self.skip, self.touched) = (false, false);
        let r = self.apply(&a);
        let ok = r.is_ok() && !self.skip;
        if ok {
            self.local.push(format!("the user said \"{text}\" and it was done right away ({name})"));
            memory::log("WING", &name);
            self.log(Who::Did, name);
        } else if let Ok(Some(why)) = &r {
            // 사용자가 거절했으면 AI에게 다시 맡기지 않는다
            self.local.push(why.clone());
        }
        let stop = input::stopped() || r.is_ok();
        input::STOP.store(false, Relaxed);
        if stop {
            self.rest();
        }
        stop
    }

    /// 대화가 너무 길어졌으면 사용자가 기다리지 않는 지금, 메모를 넘겨받고 새로 시작한다.
    fn renew(&mut self) {
        let Some(mut b) = self.brain.take() else { return };
        if b.full() && self.stash.is_empty() {
            let mut r = Reader::default();
            let mut note = String::new();
            let me = RefCell::new(&mut *self);
            let heard = RefCell::new(false);
            let got = b.turn(prompt::HANDOFF, &[], &mut |t| {
                for o in r.feed(t) {
                    if let plan::Out::Done(d) = o {
                        note = d;
                    }
                }
            }, &mut || {
                let mut me = me.borrow_mut();
                while let Ok(c) = me.rx.try_recv() {
                    *heard.borrow_mut() |= matches!(c, Cmd::Say(_) | Cmd::Voice(_, Voice::Done(_)) | Cmd::Stop);
                    me.stash.push_back(c);
                }
                *heard.borrow()
            });
            if got.is_ok() && !heard.into_inner() {
                memory::summary(&note);
                b.renew();
                let _ = b.warm();
            }
        }
        self.brain = Some(b);
    }

    /// 한 차례 묻고, 답이 적히는 대로 실행한다.
    fn turn(&mut self, brain: &mut Box<dyn Brain>, text: &str, shots: &[Shot]) -> Result<()> {
        let small = self.small();
        let me = RefCell::new(&mut *self);
        let mut tail = String::new();
        let mut reader = Reader::default();
        brain.turn(
            text,
            &shots.iter().collect::<Vec<_>>(),
            &mut |t| {
                if !small {
                    for o in reader.feed(t) {
                        me.borrow_mut().take(o);
                    }
                    // 긴 대답은 다 적기 전부터 보여 준다
                    if let Some(a) = reader.answer() {
                        me.borrow().show(|v| v.doing = a);
                    }
                    return;
                }
                tail.push_str(t);
                while let Some(i) = tail.find('\n') {
                    let line: String = tail.drain(..=i).collect();
                    me.borrow_mut().line(&line);
                }
            },
            &mut || me.borrow_mut().poll(),
        )?;
        let me = me.into_inner();
        if small {
            me.line(&tail);
        } else {
            reader.end().into_iter().for_each(|o| me.take(o));
        }
        Ok(())
    }

    fn task(&mut self, first: String) {
        if self.brain.is_none() {
            self.prepare();
        }
        let Some(mut brain) = self.brain.take() else {
            self.early = false;
            self.rest();
            if self.cfg.current().is_none() {
                self.log(Who::Error, "먼저 설정에서 AI를 연결해 주세요.");
            }
            return;
        };
        self.begin();
        let small = self.small();
        let mut goal = first.clone();
        let mut news = self.open_with(&mut brain, &first, small);
        let (mut idle, mut refused, mut unread) = (0, false, 0);
        let mut answer = None;
        for step in 0u32.. {
            if step == STEPS && !self.full() {
                answer = Some(format!("{STEPS}번 조작해서 잠깐 멈췄어요. 계속하려면 '계속'이라고 해 주세요."));
                break;
            }
            self.show(|v| {
                v.mode = Mode::Thinking;
                v.doing.clear();
            });
            let before = self.scene.clone();
            // 새 대화이거나 오래 바뀐 것만 보냈으면 전부 다시 준다
            let all = step == 0 || self.turns >= 8;
            self.turns = if all { 0 } else { self.turns + 1 };
            let seen = self.look(all);
            let moved = !self.scene.same(&before);
            let acted = self.acted;
            let r = seen.and_then(|(shots, scene)| {
                (self.skip, self.done, self.touched, self.failed) = (false, None, false, false);
                self.results.clear();
                self.turn(&mut brain, &format!("{news}\n{scene}"), &shots)
            });
            // 생각하는 동안 사용자의 자판을 방해하지 않게 누른 채 둔 키를 뗀다
            input::release_all();
            if input::stopped() {
                break;
            }
            if let Err(e) = r {
                self.log(Who::Error, format!("{e:#}"));
                break;
            }
            let acting = self.acted > acted;
            if let Some(i) = self.stash.iter().position(|c| matches!(c, Cmd::Say(_)))
                && let Some(Cmd::Say(t)) = self.stash.remove(i)
            {
                let was = std::mem::take(&mut self.early);
                self.log(Who::Me, t.clone());
                self.results.push(match () {
                    _ if small => format!("일하는 중에 사용자가 말함: {t}"),
                    _ if was => format!("[USER] {t}\n(the whole sentence; you had already started on its beginning)"),
                    _ => format!("[USER] {t}\n(said while you were working on: {goal})"),
                });
                goal = if was { t } else { format!("{goal}; {t}") };
                (idle, refused) = (0, false);
            } else if self.stash.iter().any(|c| matches!(c, Cmd::Setup(_) | Cmd::Reset)) {
                break;
            } else if self.early && !acting {
                // 아직 분명한 것이 없다. 말이 이어지거나 끝나기를 기다린다
                self.more();
                if input::stopped() {
                    break;
                }
                if self.early && self.results.is_empty() {
                    // 말을 하다 말았다
                    self.early = false;
                    break;
                }
                let waiting = self.stash.iter().position(|c| matches!(c, Cmd::Say(_))).and_then(|i| self.stash.remove(i));
                if let Some(Cmd::Say(t)) = waiting {
                    self.early = false;
                    self.log(Who::Me, t.clone());
                    self.results.push(format!("[USER] {t}"));
                    goal = t;
                }
            } else if let Some(d) = self.done.take() {
                let checked = !acting && !self.failed;
                if self.early {
                    self.results.push("The user is still speaking; this is not finished until the sentence is.".into());
                } else if checked && !refused && self.acted == 0 && !small && talk::orders(&goal) {
                    refused = true;
                    self.results.push("You have not done anything yet, but the user asked you to do something. Do it now, or answer done again if it truly needs no action.".into());
                } else if checked || (!self.failed && (small || self.cfg.speed == Speed::Fast)) {
                    answer = Some(d);
                    break;
                } else if !self.failed {
                    self.results.push("All steps ran. Check the screen below: if it shows the result, answer done; if not, go on.".into());
                }
            } else if small && !acting && self.results.is_empty() {
                break;
            }
            if self.failed && !acting {
                unread += 1;
            } else {
                unread = 0;
            }
            // 화면도 안 바뀌고 한 일도 없는 차례가 이어지면 길을 바꾸게 한다
            idle = if acting && moved { 0 } else { idle + 1 };
            if idle >= 7 || unread >= 5 {
                answer = Some("같은 자리에서 맴돌아서 멈췄어요. 어떻게 할지 조금 더 알려 주세요.".into());
                break;
            }
            if idle == 3 {
                self.results.push("Nothing has moved for three turns. Stop, think again about what the screen really shows, ask for a screenshot if unsure, and take a different way.".into());
            }
            self.settle();
            news = match (small, self.results.is_empty()) {
                (true, true) => "[결과] 모두 실행함".into(),
                (true, false) => format!("[결과] {}", self.results.join("\n- ")),
                (false, true) => "[RESULTS] all steps ran".into(),
                (false, false) => format!("[RESULTS] {}", self.results.join("\n- ")),
            };
        }
        self.brain = Some(brain);
        self.early = false;
        if input::stopped() {
            self.log(Who::Ai, "멈췄어요.");
            self.local.push("the user stopped the last task".into());
        } else if let Some(a) = answer.filter(|a| !a.trim().is_empty()) {
            if self.cfg.speak {
                audio::speak(a.clone());
            }
            self.log(Who::Ai, a);
        }
        input::STOP.store(false, Relaxed);
        self.rest();
    }

    /// 첫 물음에 붙일 것: 새 대화면 지금까지의 일, 바로 한 일들, 이어지는 기억.
    fn open_with(&mut self, brain: &mut Box<dyn Brain>, ask: &str, small: bool) -> String {
        if small {
            self.local.clear();
            return format!("[사용자] {ask}");
        }
        let mut t = String::new();
        if brain.warm().is_ok() && brain.fresh() {
            t += &memory::recap(ask);
        }
        if !self.local.is_empty() {
            t += &format!("[ALREADY DONE] {}\n", self.local.drain(..).collect::<Vec<_>>().join("\n- "));
        }
        t += &if self.early { format!("[LIVE PARTIAL SPEECH] {ask}") } else { format!("[USER] {ask}") };
        t += &self.pointed(ask);
        t + &prompt::recall(ask)
    }

    /// "이게 뭐야"처럼 가리키며 말했으면 마우스가 있던 자리를 함께 알려 준다.
    fn pointed(&mut self, ask: &str) -> String {
        let pin = self.pin.take().filter(|p| p.1.elapsed() < Duration::from_secs(120));
        if cfg!(target_os = "android") || (pin.is_none() && !talk::points(ask)) {
            return String::new();
        }
        let c = input::cursor();
        let (x, y) = pin.map_or((c.x, c.y), |p| p.0);
        self.monitor = screen::at(screen::Point { x, y });
        let Ok(area) = self.area() else { return String::new() };
        if self.read().is_err() {
            return String::new();
        }
        let map = Map::new(area, self.norm());
        let (px, py) = map.back(x, y);
        let on = match self.scene.at(x, y) {
            Some(n) => format!("{} \"{}\"{}", n.e.kind, n.e.name.chars().take(200).collect::<String>(), if n.e.value.is_empty() || n.e.password { String::new() } else { format!(" value \"{}\"", n.e.value.chars().take(200).collect::<String>()) }),
            None => "no labelled control; look at the picture".into(),
        };
        // 그 둘레를 그림으로도 준다
        let (w, h) = (area.w.min(900), area.h.min(600));
        let (l, t) = ((x - w / 2).clamp(area.x, area.x + area.w - w), (y - h / 2).clamp(area.y, area.y + area.h - h));
        self.picture = Some(Some(Rect { x: l, y: t, w, h }));
        self.near = true;
        format!("\n[POINTER] The user is pointing at {px:.0},{py:.0} on the full screen: {on}. \"This\" and \"here\" mean that. The picture shows the area around it.")
    }

    /// 가리키는 자리를 찍어 두고 표시한다. 다음 말은 그 자리에 대한 말이 된다.
    fn lens(&mut self) {
        let c = input::cursor();
        self.pin = Some(((c.x, c.y), Instant::now()));
        let area = screen::monitors().get(screen::at(c)).copied().unwrap_or_default();
        self.show(|v| {
            v.screen = area;
            v.marks = vec![Mark { shape: Shape::Circle, points: vec![(c.x, c.y)], radius: 28.0, text: "여기에 대해 말해 보세요".into() }];
        });
    }

    /// 사용자의 말을 듣는 중인지. 부르는 말만 기다리는 것은 아니다.
    fn hearing(&self) -> bool {
        self.mic.is_some() || (self.listen.is_some() && !self.asleep.load(Relaxed))
    }

    /// 사용자가 말을 마치거나 낱말이 더 쌓이기를 기다린다.
    fn more(&mut self) {
        let end = Instant::now() + Duration::from_secs(12);
        while self.early && self.results.is_empty() && Instant::now() < end && !input::stopped() && !self.stash.iter().any(|c| matches!(c, Cmd::Say(_))) {
            match self.rx.recv_timeout(Duration::from_millis(50)) {
                Ok(c) => self.hear(c),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    // ── 실시간 AI ──

    fn open_link(&mut self) -> Result<()> {
        if self.link.is_some() {
            return Ok(());
        }
        let c = self.cfg.current().cloned().ok_or_else(|| anyhow!("먼저 설정에서 AI를 연결해 주세요."))?;
        self.link_no += 1;
        let (no, tx) = (self.link_no, self.tx.clone());
        let system = format!("{}{}", self.system(), prompt::LIVE);
        self.link = Some(Link::open(&c, &system, self.cfg.speak, move |o| {
            let _ = tx.send(Cmd::Live(no, o));
        })?);
        if self.cfg.speak && self.speaker.is_none() {
            self.speaker = Speaker::open().ok();
        }
        self.frame = None;
        self.monitor = screen::at(input::cursor());
        self.show(|v| v.connecting = true);
        Ok(())
    }

    fn close_link(&mut self) {
        self.link = None;
        self.speaker = None;
        self.show(|v| v.connecting = false);
    }

    fn live_say(&mut self, text: &str) {
        if let Some(s) = &self.speaker {
            s.clear();
        }
        if let Err(e) = self.open_link() {
            self.log(Who::Error, format!("{e:#}"));
            return;
        }
        self.monitor = screen::at(input::cursor());
        uia::leave_own();
        self.send_look(None, text);
    }

    /// 새 화면을 보내고, 이어서 말이나 함수 결과를 보낸다.
    fn send_look(&mut self, call: Option<String>, text: &str) {
        // 듣는 중에도 화면 그림을 늘 함께 준다
        self.picture.get_or_insert(None);
        let scene = match self.look(call.is_none()) {
            Ok((mut shots, scene)) => {
                if let Some(l) = &self.link {
                    for s in &shots {
                        l.send(In::Frame(s.base64()));
                    }
                }
                self.frame = Some(shots.swap_remove(0));
                self.last_frame = Instant::now();
                scene
            }
            Err(e) => e.to_string(),
        };
        if let Some(l) = &self.link {
            let t = format!("{text}\n{scene}");
            l.send(match call {
                Some(id) => In::Result(id, t),
                None => In::Text(t),
            });
        }
    }

    fn on_live(&mut self, out: Out) {
        match out {
            Out::Ready => self.show(|v| v.connecting = false),
            Out::Say(t) => self.show(|v| match v.log.last_mut() {
                Some((Who::Ai, s)) if v.mode != Mode::Idle => s.push_str(&t),
                _ => {
                    v.mode = Mode::Thinking;
                    v.log.push((Who::Ai, t));
                }
            }),
            Out::Heard(t) => {
                self.last_voice = Instant::now();
                self.show(|v| {
                    v.hearing.push_str(&t);
                    let n = v.hearing.chars().count();
                    if n > 120 {
                        v.hearing = v.hearing.chars().skip(n - 120).collect();
                    }
                });
            }
            Out::Audio(pcm) => {
                if let Some(s) = &mut self.speaker {
                    s.play(&pcm);
                }
            }
            Out::Interrupted => {
                if let Some(s) = &self.speaker {
                    s.clear();
                }
                self.show(|v| v.hearing.clear());
            }
            Out::Call(id, commands) => {
                if self.map.w <= 1.0 {
                    let _ = self.look(true);
                }
                input::STOP.store(false, Relaxed);
                input::WORKING.store(true, Relaxed);
                (self.skip, self.done, self.touched, self.hold, self.early) = (false, None, false, false, false);
                self.results.clear();
                let mut r = Reader::default();
                for o in r.feed(&commands) {
                    self.take(o);
                }
                self.settle();
                let stopped = input::stopped();
                if stopped {
                    self.results.push("The user pressed stop. Do nothing more and wait.".into());
                }
                let r = if self.results.is_empty() { "all steps ran".into() } else { self.results.join("\n") };
                self.send_look(Some(id), &r);
                input::STOP.store(false, Relaxed);
                self.rest();
            }
            Out::TurnEnd => self.show(|v| {
                v.mode = Mode::Idle;
                v.hearing.clear();
            }),
            Out::Closed(why) => {
                let mic = self.mic.is_some() || self.listen.is_some();
                self.mic = None;
                self.listen = None;
                self.close_link();
                self.rest();
                match why {
                    Some(e) => {
                        self.show(|v| v.mic = false);
                        self.log(Who::Error, e);
                    }
                    // 서버가 시간 제한으로 끊은 것이면 이어서 다시 연다
                    None if mic => self.set_mic(true),
                    None => {}
                }
            }
        }
    }

    fn tick(&mut self) {
        if self.sleep_at.is_some_and(|t| Instant::now() > t) {
            self.set_mic(false);
        }
        let minutes = self.cfg.mic_off_min as u64;
        if minutes > 0 && self.last_voice.elapsed() > Duration::from_secs(minutes * 60) {
            if self.hearing() {
                self.set_mic(false);
                self.log(Who::Ai, format!("{minutes}분 동안 말이 없어서 마이크를 껐어요."));
            }
            if self.link.is_some() {
                self.close_link();
            }
        }
        if self.link.is_none() || self.last_frame.elapsed() < Duration::from_secs(1) {
            return;
        }
        self.last_frame = Instant::now();
        let monitors = screen::monitors();
        let Some(area) = monitors.get(self.monitor).or(monitors.first()) else { return };
        if let Ok(shot) = screen::capture(*area, SIDE)
            && self.frame.as_ref().is_none_or(|f| f.differs(&shot))
        {
            self.map = Map::of(&shot, self.norm());
            if let Some(l) = &self.link {
                l.send(In::Frame(shot.base64()));
            }
            self.frame = Some(shot);
        }
    }

    fn set_mic(&mut self, on: bool) {
        self.sleep_at = None;
        self.last_voice = Instant::now();
        let wait = !on && self.cfg.wake && !cfg!(target_os = "android");
        // 이미 듣고 있으면 그대로 두고 잠들거나 깨기만 한다
        let keep = self.listen.is_some() && !self.live() && (on || wait);
        self.asleep.store(wait, Relaxed);
        if !keep {
            self.mic = None;
            self.listen = None;
        }
        if wait && !keep {
            if let Err(e) = self.listen() {
                self.log(Who::Error, format!("{e:#}"));
            }
        } else if on && !keep {
            let r = if self.live() && self.cfg.raw_voice { self.live_mic() } else { self.listen() };
            if let Err(e) = r {
                self.log(Who::Error, format!("{e:#}"));
            }
        }
        let on = self.hearing();
        self.show(|v| {
            v.mic = on;
            v.level = 0.0;
            v.hearing.clear();
        });
    }

    fn live_mic(&mut self) -> Result<()> {
        self.open_link()?;
        let link = self.link.as_ref().unwrap();
        let (to, tx) = (link.sender(), self.tx.clone());
        let playing = self.speaker.as_ref().map(|s| s.playing());
        let mut n = 0u32;
        self.mic = Some(Mic::open(link.rate, move |mut pcm, level| {
            // 스피커로 나온 AI 목소리를 사용자의 말로 듣지 않게, 작은 소리는 지운다
            if level < 0.06 && playing.as_ref().is_some_and(|p| p()) {
                pcm.fill(0);
            }
            let _ = to.send(In::Audio(pcm));
            n += 1;
            if n.is_multiple_of(3) {
                let _ = tx.send(Cmd::Level(level));
            }
        })?);
        Ok(())
    }

    fn listen(&mut self) -> Result<()> {
        if self.live() && !self.asleep.load(Relaxed) {
            // 소리로 답하는 중인지 알아야 하고, 말하기 전에 연결해 두면 답도 빠르다
            self.open_link()?;
        }
        self.listen_no += 1;
        let (no, tx, asleep) = (self.listen_no, self.tx.clone(), self.asleep.clone());
        let playing = self.speaker.as_ref().map(|s| s.playing());
        let lang = if self.cfg.voice_lang.is_empty() { voice::system_lang().into() } else { self.cfg.voice_lang.clone() };
        self.listen = Some(Listen::start(lang, move || playing.as_ref().is_some_and(|p| p()), move |v| {
            let c = match v {
                Voice::Level(_) | Voice::Part(_) if asleep.load(Relaxed) => return,
                Voice::Done(t) if asleep.load(Relaxed) => match talk::called(&t) {
                    Some(rest) => Cmd::Called(rest),
                    None => return,
                },
                v => Cmd::Voice(no, v),
            };
            let _ = tx.send(c);
        }));
        Ok(())
    }
}

/// 일하는 동안 화면을 계속 지켜보며 바뀐 장면만 잠깐 메모리에 모은다. 파일로 남기지 않는다.
#[derive(Default)]
struct Tape {
    frames: Arc<Mutex<VecDeque<(Instant, Shot)>>>,
    /// 이 번호가 바뀌면 앞서 돌던 녹화가 멈춘다
    turn: Arc<AtomicU32>,
}

impl Tape {
    fn start(&self, area: Rect) {
        let mine = self.turn.fetch_add(1, Relaxed) + 1;
        self.lock().clear();
        let (frames, turn) = (self.frames.clone(), self.turn.clone());
        std::thread::spawn(move || {
            while turn.load(Relaxed) == mine {
                if let Ok(s) = screen::capture(area, SIDE) {
                    let mut f = frames.lock().unwrap_or_else(|e| e.into_inner());
                    if turn.load(Relaxed) == mine && f.back().is_none_or(|(_, old)| old.differs(&s)) {
                        f.push_back((Instant::now(), s));
                        if f.len() > 12 {
                            f.pop_front();
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(250));
            }
        });
    }

    fn stop(&self) {
        self.turn.fetch_add(1, Relaxed);
        self.lock().clear();
    }

    fn lock(&self) -> MutexGuard<'_, VecDeque<(Instant, Shot)>> {
        self.frames.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// 지금과 다른 장면을 오래된 것부터 두 장까지. 처음 장면은 AI가 이미 본 것이라 뺀다.
    fn take(&self, now: &Shot) -> Vec<(f32, Shot)> {
        let mut f = self.lock();
        let last = f.back().cloned();
        let mut all: Vec<_> = f.drain(..).skip(1).filter(|(_, s)| s.differs(now)).map(|(t, s)| (t.elapsed().as_secs_f32(), s)).collect();
        // 다음 차례는 지금 장면부터 비교한다
        f.extend(last);
        let n = all.len();
        if n > 2 {
            let mid = all.swap_remove(n / 2);
            let end = all.pop().unwrap();
            all = vec![mid, end];
            all.sort_by(|a, b| b.0.total_cmp(&a.0));
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Connection, Kind};

    #[test]
    fn tape_keeps_only_passing_scenes() {
        let shot = |v: u8| Shot { jpeg: vec![], area: Rect::default(), w: 1, h: 1, thumb: vec![v; 4096] };
        let tape = Tape::default();
        for v in [0, 60, 120, 180, 240] {
            tape.lock().push_back((Instant::now(), shot(v)));
        }
        let got: Vec<u8> = tape.take(&shot(240)).iter().map(|s| s.1.thumb[0]).collect();
        assert_eq!(got, [120, 180]);
        assert_eq!(tape.lock().len(), 1);
    }

    /// 조작 없이 보기만 한다. 화면은 이 PC 안의 흉내 서버로만 간다. 내용은 찍지 않고 개수만 알린다.
    #[test]
    #[ignore = "실제 화면을 읽는다"]
    fn sees_everything() {
        use std::io::{Read, Write};
        crate::sys::sharp();
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}/v1", server.local_addr().unwrap());
        let cfg = Config { connections: vec![Connection { id: "t".into(), name: "mock".into(), kind: Kind::OpenAi, base, model: "m".into() }], ..Default::default() };
        let tx = start(cfg, Default::default(), Arc::new(|| {}));
        let t = Instant::now();
        tx.send(Cmd::Say("보기만 해".into())).unwrap();
        for turn in 0..3 {
            let (mut c, _) = server.accept().unwrap();
            println!("{turn}: 요청까지 {:?}", t.elapsed());
            let mut data = Vec::new();
            let mut buf = vec![0; 1 << 16];
            let body = loop {
                let n = c.read(&mut buf).unwrap();
                data.extend_from_slice(&buf[..n]);
                if let Some(i) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&data[..i]).to_lowercase();
                    let len: usize = head.split("content-length:").nth(1).unwrap().lines().next().unwrap().trim().parse().unwrap();
                    if data.len() >= i + 4 + len {
                        break data[i + 4..].to_vec();
                    }
                }
            };
            let v: serde_json::Value = serde_json::from_slice(&body).unwrap();
            let last = v["messages"].as_array().unwrap().last().unwrap()["content"].as_array().unwrap();
            let text = last.iter().find_map(|p| p["text"].as_str()).unwrap();
            let count = |s: &str| text.matches(s).count();
            println!("   그림 {} (모니터 {}, 지나간 장면 {}), 다른 창 {}, 단추 묶음 {}, 글 {}자, 전송 {}KB", last.len() - 1, screen::monitors().len(), count("지나간 장면. "), text.split("[다른 창] ").nth(1).map_or(0, |s| s.lines().next().unwrap().split(" / ").count()), count("\n[단추"), text.chars().count(), body.len() / 1024);
            assert_eq!(last.len() > 1, turn > 0, "그림은 달라고 한 뒤에만 간다");
            std::thread::sleep(Duration::from_secs(2));
            let say = if turn < 2 { r#"{\"steps\":[{\"tool\":\"screenshot\",\"args\":{}}]}"# } else { r#"{\"done\":\"봤어요\"}"# };
            let out = format!("data: {{\"choices\":[{{\"delta\":{{\"content\":\"{say}\"}}}}]}}\n\ndata: [DONE]\n\n");
            write!(c, "HTTP/1.1 200 OK\r\nconnection: close\r\ncontent-length: {}\r\n\r\n{out}", out.len()).unwrap();
        }
    }

    #[test]
    #[ignore = "실제 화면을 읽는다"]
    fn look_speed() {
        crate::sys::sharp();
        let (area, mut s) = (screen::monitors()[0], Scene::default());
        for _ in 0..3 {
            let t = Instant::now();
            let new = Scene::read(area, &s);
            println!("읽기 {:?} 개수 {} 글 {}자, 바뀐 줄 {:?}", t.elapsed(), new.nodes.len(), new.text(&Map::new(area, false)).chars().count(), new.changes(&s, &Map::new(area, false)).map(|c| c.len()));
            s = new;
        }
        let t = Instant::now();
        screen::capture(area, SIDE).unwrap();
        println!("찍기 {:?}", t.elapsed());
    }

    /// 시험 창과 흉내 서버(18777)를 켜고 돌린다. 실제 마우스가 움직인다.
    #[test]
    #[ignore = "시험 창이 필요하다"]
    fn window_flow() {
        crate::sys::sharp();
        let c = match std::env::var("CLI") {
            Ok(cli) => Connection { id: "t".into(), name: cli.clone(), kind: Kind::Cli, base: cli, model: std::env::var("MODEL").unwrap_or_default() },
            Err(_) => Connection { id: "t".into(), name: "mock".into(), kind: Kind::OpenAi, base: "http://127.0.0.1:18777/v1".into(), model: String::new() },
        };
        let cfg = Config { connections: vec![c], ..Default::default() };
        let view: Shared = Default::default();
        let tx = start(cfg, view.clone(), Arc::new(|| {}));
        std::thread::sleep(Duration::from_secs(1));
        while view.lock().unwrap().connecting {
            std::thread::sleep(Duration::from_millis(50));
        }
        let asks = std::env::var("ASKS").unwrap_or("이름 칸에 입력해|보내줘:n|보내줘:y|비번 넣어|느리게:s|그려줘".into());
        for ask in asks.split('|') {
            let (ask, how) = ask.rsplit_once(':').unwrap_or((ask, ""));
            uia::focus("WingTest");
            std::thread::sleep(Duration::from_millis(200));
            // 시험 창이 아니면 사용자의 창을 건드리게 되므로 아무것도 하지 않는다
            assert_eq!(uia::front().title, "WingTest", "시험 창이 맨 앞에 없다");
            let from = view.lock().unwrap().log.len();
            let t = Instant::now();
            tx.send(Cmd::Say(ask.into())).unwrap();
            let mut busy = false;
            let mut stopped = None;
            while t.elapsed() < Duration::from_secs(50) {
                std::thread::sleep(Duration::from_millis(10));
                let v = view.lock().unwrap();
                busy |= v.mode != Mode::Idle;
                if let Some(q) = &v.confirm {
                    println!("  확인: {q}");
                    drop(v);
                    let _ = tx.send(Cmd::Answer(how != "n"));
                    std::thread::sleep(Duration::from_millis(150));
                    continue;
                }
                if how == "i" && stopped.is_none() && t.elapsed() > Duration::from_secs(1) {
                    stopped = Some(Instant::now());
                    drop(v);
                    let _ = tx.send(Cmd::Say("이름 칸에 입력해".into()));
                    continue;
                }
                if how == "s" && stopped.is_none() && t.elapsed() > Duration::from_secs(2) {
                    stopped = Some(Instant::now());
                    drop(v);
                    input::STOP.store(true, Relaxed);
                    let _ = tx.send(Cmd::Stop);
                    continue;
                }
                if busy && v.mode == Mode::Idle {
                    break;
                }
            }
            let v = view.lock().unwrap();
            println!("■ {ask}:{how} {:?} 정지까지 {:?} 그림 {}", t.elapsed(), stopped.map(|s| s.elapsed()), v.marks.len());
            for l in &v.log[from..] {
                println!("  {l:?}");
            }
        }
    }
}
