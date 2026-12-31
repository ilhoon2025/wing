//! 리눅스와 맥이 함께 쓰는 것.
use crate::audio::TALKING;
use anyhow::{Result, bail};
use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::Ordering::Relaxed;

pub fn home() -> PathBuf {
    std::env::var_os("HOME").unwrap_or_default().into()
}

/// 자식까지 한 묶음으로 만들어 나중에 함께 끈다.
pub fn quiet(c: &mut Command) -> &mut Command {
    c.process_group(0)
}

/// 우리가 꺼지면 CLI와 그 자식까지 함께 꺼지게 한다.
pub struct Job(i32);

impl Job {
    pub fn holding(child: &Child) -> Option<Self> {
        i32::try_from(child.id()).ok().filter(|p| *p > 1).map(Self)
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: quiet()로 만든 묶음에만 보낸다. 묶음이 아니면 아무 일도 없다.
        unsafe { libc::killpg(self.0, libc::SIGKILL) };
    }
}

#[allow(clippy::unnecessary_cast)] // 맥과 리눅스의 자료형이 다르다
pub fn free(at: &Path) -> Result<u64> {
    let path = std::ffi::CString::new(at.as_os_str().as_encoded_bytes())?;
    // SAFETY: 0으로 채운 구조체를 시스템이 채운다.
    unsafe {
        let mut s: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(path.as_ptr(), &mut s) != 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(s.f_bavail as u64 * s.f_frsize as u64)
    }
}

/// 묶음 안의 맨 위 폴더 하나는 벗긴다.
pub fn unpack(file: &Path, to: &Path) -> Result<()> {
    if !Command::new("tar").arg("-xzf").arg(file).arg("--strip-components=1").arg("-C").arg(to).status()?.success() {
        bail!("tar");
    }
    Ok(())
}

/// 실행 파일을 찾는다. 앱으로 켜면 PATH가 짧아서 흔한 자리도 함께 본다.
pub fn find(name: &str) -> Option<(PathBuf, Vec<String>)> {
    use std::os::unix::fs::PermissionsExt;
    let given = Path::new(name);
    let home = home();
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    dirs.extend([".local/bin", ".bun/bin", ".npm-global/bin", ".cargo/bin", ".opencode/bin", ".volta/bin"].map(|d| home.join(d)));
    dirs.extend(["/usr/local/bin", "/opt/homebrew/bin", "/snap/bin"].map(PathBuf::from));
    let nvm = std::fs::read_dir(home.join(".nvm/versions/node")).into_iter().flatten().flatten();
    dirs.extend(nvm.map(|d| d.path().join("bin")));
    if given.is_absolute() {
        dirs = vec![given.parent()?.into()];
    }
    let file = given.file_name()?;
    let found = dirs.into_iter().map(|d| d.join(file)).find(|p| std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0))?;
    // node로 도는 CLI는 PATH에서 node를 찾는다
    if let Some(dir) = found.parent() {
        let old = std::env::var_os("PATH").unwrap_or_default();
        if !std::env::split_paths(&old).any(|p| p == dir) && !given.is_absolute() {
            return Some(("/usr/bin/env".into(), vec![format!("PATH={}:{}", dir.display(), old.to_string_lossy()), found.to_string_lossy().into_owned()]));
        }
    }
    Some((found, vec![]))
}

/// 읽는 동안은 받아쓰기가 자기 목소리를 듣지 않게 한다.
pub fn say_with(cmd: Option<Command>) {
    static NOW: Mutex<Option<Job>> = Mutex::new(None);
    let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
    *now = None;
    TALKING.store(false, Relaxed);
    let Some(mut cmd) = cmd else { return };
    let Ok(mut child) = quiet(&mut cmd).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else { return };
    let id = child.id() as i32;
    *now = Job::holding(&child);
    TALKING.store(true, Relaxed);
    std::thread::spawn(move || {
        let _ = child.wait();
        let mut now = NOW.lock().unwrap_or_else(|e| e.into_inner());
        if now.as_ref().is_some_and(|j| j.0 == id) {
            std::mem::forget(now.take());
            TALKING.store(false, Relaxed);
        }
    });
}

/// 이미 켜져 있으면 그쪽을 부르고 true.
pub fn single() -> bool {
    let dir = super::config_dir();
    let _ = std::fs::create_dir_all(&dir);
    let at = dir.join("wing.sock");
    if let Ok(mut s) = UnixStream::connect(&at) {
        let _ = s.write_all(b"show");
        return true;
    }
    let _ = std::fs::remove_file(&at);
    if let Ok(l) = UnixListener::bind(&at) {
        std::thread::spawn(move || {
            for mut s in l.incoming().flatten() {
                let _ = s.read(&mut [0; 8]);
                super::show(true);
            }
        });
    }
    false
}

/// 이름이 얼마나 비슷한지. 작을수록 가깝다.
pub fn close(have: &str, want: &str) -> Option<usize> {
    let plain = |s: &str| s.to_lowercase().replace([' ', '-', '_'], "");
    let (have, want) = (plain(have), plain(want));
    if want.is_empty() {
        None
    } else if have == want {
        Some(0)
    } else if have.starts_with(&want) {
        Some(have.len())
    } else {
        have.contains(&want).then(|| 100 + have.len())
    }
}

/// 자판의 글자 자리 (미국 배열): 가상 키와 shift.
pub fn on_board(c: char) -> Option<Vec<u16>> {
    let (vk, shift) = match c {
        'a'..='z' | '0'..='9' => (c.to_ascii_uppercase() as u16, false),
        'A'..='Z' => (c as u16, true),
        ' ' => (0x20, false),
        _ => {
            const PLAIN: &str = "=-,./;`[\\]'";
            const SHIFT: &str = "+_<>?:~{|}\"";
            const VK: [u16; 11] = [0xBB, 0xBD, 0xBC, 0xBE, 0xBF, 0xBA, 0xC0, 0xDB, 0xDC, 0xDD, 0xDE];
            if let Some(i) = PLAIN.find(c) {
                (VK[i], false)
            } else if let Some(i) = SHIFT.find(c) {
                (VK[i], true)
            } else {
                (b'0' as u16 + ")!@#$%^&*(".find(c)? as u16, true)
            }
        }
    };
    Some(if shift { vec![0x10, vk] } else { vec![vk] })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn board() {
        assert_eq!(on_board('?'), Some(vec![0x10, 0xBF]));
        assert_eq!(on_board('@'), Some(vec![0x10, 0x32]));
        assert_eq!(on_board('Q'), Some(vec![0x10, 0x51]));
        assert_eq!(on_board('한'), None);
    }

    #[test]
    fn names() {
        assert_eq!(close("Text Editor", "text-editor"), Some(0));
        assert!(close("Firefox Web Browser", "firefox") < close("My Firefox", "firefox"));
        assert_eq!(close("Files", "gimp"), None);
    }

    #[test]
    fn group() {
        let mut c = Command::new("sh");
        let mut child = quiet(&mut c).args(["-c", "sleep 30 & sleep 30"]).spawn().unwrap();
        drop(Job::holding(&child));
        assert!(!child.wait().unwrap().success());
    }
}

/// 유리 뒤의 화면이 바뀌었는지 본다. 한동안 그대로면 천천히 본다.
#[derive(Default)]
pub struct Still {
    old: Vec<u8>,
    same: u32,
}

impl Still {
    pub fn wait(&self, moved: bool) {
        std::thread::sleep(std::time::Duration::from_millis(match self.same {
            _ if moved => 4,
            0..40 => 24,
            _ => 90,
        }));
    }

    pub fn changed(&mut self, px: Vec<u8>, moved: bool) -> Option<Vec<u8>> {
        if !moved && px == self.old {
            self.same += 1;
            return None;
        }
        self.same = 0;
        self.old.clone_from(&px);
        Some(px)
    }
}
