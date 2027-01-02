//! 설치된 AI CLI를 한 번만 켜 두고 계속 대화한다. 매번 새로 켜면 몇 초씩 늦어진다.
use crate::ai::{Brain, wait};
use crate::config;
use crate::sys::{Job, find, quiet};
use crate::screen::Shot;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
enum Talk {
    Claude,
    Codex,
    Pi,
    Omp,
    /// Agent Client Protocol: Antigravity, Gemini, opencode, Copilot, Qwen, Cursor …
    Acp,
}

/// 이름 → (실행 파일, 인자, 방식)
fn recipe(name: &str) -> Result<(String, Vec<String>, Talk)> {
    let (exe, args, talk) = match name {
        "claude" => ("claude", "", Talk::Claude),
        "codex" => ("codex", "app-server", Talk::Codex),
        "pi" => ("pi", "--mode rpc --no-session --no-tools", Talk::Pi),
        "omp" => ("omp", "--mode rpc", Talk::Omp),
        "agy" => ("agy", "acp", Talk::Acp),
        "opencode" => ("opencode", "acp", Talk::Acp),
        "copilot" => ("copilot", "--acp", Talk::Acp),
        "gemini" => ("gemini", "--acp", Talk::Acp),
        "qwen" => ("qwen", "--acp", Talk::Acp),
        "cursor" => ("cursor-agent", "acp", Talk::Acp),
        other => {
            let mut w = words(other).into_iter();
            let exe = w.next().ok_or_else(|| anyhow!("설정에서 실행할 명령을 적어 주세요."))?;
            return Ok((exe, w.collect(), Talk::Acp));
        }
    };
    Ok((exe.into(), args.split_whitespace().map(String::from).collect(), talk))
}

fn words(s: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quoted = false;
    for c in s.trim().chars() {
        match c {
            '"' => quoted = !quoted,
            c if c.is_whitespace() && !quoted => out.push(String::new()),
            c => out.last_mut().unwrap().push(c),
        }
    }
    out.retain(|w| !w.is_empty());
    out
}

struct Proc {
    child: Child,
    _job: Option<Job>,
    stdin: ChildStdin,
    rx: Receiver<Value>,
    noise: Arc<Mutex<String>>,
}

impl Proc {
    fn start(exe: &str, args: &[String], dir: &Path) -> Result<Self> {
        let (path, mut all) = find(exe).ok_or_else(|| anyhow!("{exe}가 설치되어 있지 않아요."))?;
        all.extend_from_slice(args);
        std::fs::create_dir_all(dir)?;
        let mut child = quiet(&mut Command::new(path))
            .args(all)
            .current_dir(dir)
            .env_remove("CLAUDECODE")
            .env_remove("CLAUDE_CODE_ENTRYPOINT")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("{exe}를 켜지 못했어요"))?;
        let job = Job::holding(&child);
        let noise = Arc::new(Mutex::new(String::new()));
        let (tx, rx) = channel();
        let (out, err, stdin) = (child.stdout.take().unwrap(), child.stderr.take().unwrap(), child.stdin.take().unwrap());
        let add = |to: &Arc<Mutex<String>>, line: &str| {
            let mut n = to.lock().unwrap();
            if n.len() < 4000 {
                n.push_str(line);
                n.push('\n');
            }
        };
        let n = noise.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(out).split(b'\n').map_while(Result::ok) {
                let line = String::from_utf8_lossy(&line);
                match serde_json::from_str::<Value>(line.trim()) {
                    Ok(v) if v.is_object() => {
                        if tx.send(v).is_err() {
                            return;
                        }
                    }
                    _ => add(&n, line.trim()),
                }
            }
        });
        let n = noise.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(err).split(b'\n').map_while(Result::ok) {
                add(&n, String::from_utf8_lossy(&line).trim());
            }
        });
        Ok(Self { child, _job: job, stdin, rx, noise })
    }

    fn send(&mut self, v: Value) -> Result<()> {
        let mut line = v.to_string();
        line.push('\n');
        self.stdin.write_all(line.as_bytes()).and_then(|_| self.stdin.flush()).map_err(|_| self.died())
    }

    fn died(&self) -> anyhow::Error {
        let n = self.noise.lock().unwrap();
        let tail = n.lines().rev().find(|l| !l.is_empty()).unwrap_or("").chars().take(240).collect::<String>();
        anyhow!("CLI가 꺼졌어요. {tail}")
    }

    fn dead(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }

    /// 요청 하나를 보내고 그 답을 기다린다 (JSON-RPC).
    fn ask(&mut self, id: u64, method: &str, params: Value, seconds: u64) -> Result<Value> {
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}))?;
        let end = Instant::now() + Duration::from_secs(seconds);
        while Instant::now() < end {
            match wait(&self.rx) {
                Some(v) if v["id"] == id && v.get("method").is_none() => {
                    if let Some(e) = v.get("error") {
                        bail!("{}", reason(e));
                    }
                    return Ok(v["result"].clone());
                }
                Some(v) => self.refuse(&v)?,
                None if self.dead() => return Err(self.died()),
                None => {}
            }
        }
        bail!("CLI가 {seconds}초 동안 답하지 않았어요.")
    }

    /// CLI가 자기 도구를 쓰겠다고 물으면 거절한다. 조작은 이 앱만 한다.
    fn refuse(&mut self, v: &Value) -> Result<()> {
        let (Some(id), Some(method)) = (v.get("id"), v["method"].as_str()) else { return Ok(()) };
        let mut r = json!({"jsonrpc": "2.0", "id": id});
        match method {
            "session/request_permission" => r["result"] = json!({"outcome": {"outcome": "cancelled"}}),
            "item/commandExecution/requestApproval" | "item/fileChange/requestApproval" => r["result"] = json!({"decision": "decline"}),
            _ => r["error"] = json!({"code": -32601, "message": "not supported"}),
        }
        self.send(r)
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn reason(e: &Value) -> String {
    let detail = e["data"]["message"].as_str().or(e["data"]["details"].as_str()).or(e["data"].as_str());
    let msg = e["message"].as_str().or(e.as_str()).unwrap_or("알 수 없는 오류");
    match detail {
        Some(d) if d != msg => format!("{msg}: {d}"),
        _ => msg.to_string(),
    }
}

enum Got {
    Text(String),
    End(Result<()>),
    Nothing,
}

fn read(talk: Talk, turn: u64, v: &Value) -> Got {
    let text = |t: &Value| t.as_str().map(|s| Got::Text(s.to_string())).unwrap_or(Got::Nothing);
    match talk {
        Talk::Claude => match v["type"].as_str() {
            Some("stream_event") if v["event"]["delta"]["type"] == "text_delta" => text(&v["event"]["delta"]["text"]),
            Some("result") if v["is_error"] == true && v["subtype"] != "error_during_execution" => Got::End(Err(anyhow!("{}", v["result"].as_str().unwrap_or("Claude Code 오류")))),
            Some("result") => Got::End(Ok(())),
            _ => Got::Nothing,
        },
        Talk::Codex => match v["method"].as_str() {
            Some("item/agentMessage/delta") => text(&v["params"]["delta"]),
            // 메시지 사이 줄바꿈이 없으면 다음 명령이 앞 줄에 붙는다
            Some("item/completed") if v["params"]["item"]["type"] == "agentMessage" => Got::Text("\n".into()),
            Some("turn/completed") if v["params"]["turn"]["status"] == "failed" => Got::End(Err(anyhow!("{}", reason(&v["params"]["turn"]["error"])))),
            Some("turn/completed") => Got::End(Ok(())),
            Some("error") if v["params"]["willRetry"] == false => Got::End(Err(anyhow!("{}", reason(&v["params"]["error"])))),
            _ if v["id"] == turn && v["error"].is_object() => Got::End(Err(anyhow!("{}", reason(&v["error"])))),
            _ => Got::Nothing,
        },
        Talk::Pi | Talk::Omp => match v["type"].as_str() {
            Some("message_update") if v["assistantMessageEvent"]["type"] == "text_delta" => text(&v["assistantMessageEvent"]["delta"]),
            Some("message_end") if v["message"]["role"] == "assistant" => match v["message"]["errorMessage"].as_str() {
                Some(e) if v["message"]["stopReason"] == "error" => Got::End(Err(anyhow!("{e}"))),
                _ => Got::Text("\n".into()),
            },
            Some("response") if v["success"] == false => Got::End(Err(anyhow!("{}", reason(&v["error"])))),
            Some("agent_settled") if talk == Talk::Pi => Got::End(Ok(())),
            Some("agent_end" | "prompt_result" | "session_settled") if talk == Talk::Omp => Got::End(Ok(())),
            _ => Got::Nothing,
        },
        Talk::Acp => {
            if v["method"] == "session/update" && v["params"]["update"]["sessionUpdate"] == "agent_message_chunk" {
                return text(&v["params"]["update"]["content"]["text"]);
            }
            if v["id"] == turn && v.get("method").is_none() {
                return Got::End(match v.get("error") {
                    Some(e) => Err(anyhow!("{}", reason(e))),
                    None if v["result"]["stopReason"] == "refusal" => Err(anyhow!("AI가 이 요청을 거절했어요.")),
                    None => Ok(()),
                });
            }
            Got::Nothing
        }
    }
}

pub struct Cli {
    name: String,
    model: String,
    system: String,
    proc: Option<(Proc, Talk)>,
    session: String,
    turn_id: String,
    next: u64,
    last: u64,
    turns: u32,
    /// 중간에 끊어서 앞 차례의 답이 아직 남아 있다
    dirty: bool,
    /// 이 대화에서 주고받은 글자 수
    used: usize,
}

pub fn connect(name: &str, model: &str, system: &str) -> Result<Box<dyn Brain>> {
    Ok(Box::new(Cli::new(name, model, system)))
}

impl Cli {
    fn new(name: &str, model: &str, system: &str) -> Self {
        Self { name: name.into(), model: model.into(), system: system.into(), proc: None, session: String::new(), turn_id: String::new(), next: 1, last: 0, turns: 0, dirty: false, used: 0 }
    }

    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn start(&mut self) -> Result<()> {
        self.proc = None;
        let (exe, mut args, talk) = recipe(&self.name)?;
        let dir = config::dir().join("work");
        std::fs::create_dir_all(&dir)?;
        let mut arg = |list: &[&str]| args.extend(list.iter().map(|s| s.to_string()));
        match talk {
            Talk::Claude => {
                arg(&["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--include-partial-messages", "--tools", "", "--no-session-persistence", "--strict-mcp-config", "--setting-sources", "", "--effort", "low", "--system-prompt", &self.system]);
                if !self.model.is_empty() {
                    arg(&["--model", &self.model]);
                }
            }
            Talk::Pi | Talk::Omp if !self.model.is_empty() => arg(&["--model", &self.model]),
            Talk::Acp if self.name == "opencode" => {
                // 화면 조작 말고 자기 도구로 파일을 건드리지 못하게
                std::fs::write(dir.join("opencode.json"), r#"{"permission":{"edit":"deny","bash":"deny","webfetch":"deny"}}"#)?;
            }
            _ => {}
        }
        let mut p = Proc::start(&exe, &args, &dir)?;
        let cwd = dir.to_string_lossy().into_owned();
        match talk {
            Talk::Codex => {
                let id = self.id();
                p.ask(id, "initialize", json!({"clientInfo": {"name": "wing", "title": "Wing", "version": env!("CARGO_PKG_VERSION")}}), 20)?;
                p.send(json!({"method": "initialized"}))?;
                let mut q = json!({"cwd": cwd, "approvalPolicy": "never", "sandbox": "read-only", "ephemeral": true, "baseInstructions": self.system});
                if !self.model.is_empty() {
                    q["model"] = json!(self.model);
                }
                let id = self.id();
                self.session = p.ask(id, "thread/start", q, 40)?["thread"]["id"].as_str().context("Codex 대화를 시작하지 못했어요")?.into();
            }
            Talk::Acp => {
                let id = self.id();
                p.ask(id, "initialize", json!({"protocolVersion": 1, "clientCapabilities": {}, "clientInfo": {"name": "wing", "version": env!("CARGO_PKG_VERSION")}}), 30)?;
                let id = self.id();
                let s = p.ask(id, "session/new", json!({"cwd": cwd, "mcpServers": []}), 60)?;
                self.session = s["sessionId"].as_str().context("대화를 시작하지 못했어요. CLI에서 로그인했는지 확인해 주세요.")?.into();
                if !self.model.is_empty() {
                    let (a, b) = (self.id(), self.id());
                    if p.ask(a, "session/set_config_option", json!({"sessionId": self.session, "configId": "model", "value": self.model}), 20).is_err() {
                        p.ask(b, "session/set_model", json!({"sessionId": self.session, "modelId": self.model}), 20).with_context(|| format!("모델 {}을(를) 고르지 못했어요", self.model))?;
                    }
                }
            }
            _ => {}
        }
        self.proc = Some((p, talk));
        self.turns = 0;
        self.used = 0;
        self.dirty = false;
        Ok(())
    }

    fn prompt(&mut self, text: &str, images: &[&Shot]) -> Result<u64> {
        let id = self.id();
        let Some((_, talk)) = self.proc else { bail!("CLI가 꺼져 있어요") };
        let mut text = text.to_string();
        if self.turns == 0 {
            if !matches!(talk, Talk::Claude | Talk::Codex) {
                text = format!("{}\n\nDo not use any tools of your own (files, terminal, search). Answer only with the JSON object described above.\n\n{text}", self.system);
            }
        }
        self.turns += 1;
        let data: Vec<String> = images.iter().map(|s| s.base64()).collect();
        let v = match talk {
            Talk::Claude => {
                let mut parts = vec![];
                for d in data {
                    parts.push(json!({"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": d}}));
                }
                parts.push(json!({"type": "text", "text": text}));
                json!({"type": "user", "message": {"role": "user", "content": parts}})
            }
            Talk::Codex => {
                let mut input = vec![json!({"type": "text", "text": text})];
                for d in data {
                    input.push(json!({"type": "image", "url": format!("data:image/jpeg;base64,{d}")}));
                }
                json!({"id": id, "method": "turn/start", "params": {"threadId": self.session, "input": input, "effort": "low"}})
            }
            Talk::Pi | Talk::Omp => {
                let images: Vec<Value> = data.into_iter().map(|d| json!({"type": "image", "data": d, "mimeType": "image/jpeg"})).collect();
                json!({"id": id.to_string(), "type": "prompt", "message": text, "images": images})
            }
            Talk::Acp => {
                let mut parts = vec![json!({"type": "text", "text": text})];
                for d in data {
                    parts.push(json!({"type": "image", "data": d, "mimeType": "image/jpeg"}));
                }
                json!({"jsonrpc": "2.0", "id": id, "method": "session/prompt", "params": {"sessionId": self.session, "prompt": parts}})
            }
        };
        self.proc.as_mut().unwrap().0.send(v)?;
        Ok(id)
    }

    fn interrupt(&mut self) {
        let id = self.id();
        let Some((p, talk)) = &mut self.proc else { return };
        let _ = p.send(match talk {
            Talk::Claude => json!({"type": "control_request", "request_id": id.to_string(), "request": {"subtype": "interrupt"}}),
            Talk::Codex => json!({"id": id, "method": "turn/interrupt", "params": {"threadId": self.session, "turnId": self.turn_id}}),
            Talk::Pi | Talk::Omp => json!({"type": "abort"}),
            Talk::Acp => json!({"jsonrpc": "2.0", "method": "session/cancel", "params": {"sessionId": self.session}}),
        });
    }

    /// 끊은 차례가 정말 끝날 때까지 흘려보낸다. 안 끝나면 다시 켠다.
    fn drain(&mut self, last: u64) {
        let end = Instant::now() + Duration::from_secs(4);
        while self.dirty && Instant::now() < end {
            let Some((p, talk)) = &mut self.proc else { return };
            match wait(&p.rx) {
                Some(v) => {
                    let _ = p.refuse(&v);
                    if matches!(read(*talk, last, &v), Got::End(_)) {
                        self.dirty = false;
                    }
                }
                None if p.dead() => break,
                None => {}
            }
        }
        if self.dirty {
            self.proc = None;
        }
    }
}

impl Brain for Cli {
    fn fresh(&self) -> bool {
        self.turns == 0
    }

    fn full(&self) -> bool {
        self.turns >= 60 || self.used > 240_000
    }

    fn renew(&mut self) {
        self.proc = None;
        self.turns = 0;
    }

    fn warm(&mut self) -> Result<()> {
        if self.proc.as_mut().is_some_and(|(p, _)| p.dead()) {
            self.proc = None;
        }
        if self.proc.is_none() {
            self.start()?;
        }
        Ok(())
    }

    fn turn(&mut self, text: &str, images: &[&Shot], say: &mut dyn FnMut(&str), cut: &mut dyn FnMut() -> bool) -> Result<()> {
        if self.dirty {
            self.drain(self.last);
        }
        self.warm()?;
        let id = match self.prompt(text, images) {
            Ok(id) => id,
            Err(_) => {
                self.start()?;
                self.prompt(text, images)?
            }
        };
        self.last = id;
        let mut answer = String::new();
        let mut heard = Instant::now();
        let end = loop {
            if cut() {
                self.dirty = true;
                self.interrupt();
                break Ok(());
            }
            let Some((p, talk)) = &mut self.proc else { bail!("CLI가 꺼졌어요") };
            let Some(v) = wait(&p.rx) else {
                if p.dead() {
                    let e = p.died();
                    self.proc = None;
                    break Err(e);
                }
                if heard.elapsed() > Duration::from_secs(150) {
                    self.proc = None;
                    break Err(anyhow!("AI가 오래 답하지 않아서 끊었어요. 다시 말해 주세요."));
                }
                continue;
            };
            heard = Instant::now();
            if v["method"] == "turn/started" {
                self.turn_id = v["params"]["turn"]["id"].as_str().unwrap_or_default().into();
            }
            p.refuse(&v)?;
            match read(*talk, id, &v) {
                Got::Text(t) => {
                    answer.push_str(&t);
                    say(&t);
                }
                Got::End(r) => break r,
                Got::Nothing => {}
            }
        };
        self.used += text.len() + answer.len();
        end
    }
}

/// 다른 AI에게 따로 맡긴 일. 끝나면 결과 글을 돌려준다.
/// 그 프로그램을 한 번 부르고 끝날 때까지 기다린다.
pub fn once(who: &str, args: &[&str]) -> Result<()> {
    let (path, mut all) = find(who).ok_or_else(|| anyhow!("{who}가 설치되어 있지 않아요."))?;
    all.extend(args.iter().map(|a| a.to_string()));
    let o = quiet(&mut Command::new(path)).args(all).env_remove("CLAUDECODE").stdin(Stdio::null()).output()?;
    let said = [o.stdout, o.stderr].concat();
    let said = String::from_utf8_lossy(&said);
    if !o.status.success() && !said.contains("already exists") {
        bail!("{who}: {}", said.trim());
    }
    Ok(())
}

pub fn helper(who: &str, task: &str, dir: &Path, full: bool) -> Result<String> {
    let args: Vec<String> = match who {
        "claude" => ["-p", "--permission-mode", if full { "bypassPermissions" } else { "acceptEdits" }, "--output-format", "text"].map(String::from).to_vec(),
        "codex" => ["exec", "--skip-git-repo-check", "--sandbox", if full { "danger-full-access" } else { "workspace-write" }, "-"].map(String::from).to_vec(),
        _ => bail!("맡길 수 있는 AI는 claude와 codex예요."),
    };
    let (path, mut all) = find(who).ok_or_else(|| anyhow!("{who}가 설치되어 있지 않아요."))?;
    all.extend(args);
    std::fs::create_dir_all(dir)?;
    let mut child = quiet(&mut Command::new(path)).args(all).current_dir(dir).env_remove("CLAUDECODE").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let _job = Job::holding(&child);
    child.stdin.take().unwrap().write_all(task.as_bytes())?;
    let err = child.stderr.take().unwrap();
    let err = std::thread::spawn(move || crate::ai::read_all(err));
    let out = crate::ai::read_all(child.stdout.take().unwrap());
    let ok = child.wait()?.success();
    if !ok {
        bail!("{who}가 실패했어요: {}", err.join().unwrap_or_default().lines().last().unwrap_or("").chars().take(200).collect::<String>());
    }
    let n = out.trim().chars().count();
    Ok(out.trim().chars().skip(n.saturating_sub(1500)).collect())
}

pub fn installed(name: &str) -> bool {
    recipe(name).is_ok_and(|(exe, _, _)| find(&exe).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(windows)]
    fn shims() {
        use crate::sys::unshim;
        let dir = Path::new(r"C:\npm");
        let t = "@ECHO off\r\n\"%dp0%\\node_modules\\@x\\y\\bin\\y.exe\"   %*\r\n)";
        assert_eq!(unshim(t, dir).unwrap().0, Path::new(r"C:\npm\node_modules\@x\y\bin\y.exe"));
        assert_eq!(words(r#""C:\a b\x.exe" --acp  -v"#), [r"C:\a b\x.exe", "--acp", "-v"]);
    }

    /// 실제로 설치된 CLI와 그림을 주고받는다: cargo test live_cli -- --ignored --nocapture
    #[test]
    #[ignore = "내 구독을 쓴다"]
    fn live_cli() {
        let names = std::env::var("CLI").unwrap_or("claude".into());
        let mut img = image::RgbImage::from_pixel(400, 300, image::Rgb([255, 255, 255]));
        for y in 180..220 {
            for x in 250..330 {
                img.put_pixel(x, y, image::Rgb([220, 0, 0]));
            }
        }
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg).encode_image(&img).unwrap();
        let shot = Shot { jpeg, area: crate::screen::Rect { x: 0, y: 0, w: 400, h: 300 }, w: 400, h: 300, thumb: vec![] };
        for name in names.split(',') {
            let mut b = Cli::new(name, &std::env::var("MODEL").unwrap_or_default(), &crate::prompt::full("", &[], false, false));
            let t = Instant::now();
            println!("{name} 켜기 {:?} {:?}", b.warm().map_err(|e| e.to_string()), t.elapsed());
            for ask in ["[USER] 빨간 상자를 눌러줘\n[SCREEN 400x300] A picture is attached.", "[RESULTS] all steps ran\nThe red box is gone."] {
                let t = Instant::now();
                let mut first = None;
                let mut out = String::new();
                let r = b.turn(ask, &[&shot], &mut |s| { first.get_or_insert(t.elapsed()); out.push_str(s) }, &mut || false);
                println!("{name} {r:?} 첫 글자 {first:?} 전체 {:?}\n{out}", t.elapsed());
            }
            let t = Instant::now();
            let mut n = 0;
            let _ = b.turn("[사용자] 1부터 200까지 한 줄에 하나씩 세줘", &[], &mut |_| {}, &mut || { n += 1; t.elapsed().as_secs() > 5 });
            let t = Instant::now();
            let mut out = String::new();
            let r = b.turn("[사용자] 그만하고 '네'라고만 답해", &[], &mut |s| out.push_str(s), &mut || false);
            println!("{name} 끊고 다시: {r:?} {:?} {out}", t.elapsed());
        }
    }
}
