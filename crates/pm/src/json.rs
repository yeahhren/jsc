use anyhow::{anyhow, bail, Result};

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(String),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn parse(text: &str) -> Result<Json> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let mut p = Parser { s: text.as_bytes(), src: text, i: 0 };
        p.ws();
        let v = p.value()?;
        p.ws();
        if p.i != p.s.len() {
            bail!("unexpected trailing content at offset {}", p.i);
        }
        Ok(v)
    }

    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_obj(&self) -> Option<&Vec<(String, Json)>> {
        match self {
            Json::Obj(m) => Some(m),
            _ => None,
        }
    }

    pub fn string_map(&self) -> Vec<(String, String)> {
        match self {
            Json::Obj(m) => m.iter().filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string()))).collect(),
            _ => vec![],
        }
    }

    pub fn set(&mut self, key: &str, value: Json) {
        if let Json::Obj(m) = self {
            match m.iter_mut().find(|(k, _)| k == key) {
                Some((_, v)) => *v = value,
                None => m.push((key.to_string(), value)),
            }
        }
    }

    pub fn remove(&mut self, key: &str) -> Option<Json> {
        if let Json::Obj(m) = self {
            let at = m.iter().position(|(k, _)| k == key)?;
            return Some(m.remove(at).1);
        }
        None
    }

    pub fn get_mut(&mut self, key: &str) -> Option<&mut Json> {
        match self {
            Json::Obj(m) => m.iter_mut().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn write(&self, indent: &str) -> String {
        let mut out = String::new();
        self.emit(&mut out, indent, 0);
        out
    }

    fn emit(&self, out: &mut String, indent: &str, depth: usize) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
            Json::Num(n) => out.push_str(n),
            Json::Str(s) => out.push_str(&serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string())),
            Json::Arr(a) => {
                if a.is_empty() {
                    out.push_str("[]");
                    return;
                }
                out.push_str("[\n");
                for (i, v) in a.iter().enumerate() {
                    pad(out, indent, depth + 1);
                    v.emit(out, indent, depth + 1);
                    if i + 1 < a.len() {
                        out.push(',');
                    }
                    out.push('\n');
                }
                pad(out, indent, depth);
                out.push(']');
            }
            Json::Obj(m) => {
                if m.is_empty() {
                    out.push_str("{}");
                    return;
                }
                out.push_str("{\n");
                for (i, (k, v)) in m.iter().enumerate() {
                    pad(out, indent, depth + 1);
                    out.push_str(&serde_json::to_string(k).unwrap_or_else(|_| "\"\"".to_string()));
                    out.push_str(": ");
                    v.emit(out, indent, depth + 1);
                    if i + 1 < m.len() {
                        out.push(',');
                    }
                    out.push('\n');
                }
                pad(out, indent, depth);
                out.push('}');
            }
        }
    }
}

fn pad(out: &mut String, indent: &str, depth: usize) {
    for _ in 0..depth {
        out.push_str(indent);
    }
}

pub fn detect_indent(text: &str) -> String {
    for line in text.lines().skip(1) {
        let n = line.len() - line.trim_start().len();
        if n > 0 && !line.trim().is_empty() {
            return line[..n].to_string();
        }
    }
    "  ".to_string()
}

struct Parser<'a> {
    s: &'a [u8],
    src: &'a str,
    i: usize,
}

impl<'a> Parser<'a> {
    fn ws(&mut self) {
        while self.i < self.s.len() && matches!(self.s[self.i], b' ' | b'\t' | b'\n' | b'\r') {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> Result<()> {
        if self.s.get(self.i) == Some(&c) {
            self.i += 1;
            Ok(())
        } else {
            Err(anyhow!("expected `{}` at offset {}", c as char, self.i))
        }
    }

    fn lit(&mut self, word: &str, v: Json) -> Result<Json> {
        if self.src[self.i..].starts_with(word) {
            self.i += word.len();
            Ok(v)
        } else {
            Err(anyhow!("unexpected token at offset {}", self.i))
        }
    }

    fn value(&mut self) -> Result<Json> {
        match self.s.get(self.i) {
            Some(b'{') => {
                self.i += 1;
                let mut m = Vec::new();
                self.ws();
                if self.s.get(self.i) == Some(&b'}') {
                    self.i += 1;
                    return Ok(Json::Obj(m));
                }
                loop {
                    self.ws();
                    let k = self.string()?;
                    self.ws();
                    self.eat(b':')?;
                    self.ws();
                    let v = self.value()?;
                    match m.iter_mut().find(|(ek, _): &&mut (String, Json)| *ek == k) {
                        Some(slot) => slot.1 = v,
                        None => m.push((k, v)),
                    }
                    self.ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b'}') => {
                            self.i += 1;
                            return Ok(Json::Obj(m));
                        }
                        _ => bail!("expected `,` or `}}` at offset {}", self.i),
                    }
                }
            }
            Some(b'[') => {
                self.i += 1;
                let mut a = Vec::new();
                self.ws();
                if self.s.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(Json::Arr(a));
                }
                loop {
                    self.ws();
                    a.push(self.value()?);
                    self.ws();
                    match self.s.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(Json::Arr(a));
                        }
                        _ => bail!("expected `,` or `]` at offset {}", self.i),
                    }
                }
            }
            Some(b'"') => Ok(Json::Str(self.string()?)),
            Some(b't') => self.lit("true", Json::Bool(true)),
            Some(b'f') => self.lit("false", Json::Bool(false)),
            Some(b'n') => self.lit("null", Json::Null),
            Some(c) if *c == b'-' || c.is_ascii_digit() => {
                let start = self.i;
                self.i += 1;
                while self.i < self.s.len() && matches!(self.s[self.i], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-') {
                    self.i += 1;
                }
                Ok(Json::Num(self.src[start..self.i].to_string()))
            }
            _ => Err(anyhow!("unexpected character at offset {}", self.i)),
        }
    }

    fn string(&mut self) -> Result<String> {
        let start = self.i;
        self.eat(b'"')?;
        while self.i < self.s.len() {
            match self.s[self.i] {
                b'\\' => self.i += 2,
                b'"' => {
                    self.i += 1;
                    return serde_json::from_str(&self.src[start..self.i]).map_err(|e| anyhow!("bad string at offset {start}: {e}"));
                }
                _ => self.i += 1,
            }
        }
        bail!("unterminated string at offset {start}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_key_order_and_roundtrips() {
        let src = "{\n  \"name\": \"x\",\n  \"version\": \"1.0.0\",\n  \"scripts\": {\n    \"b\": \"1\",\n    \"a\": \"2\"\n  },\n  \"n\": 1.5e3,\n  \"list\": [\n    1,\n    \"two\",\n    null,\n    true\n  ],\n  \"empty\": {}\n}";
        let v = Json::parse(src).unwrap();
        assert_eq!(v.write("  "), src);
        let keys: Vec<_> = v.as_obj().unwrap().iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["name", "version", "scripts", "n", "list", "empty"]);
    }

    #[test]
    fn edits_in_place() {
        let mut v = Json::parse("{\"a\":1,\"b\":2}").unwrap();
        v.set("a", Json::Str("z".into()));
        v.set("c", Json::Bool(true));
        v.remove("b");
        assert_eq!(v.write("\t"), "{\n\t\"a\": \"z\",\n\t\"c\": true\n}");
    }

    #[test]
    fn handles_escapes_and_bom() {
        let v = Json::parse("\u{feff}{\"k\":\"a\\n\\u00e9\\\"\"}").unwrap();
        assert_eq!(v.get("k").unwrap().as_str().unwrap(), "a\né\"");
    }

    #[test]
    fn detects_indent() {
        assert_eq!(detect_indent("{\n\t\"a\": 1\n}"), "\t");
        assert_eq!(detect_indent("{\n    \"a\": 1\n}"), "    ");
        assert_eq!(detect_indent("{}"), "  ");
    }

    #[test]
    fn rejects_malformed() {
        assert!(Json::parse("{\"a\":}").is_err());
        assert!(Json::parse("{\"a\":1").is_err());
        assert!(Json::parse("[1,2] x").is_err());
    }
}
