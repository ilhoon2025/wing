//! 이 PC 안에서 도는 받아쓰기 (SenseVoice Small). 목소리는 밖으로 나가지 않는다.
//! 모델은 처음 한 번만 받는다 (약 240MB).
use crate::ai;
use crate::audio::{Mic, TALKING};
use anyhow::{Context, Result, anyhow, bail};
use sha2::{Digest, Sha256};
use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig, OfflineSenseVoiceModelConfig, SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

const RATE: usize = 16000;
/// 목소리 감지기가 한 번에 보는 길이
const WINDOW: usize = 512;
const VAD: &[u8] = include_bytes!("../assets/silero_vad.onnx");
const FROM: &str = "https://huggingface.co/csukuangfj/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-2024-07-17/resolve/2365baeacb507f821a0c8120fcee3d484dba7a07";
/// (이름, 크기, SHA-256)
const FILES: [(&str, u64, &str); 2] = [
    ("tokens.txt", 315_894, "f449eb28dc567533d7fa59be34e2abca8784f771850c78a47fb731a31429a1dc"),
    ("model.int8.onnx", 239_233_841, "c71f0ce00bec95b07744e116345e33d8cbbe08cef896382cf907bf4b51a2cd51"),
];

pub enum Voice {
    /// 준비 상황
    Status(String),
    Ready,
    Level(f32),
    /// 말하는 중인 글
    Part(String),
    Done(String),
    Failed(String),
    /// 남은 말까지 다 적고 그만 듣는다
    Ended,
}

fn dir() -> PathBuf {
    crate::sys::data_dir().join("voice")
}

/// 빠진 파일만 받는다. 받은 것은 해시가 맞아야 쓴다.
fn fetch(dir: &Path, stop: &AtomicBool, on: &dyn Fn(Voice)) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let vad = dir.join("silero_vad.onnx");
    if std::fs::metadata(&vad).map(|m| m.len()).ok() != Some(VAD.len() as u64) {
        std::fs::write(vad, VAD)?;
    }
    for (name, size, hash) in FILES {
        let file = dir.join(name);
        if std::fs::metadata(&file).map(|m| m.len()).ok() == Some(size) {
            continue;
        }
        let mut res = ai::agent(None).get(format!("{FROM}/{name}")).call().context("음성 인식 모델을 받지 못했어요. 인터넷 연결을 확인해 주세요.")?;
        if res.status().as_u16() != 200 {
            bail!("음성 인식 모델을 받지 못했어요 ({}).", res.status());
        }
        let part = file.with_extension("part");
        let mut out = std::fs::File::create(&part)?;
        let mut body = res.body_mut().as_reader();
        let (mut sum, mut got, mut told, mut buf) = (Sha256::new(), 0u64, u64::MAX, vec![0; 1 << 17]);
        loop {
            if stop.load(Relaxed) {
                bail!("멈췄어요");
            }
            let n = body.read(&mut buf).context("모델을 받다가 끊겼어요. 다시 눌러 주세요.")?;
            if n == 0 {
                break;
            }
            sum.update(&buf[..n]);
            out.write_all(&buf[..n]).context("모델을 저장하지 못했어요. 남은 디스크 공간을 확인해 주세요.")?;
            got += n as u64;
            if got * 100 / size != told {
                told = got * 100 / size;
                on(Voice::Status(format!("음성 인식 모델 받는 중 {told}% (처음 한 번만)")));
            }
        }
        drop(out);
        let have: String = sum.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if have != hash {
            let _ = std::fs::remove_file(&part);
            bail!("받은 음성 인식 모델이 온전하지 않아요. 다시 눌러 주세요.");
        }
        std::fs::rename(part, file)?;
    }
    Ok(())
}

fn text(p: PathBuf) -> Option<String> {
    Some(p.to_string_lossy().into_owned())
}

/// 모델이 한국어 조사와 어미를 띄어 쓰는 버릇이 있어 앞말에 붙인다. 홀로 낱말이 되는 일이 거의 없는 것만 다룬다.
fn tidy(text: &str) -> String {
    const TAIL: &[&str] = &["을", "를", "은", "는", "의", "에", "에서", "에게", "한테", "으로", "로", "와", "과", "랑", "면", "면서", "니까", "지만", "는데", "세요", "어요", "아요", "습니다", "줘", "까지", "부터", "처럼"];
    let mut out = String::new();
    for w in text.split_whitespace() {
        let bare = w.trim_end_matches(['.', ',', '?', '!']);
        let korean = out.chars().last().is_some_and(|c| ('가'..='힣').contains(&c));
        if !out.is_empty() && !(korean && TAIL.contains(&bare)) {
            out.push(' ');
        }
        out.push_str(w);
    }
    out
}

struct Ears {
    asr: OfflineRecognizer,
    vad: VoiceActivityDetector,
    rest: Vec<f32>,
    /// 지금 하고 있는 말
    now: Vec<f32>,
    speaking: bool,
    /// 중간 글을 마지막으로 만든 길이
    shown: usize,
}

impl Ears {
    fn new(dir: &Path, lang: &str) -> Result<Self> {
        let mut c = OfflineRecognizerConfig::default();
        c.model_config.sense_voice = OfflineSenseVoiceModelConfig { model: text(dir.join("model.int8.onnx")), language: Some(lang.into()), use_itn: true };
        c.model_config.tokens = text(dir.join("tokens.txt"));
        c.model_config.num_threads = std::thread::available_parallelism().map_or(2, |n| (n.get() / 2).clamp(1, 4)) as i32;
        let v = VadModelConfig {
            silero_vad: SileroVadModelConfig { model: text(dir.join("silero_vad.onnx")), threshold: 0.5, min_silence_duration: 0.5, min_speech_duration: 0.2, window_size: WINDOW as i32, max_speech_duration: 25.0 },
            sample_rate: RATE as i32,
            num_threads: 1,
            ..Default::default()
        };
        let fail = || anyhow!("음성 인식을 켜지 못했어요.");
        Ok(Self { asr: OfflineRecognizer::create(&c).ok_or_else(fail)?, vad: VoiceActivityDetector::create(&v, 40.0).ok_or_else(fail)?, rest: vec![], now: vec![], speaking: false, shown: 0 })
    }

    fn read(&self, samples: &[f32]) -> String {
        let s = self.asr.create_stream();
        s.accept_waveform(RATE as i32, samples);
        self.asr.decode(&s);
        let t = tidy(&s.get_result().map(|r| r.text).unwrap_or_default());
        // 숨소리나 잡음은 문장 부호만 남는다
        if t.chars().any(char::is_alphanumeric) { t } else { String::new() }
    }

    fn hear(&mut self, samples: &[f32], on: &dyn Fn(Voice)) {
        self.rest.extend_from_slice(samples);
        let whole = self.rest.len() / WINDOW * WINDOW;
        let ready: Vec<f32> = self.rest.drain(..whole).collect();
        for w in ready.chunks(WINDOW) {
            self.vad.accept_waveform(w);
            self.now.extend_from_slice(w);
            self.speaking = self.vad.detected();
            if !self.speaking {
                // 말이 시작되기 직전 0.4초는 남겨 첫 글자가 잘리지 않게 한다
                let extra = self.now.len().saturating_sub(RATE * 2 / 5);
                self.now.drain(..extra);
                self.shown = 0;
            }
            self.finish(on);
        }
        if self.speaking && self.now.len() >= self.shown + RATE / 2 {
            self.shown = self.now.len();
            let t = self.read(&self.now);
            if !t.is_empty() {
                on(Voice::Part(t));
            }
        }
    }

    fn finish(&mut self, on: &dyn Fn(Voice)) {
        while let Some(s) = self.vad.front() {
            let t = self.read(s.samples());
            self.vad.pop();
            on(if t.is_empty() { Voice::Part(t) } else { Voice::Done(t) });
        }
    }

    fn forget(&mut self) {
        self.vad.reset();
        self.rest.clear();
        self.now.clear();
        self.shown = 0;
    }
}

/// 켜져 있는 동안 듣는다. 버리면 마이크도 꺼진다.
pub struct Listen(Arc<AtomicBool>, Arc<AtomicBool>);

impl Drop for Listen {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

impl Listen {
    /// `playing`: 실시간 AI의 목소리가 스피커로 나오는 중인지
    pub fn start(lang: String, playing: impl Fn() -> bool + Send + 'static, on: impl Fn(Voice) + Send + 'static) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let end = stop.clone();
        let last = Arc::new(AtomicBool::new(false));
        let finish = last.clone();
        std::thread::spawn(move || {
            if let Err(e) = run(&lang, &end, &finish, &playing, &on)
                && !end.load(Relaxed)
            {
                on(Voice::Failed(format!("{e:#}")));
            }
        });
        Self(stop, last)
    }

    /// 지금까지 한 말만 마저 적고 끝낸다.
    pub fn finish(&self) {
        self.1.store(true, Relaxed);
    }
}

fn run(lang: &str, stop: &AtomicBool, finish: &AtomicBool, playing: &dyn Fn() -> bool, on: &dyn Fn(Voice)) -> Result<()> {
    let dir = dir();
    fetch(&dir, stop, on)?;
    on(Voice::Status("음성 인식 준비 중".into()));
    let (tx, rx) = channel();
    let _mic = Mic::open(RATE as u32, move |pcm, level| {
        let _ = tx.send((pcm, level));
    })?;
    // 준비하는 동안 한 말도 놓치지 않게 마이크부터 켰다
    let mut ears = Ears::new(&dir, lang)?;
    on(Voice::Ready);
    let mut n = 0u32;
    while !stop.load(Relaxed) {
        let (pcm, level) = match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(v) => v,
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => bail!("마이크 연결이 끊겼어요."),
        };
        n += 1;
        if n.is_multiple_of(3) {
            on(Voice::Level(level));
        }
        // 스피커로 나온 AI 목소리를 사용자의 말로 듣지 않는다
        if TALKING.load(Relaxed) || (level < 0.06 && playing()) {
            ears.forget();
            continue;
        }
        let f: Vec<f32> = pcm.iter().map(|s| *s as f32 / 32768.0).collect();
        ears.hear(&f, on);
        if finish.load(Relaxed) {
            let rest: Vec<f32> = rx.try_iter().flat_map(|(pcm, _)| pcm).map(|s| s as f32 / 32768.0).collect();
            ears.hear(&rest, on);
            // 조용해져야 말이 끝난 것으로 안다
            ears.hear(&vec![0.0; RATE], on);
            on(Voice::Ended);
            break;
        }
    }
    Ok(())
}

/// 기기 언어에 맞춘 기본 언어.
pub fn system_lang() -> &'static str {
    let name = crate::sys::locale();
    ["ko", "en", "ja", "zh"].into_iter().find(|l| name.starts_with(l)).unwrap_or("auto")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::time::Instant;

    #[test]
    fn spacing() {
        assert_eq!(tidy(" 생각 을 하 면서 살 면 편할 거야."), "생각을 하면서 살면 편할 거야.");
        assert_eq!(tidy("크롬 열어 줘."), "크롬 열어줘.");
        assert_eq!(tidy("open the 로 file"), "open the 로 file");
    }

    /// VOICE_WAV 폴더의 녹음을 마이크처럼 조금씩 흘려 넣는다.
    #[test]
    #[ignore = "모델과 녹음이 필요하다"]
    fn hears_recordings() {
        let t = Instant::now();
        fetch(&dir(), &AtomicBool::new(false), &|_| {}).unwrap();
        for lang in ["ko", "en"] {
            let mut ears = Ears::new(&dir(), lang).unwrap();
            println!("{lang} 켜기 {:?}", t.elapsed());
            let wav = sherpa_onnx::Wave::read(&format!("{}/{lang}.wav", std::env::var("VOICE_WAV").unwrap())).unwrap();
            assert_eq!(wav.sample_rate(), RATE as i32);
            let mut sound = vec![0.0; RATE / 2];
            sound.extend_from_slice(wav.samples());
            sound.extend(vec![0.0; RATE]);
            let done = RefCell::new(Vec::new());
            let (t, mut worst) = (Instant::now(), Duration::ZERO);
            for c in sound.chunks(640) {
                let one = Instant::now();
                ears.hear(c, &|v| match v {
                    Voice::Part(p) => println!("  … {p}"),
                    Voice::Done(d) => done.borrow_mut().push(d),
                    _ => {}
                });
                worst = worst.max(one.elapsed());
            }
            println!("{lang} 소리 {:.1}초를 {:?}에 처리, 가장 긴 멈춤 {worst:?}\n  => {:?}", sound.len() as f32 / RATE as f32, t.elapsed(), done.borrow());
            assert!(!done.borrow().is_empty());
        }
        println!("기본 언어 {}", system_lang());
    }
}
