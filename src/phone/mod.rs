//! 안드로이드 앱(자바)과 엔진을 잇는 문.
pub mod none;
mod pane;
pub mod voice;

use crate::agent::{self, Cmd, Mode, Shared};
use crate::config::Config;
use crate::voice::{Voice, heard};
use crate::{input, sys};
use jni::JNIEnv;
use jni::objects::{JClass, JObject, JString};
use jni::sys::jboolean;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, OnceLock};

struct App {
    tx: Mutex<Sender<Cmd>>,
    view: Shared,
    cfg: Mutex<Config>,
}

static APP: OnceLock<App> = OnceLock::new();

fn text(env: &mut JNIEnv, s: &JString) -> String {
    env.get_string(s).map(Into::into).unwrap_or_default()
}

fn hold<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn send(c: Cmd) {
    if let Some(a) = APP.get() {
        let _ = hold(&a.tx).send(c);
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_usewing_wing_Core_start(mut env: JNIEnv, _: JClass, host: JObject, context: JObject, dir: JString, locale: JString) {
    if APP.get().is_some() {
        return;
    }
    let (dir, locale) = (text(&mut env, &dir), text(&mut env, &locale));
    if sys::begin(&mut env, &host, dir, locale).is_err() {
        return;
    }
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();
    // 스피커와 마이크 라이브러리가 앱을 찾을 수 있게 알려 준다. 앱이 사는 동안 살아 있어야 해서 놓지 않는다
    if let (Ok(vm), Ok(c)) = (env.get_java_vm(), env.new_global_ref(&context)) {
        // SAFETY: vm은 앱과 함께 살고, context는 잊어서 끝까지 유효하다.
        unsafe { ndk_context::initialize_android_context(vm.get_java_vm_pointer() as _, c.as_obj().as_raw() as _) };
        std::mem::forget(c);
    }
    let cfg = Config::load();
    let view = Shared::default();
    let v = view.clone();
    let tx = agent::start(cfg.clone(), view.clone(), Arc::new(move || {
        // 접어 둔 동안에도 하는 일과 확인, 답은 보여야 한다
        static SEEN: AtomicUsize = AtomicUsize::new(0);
        let (need, memory) = {
            let mut v = hold(&v);
            let n = v.log.len();
            (v.mode != Mode::Idle || v.mic || v.confirm.is_some() || n > SEEN.swap(n, Relaxed), v.memory.take())
        };
        if let (Some(m), Some(a)) = (memory, APP.get()) {
            let mut c = hold(&a.cfg);
            c.memory = m;
            let _ = c.save();
        }
        if need {
            sys::show(false);
        }
        let _ = sys::call("changed", "");
    }));
    let _ = APP.set(App { tx: Mutex::new(tx), view, cfg: Mutex::new(cfg) });
}

/// 지금 상태: 1 일하는 중, 2 화면에 그린 것이 있음.
#[unsafe(no_mangle)]
extern "system" fn Java_app_usewing_wing_Core_state(_: JNIEnv, _: JClass) -> i32 {
    let Some(a) = APP.get() else { return 0 };
    let v = hold(&a.view);
    (v.mode != Mode::Idle) as i32 | ((!v.marks.is_empty()) as i32) << 1
}

/// 접근성 서비스가 켜지고 꺼질 때.
#[unsafe(no_mangle)]
extern "system" fn Java_app_usewing_wing_Core_power(_: JNIEnv, _: JClass, on: jboolean) {
    sys::ON.store(on != 0, Relaxed);
    if on == 0 {
        sys::hide();
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_usewing_wing_Core_send(mut env: JNIEnv, _: JClass, op: JString, arg: JString) {
    let (op, arg) = (text(&mut env, &op), text(&mut env, &arg));
    match op.as_str() {
        "say" => send(Cmd::Say(arg)),
        "answer" => send(Cmd::Answer(arg == "1")),
        "mic" => send(Cmd::Mic(arg == "1")),
        "summon" => crate::app::summon(),
        // 휴대폰에는 Esc가 없어서 화면을 만지면 멈춘다. 허락을 묻는 동안에는 화면을 살펴볼 수 있게 둔다
        "touched" if !input::WORKING.load(Relaxed) || APP.get().is_some_and(|a| hold(&a.view).confirm.is_some()) => {}
        "touched" | "stop" => {
            input::STOP.store(true, Relaxed);
            send(Cmd::Stop);
        }
        "ready" => heard(Voice::Ready),
        "part" => heard(Voice::Part(arg)),
        "heard" => heard(Voice::Done(arg)),
        "level" => heard(Voice::Level(arg.parse().unwrap_or(0.0))),
        "deaf" => heard(Voice::Failed(arg)),
        _ => {}
    }
}
