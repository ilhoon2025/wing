//! AI에게 묻지 않아도 되는 쉬운 말. 확실할 때만 바로 하고, 조금이라도 애매하면 AI에게 넘긴다.
use crate::act::{Act, Aim};
use crate::input::Button;
use crate::scene::{Scene, plain};
use crate::sys;

/// 자주 여는 사이트: 부르는 이름들과 주소
const SITES: &[(&[&str], &str)] = &[
    (&["유튜브", "youtube"], "youtube.com"),
    (&["네이버", "naver"], "naver.com"),
    (&["구글", "google"], "google.com"),
    (&["지메일", "gmail"], "mail.google.com"),
    (&["구글 드라이브", "google drive"], "drive.google.com"),
    (&["구글 캘린더", "google calendar"], "calendar.google.com"),
    (&["다음", "daum"], "daum.net"),
    (&["깃허브", "github"], "github.com"),
    (&["인스타", "인스타그램", "instagram"], "instagram.com"),
    (&["페이스북", "facebook"], "facebook.com"),
    (&["트위터", "twitter", "엑스"], "x.com"),
    (&["레딧", "reddit"], "reddit.com"),
    (&["넷플릭스", "netflix"], "netflix.com"),
    (&["챗지피티", "chatgpt"], "chatgpt.com"),
    (&["클로드", "claude"], "claude.ai"),
    (&["제미나이", "gemini"], "gemini.google.com"),
    (&["쿠팡", "coupang"], "coupang.com"),
    (&["네이버 지도", "naver map"], "map.naver.com"),
    (&["구글 지도", "google maps"], "maps.google.com"),
    (&["위키백과", "wikipedia"], "wikipedia.org"),
    (&["나무위키"], "namu.wiki"),
    (&["치지직"], "chzzk.naver.com"),
];

fn site(name: &str) -> Option<String> {
    let n = plain(name);
    SITES.iter().find(|(names, _)| names.iter().any(|w| plain(w) == n)).map(|s| format!("https://{}", s.1)).or_else(|| {
        // "naver.com 열어줘"
        let ok = n.is_ascii() && n.split('.').count() > 1 && n.split('.').next_back().is_some_and(|t| (2..=6).contains(&t.len()) && t.chars().all(|c| c.is_ascii_alphabetic()));
        (ok && !crate::act::runs_code(&n)).then(|| format!("https://{n}"))
    })
}

/// "X 열어줘", "open X"에서 X
fn object<'a>(t: &'a str, after: &[&str], before: &[&str]) -> Option<&'a str> {
    let tail = |s: &'a str| -> &'a str {
        let s = s.trim();
        ["으로", "로", "을", "를", "좀", "에"].iter().find_map(|j| s.strip_suffix(j)).filter(|s| !s.is_empty()).unwrap_or(s).trim()
    };
    after.iter().find_map(|a| t.strip_suffix(a)).map(tail).or_else(|| before.iter().find_map(|b| t.strip_prefix(b)).map(|s| s.trim().trim_start_matches("the ").trim())).filter(|s| !s.is_empty() && s.chars().count() <= 30)
}

/// 말끝의 부탁하는 꼴을 떼어 같은 말로 만든다.
fn core(t: &str) -> String {
    let mut t = t.trim().trim_matches(['.', '!', '?', '~', ',', ' ']).to_lowercase();
    for p in ["please ", "can you ", "could you "] {
        t = t.strip_prefix(p).unwrap_or(&t).to_string();
    }
    for e in [" please", "주세요", "줄래", "줘요", "줘", "봐", "요"] {
        if let Some(s) = t.strip_suffix(e).map(str::trim_end).filter(|s| !s.is_empty()) {
            t = s.to_string();
        }
    }
    t
}

pub fn find(said: &str, s: &Scene) -> Option<Act> {
    let t = core(said);
    let key = |k: &str| Some(Act::Key(k.into(), 1));
    let scroll = |dy| Some(Act::Scroll { at: None, dy, dx: 0 });
    let words = |list: &[&str]| list.contains(&t.as_str());
    if words(&["아래로", "내려", "아래로 내려", "스크롤", "스크롤 내려", "아래로 스크롤해", "아래로 스크롤", "scroll", "scroll down", "down"]) {
        return scroll(6);
    }
    if words(&["위로", "올려", "위로 올려", "스크롤 올려", "위로 스크롤해", "위로 스크롤", "scroll up", "up"]) {
        return scroll(-6);
    }
    if words(&["뒤로", "뒤로 가", "뒤로가기", "이전으로", "go back", "back"]) {
        return key(sys::BACK);
    }
    #[cfg(not(target_os = "android"))]
    {
        let m = sys::MAIN;
        let web = crate::act::browser(&s.front.app);
        if words(&["맨 위로", "맨 위로 가", "맨 위로 올려", "scroll to the top", "go to the top"]) {
            return key(if cfg!(target_os = "macos") { "cmd+up" } else { "ctrl+home" });
        }
        if words(&["맨 아래로", "맨 아래로 가", "맨 아래로 내려", "scroll to the bottom", "go to the bottom"]) {
            return key(if cfg!(target_os = "macos") { "cmd+down" } else { "ctrl+end" });
        }
        if words(&["실행 취소", "실행취소", "되돌려", "undo"]) {
            return key(&format!("{m}+z"));
        }
        if words(&["복사", "복사해", "copy"]) {
            return key(&format!("{m}+c"));
        }
        if words(&["붙여넣어", "붙여넣기", "붙여 넣어", "paste"]) {
            return key(&format!("{m}+v"));
        }
        if words(&["전체 선택", "전체 선택해", "모두 선택해", "select all"]) {
            return key(&format!("{m}+a"));
        }
        if words(&["창 내려", "창 최소화해", "최소화해", "minimize", "minimize the window"]) {
            return Some(Act::Window("minimize".into(), String::new()));
        }
        if words(&["창 키워", "창 크게 해", "최대화해", "maximize", "maximize the window"]) {
            return Some(Act::Window("maximize".into(), String::new()));
        }
        if web {
            if words(&["앞으로", "앞으로 가", "go forward", "forward"]) {
                return key(if cfg!(target_os = "macos") { "cmd+]" } else { "alt+right" });
            }
            if words(&["새로고침", "새로 고침", "새로고침해", "새로 고침해", "refresh", "reload"]) {
                return key(&format!("{m}+r"));
            }
            if words(&["새 탭", "새 탭 열어", "new tab", "open a new tab"]) {
                return key(&format!("{m}+t"));
            }
            if words(&["탭 닫아", "이 탭 닫아", "close tab", "close the tab", "close this tab"]) {
                return key(&format!("{m}+w"));
            }
            if words(&["다음 탭", "다음 탭으로", "next tab"]) {
                return key("ctrl+tab");
            }
            if words(&["이전 탭", "이전 탭으로", "previous tab"]) {
                return key("ctrl+shift+tab");
            }
        }
    }
    // 이미 열려 있으면 그리로 간다
    if let Some(x) = object(&t, &["(으)로 가", "로 가", "으로 가", "로 돌아가", "으로 돌아가", "로 바꿔", "으로 바꿔", "로 넘어가"], &["go back to ", "switch to ", "go to "]) {
        return here(x, s).then(|| Act::Switch { to: x.into(), url: site(x).unwrap_or_default(), app: String::new() }).or_else(|| site(x).map(Act::OpenUrl));
    }
    if let Some(x) = object(&t, &["열어", "켜", "실행해", "실행", "틀어", "들어가"], &["open ", "launch ", "start "]) {
        // 여러 일을 한 번에 시킨 말이거나 가리키는 말이면 AI가 본다
        if x.split_whitespace().any(|w| ["이거", "그거", "저거", "이", "그", "저", "새", "새로운", "and", "this", "that", "new", "a", "my"].contains(&w)) || x.ends_with(['고', '서']) {
            return None;
        }
        if let Some(u) = site(x) {
            return Some(if here(x, s) { Act::Switch { to: x.into(), url: u, app: String::new() } } else { Act::OpenUrl(u) });
        }
        let known = sys::known(x).is_some() || sys::find_app(x).is_some_and(|f| plain(&f.1) == plain(x));
        return (known && !crate::act::runs_code(x)).then(|| Act::OpenApp(x.into()));
    }
    if let Some(x) = object(&t, &["눌러", "클릭해", "클릭", "버튼 눌러", "단추 눌러"], &["click ", "press ", "tap "]) {
        let x = ["버튼", "단추", "button"].iter().find_map(|w| x.strip_suffix(w)).unwrap_or(x).trim();
        // 똑같은 이름이 딱 하나일 때만
        let mut hit = s.nodes.iter().filter(|n| n.hwnd == s.front.hwnd && matches!(n.e.kind, "button" | "link" | "tab" | "menu" | "check" | "radio" | "item") && plain(&n.e.name) == plain(x));
        return match (hit.next(), hit.next()) {
            (Some(n), None) => Some(Act::Click { at: Aim::Id(n.id), button: Button::Left, count: 1, mouse: false }),
            _ => None,
        };
    }
    None
}

/// 그 이름의 탭이나 창이 이미 열려 있는지.
fn here(x: &str, s: &Scene) -> bool {
    let w = plain(x);
    w.chars().count() > 1 && (s.nodes.iter().any(|n| n.e.kind == "tab" && plain(&n.e.name).contains(&w)) || s.open.iter().any(|o| plain(&o.0.title).contains(&w)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::tests::{node, scene};

    #[test]
    fn easy_words_need_no_ai() {
        let s = scene(vec![node(1, "button", "저장"), node(2, "button", "취소"), node(3, "button", "취소"), node(4, "tab", "YouTube - 고양이")]);
        let f = |t: &str| find(t, &s);
        assert!(matches!(f("네이버 열어줘"), Some(Act::OpenUrl(u)) if u.contains("naver.com")));
        assert!(matches!(f("open youtube"), Some(Act::Switch { .. })));
        assert!(matches!(f("아래로 내려줘"), Some(Act::Scroll { dy: 6, .. })));
        assert!(matches!(f("저장 버튼 눌러줘"), Some(Act::Click { at: Aim::Id(1), .. })));
        // 둘 중 무엇인지 모르면 AI에게
        assert_eq!(f("취소 눌러줘"), None);
        for t in ["네이버 열고 날씨 찾아줘", "이거 열어줘", "안녕", "메일 써줘", "유튜브에서 고양이 영상 틀어줘", "setup.exe 열어줘", "없는 앱 열어줘"] {
            assert_eq!(f(t), None, "{t}");
        }
    }
}
