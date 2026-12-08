//! Lightweight, gettext-style translations.
//!
//! The source code is written in English and every user-facing string goes
//! through [`t`] (or the [`tr!`] macro when it has placeholders). Each extra
//! language is a JSON file in `client/locales/` that maps the English text to
//! the translated text. Missing entries fall back to English.
//!
//! Adding a language:
//! 1. Copy `client/locales/pt.json` to `client/locales/<code>.json` and translate the values.
//! 2. Add a line to [`LOCALES`] below.
//!
//! Placeholders: `{}` is replaced by the arguments in order. Translations may
//! reorder them with `{0}`, `{1}`, … (zero-based).

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::OnceLock;

pub struct Locale {
    /// BCP-47-ish code stored in the settings ("en", "pt").
    pub code: &'static str,
    /// Name shown in the language picker, in its own language.
    pub name: &'static str,
    /// JSON object: English source text -> translated text. Empty for English.
    json: &'static str,
}

pub const LOCALES: &[Locale] = &[
    Locale {
        code: "en",
        name: "English",
        json: "",
    },
    Locale {
        code: "pt",
        name: "Português",
        json: include_str!("../locales/pt.json"),
    },
];

static CURRENT: AtomicUsize = AtomicUsize::new(0);
static TABLES: OnceLock<Vec<HashMap<String, &'static str>>> = OnceLock::new();

fn tables() -> &'static Vec<HashMap<String, &'static str>> {
    TABLES.get_or_init(|| {
        LOCALES
            .iter()
            .map(|l| {
                if l.json.is_empty() {
                    return HashMap::new();
                }
                let parsed: HashMap<String, String> =
                    serde_json::from_str(l.json).unwrap_or_else(|e| {
                        log::error!("invalid locale file {}: {e}", l.code);
                        HashMap::new()
                    });
                parsed
                    .into_iter()
                    .filter(|(k, v)| !k.starts_with('_') && !v.is_empty())
                    .map(|(k, v)| (k, &*Box::leak(v.into_boxed_str())))
                    .collect()
            })
            .collect()
    })
}

/// Selects the active language by code. Unknown codes fall back to English.
pub fn set_language(code: &str) {
    let idx = LOCALES.iter().position(|l| l.code == code).unwrap_or(0);
    CURRENT.store(idx, Ordering::Relaxed);
}

#[allow(dead_code)]
pub fn current_language() -> &'static str {
    LOCALES[CURRENT.load(Ordering::Relaxed)].code
}

/// Translates a static English string.
pub fn t(s: &'static str) -> &'static str {
    let idx = CURRENT.load(Ordering::Relaxed);
    if idx == 0 {
        return s;
    }
    tables()
        .get(idx)
        .and_then(|m| m.get(s).copied())
        .unwrap_or(s)
}

/// Translates a dynamic string (for example a message sent by the server).
pub fn t_dyn(s: &str) -> String {
    let idx = CURRENT.load(Ordering::Relaxed);
    if idx == 0 {
        return s.to_string();
    }
    tables()
        .get(idx)
        .and_then(|m| m.get(s).copied())
        .unwrap_or(s)
        .to_string()
}

/// Fills `{}` (in order) and `{0}`, `{1}`… (by index) in an already translated template.
pub fn fill(template: &str, args: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(template.len() + 16);
    let mut next = 0usize;
    let mut chars = template.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c == '{' {
            let rest = &template[i + 1..];
            if let Some(end) = rest.find('}') {
                let inner = &rest[..end];
                let idx = if inner.is_empty() {
                    let n = next;
                    next += 1;
                    Some(n)
                } else {
                    inner.parse::<usize>().ok()
                };
                if let Some(n) = idx {
                    if let Some(a) = args.get(n) {
                        out.push_str(&a.to_string());
                    }
                    for _ in 0..=end {
                        chars.next();
                    }
                    continue;
                }
            }
        }
        out.push(c);
    }
    out
}

/// `tr!("Connected to {} as {}", server, nick)` → translated + filled `String`.
#[macro_export]
macro_rules! tr {
    ($s:literal $(, $a:expr)* $(,)?) => {
        $crate::i18n::fill($crate::i18n::t($s), &[$(&$a as &dyn ::std::fmt::Display),*])
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_placeholders() {
        assert_eq!(fill("{} of {}", &[&1, &2]), "1 of 2");
        assert_eq!(fill("{1} before {0}", &[&"a", &"b"]), "b before a");
        assert_eq!(fill("no args", &[]), "no args");
    }

    #[test]
    fn portuguese_table_loads() {
        let pt = &tables()[1];
        assert!(!pt.is_empty(), "pt.json should have entries");
        for (k, v) in pt {
            let count = |s: &str| {
                s.matches("{}").count() + (0..9).filter(|i| s.contains(&format!("{{{i}}}"))).count()
            };
            assert_eq!(count(k), count(v), "placeholder mismatch in '{k}' -> '{v}'");
        }
    }
}
