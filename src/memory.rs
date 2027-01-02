//! 기억. 사용자가 열어 볼 수 있는 글 파일로 이 기기에만 둔다.
use crate::config;
use anyhow::{Result, bail};
use std::collections::HashMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

fn dir() -> PathBuf {
    config::dir().join("memory")
}

fn lock() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

/// 파일 이름으로 쓸 수 있게: 글자와 숫자만
fn slug(key: &str) -> String {
    let s: String = key.trim().to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).take(40).collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() { "general".into() } else { s }
}

/// 비밀번호나 카드 번호처럼 적어 두면 안 되는 것.
pub fn secret(t: &str) -> bool {
    let low = t.to_lowercase();
    let digits = t.split(|c: char| !(c.is_ascii_digit() || c == '-' || c == ' ')).any(|p| p.chars().filter(char::is_ascii_digit).count() >= 13);
    let key = t.split_whitespace().any(|w| w.len() > 30 && w.chars().any(|c| c.is_ascii_digit()) && w.chars().any(|c| c.is_ascii_alphabetic()) && !w.contains('/') && w.is_ascii());
    digits || key || ["비밀번호는", "비번은", "비밀번호:", "password is", "password:", "인증번호", "cvc"].iter().any(|w| low.contains(w))
}

/// 모르는 사이에 커지지 않게 크기를 묶는다. 오래된 앞부분부터 버린다.
fn append(file: &str, text: &str, most: usize) -> Result<()> {
    let _g = lock();
    let at = dir().join(file);
    std::fs::create_dir_all(at.parent().unwrap())?;
    std::fs::OpenOptions::new().create(true).append(true).open(&at)?.write_all(text.as_bytes())?;
    if std::fs::metadata(&at)?.len() as usize > most * 2 {
        let all = std::fs::read_to_string(&at)?;
        let mut cut = all.len() - most;
        while !all.is_char_boundary(cut) {
            cut += 1;
        }
        let cut = all[cut..].find('\n').map_or(cut, |i| cut + i + 1);
        std::fs::write(&at, &all[cut..])?;
    }
    Ok(())
}

pub fn note(key: &str, text: &str) -> Result<String> {
    if secret(text) {
        bail!("passwords, card numbers and codes are not saved");
    }
    let f = format!("notes/{}.md", slug(key));
    append(&f, &format!("- {}\n", text.trim().replace('\n', " ")), 20_000)?;
    Ok(format!("saved in {f}"))
}

pub fn scratch(text: &str) -> Result<String> {
    if secret(text) {
        bail!("passwords, card numbers and codes are not saved");
    }
    let _g = lock();
    std::fs::create_dir_all(dir())?;
    std::fs::write(dir().join("scratchpad.md"), text)?;
    Ok("scratchpad.md written".into())
}

/// 대화 한 줄. 다시 켰을 때 이어 가는 데 쓴다.
pub fn log(who: &str, text: &str) {
    if text.trim().is_empty() || secret(text) {
        return;
    }
    let _ = append("session-log.md", &format!("{who}: {}\n", text.trim().replace('\n', " ").chars().take(500).collect::<String>()), 30_000);
}

pub fn summary(text: &str) {
    if !secret(text) {
        let _ = append("session-summaries.md", &format!("- {}\n", text.trim().replace('\n', " ")), 12_000);
    }
}

fn load(file: &str) -> String {
    std::fs::read_to_string(dir().join(file)).unwrap_or_default()
}

fn last(t: &str, lines: usize, chars: usize) -> String {
    let all: Vec<&str> = t.lines().collect();
    let t = all[all.len().saturating_sub(lines)..].join("\n");
    let n = t.chars().count();
    t.chars().skip(n.saturating_sub(chars)).collect()
}

/// 새 대화에 넘겨줄 지금까지의 일.
/// 방금 한 말 `ask`는 따로 가므로 뺀다.
pub fn recap(ask: &str) -> String {
    let (sum, mut log, pad) = (last(&load("session-summaries.md"), 2, 1500), last(&load("session-log.md"), 16, 2500), last(&load("scratchpad.md"), 30, 1200));
    if let Some(l) = log.trim_end().strip_suffix(ask.trim()).and_then(|l| l.trim_end().strip_suffix("USER:")) {
        log = l.to_string();
    }
    [("EARLIER NOTES", sum), ("RECENT CONVERSATION (finished; only for reference)", log), ("SCRATCHPAD", pad)].into_iter().filter(|p| !p.1.trim().is_empty()).map(|(n, t)| format!("[{n}]\n{t}\n")).collect()
}

/// 대화를 새로 시작할 때. 오래 둘 메모는 남긴다.
pub fn forget_session() {
    let _g = lock();
    for f in ["session-log.md", "session-summaries.md", "scratchpad.md"] {
        let _ = std::fs::remove_file(dir().join(f));
    }
}

fn files() -> Vec<String> {
    let notes = std::fs::read_dir(dir().join("notes")).into_iter().flatten().flatten().map(|f| format!("notes/{}", f.file_name().to_string_lossy()));
    ["scratchpad.md", "session-summaries.md"].into_iter().map(String::from).chain(notes).collect()
}

pub fn read(file: &str) -> Result<String> {
    if file.is_empty() {
        let all = files();
        return Ok(format!("files: {}", all.join(", ")));
    }
    let want = file.trim_start_matches("notes/").trim_end_matches(".md");
    let Some(f) = files().into_iter().find(|f| f.trim_start_matches("notes/").trim_end_matches(".md") == want || f.ends_with(&format!("/{}.md", slug(want)))) else { bail!("no such memory file: {file}") };
    Ok(crate::files::excerpt(&load(&f), "", 4000))
}

/// 찾을 때 견주는 조각. 한글은 띄어쓰기와 조사가 제각각이라 두 글자씩 자른다.
fn tokens(t: &str) -> Vec<String> {
    let low = t.to_lowercase();
    low.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).flat_map(|w| {
        let c: Vec<char> = w.chars().collect();
        if w.is_ascii() {
            vec![w.to_string()]
        } else if c.len() < 3 {
            vec![w.to_string()]
        } else {
            c.windows(2).map(|p| p.iter().collect()).collect()
        }
    }).collect()
}

/// BM25로 가까운 것부터.
fn rank(docs: &[String], ask: &str) -> Vec<(f32, usize)> {
    let all: Vec<Vec<String>> = docs.iter().map(|d| tokens(d)).collect();
    let mean = all.iter().map(Vec::len).sum::<usize>() as f32 / all.len().max(1) as f32;
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for d in &all {
        let mut u: Vec<&str> = d.iter().map(String::as_str).collect();
        u.sort_unstable();
        u.dedup();
        u.into_iter().for_each(|w| *seen.entry(w).or_default() += 1);
    }
    let mut want = tokens(ask);
    want.sort_unstable();
    want.dedup();
    let n = all.len() as f32;
    let mut out: Vec<(f32, usize)> = all.iter().enumerate().map(|(i, d)| {
        let score = want.iter().map(|w| {
            let tf = d.iter().filter(|x| *x == w).count() as f32;
            let df = seen.get(w.as_str()).copied().unwrap_or(0) as f32;
            ((n - df + 0.5) / (df + 0.5) + 1.0).ln() * tf * 2.2 / (tf + 1.2 * (0.25 + 0.75 * d.len() as f32 / mean.max(1.0)))
        }).sum();
        (score, i)
    }).filter(|s| s.0 > 0.0).collect();
    out.sort_by(|a, b| b.0.total_cmp(&a.0));
    out
}

pub fn search(ask: &str, most: usize) -> Vec<String> {
    let docs: Vec<String> = files().iter().flat_map(|f| {
        let name = f.trim_start_matches("notes/").trim_end_matches(".md").to_string();
        load(f).lines().map(|l| l.trim_start_matches("- ").trim().to_string()).filter(|l| !l.is_empty()).map(|l| format!("{name}: {l}")).collect::<Vec<_>>()
    }).collect();
    let want = tokens(ask).len().max(1) as f32;
    // 낱말 하나가 우연히 겹친 것은 관계없는 기억이다
    rank(&docs, ask).into_iter().filter(|(s, _)| *s > (want * 0.35).clamp(0.6, 2.0)).take(most).map(|(_, i)| docs[i].chars().take(300).collect()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_closest_note() {
        let d: Vec<String> = ["printer: 프린터는 2층에 있는 것을 쓴다", "mail: 팀장님 메일은 항상 존댓말로", "game: 게임은 전체 화면으로 켠다"].map(String::from).to_vec();
        assert_eq!(rank(&d, "팀장님께 메일을 써줘")[0].1, 1);
        assert_eq!(rank(&d, "프린터로 뽑아줘")[0].1, 0);
        assert!(rank(&d, "xyz").is_empty());
    }

    #[test]
    fn keeps_no_secrets() {
        assert!(secret("비밀번호는 hunter2") && secret("4111 1111 1111 1111") && secret("sk-abcdefghijklmnopqrstuvwxyz0123456789"));
        assert!(!secret("회의는 3시") && !secret("2027-01-02에 시작"));
        assert_eq!(slug("구글 시트/메뉴"), "구글-시트-메뉴");
        assert_eq!(slug("../.."), "general");
    }
}
