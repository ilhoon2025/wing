//! 새 버전 확인과 받기. 받은 파일은 GitHub가 알려 준 SHA-256과 같을 때만 쓴다.
use crate::{ai, sys};
use anyhow::{Context as _, Result, bail};
use sha2::{Digest, Sha256};

const LATEST: &str = "https://api.github.com/repos/ilhoon2025/wing/releases/latest";
pub const PAGE: &str = "https://github.com/ilhoon2025/wing/releases/latest";

#[derive(Clone)]
pub struct New {
    pub version: String,
    url: String,
    hash: String,
}

fn number(v: &str) -> Vec<u32> {
    v.trim_start_matches('v').split('.').map(|n| n.parse().unwrap_or(0)).collect()
}

/// 지금 것보다 새 버전이 있으면 알려 준다.
pub fn check() -> Result<Option<New>> {
    let mut r = ai::agent(Some(15)).get(LATEST).header("user-agent", "Wing").call().context("새 버전을 확인하지 못했어요.")?;
    if r.status().as_u16() != 200 {
        bail!("새 버전을 확인하지 못했어요 ({}).", r.status());
    }
    let v: serde_json::Value = r.body_mut().read_json()?;
    let tag = v["tag_name"].as_str().unwrap_or_default();
    if number(tag) <= number(env!("CARGO_PKG_VERSION")) {
        return Ok(None);
    }
    let mine = v["assets"].as_array().into_iter().flatten().find(|a| a["name"] == "Wing-windows-x64.exe").cloned().unwrap_or_default();
    Ok(Some(New { version: tag.trim_start_matches('v').into(), url: mine["browser_download_url"].as_str().unwrap_or_default().into(), hash: mine["digest"].as_str().unwrap_or_default().trim_start_matches("sha256:").into() }))
}

/// 윈도우는 바로 바꾸고, 다른 곳은 받는 곳을 연다.
pub fn install(new: &New) -> Result<String> {
    if !cfg!(windows) || new.hash.len() != 64 || !new.url.starts_with("https://github.com/ilhoon2025/wing/") {
        sys::shell(PAGE)?;
        return Ok("받는 곳을 열었어요.".into());
    }
    let mut r = ai::agent(None).get(&new.url).header("user-agent", "Wing").call().context("새 버전을 받지 못했어요.")?;
    let data = r.body_mut().with_config().limit(500 << 20).read_to_vec().context("받다가 끊겼어요.")?;
    let have: String = Sha256::digest(&data).iter().map(|b| format!("{b:02x}")).collect();
    if have != new.hash {
        bail!("받은 파일이 온전하지 않아서 쓰지 않았어요.");
    }
    let me = std::env::current_exe()?;
    let (next, old) = (me.with_extension("new"), me.with_extension("old"));
    std::fs::write(&next, data).context("Wing이 있는 폴더에 쓸 수 없어요.")?;
    let _ = std::fs::remove_file(&old);
    // 켜져 있는 파일은 지울 수 없지만 이름은 바꿀 수 있다
    std::fs::rename(&me, &old)?;
    if let Err(e) = std::fs::rename(&next, &me) {
        std::fs::rename(&old, &me)?;
        return Err(e.into());
    }
    Ok(format!("{} 버전으로 바꿨어요. Wing을 껐다 켜면 적용돼요.", new.version))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(number("v0.10.0") > number("0.9.9"));
        assert!(number("v0.1.0") <= number("0.1.0"));
    }
}
