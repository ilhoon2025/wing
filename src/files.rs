//! 파일 찾기와 읽기. 사용자 폴더 밖과 비밀이 든 파일은 먼저 묻는다.
use anyhow::{Context, Result, anyhow, bail};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// "Downloads", "바탕화면", "~/a" 같은 말을 진짜 자리로.
pub fn place(p: &str) -> Result<PathBuf> {
    let p = p.trim().trim_matches('"');
    let home = crate::sys::home();
    let (head, rest) = p.split_once(['/', '\\']).unwrap_or((p, ""));
    let base = match head.to_lowercase().as_str() {
        "desktop" | "바탕화면" | "바탕 화면" => Some("Desktop"),
        "downloads" | "download" | "다운로드" => Some("Downloads"),
        "documents" | "문서" | "내 문서" => Some("Documents"),
        "pictures" | "사진" | "그림" => Some("Pictures"),
        "music" | "음악" => Some("Music"),
        "videos" | "movies" | "동영상" | "비디오" => Some(if cfg!(target_os = "macos") { "Movies" } else { "Videos" }),
        "~" | "" if !p.starts_with(['/', '\\']) => Some(""),
        _ => None,
    };
    let mut at = match base {
        // 원드라이브가 바탕화면과 문서를 옮겨 둔 PC가 많다
        Some(b) => [home.join("OneDrive").join(b), home.join(b)].into_iter().find(|d| !b.is_empty() && d.is_dir()).unwrap_or_else(|| home.join(b)),
        None => PathBuf::from(p),
    };
    if base.is_some() && !rest.is_empty() {
        at.push(rest);
    }
    if !at.is_absolute() {
        at = home.join(at);
    }
    if !at.exists() {
        bail!("{} does not exist", at.display());
    }
    Ok(at)
}

pub fn list(dir: &str, find: &str, by_name: bool) -> Result<String> {
    let at = place(if dir.is_empty() { "Downloads" } else { dir })?;
    let want = find.to_lowercase();
    let mut all: Vec<(u64, String)> = std::fs::read_dir(&at)
        .with_context(|| format!("cannot list {}", at.display()))?
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let m = e.metadata().ok()?;
            let when = m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs();
            (!name.starts_with('.') && name.to_lowercase().contains(&want)).then(|| (when, if m.is_dir() { format!("{name}/") } else { format!("{name} ({} KB)", m.len().div_ceil(1024)) }))
        })
        .collect();
    if by_name { all.sort_by(|a, b| a.1.cmp(&b.1)) } else { all.sort_by_key(|a| std::cmp::Reverse(a.0)) }
    let n = all.len();
    let shown: Vec<String> = all.into_iter().take(40).map(|f| f.1).collect();
    Ok(format!("{} ({n} items{})\n{}", at.display(), if by_name { "" } else { ", newest first" }, shown.join("\n")))
}

pub fn read(p: &str) -> Result<String> {
    use std::io::Read;
    let at = place(p)?;
    let mut raw = Vec::new();
    std::fs::File::open(&at)?.take(64 * 1024).read_to_end(&mut raw)?;
    if raw.contains(&0) {
        return Err(anyhow!("{} is not a text file", at.display()));
    }
    Ok(excerpt(&String::from_utf8_lossy(&raw), "", 6000))
}

/// 비밀이 들어 있을 만한 파일이거나 사용자 폴더 밖인지.
pub fn private(p: &str) -> bool {
    let Ok(at) = place(p) else { return true };
    let s = at.to_string_lossy().replace('\\', "/").to_lowercase();
    let hidden = at.strip_prefix(crate::sys::home()).map(|r| r.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) || r.starts_with("AppData") || r.starts_with("Library"));
    hidden.unwrap_or(true) || ["password", "secret", "credential", "token", "비밀번호", "인증서", ".pem", ".key", ".pfx", ".p12", ".env", "id_rsa", ".kdbx", "wallet"].iter().any(|w| s.contains(w)) || !Path::new(&at).is_file()
}

/// 글에서 필요한 만큼만. `find`가 있으면 그 둘레를 보여 준다.
pub fn excerpt(t: &str, find: &str, max: usize) -> String {
    let lines: Vec<&str> = t.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let want = find.to_lowercase();
    let pick: Vec<&str> = if want.is_empty() {
        lines.clone()
    } else {
        let hit: Vec<usize> = lines.iter().enumerate().filter(|(_, l)| want.split('|').any(|w| l.to_lowercase().contains(w.trim()))).map(|(i, _)| i).collect();
        if hit.is_empty() {
            return format!("\"{find}\" is not in this text ({} lines)", lines.len());
        }
        lines.iter().enumerate().filter(|(i, _)| hit.iter().any(|h| h.abs_diff(*i) <= 3)).map(|(_, l)| *l).collect()
    };
    let all = pick.join("\n");
    let n = all.chars().count();
    if n <= max { all } else { format!("{}\n… ({} more characters)", all.chars().take(max).collect::<String>(), n - max) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn excerpts() {
        let t = (0..50).map(|i| format!("줄 {i}")).collect::<Vec<_>>().join("\n\n");
        let e = excerpt(&t, "줄 20", 1000);
        assert!(e.starts_with("줄 17") && e.ends_with("줄 23"), "{e}");
        assert!(excerpt(&t, "없음", 100).contains("not in this text"));
        assert!(excerpt(&t, "", 20).contains("more characters"));
    }

    #[test]
    fn secrets_are_asked_about() {
        let d = crate::sys::home();
        assert!(private(&d.join(".ssh/id_rsa").to_string_lossy()));
        assert!(private("no such file at all"));
    }
}
