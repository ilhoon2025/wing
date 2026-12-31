//! 마이크와 스피커, 기기의 목소리로 읽어 주기.
use anyhow::{Context, Result, anyhow, bail};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// 스트림은 만든 스레드에서만 다룬다. 버리면 꺼진다.
struct Keep(Sender<()>);

impl Drop for Keep {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

fn hold(make: impl FnOnce() -> Result<cpal::Stream> + Send + 'static) -> Result<Keep> {
    let (stop, stopped) = channel();
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let stream = make().and_then(|s| {
            s.play()?;
            Ok(s)
        });
        let ok = stream.is_ok();
        let _ = tx.send(stream.as_ref().map(|_| ()).map_err(|e| e.to_string()));
        if ok {
            let _ = stopped.recv();
        }
    });
    rx.recv_timeout(Duration::from_secs(5)).context("소리 장치가 답하지 않아요")?.map_err(|e| anyhow!(e))?;
    Ok(Keep(stop))
}

/// 이어지는 조각을 끊김 없이 다른 속도로 바꾼다.
struct Resample {
    step: f64,
    at: f64,
    last: f32,
}

impl Resample {
    fn new(from: u32, to: u32) -> Self {
        Self { step: from as f64 / to as f64, at: 0.0, last: 0.0 }
    }

    fn run(&mut self, input: &[f32]) -> Vec<f32> {
        let mut out = Vec::with_capacity((input.len() as f64 / self.step) as usize + 1);
        // 0번은 앞 조각의 마지막 값
        let get = |i: usize| if i == 0 { self.last } else { input[i - 1] };
        while (self.at as usize) < input.len() {
            let i = self.at as usize;
            let f = (self.at - i as f64) as f32;
            out.push(get(i) * (1.0 - f) + get(i + 1) * f);
            self.at += self.step;
        }
        self.at -= input.len() as f64;
        self.last = input.last().copied().unwrap_or(self.last);
        out
    }
}

pub struct Mic(#[allow(dead_code)] Keep);

impl Mic {
    /// `rate` Hz 모노로 바꿔 약 40ms마다 넘긴다. 두 번째 값은 소리 크기(0~1).
    pub fn open(rate: u32, mut on: impl FnMut(Vec<i16>, f32) + Send + 'static) -> Result<Self> {
        Ok(Self(hold(move || {
            let dev = cpal::default_host().default_input_device().context("마이크가 없어요")?;
            let conf = dev.default_input_config().context("마이크를 열지 못했어요. 시스템 설정에서 마이크를 쓰게 허용했는지 확인해 주세요.")?;
            let (ch, format) = (conf.channels() as usize, conf.sample_format());
            let mut re = Resample::new(conf.sample_rate(), rate);
            let mut buf: Vec<f32> = Vec::new();
            let mut take = move |mono: Vec<f32>| {
                buf.extend(re.run(&mono));
                if buf.len() >= rate as usize / 25 {
                    let level = (buf.iter().map(|s| s * s).sum::<f32>() / buf.len() as f32).sqrt();
                    on(buf.drain(..).map(|s| (s.clamp(-1.0, 1.0) * 32767.0) as i16).collect(), level);
                }
            };
            let fail = |e| eprintln!("마이크: {e}");
            Ok(match format {
                cpal::SampleFormat::F32 => dev.build_input_stream(conf.into(), move |d: &[f32], _: &_| take(d.chunks(ch).map(|c| c.iter().sum::<f32>() / ch as f32).collect()), fail, None)?,
                cpal::SampleFormat::I16 => dev.build_input_stream(conf.into(), move |d: &[i16], _: &_| take(d.chunks(ch).map(|c| c.iter().map(|s| *s as f32 / 32768.0).sum::<f32>() / ch as f32).collect()), fail, None)?,
                f => bail!("지원하지 않는 마이크 형식이에요: {f}"),
            })
        })?))
    }
}

pub struct Speaker {
    _keep: Keep,
    queue: Arc<Mutex<VecDeque<f32>>>,
    re: Resample,
}

impl Speaker {
    /// 24kHz 모노를 받는다.
    pub fn open() -> Result<Self> {
        let dev = cpal::default_host().default_output_device().context("스피커가 없어요")?;
        let conf = dev.default_output_config()?;
        let rate = conf.sample_rate();
        let queue = Arc::new(Mutex::new(VecDeque::new()));
        let q = queue.clone();
        let keep = hold(move || {
            let ch = conf.channels() as usize;
            if conf.sample_format() != cpal::SampleFormat::F32 {
                bail!("지원하지 않는 스피커 형식이에요");
            }
            Ok(dev.build_output_stream(
                conf.into(),
                move |out: &mut [f32], _: &_| {
                    let mut q = q.lock().unwrap();
                    for frame in out.chunks_mut(ch) {
                        frame.fill(q.pop_front().unwrap_or(0.0));
                    }
                },
                |e| eprintln!("스피커: {e}"),
                None,
            )?)
        })?;
        Ok(Self { _keep: keep, queue, re: Resample::new(24000, rate) })
    }

    pub fn play(&mut self, pcm: &[i16]) {
        let f: Vec<f32> = pcm.iter().map(|s| *s as f32 / 32768.0).collect();
        self.queue.lock().unwrap().extend(self.re.run(&f));
    }

    pub fn clear(&self) {
        self.queue.lock().unwrap().clear();
    }

    /// 지금 소리가 나는 중인지 마이크 쪽에서 볼 수 있게.
    pub fn playing(&self) -> impl Fn() -> bool + Send + 'static {
        let q = self.queue.clone();
        move || !q.lock().unwrap().is_empty()
    }
}

pub use crate::sys::speak;

/// 글을 읽어 주는 중이다.
pub static TALKING: AtomicBool = AtomicBool::new(false);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resample_is_seamless() {
        let wave: Vec<f32> = (0..4800).map(|i| (i as f32 * 0.02).sin()).collect();
        let whole = Resample::new(48000, 16000).run(&wave);
        let mut re = Resample::new(48000, 16000);
        let parts: Vec<f32> = wave.chunks(441).flat_map(|c| re.run(c)).collect();
        assert_eq!(whole.len(), 1600);
        assert_eq!(whole.len(), parts.len());
        assert!(whole.iter().zip(&parts).all(|(a, b)| (a - b).abs() < 1e-3));
    }
}

#[cfg(test)]
mod device {
    use super::*;

    #[test]
    #[ignore = "마이크가 필요하다"]
    fn mic_gives_sound() {
        let (tx, rx) = channel();
        let _mic = Mic::open(16000, move |pcm, _| {
            let _ = tx.send(pcm.len());
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(700));
        let n: usize = rx.try_iter().sum();
        assert!((6000..14000).contains(&n), "{n}");
        Speaker::open().unwrap();
    }
}
