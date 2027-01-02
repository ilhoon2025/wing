//! 다른 AI 앱에 Wing을 MCP 도구로 올리고 내리기. 앱마다 다른 것은 아래 표 한 곳에만 있다.
use crate::{cli, sys};
use anyhow::{Context as _, Result, anyhow, bail};
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

pub struct App {
    pub id: &'static str,
    pub name: &'static str,
}

pub const APPS: &[App] = &[
    App { id: "claude-desktop", name: "Claude 앱" },
    App { id: "codex", name: "ChatGPT 앱 · Codex" },
    App { id: "claude", name: "Claude Code · Paseo 채팅" },
    App { id: "gemini", name: "Gemini CLI" },
    App { id: "antigravity", name: "Antigravity" },
    App { id: "cursor", name: "Cursor" },
    App { id: "vscode", name: "VS Code" },
    App { id: "windsurf", name: "Windsurf" },
    App { id: "copilot", name: "Copilot CLI" },
    App { id: "opencode", name: "opencode" },
    App { id: "kimi", name: "Kimi Code" },
    App { id: "lmstudio", name: "LM Studio" },
];

/// 앱들이 설정을 두는 곳
fn roaming() -> PathBuf {
    #[cfg(windows)]
    return std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| sys::home().join("AppData/Roaming"));
    #[cfg(target_os = "macos")]
    return sys::home().join("Library/Application Support");
    #[cfg(not(any(windows, target_os = "macos")))]
    return std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| sys::home().join(".config"));
}

/// 설정 파일들. 비어 있으면 그 앱이 없다.
fn files(id: &str) -> Vec<PathBuf> {
    let h = sys::home();
    // 앱이 있다는 표시가 되는 폴더와, 그 앱이 읽는 파일
    let one = |mark: PathBuf, file: PathBuf| if mark.is_dir() { vec![file] } else { vec![] };
    match id {
        "claude-desktop" => {
            let dir = roaming().join("Claude");
            #[cfg_attr(not(windows), allow(unused_mut))]
            let mut all = one(dir.clone(), dir.join("claude_desktop_config.json"));
            // 스토어 꾸러미로 깔린 Claude는 자기 폴더 안의 것을 읽는다
            #[cfg(windows)]
            if let Some(local) = std::env::var_os("LOCALAPPDATA") {
                let packed = Path::new(&local).join("Packages/Claude_pzs8sxrjxfjjc/LocalCache/Roaming/Claude");
                all.extend(one(packed.clone(), packed.join("claude_desktop_config.json")));
            }
            all
        }
        "codex" => {
            let dir = std::env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| h.join(".codex"));
            one(dir.clone(), dir.join("config.toml"))
        }
        "gemini" if cli::installed("gemini") => vec![h.join(".gemini/settings.json")],
        "antigravity" => {
            let file = h.join(".gemini/config/mcp_config.json");
            if file.exists() { vec![file] } else { one(h.join(".gemini/antigravity"), file) }
        }
        "cursor" => one(roaming().join("Cursor"), h.join(".cursor/mcp.json")),
        "vscode" => one(roaming().join("Code/User"), roaming().join("Code/User/mcp.json")),
        "windsurf" => one(h.join(".codeium/windsurf"), h.join(".codeium/windsurf/mcp_config.json")),
        "copilot" => one(h.join(".copilot"), h.join(".copilot/mcp-config.json")),
        "opencode" => {
            let dir = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|| h.join(".config")).join("opencode");
            let commented = dir.join("opencode.jsonc");
            one(dir.clone(), if commented.exists() { commented } else { dir.join("opencode.json") })
        }
        "kimi" => {
            let dir = std::env::var_os("KIMI_CODE_HOME").map(PathBuf::from).unwrap_or_else(|| h.join(".kimi-code"));
            one(dir.clone(), dir.join("mcp.json"))
        }
        "lmstudio" => one(h.join(".lmstudio"), h.join(".lmstudio/mcp.json")),
        _ => vec![],
    }
}

/// 이 기기에 있는 앱이면, 지금 Wing이 올라가 있는지.
pub fn state(id: &str) -> Option<bool> {
    if id == "claude" {
        return cli::installed("claude").then(|| {
            let dir = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(sys::home);
            read(&dir.join(".claude.json")).is_ok_and(|v| v["mcpServers"]["wing"].is_object())
        });
    }
    let all = files(id);
    if all.is_empty() {
        return None;
    }
    Some(all.iter().all(|f| match id {
        "codex" => text(f).is_ok_and(|t| table(&t).is_some()),
        _ => read(f).is_ok_and(|v| {
            let m = &v[key(id)];
            m["wing"].is_object() || id == "opencode" && m["servers"]["wing"].is_object()
        }),
    }))
}

pub fn set(id: &str, on: bool) -> Result<String> {
    let app = APPS.iter().find(|a| a.id == id).ok_or_else(|| anyhow!("이 가운데 하나를 골라 주세요: {}", APPS.iter().map(|a| a.id).collect::<Vec<_>>().join(", ")))?;
    let me = if on { me()? } else { String::new() };
    if id == "claude" {
        if state(id) == Some(true) {
            cli::once(id, &["mcp", "remove", "--scope", "user", "wing"])?;
        }
        if on {
            cli::once(id, &["mcp", "add", "--scope", "user", "wing", "--", &me, "mcp"])?;
        }
    } else {
        let all = files(id);
        if all.is_empty() {
            bail!("{}이(가) 이 기기에 없어요.", app.name);
        }
        for f in all {
            let old = text(&f)?;
            let new = if id == "codex" { toml(&old, on.then_some(&*me)) } else { merge(id, &old, on.then_some(&*me)).with_context(|| format!("{} 설정을 고치지 못했어요. 아래 ‘연결 글 복사’로 직접 넣어 주세요", app.name))? };
            if new != old {
                write(&f, &new)?;
            }
        }
    }
    Ok(if on { format!("{}에 연결했어요. 켜져 있으면 껐다 켜 주세요.", app.name) } else { format!("{}에서 연결을 끊었어요.", app.name) })
}

/// 표에 없는 앱에 붙여 넣을 글
pub fn snippet() -> Result<String> {
    Ok(serde_json::to_string_pretty(&json!({"mcpServers": {"wing": {"command": me()?, "args": ["mcp"]}}}))?)
}

fn me() -> Result<String> {
    let me = match std::env::var("APPIMAGE") {
        Ok(p) => p,
        _ => std::env::current_exe()?.display().to_string(),
    };
    if me.contains("/AppTranslocation/") || me.starts_with("/Volumes/") {
        bail!("Wing을 응용 프로그램 폴더로 옮긴 뒤 다시 해 주세요.");
    }
    Ok(me)
}

fn key(id: &str) -> &'static str {
    match id {
        "vscode" => "servers",
        "opencode" => "mcp",
        _ => "mcpServers",
    }
}

fn text(f: &Path) -> Result<String> {
    match std::fs::read_to_string(f) {
        Ok(t) => Ok(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e).with_context(|| f.display().to_string()),
    }
}

fn read(f: &Path) -> Result<Value> {
    Ok(serde_json::from_str(text(f)?.trim_start_matches('\u{feff}'))?)
}

/// 남의 설정은 그대로 두고 wing 한 칸만 바꾼다. 읽을 수 없는 파일은 건드리지 않는다.
fn merge(id: &str, old: &str, me: Option<&str>) -> Result<String> {
    let t = old.trim_start_matches('\u{feff}').trim();
    let mut v: Value = if t.is_empty() { json!({}) } else { serde_json::from_str(t).context("설정 파일에 주석이 있거나 모양이 달라요")? };
    let root = v.as_object_mut().context("설정 파일의 모양이 달라요")?;
    if me.is_none() && !root.contains_key(key(id)) {
        return Ok(old.into());
    }
    let mut list: &mut Map<String, Value> = root.entry(key(id)).or_insert_with(|| json!({})).as_object_mut().context("설정 파일의 모양이 달라요")?;
    // opencode 2는 서버들을 한 칸 더 안에 둔다
    let nested = id == "opencode" && list.get("servers").is_some_and(|s| s.is_object() && s.get("type").is_none());
    if nested {
        list = list["servers"].as_object_mut().unwrap();
    }
    match me {
        Some(me) => {
            let entry = match id {
                "vscode" => json!({"type": "stdio", "command": me, "args": ["mcp"]}),
                "copilot" => json!({"type": "local", "command": me, "args": ["mcp"], "tools": ["*"]}),
                "opencode" if nested => json!({"type": "local", "command": [me, "mcp"]}),
                "opencode" => json!({"type": "local", "command": [me, "mcp"], "enabled": true}),
                _ => json!({"command": me, "args": ["mcp"]}),
            };
            list.insert("wing".into(), entry);
        }
        None if list.shift_remove("wing").is_none() => return Ok(old.into()),
        None => {}
    }
    Ok(serde_json::to_string_pretty(&v)? + "\n")
}

/// TOML 글에서 wing 표(아래 딸린 표까지)가 차지하는 자리
fn table(t: &str) -> Option<std::ops::Range<usize>> {
    let (mut at, mut start) = (0, None);
    for line in t.split_inclusive('\n') {
        let l = line.trim();
        if l.starts_with('[') {
            let name: String = l.chars().filter(|c| !c.is_whitespace() && *c != '"' && *c != '\'').collect();
            let ours = name.starts_with("[mcp_servers.wing]") || name.starts_with("[mcp_servers.wing.");
            match start {
                None if ours => start = Some(at),
                Some(s) if !ours => return Some(s..at),
                _ => {}
            }
        }
        at += line.len();
    }
    start.map(|s| s..at)
}

fn toml(old: &str, me: Option<&str>) -> String {
    let mut t = old.to_string();
    while let Some(r) = table(&t) {
        t.replace_range(r, "");
    }
    if let Some(me) = me {
        if !t.is_empty() {
            t.truncate(t.trim_end().len());
            t += "\n\n";
        }
        // JSON 글자열은 TOML의 큰따옴표 글자열로도 맞다
        t += &format!("[mcp_servers.wing]\ncommand = {}\nargs = [\"mcp\"]\n", json!(me));
    }
    t
}

/// 쓰다 멈춰도 앱의 설정이 깨지지 않게 옆에 다 쓴 뒤 바꿔 놓는다.
fn write(f: &Path, t: &str) -> Result<()> {
    let real = std::fs::canonicalize(f).unwrap_or_else(|_| f.into());
    if let Some(d) = real.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = real.with_extension("wing-tmp");
    std::fs::write(&tmp, t)?;
    if let Ok(m) = std::fs::metadata(&real) {
        let _ = std::fs::set_permissions(&tmp, m.permissions());
    }
    std::fs::rename(&tmp, &real).inspect_err(|_| drop(std::fs::remove_file(&tmp))).with_context(|| format!("{}에 쓰지 못했어요", real.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_other_settings() {
        let old = "{\n  \"z\": 1,\n  \"mcpServers\": {\n    \"b\": {\n      \"command\": \"x\"\n    }\n  },\n  \"a\": 2\n}\n";
        let on = merge("cursor", old, Some(r"C:\한 글\Wing.exe")).unwrap();
        let v: Value = serde_json::from_str(&on).unwrap();
        assert_eq!(v["mcpServers"]["wing"]["command"], r"C:\한 글\Wing.exe");
        assert!(on.find("\"z\"") < on.find("\"a\""));
        assert_eq!(merge("cursor", &on, Some(r"C:\한 글\Wing.exe")).unwrap(), on);
        assert_eq!(merge("cursor", &on, None).unwrap(), old);
        assert!(merge("vscode", "", Some("w")).unwrap().contains("\"servers\""));
        assert_eq!(merge("vscode", "", None).unwrap(), "");
        assert!(merge("opencode", "{\"mcp\":{\"servers\":{}}}", Some("w")).unwrap().find("servers") < Some(40));
        // 주석이 있으면 그대로 둔다
        assert!(merge("opencode", "{ // 메모\n}", Some("w")).is_err());
    }

    #[test]
    fn toml_table() {
        let old = "model = \"m\"\n\n[mcp_servers.a]\ncommand = \"a\"\n";
        let on = toml(old, Some(r"C:\w.exe"));
        assert_eq!(on, format!("{old}\n[mcp_servers.wing]\ncommand = \"C:\\\\w.exe\"\nargs = [\"mcp\"]\n"));
        assert_eq!(toml(&on, Some(r"C:\w.exe")), on);
        let mid = "[mcp_servers.\"wing\"]\ncommand = \"o\"\n[mcp_servers.wing.env]\nA = \"1\"\n[mcp_servers.wings]\ncommand = \"k\"\n";
        assert_eq!(toml(mid, None), "[mcp_servers.wings]\ncommand = \"k\"\n");
    }
}
