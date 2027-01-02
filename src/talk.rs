//! 사용자의 말을 가려듣는다: 멈춤, 기다림, 나중에 할 일, 고침. 말하는 도중에 시작할지도 정한다.

#[derive(Debug, PartialEq, Clone)]
pub enum Said {
    /// 하던 것을 모두 그만둔다
    Stop,
    /// 잠깐 멈춘다
    Hold,
    /// 멈춘 것을 이어서 한다
    Go,
    /// 소리 내어 읽는 것을 멈춘다
    Quiet,
    /// 지금 일이 끝난 다음에 할 일
    Later(String),
    /// 그 밖의 모든 말
    Words(String),
}

/// 견주기 쉽게 다듬는다.
fn bare(t: &str) -> String {
    t.trim().trim_matches(|c: char| c.is_ascii_punctuation() || "…。！？~".contains(c) || c.is_whitespace()).to_lowercase()
}

const STOP: &[&str] = &["멈춰", "멈춰줘", "멈춰 줘", "정지", "그만", "그만해", "그만 해", "그만둬", "스톱", "스탑", "중지", "취소", "취소해", "stop", "stop it", "stop that", "cancel", "abort", "never mind", "nevermind"];
const HOLD: &[&str] = &["잠깐", "잠깐만", "잠시만", "기다려", "기다려봐", "기다려 봐", "잠깐 기다려", "잠깐만 기다려", "wait", "hold on", "wait a second", "one second", "hang on", "pause"];
const GO: &[&str] = &["계속", "계속해", "계속 해", "계속해줘", "계속해 줘", "이어서 해", "이어서 해줘", "다시 해", "됐어 계속해", "go on", "continue", "keep going", "resume", "go ahead"];
const QUIET: &[&str] = &["조용", "조용히", "조용히 해", "조용히 해줘", "읽지 마", "읽지마", "그만 읽어", "quiet", "be quiet", "shut up", "stop talking", "stop reading"];
const LATER: &[&str] = &["그 다음에", "그다음에", "그 다음엔", "그다음엔", "그거 끝나면", "그게 끝나면", "이거 끝나면", "끝나면", "끝나고 나서", "다 하고 나서", "다 하면", "after that", "when you're done", "when you are done", "when that's done", "once that's done", "and then"];

/// `busy`: 일하는 중이어야 뜻이 있는 말들이 있다.
pub fn sort(t: &str, busy: bool) -> Said {
    let b = bare(t);
    let is = |list: &[&str]| list.contains(&b.as_str());
    if is(QUIET) {
        return Said::Quiet;
    }
    if is(STOP) {
        return Said::Stop;
    }
    if busy {
        if is(HOLD) {
            return Said::Hold;
        }
        if is(GO) {
            return Said::Go;
        }
        // "끝나면 알려줘"는 지금 일에 붙는 말이다
        if let Some(rest) = LATER.iter().find_map(|w| b.strip_prefix(w)).map(bare).filter(|r| !r.is_empty() && !["알려줘", "알려 줘", "말해줘", "말해 줘", "tell me", "let me know"].contains(&r.as_str())) {
            return Said::Later(rest);
        }
    }
    Said::Words(t.trim().into())
}

fn words(t: &str) -> Vec<&str> {
    t.split_whitespace().collect()
}

/// 받아쓰는 중인 말에서 더는 바뀌지 않을 앞부분을 골라, 새 낱말이 충분히 쌓이면 내놓는다.
#[derive(Default)]
pub struct Ear {
    last: String,
    sent: String,
}

/// 이만큼 새로 굳으면 보낸다
const ENOUGH: usize = 3;

impl Ear {
    pub fn part(&mut self, t: &str) -> Option<String> {
        let now = words(t);
        let same = now.iter().zip(words(&self.last)).take_while(|(a, b)| **a == *b).count();
        let firm = now[..same].join(" ");
        self.last = t.into();
        let (have, old) = (same, words(&self.sent).len());
        // 앞서 보낸 것이 뒤집혔거나 낱말이 더 쌓였을 때만
        let fresh = if firm.starts_with(&self.sent) { have >= old + ENOUGH } else { have >= ENOUGH };
        if !fresh {
            return None;
        }
        self.sent.clone_from(&firm);
        Some(firm)
    }

    /// 말이 끝났다. 이미 보낸 것과 견줘 새 말이 있는지 알려 준다.
    pub fn end(&mut self, t: &str) -> bool {
        let same = !self.sent.is_empty() && bare(&self.sent).replace(' ', "") == bare(t).replace(' ', "");
        *self = Self::default();
        !same
    }
}

/// 조작을 시키는 말인지. 확실할 때만 true. 아무것도 안 하고 끝났다고 하는 것을 걸러낼 때 쓴다.
pub fn orders(t: &str) -> bool {
    let b = bare(t);
    const ASK: &[&str] = &["알려", "설명", "뭐", "무엇", "왜", "어떻게", "어디", "번역", "요약", "말해", "대답", "생각", "누구", "언제", "얼마", "?", "what", "why", "how", "where", "who", "when", "explain", "tell me", "summar", "translate"];
    const DO: &[&str] = &["열어", "켜줘", "켜 줘", "꺼줘", "꺼 줘", "눌러", "클릭", "입력해", "적어", "써줘", "쳐줘", "보내", "닫아", "옮겨", "지워", "삭제", "저장", "만들어", "다운", "틀어", "재생", "검색해", "바꿔", "스크롤", "그려", "복사", "붙여", "설치"];
    const START: &[&str] = &["open ", "click ", "press ", "type ", "send ", "close ", "play ", "search ", "save ", "delete ", "move ", "download ", "draw ", "turn ", "go to ", "switch ", "scroll ", "write ", "copy ", "paste "];
    !ASK.iter().any(|w| b.contains(w) || t.contains(w)) && (DO.iter().any(|w| b.contains(w)) || START.iter().any(|w| b.starts_with(w)))
}

/// 마우스로 가리키며 묻거나 시키는 말인지.
pub fn points(t: &str) -> bool {
    let b = format!(" {} ", bare(t));
    const HERE: &[&str] = &[" 이게 ", " 이거 ", " 이건 ", " 이걸 ", " 이것 ", " 이 단추", " 이 버튼", " 이 글", " 이 창", " 이 아이콘", " 이 부분", " 여기 ", " 여기가 ", " 여기에 ", " 무슨 뜻", " this ", " this?", " here "];
    HERE.iter().any(|w| b.contains(w))
}

/// 확인을 말로 답했을 때.
pub fn yes(t: &str) -> Option<bool> {
    match bare(t).as_str() {
        "응" | "어" | "네" | "예" | "그래" | "좋아" | "해" | "해줘" | "진행해" | "ㅇㅇ" | "ㄱ" | "ㄱㄱ" | "yes" | "ok" | "okay" | "yeah" | "yep" | "sure" | "go" | "go ahead" | "do it" => Some(true),
        "아니" | "아니요" | "아니오" | "안돼" | "안 돼" | "하지마" | "하지 마" | "취소" | "ㄴㄴ" | "no" | "nope" | "cancel" | "don't" | "stop" => Some(false),
        _ => None,
    }
}

/// 부르는 말로 시작하면 그 뒤의 말. 받아쓰기가 이름을 여러 모양으로 적는다.
pub fn called(t: &str) -> Option<String> {
    let b = t.trim().trim_start_matches(|c: char| !c.is_alphanumeric());
    let low = b.to_lowercase();
    const NAMES: &[&str] = &["헤이 윙", "헤이윙", "야 윙", "윙아", "윙 아", "hey wing", "hey, wing", "okay wing", "ok wing", "윙", "wing"];
    let n = NAMES.iter().find(|n| low.strip_prefix(**n).is_some_and(|r| r.is_empty() || !r.starts_with(char::is_alphanumeric)))?;
    Some(b.chars().skip(n.chars().count()).collect::<String>().trim_start_matches(|c: char| !c.is_alphanumeric()).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pointing_and_calling() {
        assert!(points("이게 뭐야?") && points("what does this mean?") && points("이거 눌러줘"));
        assert!(!points("메모장 열어줘") && !points("이거나마 thistle"));
        assert_eq!(called("헤이 윙, 이게 뭐야?").as_deref(), Some("이게 뭐야?"));
        assert_eq!(called("Hey Wing.").as_deref(), Some(""));
        assert_eq!(called("윙크하는 사진"), None);
    }

    #[test]
    fn sorts_what_was_said() {
        assert_eq!(sort("멈춰!", false), Said::Stop);
        assert_eq!(sort("잠깐만.", true), Said::Hold);
        assert_eq!(sort("잠깐만", false), Said::Words("잠깐만".into()));
        assert_eq!(sort("계속해줘", true), Said::Go);
        assert_eq!(sort("그거 끝나면 메모장 열어줘", true), Said::Later("메모장 열어줘".into()));
        assert_eq!(sort("after that, open notepad", true), Said::Later("open notepad".into()));
        assert!(matches!(sort("끝나면 알려줘", true), Said::Words(_)));
        assert!(matches!(sort("취소 단추 눌러줘", true), Said::Words(_)));
        assert_eq!(sort("조용히 해", false), Said::Quiet);
    }

    #[test]
    fn starts_mid_sentence_only_on_firm_words() {
        let mut e = Ear::default();
        assert_eq!(e.part("유튜브"), None);
        assert_eq!(e.part("유튜브 열어서 고양이"), None);
        assert_eq!(e.part("유튜브 열어서 고양이 영상"), Some("유튜브 열어서 고양이".into()));
        assert_eq!(e.part("유튜브 열어서 고양이 영상 찾아"), None);
        assert!(e.end("유튜브 열어서 고양이 영상 찾아줘"));
        assert!(e.sent.is_empty());
        e.part("메모장 열고 안녕 써줘");
        e.part("메모장 열고 안녕 써줘");
        assert!(!e.end("메모장 열고 안녕 써줘."));
    }

    #[test]
    fn knows_orders_and_questions() {
        assert!(orders("메모장 열어줘") && orders("open the settings"));
        assert!(!orders("이거 어떻게 저장해?") && !orders("저장이 뭐야") && !orders("안녕"));
    }

    #[test]
    fn spoken_answers() {
        assert_eq!(yes(" 네. "), Some(true));
        assert_eq!(yes("하지 마"), Some(false));
        assert_eq!(yes("네이버 열어"), None);
    }

    #[test]
    fn hears_its_name() {
        assert_eq!(called("헤이 윙, 메모장 열어줘").as_deref(), Some("메모장 열어줘"));
        assert_eq!(called("Hey Wing open mail").as_deref(), Some("open mail"));
        assert_eq!(called("윙").as_deref(), Some(""));
        assert_eq!(called("윙크하는 법"), None);
        assert_eq!(called("메모장 열어줘"), None);
    }
}
