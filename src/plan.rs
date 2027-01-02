//! AI의 답을 글자가 도착하는 대로 읽는다. 한 단계가 다 적히면 나머지를 기다리지 않고 바로 내놓는다.
use serde_json::Value;

#[derive(Debug, PartialEq)]
pub enum Out {
    Step(Value),
    /// 지금 무엇을 하려는지 한 줄
    Plan(String),
    /// 끝났다는 말과 결과
    Done(String),
    /// 읽을 수 없는 단계
    Bad(String),
}

#[derive(Default)]
pub struct Reader {
    buf: String,
    /// 여기까지 살펴봤다
    at: usize,
    /// 지금 열려 있는 것들: '{'나 '['와 시작 자리
    open: Vec<(u8, usize)>,
    quoted: bool,
    escaped: bool,
    /// 지금 바깥 객체에서 먼저 내놓은 단계 수
    sent: usize,
    any: bool,
    plan: bool,
}

impl Reader {
    /// 새로 온 글을 더하고, 그 덕에 다 읽힌 것을 돌려준다.
    pub fn feed(&mut self, text: &str) -> Vec<Out> {
        self.buf.push_str(text);
        let mut out = Vec::new();
        while self.at < self.buf.len() {
            let c = self.buf.as_bytes()[self.at];
            self.at += 1;
            if self.quoted {
                match c {
                    _ if self.escaped => self.escaped = false,
                    b'\\' => self.escaped = true,
                    b'"' => self.quoted = false,
                    _ => {}
                }
                continue;
            }
            match c {
                // 객체 밖의 따옴표는 그냥 말이다
                b'"' => self.quoted = !self.open.is_empty(),
                b'{' => self.open.push((c, self.at - 1)),
                b'[' if !self.open.is_empty() => self.open.push((c, self.at - 1)),
                b']' if self.open.last().is_some_and(|o| o.0 == b'[') => {
                    self.open.pop();
                }
                b'}' => {
                    while self.open.last().is_some_and(|o| o.0 == b'[') {
                        self.open.pop();
                    }
                    let Some((_, from)) = self.open.pop() else { continue };
                    match self.open.len() {
                        0 => self.close(from, &mut out),
                        // { "steps": [ {…} ← 여기
                        2 if self.key(self.open[1].1) => {
                            self.early(&mut out);
                            self.step(from, &mut out);
                            self.sent += 1;
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// 이 배열이 바깥 객체의 "steps"인지.
    fn key(&self, bracket: usize) -> bool {
        self.open[0].0 == b'{' && self.open[1].0 == b'[' && self.buf[..bracket].trim_end().trim_end_matches(':').trim_end().ends_with("\"steps\"")
    }

    /// 단계보다 먼저 적힌 생각 한 줄은 먼저 보여 준다.
    fn early(&mut self, out: &mut Vec<Out>) {
        if !self.plan && self.sent == 0 {
            self.plan = true;
            if let Some(t) = string(&self.buf[self.open[0].1..self.open[1].1], "plan") {
                out.push(Out::Plan(t));
            }
        }
    }

    fn step(&mut self, from: usize, out: &mut Vec<Out>) {
        self.any = true;
        let raw = &self.buf[from..self.at];
        out.push(match serde_json::from_str::<Value>(raw) {
            Ok(v) if v["tool"] == "done" => Out::Done(v["args"]["summary"].as_str().or(v["args"]["text"].as_str()).unwrap_or_default().into()),
            Ok(v) => Out::Step(v),
            Err(_) => Out::Bad(raw.chars().take(200).collect()),
        });
    }

    fn close(&mut self, from: usize, out: &mut Vec<Out>) {
        self.any = true;
        let (sent, told) = (std::mem::take(&mut self.sent), std::mem::take(&mut self.plan));
        let raw = &self.buf[from..self.at];
        let Ok(v) = serde_json::from_str::<Value>(raw) else {
            if sent == 0 {
                out.push(Out::Bad(raw.chars().take(200).collect()));
            }
            return;
        };
        if !told && let Some(p) = v["plan"].as_str().or(v["thought"].as_str()).filter(|p| !p.is_empty()) {
            out.push(Out::Plan(p.into()));
        }
        if v["tool"].is_string() {
            self.step(from, out);
        }
        if let Some(d) = v["done"].as_str() {
            out.push(Out::Done(d.into()));
        }
    }

    /// 답이 끝났다. 객체 없이 말로만 답했으면 그 말이 대답이다.
    pub fn end(self) -> Vec<Out> {
        let t = self.buf.trim().trim_start_matches("```json").trim_matches('`').trim();
        if !self.any && !t.is_empty() {
            return vec![if t.starts_with('{') { Out::Bad(t.chars().take(200).collect()) } else { Out::Done(t.into()) }];
        }
        vec![]
    }

    /// 아직 적는 중인 대답. 다 오기 전에도 보여 줄 수 있다.
    pub fn answer(&self) -> Option<String> {
        match self.open.first() {
            Some((_, from)) if self.open.len() == 1 => string(&self.buf[*from..], "done"),
            None if !self.any => Some(self.buf.trim()).filter(|t| t.chars().count() > 8 && !t.starts_with(['`', '{'])).map(String::from),
            _ => None,
        }
    }
}

/// `"key": "값…`에서 지금까지 적힌 값.
fn string(raw: &str, key: &str) -> Option<String> {
    let rest = raw.split_once(&format!("\"{key}\""))?.1.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let mut end = rest.len();
    let mut skip = false;
    for (i, c) in rest.char_indices() {
        if skip {
            skip = false;
        } else if c == '\\' {
            skip = true;
        } else if c == '"' {
            end = i;
            break;
        }
    }
    let mut body = &rest[..end];
    loop {
        if let Ok(s) = serde_json::from_str::<String>(&format!("\"{}\"", body.replace('\n', "\\n"))) {
            return (!s.is_empty()).then_some(s);
        }
        // 끝이 \u12 처럼 잘렸으면 그만큼 덜 보여 준다
        body = &body[..body.rfind('\\')?];
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn all(parts: &[&str]) -> Vec<Vec<Out>> {
        let mut r = Reader::default();
        let mut v: Vec<_> = parts.iter().map(|p| r.feed(p)).collect();
        v.push(r.end());
        v
    }

    #[test]
    fn steps_come_out_before_the_answer_ends() {
        let v = all(&["```json\n{\"plan\":\"메모장 열기\",\"steps\":[{\"tool\":\"open_app\",\"args\":{\"app\":\"메모장\"}", "}", ",{\"tool\":\"type_text\",\"args\":{\"text\":\"a}\\\"{\"}}]", "}\n```"]);
        assert_eq!(v[0], []);
        assert_eq!(v[1], [Out::Plan("메모장 열기".into()), Out::Step(json!({"tool": "open_app", "args": {"app": "메모장"}}))]);
        assert_eq!(v[2], [Out::Step(json!({"tool": "type_text", "args": {"text": "a}\"{"}}))]);
        assert!(v[3].is_empty() && v[4].is_empty());
    }

    #[test]
    fn other_shapes() {
        assert_eq!(all(&["{\"tool\":\"click\",\"args\":{\"id\":\"e1\"}}"])[0], [Out::Step(json!({"tool": "click", "args": {"id": "e1"}}))]);
        assert_eq!(all(&["{\"done\":\"됐어요\"}"])[0], [Out::Done("됐어요".into())]);
        assert_eq!(all(&["안녕하세요. \"무엇\"을 도와드릴까요?"])[1], [Out::Done("안녕하세요. \"무엇\"을 도와드릴까요?".into())]);
        let v = all(&["{\"steps\":[{\"tool\":\"wait\",\"args\":{}},{\"tool\":\"done\",\"args\":{\"summary\":\"끝\"}}]}"]);
        assert_eq!(v[0], [Out::Step(json!({"tool": "wait", "args": {}})), Out::Done("끝".into())]);
        // 안쪽에 든 배열과 객체는 단계가 아니다
        let v = all(&["{\"steps\":[{\"tool\":\"annotate_screen\",\"args\":{\"items\":[{\"type\":\"box\"}]}}]}"]);
        assert_eq!(v[0].len(), 1);
        assert!(matches!(all(&["{\"steps\":[{\"tool\":\"cli"])[1][0], Out::Bad(_)));
    }

    #[test]
    fn answer_while_it_is_written() {
        let mut r = Reader::default();
        r.feed("{\"done\":\"합계는 12\\u003");
        assert_eq!(r.answer().as_deref(), Some("합계는 12"));
        r.feed("0이에요");
        r.feed("\"}");
        assert_eq!(r.answer(), None);
    }
}
