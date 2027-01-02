//! 실시간 음성·화면 연결 (Gemini Live, OpenAI Realtime). 소켓 하나를 전용 스레드가 맡는다.
use crate::ai::explain;
use crate::config::{self, Connection, Kind};
use anyhow::{Context, Result, anyhow, bail};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use serde_json::{Value, json};
use std::io::ErrorKind;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::Duration;
use tungstenite::{ClientRequestBuilder, Error, Message, WebSocket, stream::MaybeTlsStream};

pub enum In {
    Audio(Vec<i16>),
    Frame(String),
    Text(String),
    Result(String, String),
    Cancel,
}

pub enum Out {
    Ready,
    Say(String),
    Heard(String),
    Audio(Vec<i16>),
    /// 사용자가 끼어들었다
    Interrupted,
    Call(String, String),
    TurnEnd,
    Closed(Option<String>),
}

pub struct Link {
    tx: Sender<In>,
    /// 마이크 입력에 맞는 속도
    pub rate: u32,
}

impl Link {
    pub fn open(c: &Connection, system: &str, speak: bool, on: impl Fn(Out) + Send + 'static) -> Result<Self> {
        let key = config::key(&c.id).ok_or_else(|| anyhow!("설정에서 {} API 키를 넣어 주세요.", c.name))?;
        let (tx, rx) = channel();
        let gemini = c.kind == Kind::GeminiLive;
        let (c, system) = (c.clone(), system.to_string());
        std::thread::spawn(move || {
            let r = run(&c, &key, &system, speak, &rx, &on);
            // 주소에 키가 들어가므로 오류 글에서 지운다
            on(Out::Closed(r.err().map(|e| e.to_string().replace(&key, "…"))));
        });
        Ok(Self { tx, rate: if gemini { 16000 } else { 24000 } })
    }

    pub fn send(&self, m: In) {
        let _ = self.tx.send(m);
    }

    pub fn sender(&self) -> Sender<In> {
        self.tx.clone()
    }
}

const TOOL: &str = "Operate the screen. commands is one JSON object with steps, as described in the instructions. Returns the new screen.";

pub fn hello(c: &Connection, system: &str, speak: bool) -> Value {
    let params = json!({"type": "object", "properties": {"commands": {"type": "string", "description": "for example {\"steps\":[{\"tool\":\"click\",\"args\":{\"id\":\"e5\"}}]}"}}, "required": ["commands"]});
    if c.kind == Kind::GeminiLive {
        json!({"setup": {
            "model": format!("models/{}", c.model.trim_start_matches("models/")),
            "generationConfig": {"responseModalities": ["AUDIO"]},
            "inputAudioTranscription": {}, "outputAudioTranscription": {},
            "systemInstruction": {"parts": [{"text": system}]},
            "contextWindowCompression": {"slidingWindow": {}},
            "tools": [{"functionDeclarations": [{"name": "act", "description": TOOL, "parameters": params}]}],
        }})
    } else {
        json!({"type": "session.update", "session": {
            "type": "realtime", "instructions": system,
            "output_modalities": [if speak { "audio" } else { "text" }],
            "audio": {
                "input": {"format": {"type": "audio/pcm", "rate": 24000}, "turn_detection": {"type": "semantic_vad"}, "transcription": {"model": "gpt-4o-mini-transcribe"}},
                "output": {"format": {"type": "audio/pcm", "rate": 24000}, "voice": "marin"},
            },
            "tools": [{"type": "function", "name": "act", "description": TOOL, "parameters": params}],
        }})
    }
}

pub fn pack(gemini: bool, m: &In) -> Vec<Value> {
    let pcm = |a: &[i16]| B64.encode(a.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>());
    match (gemini, m) {
        (true, In::Audio(a)) => vec![json!({"realtimeInput": {"audio": {"data": pcm(a), "mimeType": "audio/pcm;rate=16000"}}})],
        (true, In::Frame(d)) => vec![json!({"realtimeInput": {"video": {"data": d, "mimeType": "image/jpeg"}}})],
        (true, In::Text(t)) => vec![json!({"realtimeInput": {"text": t}})],
        (true, In::Result(id, t)) => vec![json!({"toolResponse": {"functionResponses": [{"id": id, "name": "act", "response": {"result": t}}]}})],
        (true, In::Cancel) => vec![],
        (false, In::Audio(a)) => vec![json!({"type": "input_audio_buffer.append", "audio": pcm(a)})],
        (false, In::Frame(d)) => vec![json!({"type": "conversation.item.create", "item": {"type": "message", "role": "user", "content": [{"type": "input_image", "image_url": format!("data:image/jpeg;base64,{d}")}]}})],
        (false, In::Text(t)) => vec![json!({"type": "conversation.item.create", "item": {"type": "message", "role": "user", "content": [{"type": "input_text", "text": t}]}}), json!({"type": "response.create"})],
        (false, In::Result(id, t)) => vec![json!({"type": "conversation.item.create", "item": {"type": "function_call_output", "call_id": id, "output": t}}), json!({"type": "response.create"})],
        (false, In::Cancel) => vec![json!({"type": "response.cancel"})],
    }
}

fn unpcm(s: &str) -> Vec<i16> {
    B64.decode(s).unwrap_or_default().as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b)).collect()
}

pub fn unpack(gemini: bool, v: &Value, on: &dyn Fn(Out)) -> Result<()> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    if gemini {
        if v.get("setupComplete").is_some() {
            on(Out::Ready);
        }
        let s = &v["serverContent"];
        for p in s["modelTurn"]["parts"].as_array().into_iter().flatten() {
            if let Some(d) = p["inlineData"]["data"].as_str() {
                on(Out::Audio(unpcm(d)));
            }
        }
        if let Some(t) = s["inputTranscription"]["text"].as_str() {
            on(Out::Heard(t.into()));
        }
        if let Some(t) = s["outputTranscription"]["text"].as_str() {
            on(Out::Say(t.into()));
        }
        if s["interrupted"] == true || v.get("toolCallCancellation").is_some() {
            on(Out::Interrupted);
        }
        for c in v["toolCall"]["functionCalls"].as_array().into_iter().flatten() {
            on(Out::Call(text(&c["id"]), text(&c["args"]["commands"])));
        }
        if s["turnComplete"] == true {
            on(Out::TurnEnd);
        }
        return Ok(());
    }
    match v["type"].as_str().unwrap_or_default() {
        "session.updated" => on(Out::Ready),
        "response.output_audio.delta" => on(Out::Audio(unpcm(v["delta"].as_str().unwrap_or_default()))),
        "response.output_audio_transcript.delta" | "response.output_text.delta" => on(Out::Say(text(&v["delta"]))),
        "conversation.item.input_audio_transcription.completed" => on(Out::Heard(text(&v["transcript"]))),
        "input_audio_buffer.speech_started" => on(Out::Interrupted),
        "response.function_call_arguments.done" => {
            let args: Value = serde_json::from_str(v["arguments"].as_str().unwrap_or_default()).unwrap_or_default();
            on(Out::Call(text(&v["call_id"]), text(&args["commands"])));
        }
        "response.done" if v["response"]["status"] == "failed" => bail!("{}", explain(400, &v["response"]["status_details"].to_string())),
        "response.done" => on(Out::TurnEnd),
        // 이미 끝난 답을 취소하려 한 것은 오류가 아니다
        "error" if v["error"]["code"] != "response_cancel_not_active" => bail!("{}", explain(400, &v.to_string())),
        _ => {}
    }
    Ok(())
}

fn block(ws: &WebSocket<MaybeTlsStream<std::net::TcpStream>>, off: bool) -> std::io::Result<()> {
    match ws.get_ref() {
        MaybeTlsStream::Plain(s) => s.set_nonblocking(off),
        #[cfg(not(target_os = "android"))]
        MaybeTlsStream::NativeTls(s) => s.get_ref().set_nonblocking(off),
        #[cfg(target_os = "android")]
        MaybeTlsStream::Rustls(s) => s.get_ref().set_nonblocking(off),
        _ => Ok(()),
    }
}

fn run(c: &Connection, key: &str, system: &str, speak: bool, rx: &Receiver<In>, on: &dyn Fn(Out)) -> Result<()> {
    let gemini = c.kind == Kind::GeminiLive;
    let base = c.base.trim_end_matches('/');
    let req = if gemini {
        ClientRequestBuilder::new(format!("{base}/ws/google.ai.generativelanguage.v1beta.GenerativeService.BidiGenerateContent?key={key}").parse()?)
    } else {
        ClientRequestBuilder::new(format!("{base}?model={}", c.model).parse()?).with_header("Authorization", format!("Bearer {key}"))
    };
    let (mut ws, _) = tungstenite::connect(req).map_err(|e| match e {
        Error::Http(r) => anyhow!(explain(r.status().as_u16(), &r.body().as_ref().map(|b| String::from_utf8_lossy(b).into_owned()).unwrap_or_default())),
        e => anyhow!("실시간 AI에 연결하지 못했어요: {e}"),
    })?;
    ws.send(Message::text(hello(c, system, speak).to_string()))?;
    block(&ws, true).context("소켓 설정")?;
    let mut ready = false;
    loop {
        // 준비되기 전에 온 것은 채널에 그대로 둔다
        loop {
            if !ready {
                break;
            }
            match rx.try_recv() {
                Ok(m) => {
                    for v in pack(gemini, &m) {
                        pass(ws.write(Message::text(v.to_string())))?;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    let _ = block(&ws, false);
                    let _ = ws.close(None);
                    return Ok(());
                }
            }
        }
        pass(ws.flush())?;
        let data = match ws.read() {
            Ok(Message::Text(t)) => t.to_string(),
            Ok(Message::Binary(b)) => String::from_utf8_lossy(&b).into_owned(),
            Ok(Message::Close(f)) => {
                let why = f.map(|f| f.reason.to_string()).unwrap_or_default();
                if why.is_empty() {
                    return Ok(());
                }
                bail!("연결이 끝났어요: {why}");
            }
            Ok(_) => continue,
            Err(Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
            Err(Error::ConnectionClosed | Error::AlreadyClosed) => return Ok(()),
            Err(e) => bail!("연결이 끊겼어요: {e}"),
        };
        let v: Value = serde_json::from_str(&data).unwrap_or_default();
        unpack(gemini, &v, &|o| on(o))?;
        ready |= v.get("setupComplete").is_some() || v["type"] == "session.updated";
    }
}

fn pass(r: tungstenite::Result<()>) -> Result<()> {
    match r {
        Err(Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => Ok(()),
        r => Ok(r?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// 흉내 서버와 실제 소켓으로 주고받는다.
    #[test]
    fn talks_to_both_servers() {
        for kind in [Kind::GeminiLive, Kind::OpenAiLive] {
            let gemini = kind == Kind::GeminiLive;
            let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let c = Connection { id: format!("test-live-{gemini}"), name: "시험".into(), kind, base: format!("ws://{}/v1/realtime", server.local_addr().unwrap()), model: "m".into() };
            config::set_key(&c.id, "k-123").unwrap();
            let serve = std::thread::spawn(move || {
                let mut ws = tungstenite::accept(server.accept().unwrap().0).unwrap();
                let mut next = || loop {
                    if let Message::Text(t) = ws.read().unwrap() {
                        return (serde_json::from_str::<Value>(&t).unwrap(), &mut ws as *mut WebSocket<std::net::TcpStream>);
                    }
                };
                // SAFETY: 이 스레드에서만, next가 돌고 있지 않을 때만 쓴다.
                let put = |ws: *mut WebSocket<std::net::TcpStream>, v: Value| unsafe { (*ws).send(Message::text(v.to_string())).unwrap() };
                let (hello, ws) = next();
                assert!(hello.to_string().contains("\"act\""));
                put(ws, if gemini { json!({"setupComplete": {}}) } else { json!({"type": "session.updated"}) });
                let (first, ws) = next();
                assert!(first.to_string().contains("image/jpeg"));
                put(ws, if gemini { json!({"toolCall": {"functionCalls": [{"id": "7", "name": "act", "args": {"commands": "> look"}}]}}) } else { json!({"type": "response.function_call_arguments.done", "call_id": "7", "arguments": "{\"commands\":\"> look\"}"}) });
                let (answer, ws) = next();
                assert!(answer.to_string().contains("다 됨") && answer.to_string().contains("\"7\""));
                put(ws, if gemini { json!({"serverContent": {"modelTurn": {"parts": [{"inlineData": {"data": "AQACAA=="}}]}, "outputTranscription": {"text": "네"}, "turnComplete": true}}) } else { json!({"type": "response.output_text.delta", "delta": "네"}) });
                std::thread::sleep(Duration::from_millis(100));
            });
            let (tx, rx) = channel();
            let tx = Mutex::new(tx);
            let link = Link::open(&c, "규칙", false, move |o| {
                let _ = tx.lock().unwrap().send(o);
            })
            .unwrap();
            link.send(In::Frame("AAAA".into()));
            let mut said = String::new();
            while let Ok(o) = rx.recv_timeout(Duration::from_secs(5)) {
                match o {
                    Out::Call(id, commands) => {
                        assert_eq!(commands, "> look");
                        link.send(In::Result(id, "다 됨".into()));
                    }
                    Out::Audio(a) => assert_eq!(a, [1, 2]),
                    Out::Say(t) => {
                        said = t;
                        break;
                    }
                    Out::Closed(e) => panic!("{e:?}"),
                    _ => {}
                }
            }
            config::set_key(&c.id, "").unwrap();
            assert_eq!(said, "네");
            serve.join().unwrap();
        }
    }
}
