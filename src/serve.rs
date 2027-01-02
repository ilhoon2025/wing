//! 창 없이 쓰기: 다른 AI가 Wing의 눈과 손을 빌리는 MCP 서버, 명령창에서 시키기, 다른 AI에 등록하기.
use super::*;
use crate::connect;
use serde_json::json;
use std::io::{BufRead, Write};

const TOOLS: &str = "open_url url | open_app app | open_path path | click | toggle | select | expand | type_text text, clear?, press_enter? | hotkey keys | hold_key key, duration_ms | scroll direction, amount? | move | drag from_…, to_… | draw_strokes strokes or shapes | switch_tab target | window_control action, title? | list_files path | read_file path | read_page find? | clipboard_read | clipboard_write text, paste? | wait wait_for|wait_gone|until_change|ms | annotate_screen items. Targets are \"id\":\"e5\", \"name\":\"exact label\" or \"x\",\"y\".";

/// 명령으로 불렸으면 그 일을 하고 true.
pub fn command() -> bool {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(first) = args.first() else { return false };
    let r = match first.as_str() {
        "mcp" => mcp(),
        "run" => {
            sys::console();
            let sure = args.iter().any(|a| a == "--yes");
            run(args[1..].iter().filter(|a| *a != "--yes").cloned().collect::<Vec<_>>().join(" "), sure)
        }
        "connect" | "disconnect" => {
            sys::console();
            match args.get(1) {
                Some(w) => connect::set(w, first == "connect").map(|t| println!("{t}")),
                None => {
                    for a in connect::APPS {
                        let s = match connect::state(a.id) {
                            Some(true) => "켜짐",
                            Some(false) => "꺼짐",
                            None => "없음",
                        };
                        println!("{:<16}{s}  {}", a.id, a.name);
                    }
                    connect::snippet().map(|t| println!("\n다른 앱에는 이 글을 넣으세요:\n{t}"))
                }
            }
        }
        "-V" | "--version" => {
            sys::console();
            println!("Wing {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        "-h" | "--help" => {
            sys::console();
            println!("wing                      창 켜기\nwing run [--yes] \"할 일\"   명령창에서 시키기\nwing mcp                  다른 AI가 쓰는 MCP 서버\nwing connect [앱]         다른 AI 앱에 Wing 연결 (앱을 빼면 목록)\nwing disconnect 앱        연결 끊기");
            Ok(())
        }
        _ => return false,
    };
    if let Err(e) = r {
        eprintln!("{e:#}");
        std::process::exit(1);
    }
    true
}

fn run(task: String, sure: bool) -> Result<()> {
    if task.trim().is_empty() {
        bail!("wing run \"할 일\"");
    }
    sys::sharp();
    let cfg = Config::load();
    if cfg.current().is_none() {
        bail!("먼저 Wing을 켜서 AI를 연결해 주세요.");
    }
    let view: Shared = Default::default();
    let tx = start(Config { wake: false, ..cfg }, view.clone(), Arc::new(|| {}));
    let t = tx.clone();
    input::watch(crate::config::Hotkey { ctrl: false, alt: false, shift: false, vk: 0 }, move |_| drop(t.send(Cmd::Stop)));
    tx.send(Cmd::Say(task))?;
    let (mut told, mut busy, mut bad) = (0, false, false);
    let t = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(30));
        let (lines, ask, idle) = {
            let v = view.lock().unwrap_or_else(|e| e.into_inner());
            (v.log[told.min(v.log.len())..].to_vec(), v.confirm.clone(), v.mode == Mode::Idle && !v.connecting)
        };
        told += lines.len();
        for (who, text) in lines {
            match who {
                Who::Me => busy = true,
                Who::Did => println!("· {text}"),
                Who::Ai => println!("{text}"),
                Who::Error => {
                    bad = true;
                    eprintln!("{text}");
                }
            }
        }
        if let Some(q) = ask {
            tx.send(Cmd::Answer(sure || sys::sure(&format!("{q} — 할까요?"))))?;
            std::thread::sleep(Duration::from_millis(200));
        }
        if idle && busy && t.elapsed() > Duration::from_millis(400) {
            // 마지막 말까지 적혔는지 한 번 더 본다
            std::thread::sleep(Duration::from_millis(150));
            let v = view.lock().unwrap_or_else(|e| e.into_inner());
            if v.mode == Mode::Idle && v.log.len() == told {
                break;
            }
        }
    }
    if bad {
        std::process::exit(1);
    }
    Ok(())
}

fn tools(free: bool) -> Value {
    let asks = if free { "The user has turned on full access, so nothing is confirmed: do only what they asked for." } else { "The user is asked on screen before anything is sent, deleted or paid, and types passwords themselves." };
    json!([
        {"name": "screen", "description": "Read the screen of this device as text: the front window, its controls and text with ids (e5), state and positions. Fast and exact; use it first. After an action you get the changes by themselves.", "inputSchema": {"type": "object", "properties": {"monitor": {"type": "integer", "minimum": 1}}}, "annotations": {"readOnlyHint": true}},
        {"name": "screenshot", "description": "A picture of the screen. Only when looks matter or the text has few controls. region zooms in, [x,y,w,h].", "inputSchema": {"type": "object", "properties": {"region": {"type": "array", "items": {"type": "number"}, "minItems": 4, "maxItems": 4}}}, "annotations": {"readOnlyHint": true}},
        {"name": "act", "description": format!("Operate this device. Runs the steps in order, waits for named things to appear, stops at the first failure and returns what changed. Each step is {{\"tool\":…,\"args\":{{…}}}}. Tools: {TOOLS} {asks}"), "inputSchema": {"type": "object", "properties": {"steps": {"type": "array", "items": {"type": "object", "properties": {"tool": {"type": "string"}, "args": {"type": "object"}}, "required": ["tool"]}}}, "required": ["steps"]}}
    ])
}

/// 표준 입출력으로 한 줄에 하나씩 JSON-RPC를 주고받는다.
fn mcp() -> Result<()> {
    sys::sharp();
    let view: Shared = Default::default();
    let (tx, rx) = channel();
    let v = view.clone();
    let t = tx.clone();
    // 되돌리기 어려운 일은 창이 없어도 사용자에게 묻는다
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(Duration::from_millis(50));
            let q = v.lock().unwrap_or_else(|e| e.into_inner()).confirm.clone();
            if let Some(q) = q {
                let _ = t.send(Cmd::Answer(sys::sure(&format!("다른 AI가 Wing으로 하려는 일:\n{q}\n\n할까요?"))));
                while v.lock().unwrap_or_else(|e| e.into_inner()).confirm.as_ref() == Some(&q) {
                    std::thread::sleep(Duration::from_millis(20));
                }
            }
        }
    });
    let t = tx.clone();
    input::watch(crate::config::Hotkey { ctrl: false, alt: false, shift: false, vk: 0 }, move |_| drop(t.send(Cmd::Stop)));
    // 부르는 AI는 그림 좌표를 그대로 쓰므로 이 엔진의 연결은 비워 둔다
    let cfg = Config { connections: vec![], wake: false, ..Config::load() };
    let free = cfg.ask == crate::config::Ask::Never;
    let mut e = Engine::new(cfg, view, Arc::new(|| {}), tx, rx);
    let mut out = std::io::stdout();
    for line in std::io::stdin().lock().lines() {
        let Ok(m) = serde_json::from_str::<Value>(&line?) else { continue };
        let Some(id) = m.get("id").filter(|i| !i.is_null()) else { continue };
        let p = &m["params"];
        let r = match m["method"].as_str().unwrap_or_default() {
            "initialize" => Ok(json!({"protocolVersion": p["protocolVersion"].as_str().unwrap_or("2025-06-18"), "capabilities": {"tools": {}}, "serverInfo": {"name": "wing", "version": env!("CARGO_PKG_VERSION")}, "instructions": "Wing sees and operates this device. Call screen first, then act with ids from it."})),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": tools(free)})),
            "tools/call" => Ok(match e.call(p["name"].as_str().unwrap_or_default(), &p["arguments"]) {
                Ok((text, shots, bad)) => {
                    let mut c = vec![json!({"type": "text", "text": text})];
                    c.extend(shots.iter().map(|s| json!({"type": "image", "data": s.base64(), "mimeType": "image/jpeg"})));
                    json!({"content": c, "isError": bad})
                }
                Err(e) => json!({"content": [{"type": "text", "text": format!("{e:#}")}], "isError": true}),
            }),
            o => Err(format!("unknown method {o}")),
        };
        let mut a = json!({"jsonrpc": "2.0", "id": id});
        match r {
            Ok(r) => a["result"] = r,
            Err(t) => a["error"] = json!({"code": -32601, "message": t}),
        }
        writeln!(out, "{a}")?;
        out.flush()?;
    }
    Ok(())
}

impl Engine {
    fn call(&mut self, name: &str, a: &Value) -> Result<(String, Vec<Shot>, bool)> {
        let monitor = self.monitor;
        match name {
            "screen" => {
                if let Some(n) = a["monitor"].as_u64() {
                    self.apply(&Act::Screen(n as usize))?;
                } else if self.told.is_none() {
                    self.monitor = screen::at(input::cursor());
                }
                let (shots, t) = self.look(true)?;
                Ok((t, shots, false))
            }
            "screenshot" => {
                (self.skip, self.failed) = (false, false);
                self.results.clear();
                input::STOP.store(false, Relaxed);
                self.step(act::read(&json!({"tool": "screenshot", "args": a})), a);
                let bad = std::mem::take(&mut self.failed);
                let why = std::mem::take(&mut self.results).join("\n");
                if bad {
                    return Ok((why, vec![], true));
                }
                let (shots, t) = self.look(false)?;
                Ok((t, shots, false))
            }
            "act" => {
                let Some(steps) = a["steps"].as_array() else { bail!("steps is missing") };
                self.begin();
                self.monitor = monitor;
                if self.told.is_none() {
                    self.look(true)?;
                }
                (self.skip, self.touched) = (false, false);
                for s in steps {
                    if self.skip || input::stopped() {
                        break;
                    }
                    match act::read(s) {
                        Ok(Act::Helper(..) | Act::Own(_) | Act::Save { .. }) => self.results.push("this tool is only for Wing itself".into()),
                        r => self.step(r, s),
                    }
                }
                let stopped = input::stopped();
                self.settle();
                input::STOP.store(false, Relaxed);
                self.rest();
                let mut t = if stopped { "the user stopped this\n".into() } else { String::new() };
                t += &if self.results.is_empty() { "all steps ran".into() } else { self.results.join("\n") };
                let (shots, seen) = self.look(false)?;
                Ok((format!("{t}\n{seen}"), shots, std::mem::take(&mut self.failed) || stopped))
            }
            o => bail!("unknown tool {o}"),
        }
    }
}
