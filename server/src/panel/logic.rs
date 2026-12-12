//! The flow editor's small language: `{name}` lookups with lists and fields
//! (`{args[0]}`, `{list[-1]}`, `{list.count}`, `{result.price}`), and expressions for
//! the If / Calculate boxes (`{args.count} >= 1 and {user} != "Bob"`, `({score} + 5) * 2`).
//!
//! Lists are kept as JSON arrays (`["a","b"]`). A plain text indexed like a list is
//! split on spaces, so `{args[0]}` is the first word after a command.

use serde_json::Value;
use std::collections::BTreeMap;

pub type Vars = BTreeMap<String, String>;

/// A text as a list: a JSON array, else its words.
pub fn as_list(s: &str) -> Vec<String> {
    let t = s.trim();
    if t.starts_with('[') {
        if let Ok(Value::Array(a)) = serde_json::from_str::<Value>(t) {
            return a.iter().map(value_text).collect();
        }
    }
    t.split_whitespace().map(String::from).collect()
}

/// A text as a list, split the way a person chose (lines, commas, spaces or a JSON list).
pub fn split(s: &str, sep: &str) -> Vec<String> {
    let t = s.trim();
    if t.starts_with('[') {
        if let Ok(Value::Array(a)) = serde_json::from_str::<Value>(t) {
            return a.iter().map(value_text).collect();
        }
    }
    let parts: Vec<String> = match sep {
        "lines" => t.lines().map(String::from).collect(),
        "comma" => t.split(',').map(String::from).collect(),
        "spaces" => t.split_whitespace().map(String::from).collect(),
        other if !other.is_empty() => t.split(other).map(String::from).collect(),
        // guess: lines, then commas, then spaces
        _ if t.contains('\n') => t.lines().map(String::from).collect(),
        _ if t.contains(',') => t.split(',').map(String::from).collect(),
        _ => t.split_whitespace().map(String::from).collect(),
    };
    parts
        .into_iter()
        .map(|p| p.trim().to_string())
        .filter(|p| !p.is_empty())
        .collect()
}

pub fn list_text(items: &[String]) -> String {
    serde_json::to_string(items).unwrap_or_else(|_| "[]".into())
}

fn value_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// `name`, `name[0]`, `name[-1]`, `name.count`, `name.key`, `name[2].key`…
pub fn resolve(expr: &str, ctx: &Vars, vars: &Vars) -> Option<String> {
    let expr = expr.trim();
    let end = expr.find(['[', '.']).unwrap_or(expr.len());
    let (name, mut rest) = expr.split_at(end);
    let mut cur = ctx.get(name).or_else(|| vars.get(name))?.clone();
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix('[') {
            let close = r.find(']')?;
            let idx: i64 = r[..close].trim().parse().ok()?;
            let list = as_list(&cur);
            let i = if idx < 0 { list.len() as i64 + idx } else { idx };
            cur = if i >= 0 { list.get(i as usize).cloned().unwrap_or_default() } else { String::new() };
            rest = &r[close + 1..];
        } else if let Some(r) = rest.strip_prefix('.') {
            let end = r.find(['[', '.']).unwrap_or(r.len());
            let key = &r[..end];
            rest = &r[end..];
            cur = match key {
                "count" | "length" | "size" => {
                    if cur.trim().starts_with('[') || !cur.trim().starts_with('{') {
                        as_list(&cur).len().to_string()
                    } else {
                        "0".into()
                    }
                }
                "chars" => cur.chars().count().to_string(),
                "upper" => cur.to_uppercase(),
                "lower" => cur.to_lowercase(),
                "trim" => cur.trim().to_string(),
                "first" => as_list(&cur).first().cloned().unwrap_or_default(),
                "last" => as_list(&cur).last().cloned().unwrap_or_default(),
                "rest" => as_list(&cur).get(1..).map(|r| r.join(" ")).unwrap_or_default(),
                _ => match serde_json::from_str::<Value>(&cur) {
                    Ok(Value::Object(o)) => o.get(key).map(value_text).unwrap_or_default(),
                    _ => String::new(),
                },
            };
        } else {
            return None;
        }
    }
    Some(cur)
}

// ------------------------------------------------------------------ expressions

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Num(f64),
    Str(String),
    Word(String),
    Op(String),
    LParen,
    RParen,
}

fn lex(s: &str) -> Result<Vec<Tok>, String> {
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < c.len() {
        let ch = c[i];
        if ch.is_whitespace() {
            i += 1;
        } else if ch == '"' || ch == '\'' {
            let q = ch;
            let mut t = String::new();
            i += 1;
            while i < c.len() && c[i] != q {
                t.push(c[i]);
                i += 1;
            }
            if i >= c.len() {
                return Err("a text in quotes isn't closed".into());
            }
            i += 1;
            out.push(Tok::Str(t));
        } else if ch == '(' {
            out.push(Tok::LParen);
            i += 1;
        } else if ch == ')' {
            out.push(Tok::RParen);
            i += 1;
        } else if ch.is_ascii_digit()
            || (ch == '.' && i + 1 < c.len() && c[i + 1].is_ascii_digit())
        {
            let st = i;
            while i < c.len() && (c[i].is_ascii_digit() || c[i] == '.') {
                i += 1;
            }
            let t: String = c[st..i].iter().collect();
            out.push(Tok::Num(t.parse().map_err(|_| format!("bad number {t}"))?));
        } else if "=!<>&|".contains(ch) {
            let two: String = c[i..(i + 2).min(c.len())].iter().collect();
            if ["==", "!=", "<=", ">=", "&&", "||"].contains(&two.as_str()) {
                out.push(Tok::Op(two));
                i += 2;
            } else {
                out.push(Tok::Op(ch.to_string()));
                i += 1;
            }
        } else if "+-*/%".contains(ch) {
            out.push(Tok::Op(ch.to_string()));
            i += 1;
        } else {
            let st = i;
            while i < c.len()
                && !c[i].is_whitespace()
                && !"()=!<>&|+-*/%\"'".contains(c[i])
            {
                i += 1;
            }
            out.push(Tok::Word(c[st..i].iter().collect()));
        }
    }
    Ok(out)
}

#[derive(Debug, Clone)]
enum Val {
    N(f64),
    S(String),
    B(bool),
}

impl Val {
    fn num(&self) -> Option<f64> {
        match self {
            Val::N(n) => Some(*n),
            Val::S(s) => s.trim().replace(',', ".").parse().ok(),
            Val::B(b) => Some(if *b { 1.0 } else { 0.0 }),
        }
    }
    fn truthy(&self) -> bool {
        match self {
            Val::B(b) => *b,
            Val::N(n) => *n != 0.0,
            Val::S(s) => {
                let t = s.trim().to_lowercase();
                !(t.is_empty() || t == "false" || t == "0" || t == "no" || t == "não" || t == "[]")
            }
        }
    }
    fn text(&self) -> String {
        match self {
            Val::N(n) => fmt_num(*n),
            Val::S(s) => s.clone(),
            Val::B(b) => b.to_string(),
        }
    }
}

pub fn fmt_num(n: f64) -> String {
    if n.fract() == 0.0 && n.abs() < 1e15 {
        format!("{}", n as i64)
    } else {
        let s = format!("{n:.4}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

struct P {
    t: Vec<Tok>,
    i: usize,
}

impl P {
    fn peek(&self) -> Option<&Tok> {
        self.t.get(self.i)
    }
    fn word_is(&self, w: &[&str]) -> bool {
        matches!(self.peek(), Some(Tok::Word(x)) if w.contains(&x.to_lowercase().as_str()))
            || matches!(self.peek(), Some(Tok::Op(x)) if w.contains(&x.as_str()))
    }
    fn or(&mut self) -> Result<Val, String> {
        let mut l = self.and()?;
        while self.word_is(&["or", "ou", "||"]) {
            self.i += 1;
            let r = self.and()?;
            l = Val::B(l.truthy() || r.truthy());
        }
        Ok(l)
    }
    fn and(&mut self) -> Result<Val, String> {
        let mut l = self.not()?;
        while self.word_is(&["and", "e", "&&"]) {
            self.i += 1;
            let r = self.not()?;
            l = Val::B(l.truthy() && r.truthy());
        }
        Ok(l)
    }
    fn not(&mut self) -> Result<Val, String> {
        if self.word_is(&["not", "não", "nao", "!"]) {
            self.i += 1;
            let v = self.not()?;
            return Ok(Val::B(!v.truthy()));
        }
        self.cmp()
    }
    fn cmp(&mut self) -> Result<Val, String> {
        let l = self.add()?;
        let op = match self.peek() {
            Some(Tok::Op(o)) if ["=", "==", "!=", "<", ">", "<=", ">="].contains(&o.as_str()) => o.clone(),
            Some(Tok::Word(w)) => {
                let w = w.to_lowercase();
                if [
                    "contains", "contém", "contem", "startswith", "começa", "comeca", "endswith",
                    "acaba", "in", "em",
                ]
                .contains(&w.as_str())
                {
                    w
                } else {
                    return Ok(l);
                }
            }
            _ => return Ok(l),
        };
        self.i += 1;
        let r = self.add()?;
        let (ls, rs) = (l.text(), r.text());
        let num = l.num().zip(r.num());
        let ci = |a: &str, b: &str| a.trim().to_lowercase() == b.trim().to_lowercase();
        let b = match op.as_str() {
            "=" | "==" => num.map(|(a, b)| a == b).unwrap_or_else(|| ci(&ls, &rs)),
            "!=" => !num.map(|(a, b)| a == b).unwrap_or_else(|| ci(&ls, &rs)),
            "<" | ">" | "<=" | ">=" => {
                let o = match num {
                    Some((a, b)) => a.partial_cmp(&b),
                    None => Some(ls.to_lowercase().cmp(&rs.to_lowercase())),
                };
                match (op.as_str(), o) {
                    ("<", Some(std::cmp::Ordering::Less)) => true,
                    (">", Some(std::cmp::Ordering::Greater)) => true,
                    ("<=", Some(o)) => o != std::cmp::Ordering::Greater,
                    (">=", Some(o)) => o != std::cmp::Ordering::Less,
                    _ => false,
                }
            }
            "contains" | "contém" | "contem" => {
                if ls.trim().starts_with('[') {
                    as_list(&ls).iter().any(|x| ci(x, &rs))
                } else {
                    ls.to_lowercase().contains(&rs.to_lowercase())
                }
            }
            "startswith" | "começa" | "comeca" => ls.to_lowercase().starts_with(&rs.to_lowercase()),
            "endswith" | "acaba" => ls.to_lowercase().ends_with(&rs.to_lowercase()),
            // "a in [list]" / "a in a,b,c"
            _ => {
                let items = if rs.trim().starts_with('[') {
                    as_list(&rs)
                } else {
                    split(&rs, "comma")
                };
                items.iter().any(|x| ci(x, &ls))
            }
        };
        Ok(Val::B(b))
    }
    fn add(&mut self) -> Result<Val, String> {
        let mut l = self.mul()?;
        while let Some(Tok::Op(o)) = self.peek().cloned() {
            if o != "+" && o != "-" {
                break;
            }
            self.i += 1;
            let r = self.mul()?;
            l = match (l.num(), r.num()) {
                (Some(a), Some(b)) => Val::N(if o == "+" { a + b } else { a - b }),
                // text + text joins them
                _ if o == "+" => Val::S(format!("{}{}", l.text(), r.text())),
                _ => return Err(format!("can't subtract \"{}\"", r.text())),
            };
        }
        Ok(l)
    }
    fn mul(&mut self) -> Result<Val, String> {
        let mut l = self.unary()?;
        while let Some(Tok::Op(o)) = self.peek().cloned() {
            if !["*", "/", "%"].contains(&o.as_str()) {
                break;
            }
            self.i += 1;
            let r = self.unary()?;
            let (a, b) = l
                .num()
                .zip(r.num())
                .ok_or_else(|| format!("\"{}\" {o} \"{}\" needs numbers", l.text(), r.text()))?;
            l = Val::N(match o.as_str() {
                "*" => a * b,
                "/" if b == 0.0 => return Err("division by zero".into()),
                "/" => a / b,
                _ if b == 0.0 => return Err("division by zero".into()),
                _ => a % b,
            });
        }
        Ok(l)
    }
    fn unary(&mut self) -> Result<Val, String> {
        if let Some(Tok::Op(o)) = self.peek() {
            if o == "-" {
                self.i += 1;
                let v = self.unary()?;
                return Ok(Val::N(-v.num().ok_or("minus needs a number")?));
            }
        }
        self.atom()
    }
    fn atom(&mut self) -> Result<Val, String> {
        let t = self.peek().cloned().ok_or("the expression ends too soon")?;
        self.i += 1;
        Ok(match t {
            Tok::Num(n) => Val::N(n),
            Tok::Str(s) => Val::S(s),
            Tok::LParen => {
                let v = self.or()?;
                if self.peek() != Some(&Tok::RParen) {
                    return Err("a ( isn't closed".into());
                }
                self.i += 1;
                v
            }
            Tok::Word(w) => match w.to_lowercase().as_str() {
                "true" | "verdade" | "sim" | "yes" => Val::B(true),
                "false" | "falso" | "no" => Val::B(false),
                // round(x), floor(x), ceil(x), abs(x), random(a b)
                f @ ("round" | "floor" | "ceil" | "abs" | "sqrt") if self.peek() == Some(&Tok::LParen) => {
                    self.i += 1;
                    let v = self.or()?.num().ok_or("needs a number")?;
                    if self.peek() != Some(&Tok::RParen) {
                        return Err("a ( isn't closed".into());
                    }
                    self.i += 1;
                    Val::N(match f {
                        "round" => v.round(),
                        "floor" => v.floor(),
                        "ceil" => v.ceil(),
                        "abs" => v.abs(),
                        _ => v.sqrt(),
                    })
                }
                _ => Val::S(w),
            },
            other => return Err(format!("didn't expect {other:?}")),
        })
    }
}

fn parse(src: &str) -> Result<Val, String> {
    let t = lex(src)?;
    if t.is_empty() {
        return Ok(Val::S(String::new()));
    }
    let mut p = P { t, i: 0 };
    let v = p.or()?;
    if p.i < p.t.len() {
        return Err(format!("didn't understand the end of \"{src}\""));
    }
    Ok(v)
}

/// An If: true or false. `src` is already filled ({…} replaced).
pub fn truth(src: &str) -> Result<bool, String> {
    parse(src).map(|v| v.truthy())
}

/// A Calculate: the number (or text) it comes to.
pub fn value(src: &str) -> Result<String, String> {
    parse(src).map(|v| v.text())
}

/// Inside a filled text a value may contain spaces or quotes: quote it so the
/// expression sees one piece. Used when filling If / Calculate boxes.
pub fn quote(v: &str) -> String {
    if v.parse::<f64>().is_ok() {
        v.to_string()
    } else {
        format!("\"{}\"", v.replace('"', "'"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vars(kv: &[(&str, &str)]) -> Vars {
        kv.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    #[test]
    fn lookups() {
        let c = vars(&[("args", "play lofi  radio"), ("list", r#"["a","b","c"]"#), ("r", r#"{"price":3.5}"#)]);
        let v = Vars::new();
        assert_eq!(resolve("args[0]", &c, &v).unwrap(), "play");
        assert_eq!(resolve("args[2]", &c, &v).unwrap(), "radio");
        assert_eq!(resolve("args[9]", &c, &v).unwrap(), "");
        assert_eq!(resolve("args.count", &c, &v).unwrap(), "3");
        assert_eq!(resolve("args.rest", &c, &v).unwrap(), "lofi radio");
        assert_eq!(resolve("list[-1]", &c, &v).unwrap(), "c");
        assert_eq!(resolve("list.count", &c, &v).unwrap(), "3");
        assert_eq!(resolve("r.price", &c, &v).unwrap(), "3.5");
        assert!(resolve("nope", &c, &v).is_none());
    }

    #[test]
    fn expressions() {
        assert!(truth("3 >= 1 and \"Bob\" != \"Ana\"").unwrap());
        assert!(truth("not (2 > 3) or false").unwrap());
        assert!(truth("\"Hello World\" contains world").unwrap());
        assert!(truth("rock in rock,paper,scissors").unwrap());
        assert!(truth("10 = 10.0").unwrap());
        assert!(!truth("\"\"").unwrap());
        assert!(truth("2 > 1 e 1 < 2").unwrap());
        assert_eq!(value("(3 + 4) * 2").unwrap(), "14");
        assert_eq!(value("10 / 4").unwrap(), "2.5");
        assert_eq!(value("round(2.6) + 1").unwrap(), "4");
        assert_eq!(value("\"a\" + \"b\"").unwrap(), "ab");
        assert!(value("1 / 0").is_err());
    }

    #[test]
    fn splitting() {
        assert_eq!(split("a, b ,c", ""), vec!["a", "b", "c"]);
        assert_eq!(split("x\ny", ""), vec!["x", "y"]);
        assert_eq!(split(r#"["p","q"]"#, "lines"), vec!["p", "q"]);
    }
}
