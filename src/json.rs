use std::collections::BTreeMap;
use std::fmt::Write as FmtWrite;

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Array(Vec<Json>),
    Object(BTreeMap<String, Json>),
}
impl Json {
    pub fn object() -> Self {
        Self::Object(BTreeMap::new())
    }
    pub fn array() -> Self {
        Self::Array(Vec::new())
    }
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Self::Object(m) => m.get(key),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        if let Self::String(s) = self {
            Some(s)
        } else {
            None
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Number(n)
                if n.is_finite()
                    && n.fract() == 0.0
                    && *n >= i64::MIN as f64
                    && *n <= i64::MAX as f64 =>
            {
                Some(*n as i64)
            }
            _ => None,
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        if let Self::Bool(v) = self {
            Some(*v)
        } else {
            None
        }
    }
    pub fn as_array(&self) -> Option<&[Json]> {
        if let Self::Array(v) = self {
            Some(v)
        } else {
            None
        }
    }
    pub fn insert(&mut self, key: impl Into<String>, value: Json) {
        if let Self::Object(m) = self {
            m.insert(key.into(), value);
        }
    }
    pub fn push(&mut self, value: Json) {
        if let Self::Array(v) = self {
            v.push(value);
        }
    }
    pub fn stringify(&self) -> String {
        let mut out = String::new();
        self.write_to(&mut out);
        out
    }
    fn write_to(&self, out: &mut String) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(v) => out.push_str(if *v { "true" } else { "false" }),
            Json::Number(v) => {
                if v.is_finite() {
                    let _ = write!(out, "{v}");
                } else {
                    out.push('0');
                }
            }
            Json::String(s) => write_string(out, s),
            Json::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write_to(out);
                }
                out.push(']');
            }
            Json::Object(map) => {
                out.push('{');
                for (i, (key, value)) in map.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_string(out, key);
                    out.push(':');
                    value.write_to(out);
                }
                out.push('}');
            }
        }
    }
}
fn write_string(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if c < ' ' => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}
pub fn parse(input: &str) -> Result<Json, String> {
    let mut parser = Parser {
        chars: input.chars().collect(),
        at: 0,
        depth: 0,
    };
    let value = parser.value()?;
    parser.space();
    if parser.at != parser.chars.len() {
        return Err(format!("unexpected content at character {}", parser.at));
    }
    Ok(value)
}
struct Parser {
    chars: Vec<char>,
    at: usize,
    depth: usize,
}
impl Parser {
    fn space(&mut self) {
        while self.at < self.chars.len() && self.chars[self.at].is_whitespace() {
            self.at += 1;
        }
    }
    fn value(&mut self) -> Result<Json, String> {
        self.space();
        if self.depth > 128 {
            return Err("JSON nesting exceeds 128 levels".into());
        }
        let c = *self.chars.get(self.at).ok_or("unexpected end of JSON")?;
        match c {
            'n' => {
                self.literal("null")?;
                Ok(Json::Null)
            }
            't' => {
                self.literal("true")?;
                Ok(Json::Bool(true))
            }
            'f' => {
                self.literal("false")?;
                Ok(Json::Bool(false))
            }
            '"' => Ok(Json::String(self.string()?)),
            '[' => self.array(),
            '{' => self.object(),
            '-' | '0'..='9' => self.number(),
            _ => Err(format!(
                "unexpected character {c:?} at character {}",
                self.at
            )),
        }
    }
    fn literal(&mut self, word: &str) -> Result<(), String> {
        for expected in word.chars() {
            if self.chars.get(self.at) != Some(&expected) {
                return Err(format!("invalid literal at character {}", self.at));
            }
            self.at += 1;
        }
        Ok(())
    }
    fn string(&mut self) -> Result<String, String> {
        self.at += 1;
        let mut out = String::new();
        while let Some(c) = self.chars.get(self.at).copied() {
            self.at += 1;
            match c {
                '"' => return Ok(out),
                '\\' => {
                    let e = *self
                        .chars
                        .get(self.at)
                        .ok_or("incomplete escape sequence")?;
                    self.at += 1;
                    match e {
                        '"' => out.push('"'),
                        '\\' => out.push('\\'),
                        '/' => out.push('/'),
                        'b' => out.push('\u{08}'),
                        'f' => out.push('\u{0c}'),
                        'n' => out.push('\n'),
                        'r' => out.push('\r'),
                        't' => out.push('\t'),
                        'u' => {
                            let first = self.hex4()?;
                            let code = if (0xd800..=0xdbff).contains(&first) {
                                if self.chars.get(self.at..self.at + 2) != Some(&['\\', 'u']) {
                                    return Err(
                                        "high surrogate is not followed by a low surrogate".into(),
                                    );
                                }
                                self.at += 2;
                                let second = self.hex4()?;
                                if !(0xdc00..=0xdfff).contains(&second) {
                                    return Err("invalid low surrogate".into());
                                }
                                0x10000 + ((first - 0xd800) << 10) + (second - 0xdc00)
                            } else if (0xdc00..=0xdfff).contains(&first) {
                                return Err("unexpected low surrogate".into());
                            } else {
                                first
                            };
                            out.push(char::from_u32(code).ok_or("invalid Unicode escape")?);
                        }
                        _ => return Err(format!("invalid escape \\{e}")),
                    }
                }
                c if c < ' ' => return Err("unescaped control character in string".into()),
                c => out.push(c),
            }
        }
        Err("unterminated JSON string".into())
    }
    fn hex4(&mut self) -> Result<u32, String> {
        let mut n = 0u32;
        for _ in 0..4 {
            let c = *self.chars.get(self.at).ok_or("incomplete Unicode escape")?;
            self.at += 1;
            n = n * 16 + c.to_digit(16).ok_or("invalid Unicode escape")?;
        }
        Ok(n)
    }
    fn array(&mut self) -> Result<Json, String> {
        self.at += 1;
        self.depth += 1;
        let mut out = Vec::new();
        self.space();
        if self.chars.get(self.at) == Some(&']') {
            self.at += 1;
            self.depth -= 1;
            return Ok(Json::Array(out));
        }
        loop {
            out.push(self.value()?);
            self.space();
            match self.chars.get(self.at) {
                Some(',') => self.at += 1,
                Some(']') => {
                    self.at += 1;
                    break;
                }
                _ => return Err(format!("expected ',' or ']' at character {}", self.at)),
            }
        }
        self.depth -= 1;
        Ok(Json::Array(out))
    }
    fn object(&mut self) -> Result<Json, String> {
        self.at += 1;
        self.depth += 1;
        let mut out = BTreeMap::new();
        self.space();
        if self.chars.get(self.at) == Some(&'}') {
            self.at += 1;
            self.depth -= 1;
            return Ok(Json::Object(out));
        }
        loop {
            self.space();
            if self.chars.get(self.at) != Some(&'"') {
                return Err(format!("expected object key at character {}", self.at));
            }
            let key = self.string()?;
            self.space();
            if self.chars.get(self.at) != Some(&':') {
                return Err(format!("expected ':' at character {}", self.at));
            }
            self.at += 1;
            let value = self.value()?;
            out.insert(key, value);
            self.space();
            match self.chars.get(self.at) {
                Some(',') => self.at += 1,
                Some('}') => {
                    self.at += 1;
                    break;
                }
                _ => return Err(format!("expected ',' or '}}' at character {}", self.at)),
            }
        }
        self.depth -= 1;
        Ok(Json::Object(out))
    }
    fn number(&mut self) -> Result<Json, String> {
        let start = self.at;
        if self.chars.get(self.at) == Some(&'-') {
            self.at += 1;
        }
        match self.chars.get(self.at) {
            Some('0') => self.at += 1,
            Some('1'..='9') => {
                self.at += 1;
                while matches!(self.chars.get(self.at), Some('0'..='9')) {
                    self.at += 1;
                }
            }
            _ => return Err("invalid number".into()),
        }
        if self.chars.get(self.at) == Some(&'.') {
            self.at += 1;
            let before = self.at;
            while matches!(self.chars.get(self.at), Some('0'..='9')) {
                self.at += 1;
            }
            if before == self.at {
                return Err("invalid fraction".into());
            }
        }
        if matches!(self.chars.get(self.at), Some('e' | 'E')) {
            self.at += 1;
            if matches!(self.chars.get(self.at), Some('+' | '-')) {
                self.at += 1;
            }
            let before = self.at;
            while matches!(self.chars.get(self.at), Some('0'..='9')) {
                self.at += 1;
            }
            if before == self.at {
                return Err("invalid exponent".into());
            }
        }
        let text: String = self.chars[start..self.at].iter().collect();
        let n: f64 = text.parse().map_err(|_| "invalid number")?;
        if !n.is_finite() {
            return Err("number is out of range".into());
        }
        Ok(Json::Number(n))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_and_escapes_json() {
        let value = parse(r#"{"message":"line\n\ud83d\ude80","array":[true,12,null]}"#).unwrap();
        let output = parse(&value.stringify()).unwrap();
        assert_eq!(value, output);
    }
    #[test]
    fn rejects_trailing_or_invalid_json() {
        assert!(parse("{} trailing").is_err());
        assert!(parse(r#""\ud800""#).is_err());
    }
}
