//! Flow-style YAML collection parser (`[...]`, `{...}`, quoted scalars).

use std::collections::BTreeMap;

use crate::mini_yaml::{scalar_value, unquote_scalar};
use crate::mini_yaml_value::YamlValue;

pub(super) struct FlowParser {
    pub(super) chars: Vec<char>,
    pub(super) pos: usize,
}

impl FlowParser {
    pub(super) fn new(input: &str) -> Self {
        Self {
            chars: input.chars().collect(),
            pos: 0,
        }
    }

    pub(super) fn skip_ws(&mut self) {
        while self.chars.get(self.pos).is_some_and(|c| c.is_whitespace()) {
            self.pos += 1;
        }
    }

    pub(super) fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    pub(super) fn parse_value(&mut self) -> Result<YamlValue, String> {
        self.skip_ws();
        match self.peek() {
            Some('[') => self.parse_list(),
            Some('{') => self.parse_map(),
            Some('"') | Some('\'') => self.parse_quoted(),
            Some(_) => self.parse_plain(),
            None => Err("unexpected end of flow YAML".to_owned()),
        }
    }

    fn parse_quoted(&mut self) -> Result<YamlValue, String> {
        let quote = self.peek().unwrap_or('"');
        self.pos += 1;
        let mut raw = String::new();
        raw.push(quote);
        let mut escaped = false;
        while let Some(ch) = self.peek() {
            self.pos += 1;
            raw.push(ch);
            if escaped {
                escaped = false;
                continue;
            }
            if ch == '\\' && quote == '"' {
                escaped = true;
                continue;
            }
            if ch == quote {
                return Ok(YamlValue::String(unquote_scalar(&raw)?));
            }
        }
        Err("unterminated quoted scalar in flow YAML".to_owned())
    }

    fn parse_plain(&mut self) -> Result<YamlValue, String> {
        let mut raw = String::new();
        while let Some(ch) = self.peek() {
            if matches!(ch, ',' | ']' | '}') {
                break;
            }
            raw.push(ch);
            self.pos += 1;
        }
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err("empty value in flow YAML".to_owned());
        }
        Ok(scalar_value(trimmed))
    }

    fn parse_list(&mut self) -> Result<YamlValue, String> {
        self.pos += 1;
        let mut items = Vec::new();
        loop {
            self.skip_ws();
            match self.peek() {
                Some(']') => {
                    self.pos += 1;
                    return Ok(YamlValue::List(items));
                }
                None => return Err("unclosed flow list".to_owned()),
                _ => {
                    items.push(self.parse_value()?);
                    self.skip_ws();
                    match self.peek() {
                        Some(',') => self.pos += 1,
                        Some(']') => {}
                        _ => return Err("expected ',' or ']' in flow list".to_owned()),
                    }
                }
            }
        }
    }

    fn parse_map(&mut self) -> Result<YamlValue, String> {
        self.pos += 1;
        let mut map = BTreeMap::new();
        loop {
            self.skip_ws();
            match self.peek() {
                Some('}') => {
                    self.pos += 1;
                    return Ok(YamlValue::Map(map));
                }
                None => return Err("unclosed flow map".to_owned()),
                _ => {
                    let mut key_raw = String::new();
                    while let Some(ch) = self.peek() {
                        if ch == ':' {
                            break;
                        }
                        if matches!(ch, ',' | '}' | ']') {
                            return Err("expected ':' in flow map".to_owned());
                        }
                        key_raw.push(ch);
                        self.pos += 1;
                    }
                    let key = unquote_scalar(key_raw.trim())?;
                    if self.peek() != Some(':') {
                        return Err("expected ':' in flow map".to_owned());
                    }
                    self.pos += 1;
                    self.skip_ws();
                    let value = match self.peek() {
                        Some(',') | Some('}') => YamlValue::Null,
                        _ => self.parse_value()?,
                    };
                    map.insert(key, value);
                    self.skip_ws();
                    match self.peek() {
                        Some(',') => self.pos += 1,
                        Some('}') => {}
                        _ => return Err("expected ',' or '}' in flow map".to_owned()),
                    }
                }
            }
        }
    }
}
