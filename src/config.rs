//! 설정과 AI 연결 목록. API 키는 파일이 아니라 운영체제의 키 보관함에 둔다.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
pub use crate::sys::{key, set_key};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Kind {
    /// 음성·화면 실시간 (Gemini Live)
    GeminiLive,
    /// 음성·화면 실시간 (OpenAI Realtime)
    OpenAiLive,
    /// `…/v1` 주소를 쓰는 모든 서버
    OpenAi,
    Anthropic,
    /// 설치된 CLI를 내 구독으로 사용
    Cli,
    /// Wing이 이 기기에서 직접 돌리는 모델. model이 파일 자리다.
    Local,
}

impl Kind {
    pub fn live(self) -> bool {
        matches!(self, Kind::GeminiLive | Kind::OpenAiLive)
    }
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
pub struct Connection {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    /// 서버 주소. CLI면 CLI 이름(claude, codex …).
    #[serde(default)]
    pub base: String,
    #[serde(default)]
    pub model: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Speed {
    Careful,
    Balanced,
    Fast,
}

impl Speed {
    /// 동작 하나 뒤에 화면이 바뀌기를 기다리는 시간과 커서 이동 시간(ms).
    pub fn timing(self) -> (u64, u64) {
        match self {
            Speed::Careful => (700, 450),
            Speed::Balanced => (300, 180),
            Speed::Fast => (120, 40),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Ask {
    /// 보내기·삭제·결제처럼 되돌리기 어려운 것만
    Risky,
    /// 클릭과 입력마다
    Always,
    /// 전체 허용: 묻지도 막지도 않는다
    Never,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Theme {
    System,
    Light,
    Dark,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub connections: Vec<Connection>,
    pub active: String,
    pub instructions: String,
    pub memory: Vec<String>,
    pub speed: Speed,
    pub ask: Ask,
    pub theme: Theme,
    /// 실시간 AI의 목소리를 스피커로 낸다
    pub speak: bool,
    /// 받아쓰기 언어. 비면 기기 언어를 따른다.
    pub voice_lang: String,
    /// 받아쓰지 않고 목소리를 그대로 실시간 AI에 보낸다
    pub raw_voice: bool,
    /// 말이 없으면 이 시간(분) 뒤 마이크를 끈다. 0이면 끄지 않는다.
    pub mic_off_min: u32,
    pub hotkey: Hotkey,
    /// 누를 때 사용자의 마우스를 움직이지 않는다
    pub free_mouse: bool,
    /// 말이 끝나기 전에 분명한 일부터 시작한다
    pub early: bool,
    /// 마이크를 꺼도 "헤이 윙"이라고 부르는 말은 듣는다
    pub wake: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub struct Hotkey {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// 가상 키 코드
    pub vk: u16,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            connections: Vec::new(),
            active: String::new(),
            instructions: String::new(),
            memory: Vec::new(),
            speed: Speed::Balanced,
            ask: Ask::Risky,
            theme: Theme::System,
            speak: false,
            voice_lang: String::new(),
            raw_voice: false,
            mic_off_min: 3,
            // Skydive(Ctrl+Shift+Space)와 겹치지 않게
            hotkey: Hotkey { ctrl: true, alt: true, shift: false, vk: 0x20 },
            free_mouse: true,
            early: true,
            wake: false,
        }
    }
}

pub fn dir() -> PathBuf {
    if let Some(d) = std::env::var_os("WING_DIR") {
        return d.into();
    }
    crate::sys::config_dir()
}

impl Config {
    pub fn load() -> Self {
        let file = dir().join("config.json");
        match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_else(|_| {
                // 깨진 파일은 남겨 두고 새로 시작한다
                let _ = std::fs::rename(&file, file.with_extension("broken.json"));
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> anyhow::Result<()> {
        let dir = dir();
        std::fs::create_dir_all(&dir)?;
        let tmp = dir.join("config.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(tmp, dir.join("config.json"))?;
        Ok(())
    }

    pub fn current(&self) -> Option<&Connection> {
        self.connections.iter().find(|c| c.id == self.active).or(self.connections.first())
    }
}

/// 연결 추가 화면의 목록: (이름, 설명, 종류, 주소, 기본 모델)
pub const PRESETS: &[(&str, &str, Kind, &str, &str)] = &[
    ("Claude Code", "내 Claude 구독", Kind::Cli, "claude", "sonnet"),
    ("Codex", "내 ChatGPT 구독", Kind::Cli, "codex", ""),
    ("Antigravity", "내 구글 계정", Kind::Cli, "agy", ""),
    ("Gemini CLI", "내 구글 계정", Kind::Cli, "gemini", ""),
    ("opencode", "opencode에 연결한 AI", Kind::Cli, "opencode", ""),
    ("GitHub Copilot", "내 Copilot 구독", Kind::Cli, "copilot", ""),
    ("Pi", "Pi에 연결한 AI", Kind::Cli, "pi", ""),
    ("Oh My Pi", "omp에 연결한 AI", Kind::Cli, "omp", ""),
    ("Qwen Code", "Qwen 계정", Kind::Cli, "qwen", ""),
    ("Cursor", "내 Cursor 구독", Kind::Cli, "cursor", ""),
    ("Gemini Live", "실시간 음성·화면", Kind::GeminiLive, "wss://generativelanguage.googleapis.com", "gemini-live-1"),
    ("OpenAI Realtime", "실시간 음성·화면", Kind::OpenAiLive, "wss://api.openai.com/v1/realtime", "gpt-realtime-2.1-mini"),
    ("OpenAI API", "API 키", Kind::OpenAi, "https://api.openai.com/v1", ""),
    ("Claude API", "API 키", Kind::Anthropic, "https://api.anthropic.com/v1", "claude-sonnet-5-6"),
    ("Gemini API", "API 키", Kind::OpenAi, "https://generativelanguage.googleapis.com/v1beta/openai", ""),
    ("OpenRouter", "API 키", Kind::OpenAi, "https://openrouter.ai/api/v1", ""),
    ("Groq", "API 키", Kind::OpenAi, "https://api.groq.com/openai/v1", ""),
    ("직접 입력", "…/v1 주소", Kind::OpenAi, "", ""),
    ("다른 CLI", "ACP를 지원하는 명령", Kind::Cli, "", ""),
];

pub fn new_id() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    format!("c{:x}", t.as_micros())
}
