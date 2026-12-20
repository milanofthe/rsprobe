//! JSON: a reader for records and traces. Numbers keep their text.

use crate::Result;

/// A JSON value; numbers as written, object members in document order.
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
    /// The value of a document.
    pub fn parse(text: &str) -> Result<Json> {
        let mut p = Parser {
            b: text.as_bytes(),
            i: 0,
            depth: 0,
        };
        let v = p.value()?;
        p.ws();
        if p.i < p.b.len() {
            return Err(p.err("trailing characters"));
        }
        Ok(v)
    }

    /// The member `key` of an object.
    pub fn get(&self, key: &str) -> Option<&Json> {
        self.members()?.iter().find(|m| m.0 == key).map(|m| &m.1)
    }

    /// A number.
    pub fn f64(&self) -> Option<f64> {
        let Json::Num(t) = self else { return None };
        t.parse().ok()
    }

    /// A non-negative integer.
    pub fn u64(&self) -> Option<u64> {
        let Json::Num(t) = self else { return None };
        let x = self.f64()?;
        t.parse()
            .ok()
            .or((x >= 0.0 && x.fract() == 0.0 && x < 1.8e19).then_some(x as u64))
    }

    /// A string.
    pub fn str(&self) -> Option<&str> {
        let Json::Str(s) = self else { return None };
        Some(s)
    }

    /// The elements of an array.
    pub fn arr(&self) -> Option<&[Json]> {
        let Json::Arr(a) = self else { return None };
        Some(a)
    }

    /// The members of an object.
    pub fn members(&self) -> Option<&[(String, Json)]> {
        let Json::Obj(o) = self else { return None };
        Some(o)
    }
}

const MAX_DEPTH: usize = 256;

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
    depth: usize,
}

impl Parser<'_> {
    fn err(&self, what: &str) -> String {
        format!("JSON: {what} at byte {}", self.i)
    }

    fn ws(&mut self) {
        while matches!(self.b.get(self.i), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.i += 1;
        }
    }

    fn eat(&mut self, s: &str) -> bool {
        self.ws();
        let hit = self.b[self.i..].starts_with(s.as_bytes());
        self.i += if hit { s.len() } else { 0 };
        hit
    }

    fn list<T>(
        &mut self,
        close: &str,
        mut item: impl FnMut(&mut Self) -> Result<T>,
    ) -> Result<Vec<T>> {
        let mut out = Vec::new();
        if self.eat(close) {
            return Ok(out);
        }
        loop {
            out.push(item(self)?);
            if self.eat(close) {
                return Ok(out);
            }
            if !self.eat(",") {
                return Err(self.err(&format!("expected ',' or '{close}'")));
            }
        }
    }

    fn value(&mut self) -> Result<Json> {
        if self.depth >= MAX_DEPTH {
            return Err(self.err("nesting too deep"));
        }
        if self.eat("{") {
            self.depth += 1;
            let member = |p: &mut Self| {
                let k = p.string()?;
                if !p.eat(":") {
                    return Err(p.err("expected ':'"));
                }
                Ok((k, p.value()?))
            };
            let res = self.list("}", member).map(Json::Obj);
            self.depth -= 1;
            return res;
        }
        if self.eat("[") {
            self.depth += 1;
            let res = self.list("]", Self::value).map(Json::Arr);
            self.depth -= 1;
            return res;
        }
        for (word, v) in [
            ("null", Json::Null),
            ("true", Json::Bool(true)),
            ("false", Json::Bool(false)),
        ] {
            if self.eat(word) {
                return Ok(v);
            }
        }
        if self.b.get(self.i) == Some(&b'"') {
            return self.string().map(Json::Str);
        }
        let start = self.i;
        while matches!(
            self.b.get(self.i),
            Some(b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E')
        ) {
            self.i += 1;
        }
        let t = std::str::from_utf8(&self.b[start..self.i]).unwrap_or("");
        t.parse::<f64>()
            .map(|_| Json::Num(t.into()))
            .map_err(|_| self.err("expected a value"))
    }

    fn string(&mut self) -> Result<String> {
        if !self.eat("\"") {
            return Err(self.err("expected a string"));
        }
        let mut out = Vec::new();
        loop {
            let c = *self
                .b
                .get(self.i)
                .ok_or_else(|| self.err("unterminated string"))?;
            self.i += 1;
            let e = match c {
                b'"' => return String::from_utf8(out).map_err(|_| self.err("invalid UTF-8")),
                b'\\' => *self
                    .b
                    .get(self.i)
                    .ok_or_else(|| self.err("unterminated string"))?,
                c if c < 0x20 => return Err(self.err("unescaped control character")),
                c => {
                    out.push(c);
                    continue;
                }
            };
            self.i += 1;
            let c = match e {
                b'n' => '\n',
                b't' => '\t',
                b'r' => '\r',
                b'b' => '\u{8}',
                b'f' => '\u{c}',
                b'"' | b'\\' | b'/' => e as char,
                b'u' => self.unicode()?,
                _ => return Err(self.err("invalid escape")),
            };
            out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
        }
    }

    fn unicode(&mut self) -> Result<char> {
        let hex = |p: &mut Self| {
            let u =
                p.b.get(p.i..p.i + 4)
                    .and_then(|h| u32::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
            p.i += 4;
            u.ok_or_else(|| p.err("invalid \\u escape"))
        };
        let u = hex(self)?;
        if (0xd800..0xdc00).contains(&u) && self.b[self.i..].starts_with(b"\\u") {
            self.i += 2;
            let low = hex(self)?;
            if !(0xdc00..0xe000).contains(&low) {
                return Err(self.err("invalid low surrogate"));
            }
            return Ok(
                char::from_u32(0x10000 + ((u - 0xd800) << 10) + (low - 0xdc00))
                    .unwrap_or('\u{fffd}'),
            );
        }
        Ok(char::from_u32(u).unwrap_or('\u{fffd}'))
    }
}
