//! YAML value model and frontmatter fence splitting.

use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YamlValue {
    Null,
    Bool(bool),
    Number(i64),
    String(String),
    List(Vec<YamlValue>),
    Map(BTreeMap<String, YamlValue>),
}

impl YamlValue {
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            Self::String(s) => match s.to_ascii_lowercase().as_str() {
                "true" | "yes" | "on" => Some(true),
                "false" | "no" | "off" => Some(false),
                _ => None,
            },
            _ => None,
        }
    }

    #[must_use]
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Number(n) => Some(*n),
            Self::String(s) => s.trim().parse().ok(),
            _ => None,
        }
    }

    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Map(map) => map.get(key),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_list(&self) -> Option<&[Self]> {
        match self {
            Self::List(items) => Some(items),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_map(&self) -> Option<&BTreeMap<String, Self>> {
        match self {
            Self::Map(map) => Some(map),
            _ => None,
        }
    }

    /// String or list-of-strings convenience (used by aliases/sources/applies_to).
    #[must_use]
    pub fn as_string_list(&self) -> Vec<String> {
        match self {
            Self::String(s) => vec![s.clone()],
            Self::List(items) => items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect(),
            _ => Vec::new(),
        }
    }
}

/// Split optional YAML frontmatter fenced by `---` at column 0.
/// Returns `Ok(None)` when no leading fence exists; `Err` when fence is malformed/unclosed.
pub fn split_frontmatter(content: &str) -> Result<Option<(&str, &str)>, String> {
    let mut lines = content.split_inclusive('\n');
    let Some(first) = lines.next() else {
        return Ok(None);
    };
    if first.trim_end_matches(['\r', '\n']).trim() != "---" {
        return Ok(None);
    }
    let mut offset = first.len();
    let body_start_fence = offset;
    for line in lines {
        let clean = line.trim_end_matches(['\r', '\n']);
        if clean.trim() == "---" && !clean.starts_with(' ') && !clean.starts_with('\t') {
            let front = content.get(body_start_fence..offset).unwrap_or("");
            let body_start = offset + line.len();
            let body = content.get(body_start..).unwrap_or("");
            return Ok(Some((front, body)));
        }
        offset += line.len();
    }
    Err("unterminated frontmatter fence".to_owned())
}
