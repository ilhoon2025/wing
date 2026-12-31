//! 안드로이드 앱(자바)과 엔진을 잇는 문.
pub mod none;
pub mod voice;

use crate::agent::{self, Cmd, Mode, Shared, Who};
use crate::config::{Config, Connection, PRESETS};
use crate::voice::{Voice, heard};
use crate::{ai, input, sys};
use jni::JNIEnv;
use jni::objects::{JClass, JObject, JString};
use jni::sys::jstring;
use serde_json::json;
use std::sync::atomic::Ordering::Relaxed;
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

fn give(env: &JNIEnv, s: String) -> jstring {
    env.new_string(s).map(|s| s.into_raw()).unwrap_or(std::ptr::null_mut())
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
    let tx = agent::start(cfg.clone(), view.clone(), Arc::new(|| {
        let _ = sys::call("changed", "");
    }));
    let _ = APP.set(App { tx: Mutex::new(tx), view, cfg: Mutex::new(cfg) });
}

/// 지금 상태를 글로.
#[unsafe(no_mangle)]
extern "system" fn Java_app_usewing_wing_Core_view(env: JNIEnv, _: JClass) -> jstring {
    let Some(a) = APP.get() else { return give(&env, "{}".into()) };
    let (out, memory) = {
        let mut v = hold(&a.view);
        let mode = match v.mode {
            Mode::Idle => "idle",
            Mode::Thinking => "thinking",
            Mode::Acting => "acting",
        };
        let log: Vec<_> = v.log.iter().map(|(w, t)| json!([match w { Who::Me => "me", Who::Ai => "ai", Who::Error => "error" }, t])).collect();
        let marks: Vec<_> = v.marks.iter().map(|m| json!({"shape": format!("{:?}", m.shape), "points": m.points, "radius": m.radius, "text": m.text})).collect();
        (json!({"mode": mode, "doing": v.doing, "log": log, "confirm": v.confirm, "marks": marks, "hearing": v.hearing, "mic": v.mic, "level": v.level, "connecting": v.connecting}), v.memory.take())
    };
    if let Some(m) = memory {
        let mut c = hold(&a.cfg);
        c.memory = m;
        let _ = c.save();
    }
    give(&env, out.to_string())
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_usewing_wing_Core_config(env: JNIEnv, _: JClass) -> jstring {
    let c = APP.get().map(|a| hold(&a.cfg).clone()).unwrap_or_default();
    give(&env, serde_json::to_string(&c).unwrap_or_default())
}

/// 연결할 수 있는 AI. CLI는 휴대폰에 없다.
#[unsafe(no_mangle)]
extern "system" fn Java_app_usewing_wing_Core_presets(env: JNIEnv, _: JClass) -> jstring {
    let all: Vec<_> = PRESETS.iter().filter(|p| p.2 != crate::config::Kind::Cli).map(|p| json!({"name": p.0, "note": p.1, "kind": p.2, "base": p.3, "model": p.4, "id": crate::config::new_id()})).collect();
    give(&env, json!(all).to_string())
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_usewing_wing_Core_setup(mut env: JNIEnv, _: JClass, cfg: JString) {
    let t = text(&mut env, &cfg);
    if let (Some(a), Ok(c)) = (APP.get(), serde_json::from_str::<Config>(&t)) {
        let _ = c.save();
        *hold(&a.cfg) = c.clone();
        send(Cmd::Setup(Box::new(c)));
    }
}

#[unsafe(no_mangle)]
extern "system" fn Java_app_usewing_wing_Core_send(mut env: JNIEnv, _: JClass, op: JString, arg: JString) {
    let (op, arg) = (text(&mut env, &op), text(&mut env, &arg));
    match op.as_str() {
        "say" => send(Cmd::Say(arg)),
        "answer" => send(Cmd::Answer(arg == "1")),
        "mic" => send(Cmd::Mic(arg == "1")),
        "reset" => send(Cmd::Reset),
        "touched" => input::touched(false),
        "stop" => {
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

/// 모델 목록. 오래 걸리므로 화면 스레드에서 부르지 않는다.
#[unsafe(no_mangle)]
extern "system" fn Java_app_usewing_wing_Core_models(mut env: JNIEnv, _: JClass, c: JString) -> jstring {
    let t = text(&mut env, &c);
    let r = serde_json::from_str::<Connection>(&t).map_err(anyhow::Error::from).and_then(|c| ai::models(&c));
    give(&env, match r {
        Ok(l) => json!(l).to_string(),
        Err(e) => format!("!{e:#}"),
    })
}
