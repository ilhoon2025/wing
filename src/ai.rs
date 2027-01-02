//! AI 하나와 이어 가는 대화. 답은 글자가 도착하는 대로 넘겨서, 다 쓰기 전에 조작을 시작할 수 있다.
use crate::config::{self, Connection, Kind};
use crate::screen::Shot;
use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

pub trait Brain: Send {
    /// 한 차례 주고받는다. `cut`이 true가 되면 바로 그만둔다.
    fn turn(&mut self, text: &str, images: &[&Shot], say: &mut dyn FnMut(&str), cut: &mut dyn FnMut() -> bool) -> Result<()>;
    /// 첫 답이 빨리 오도록 미리 켜 둔다.
    fn warm(&mut self) -> Result<()> {
        Ok(())
    }
    /// 다음 말이 이 대화의 첫마디인지. 그러면 지금까지의 일을 함께 알려 준다.
    fn fresh(&self) -> bool;
    /// 대화가 길어져 새로 시작하는 편이 나은지.
    fn full(&self) -> bool;
    fn renew(&mut self);
}

pub fn connect(c: &Connection, system: &str) -> Result<Box<dyn Brain>> {
    Ok(match c.kind {
        Kind::Cli => crate::cli::connect(&c.base, &c.model, system)?,
        Kind::OpenAi | Kind::Anthropic | Kind::Local => Box::new(Http::new(c, system)),
        Kind::GeminiLive | Kind::OpenAiLive => bail!("실시간 연결이에요"),
    })
}

/// 0~1000 좌표로 답하는 모델인지.
pub fn normalized(c: &Connection) -> bool {
    let all = format!("{} {} {}", c.base, c.model, c.name).to_lowercase();
    if all.contains("claude") || all.contains("gpt") {
        return false;
    }
    c.kind == Kind::GeminiLive || ["gemini", "googleapis", "qwen", "agy"].iter().any(|w| all.contains(w))
}

#[cfg(not(target_os = "android"))]
fn tls() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).root_certs(ureq::tls::RootCerts::PlatformVerifier).build()
}

#[cfg(target_os = "android")]
fn tls() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::Rustls).root_certs(ureq::tls::RootCerts::WebPki).build()
}

pub fn agent(seconds: Option<u64>) -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_global(seconds.map(Duration::from_secs))
        .tls_config(tls())
        .build()
        .into()
}

/// 서버가 보낸 오류에서 사람이 읽을 부분만.
pub fn explain(status: u16, body: &str) -> String {
    let v: Value = serde_json::from_str(body).unwrap_or_default();
    let v = if v.is_array() { v[0].clone() } else { v };
    let msg = v["error"]["message"].as_str().or(v["message"].as_str()).or(v["error"].as_str()).unwrap_or(body);
    let msg: String = msg.trim().chars().take(240).collect();
    match status {
        401 | 403 => format!("API 키를 확인해 주세요. {msg}"),
        402 => format!("잔액이 부족해요. {msg}"),
        404 => format!("주소나 모델 이름을 확인해 주세요. {msg}"),
        429 => format!("사용 한도에 걸렸어요. 잠시 뒤 다시 해 주세요. {msg}"),
        500.. => format!("AI 서버 오류 {status}. {msg}"),
        _ => format!("{msg} ({status})"),
    }
}

fn unreachable(base: &str, e: ureq::Error) -> anyhow::Error {
    if base.contains("localhost") || base.contains("127.0.0.1") { anyhow!("내 컴퓨터의 AI 서버가 꺼져 있어요 ({base})") } else { anyhow!("AI 서버에 연결하지 못했어요: {e}") }
}

/// 이 연결에서 쓸 수 있는 모델 목록.
pub fn models(c: &Connection) -> Result<Vec<String>> {
    let base = c.base.trim_end_matches('/');
    let mut req = agent(Some(20)).get(format!("{base}/models"));
    if let Some(k) = Some(&c.id).filter(|i| !i.is_empty()).and_then(|i| config::key(i)) {
        req = if c.kind == Kind::Anthropic { req.header("x-api-key", k).header("anthropic-version", "2023-06-01") } else { req.header("authorization", format!("Bearer {k}")) };
    }
    let mut res = req.call().map_err(|e| unreachable(base, e))?;
    let status = res.status().as_u16();
    let body = res.body_mut().read_to_string()?;
    if status >= 300 {
        bail!(explain(status, &body));
    }
    let v: Value = serde_json::from_str(&body).context("모델 목록을 읽지 못했어요")?;
    let list = v["data"].as_array().or(v["models"].as_array()).or(v.as_array()).cloned().unwrap_or_default();
    let mut out: Vec<String> = list.iter().filter_map(|m| m["id"].as_str().or(m["name"].as_str())).map(|s| s.trim_start_matches("models/").to_string()).collect();
    out.sort();
    Ok(out)
}

struct Http {
    c: Connection,
    system: String,
    /// (사용자인지, 글, 그림들)
    log: Vec<(bool, String, Vec<String>)>,
    local: Option<crate::local::Server>,
}

enum Part {
    Text(String),
    End(Result<()>),
}

impl Http {
    /// 빈 화면을 한 번 읽혀 둔다. 그래픽 준비가 끝나고 안내문도 기억해서 첫 답이 빨라진다.
    fn heat(&mut self) {
        let mut jpeg = Vec::new();
        let blank = image::RgbImage::from_pixel(1280, 720, image::Rgb([240, 240, 240]));
        if image::codecs::jpeg::JpegEncoder::new(&mut jpeg).encode_image(&blank).is_err() {
            return;
        }
        use base64::Engine;
        let old = std::mem::replace(&mut self.log, vec![(true, "[사용자] 준비".into(), vec![base64::engine::general_purpose::STANDARD.encode(jpeg)])]);
        let mut body = self.body();
        self.log = old;
        body["max_tokens"] = json!(1);
        body["stream"] = json!(false);
        if let Some(s) = &self.local {
            let _ = agent(Some(240)).post(format!("{}/chat/completions", s.base)).header("authorization", format!("Bearer {}", s.key)).send_json(&body).map(|mut r| r.body_mut().read_to_string());
        }
    }

    fn new(c: &Connection, system: &str) -> Self {
        Self { c: c.clone(), system: system.into(), log: Vec::new(), local: None }
    }

    fn body(&self) -> Value {
        let claude = self.c.kind == Kind::Anthropic;
        let messages = self.log.iter().map(|(user, text, images)| {
            if !user {
                return json!({"role": "assistant", "content": text});
            }
            let mut parts = Vec::new();
            for data in images {
                parts.push(if claude { json!({"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": data}}) } else { json!({"type": "image_url", "image_url": {"url": format!("data:image/jpeg;base64,{data}")}}) });
            }
            parts.push(json!({"type": "text", "text": text}));
            json!({"role": "user", "content": parts})
        });
        if claude {
            let mut b = json!({"model": self.c.model, "max_tokens": 16000, "stream": true, "system": self.system, "cache_control": {"type": "ephemeral"}, "messages": messages.collect::<Vec<_>>()});
            // 화면 조작은 짧고 자주 답하는 일이라 생각을 줄인다. 4.5 이하는 이 값을 받지 않는다.
            if !["4-5", "4-1", "3-"].iter().any(|old| self.c.model.contains(old)) {
                b["output_config"] = json!({"effort": "low"});
            }
            b
        } else {
            let all: Vec<Value> = std::iter::once(json!({"role": "system", "content": self.system})).chain(messages).collect();
            let mut b = json!({"model": self.c.model, "stream": true, "messages": all});
            if self.local.is_some() {
                // 작은 모델이 같은 말을 끝없이 되풀이하지 않게 길이를 묶는다
                b["temperature"] = json!(0);
                b["max_tokens"] = json!(700);
            }
            b
        }
    }
}

fn stream(c: Connection, key: Option<String>, body: Value, tx: &std::sync::mpsc::Sender<Part>) -> Result<()> {
    let base = c.base.trim_end_matches('/').to_string();
    let claude = c.kind == Kind::Anthropic;
    let mut req = agent(None).post(format!("{base}/{}", if claude { "messages" } else { "chat/completions" }));
    if claude {
        req = req.header("anthropic-version", "2023-06-01");
    }
    if let Some(k) = key {
        req = if claude { req.header("x-api-key", k) } else { req.header("authorization", format!("Bearer {k}")) };
    }
    let mut res = req.send_json(&body).map_err(|e| unreachable(&base, e))?;
    let status = res.status().as_u16();
    if status >= 300 {
        bail!(explain(status, &res.body_mut().read_to_string().unwrap_or_default()));
    }
    let mut any = false;
    let mut raw = String::new();
    for line in BufReader::new(res.body_mut().as_reader()).lines() {
        let line = line.context("답을 받다가 연결이 끊겼어요")?;
        let Some(data) = line.strip_prefix("data:").map(str::trim) else {
            if raw.len() < 1 << 20 && !line.starts_with("event:") && !line.starts_with(':') {
                raw.push_str(&line);
            }
            continue;
        };
        if data == "[DONE]" {
            break;
        }
        let v: Value = serde_json::from_str(data).unwrap_or_default();
        if !v["error"].is_null() {
            bail!(explain(400, data));
        }
        if v["type"] == "message_stop" {
            break;
        }
        if v["delta"]["stop_reason"] == "refusal" || v["choices"][0]["finish_reason"] == "content_filter" {
            bail!("AI가 이 요청을 거절했어요.");
        }
        let text = v["delta"]["text"].as_str().or(v["choices"][0]["delta"]["content"].as_str()).unwrap_or("");
        if !text.is_empty() {
            any = true;
            if tx.send(Part::Text(text.into())).is_err() {
                return Ok(());
            }
        }
    }
    if !any {
        // stream을 무시하고 한 번에 답하는 서버
        let v: Value = serde_json::from_str(&raw).unwrap_or_default();
        let text = v["choices"][0]["message"]["content"].as_str().or(v["content"][0]["text"].as_str()).ok_or_else(|| anyhow!("AI가 빈 답을 보냈어요. 다른 모델로 해 보세요."))?;
        let _ = tx.send(Part::Text(text.into()));
    }
    Ok(())
}

impl Brain for Http {
    fn fresh(&self) -> bool {
        self.log.is_empty()
    }

    fn full(&self) -> bool {
        self.local.is_none() && self.log.iter().map(|l| l.1.len()).sum::<usize>() > 240_000
    }

    fn renew(&mut self) {
        self.log.clear();
    }

    fn warm(&mut self) -> Result<()> {
        if self.c.kind == Kind::Local {
            if !self.local.as_mut().is_some_and(|s| s.alive()) {
                // 옛것이 메모리를 비운 뒤에 새로 켠다
                self.local = None;
                let s = crate::local::Server::start(&self.c.model)?;
                self.c.base = s.base.clone();
                self.local = Some(s);
                self.heat();
            }
            return Ok(());
        }
        if self.c.model.is_empty() {
            self.c.model = models(&self.c)?.into_iter().next().ok_or_else(|| anyhow!("쓸 수 있는 모델이 없어요. 설정에서 모델을 골라 주세요."))?;
        }
        Ok(())
    }

    fn turn(&mut self, text: &str, images: &[&Shot], say: &mut dyn FnMut(&str), cut: &mut dyn FnMut() -> bool) -> Result<()> {
        self.warm()?;
        self.log.push((true, text.into(), images.iter().map(|s| s.base64()).collect()));
        // 옛 화면은 몰아서 버린다. 매번 버리면 앞부분 캐시가 계속 깨진다.
        let with: Vec<usize> = (0..self.log.len()).filter(|&i| !self.log[i].2.is_empty()).collect();
        // 이 PC의 모델은 기억 칸이 작아서 지금 화면만 남긴다
        let (most, keep) = if self.local.is_some() { (1, 1) } else { (6, 2) };
        if with.len() > most {
            for &i in &with[..with.len() - keep] {
                self.log[i].2.clear();
            }
        }
        let most = if self.local.is_some() { 12 } else { 80 };
        if self.log.len() > most {
            self.log.drain(..most / 2);
        }
        let (tx, rx) = channel();
        let (c, body) = (self.c.clone(), self.body());
        let key = match &self.local {
            Some(s) => Some(s.key.clone()),
            None => config::key(&c.id),
        };
        std::thread::spawn(move || {
            let r = stream(c, key, body, &tx);
            let _ = tx.send(Part::End(r));
        });
        let mut answer = String::new();
        let mut last = Instant::now();
        let end = loop {
            if cut() {
                break Ok(());
            }
            match wait(&rx) {
                Some(Part::Text(t)) => {
                    answer.push_str(&t);
                    say(&t);
                    last = Instant::now();
                }
                Some(Part::End(r)) => break r,
                // 이 PC의 모델은 첫 화면을 읽는 데 오래 걸릴 수 있다
                None if last.elapsed() > Duration::from_secs(if self.local.is_some() { 300 } else { 120 }) => break Err(anyhow!("AI가 너무 오래 답하지 않았어요.")),
                None => {}
            }
        };
        if answer.trim().is_empty() {
            // 사용자 말이 두 번 이어지지 않게
            if end.is_err() {
                self.log.pop();
            } else {
                self.log.push((false, "(중단됨)".into(), vec![]));
            }
        } else {
            self.log.push((false, answer, vec![]));
        }
        end
    }
}

pub fn wait<T>(rx: &Receiver<T>) -> Option<T> {
    match rx.recv_timeout(Duration::from_millis(30)) {
        Ok(v) => Some(v),
        Err(RecvTimeoutError::Timeout) => None,
        Err(RecvTimeoutError::Disconnected) => {
            std::thread::sleep(Duration::from_millis(30));
            None
        }
    }
}

pub fn read_all(mut r: impl Read) -> String {
    let mut b = Vec::new();
    let _ = r.read_to_end(&mut b);
    String::from_utf8_lossy(&b).into_owned()
}
