//! 휴대폰의 받아쓰기는 안드로이드가 한다. 들은 글만 넘겨받는다.
use crate::sys;
use std::sync::Mutex;

pub enum Voice {
    #[allow(dead_code)]
    Status(String),
    Ready,
    Level(f32),
    Part(String),
    Done(String),
    Failed(String),
    #[allow(dead_code)]
    Ended,
}

type Heard = Box<dyn Fn(Voice) + Send>;
static ON: Mutex<Option<Heard>> = Mutex::new(None);

pub struct Listen;

impl Listen {
    pub fn start(lang: String, _playing: impl Fn() -> bool + Send + 'static, on: impl Fn(Voice) + Send + 'static) -> Self {
        *ON.lock().unwrap_or_else(|e| e.into_inner()) = Some(Box::new(on));
        if let Err(e) = sys::call("listen", &lang) {
            heard(Voice::Failed(e.to_string()));
        }
        Self
    }

    pub fn finish(&self) {
        heard(Voice::Ended);
    }
}

impl Drop for Listen {
    fn drop(&mut self) {
        *ON.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let _ = sys::call("unlisten", "");
    }
}

pub fn heard(v: Voice) {
    if let Some(f) = &*ON.lock().unwrap_or_else(|e| e.into_inner()) {
        f(v);
    }
}

pub fn system_lang() -> &'static str {
    let name = sys::locale();
    ["ko", "en", "ja", "zh"].into_iter().find(|l| name.starts_with(l)).unwrap_or("ko")
}
