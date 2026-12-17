//! Minimal YAML frontmatter subset parser (maps, lists, block scalars) with
//! strict errors for malformed input (zero I/O).

use std::collections::BTreeMap;

use crate::mini_yaml_flow::FlowParser;
pub use crate::mini_yaml_value::{YamlValue, split_frontmatter};

#[derive(Debug, Clone)]
struct Cursor<'a> {
    lines: Vec<&'a str>,
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn skip_blank(&mut self) {
        while let Some(line) = self.lines.get(self.pos) {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&mut self) -> Option<(usize, String)> {
        self.skip_blank();
        let line = *self.lines.get(self.pos)?;
        let indent = line.chars().take_while(|c| *c == ' ').count();
        let content = line.get(indent..).unwrap_or("").trim_end().to_owned();
        Some((indent, content))
    }
}

/// Parse YAML text into a `YamlValue`.
pub fn parse_yaml(input: &str) -> Result<YamlValue, String> {
    let lines: Vec<&str> = input
        .lines()
        .map(|line| line.trim_end_matches('\r'))
        .collect();
    let mut cursor = Cursor { lines, pos: 0 };
    let Some((indent, _)) = cursor.peek() else {
        return Ok(YamlValue::Map(BTreeMap::new()));
    };
    let value = parse_node(&mut cursor, indent)?;
    cursor.skip_blank();
    if cursor.pos < cursor.lines.len() {
        return Err("unexpected trailing YAML content".to_owned());
    }
    Ok(value)
}

fn parse_node(cursor: &mut Cursor<'_>, min_indent: usize) -> Result<YamlValue, String> {
    let Some((indent, content)) = cursor.peek() else {
        return Ok(YamlValue::Null);
    };
    if indent < min_indent {
        return Ok(YamlValue::Null);
    }
    if content == "-" || content.starts_with("- ") {
        parse_list(cursor, indent)
    } else {
        parse_map(cursor, indent, None)
    }
}

fn parse_map(
    cursor: &mut Cursor<'_>,
    indent: usize,
    first_entry: Option<(String, String)>,
) -> Result<YamlValue, String> {
    let mut map = BTreeMap::new();
    if let Some((key, raw)) = first_entry {
        let value = parse_entry_value(cursor, indent, raw)?;
        map.insert(key, value);
    }
    while let Some((cur_indent, content)) = cursor.peek() {
        if cur_indent < indent
            || (cur_indent == indent && (content == "-" || content.starts_with("- ")))
        {
            break;
        }
        if cur_indent > indent {
            return Err(format!("unexpected indentation in YAML map: {content}"));
        }
        let Some((key_part, raw_value)) = split_key_value(&content) else {
            return Err(format!("expected 'key: value' in YAML, got: {content}"));
        };
        cursor.pos += 1;
        let key = unquote_scalar(key_part.trim())?;
        let value = parse_entry_value(cursor, indent, raw_value.trim().to_owned())?;
        map.insert(key, value);
    }
    Ok(YamlValue::Map(map))
}

fn parse_list(cursor: &mut Cursor<'_>, indent: usize) -> Result<YamlValue, String> {
    let mut items = Vec::new();
    while let Some((cur_indent, content)) = cursor.peek() {
        if cur_indent != indent || !(content == "-" || content.starts_with("- ")) {
            break;
        }
        cursor.pos += 1;
        let after = content
            .strip_prefix('-')
            .unwrap_or("")
            .trim_start()
            .to_owned();
        if after.is_empty() {
            let next = cursor.peek();
            let value = match next {
                Some((next_indent, _)) if next_indent > indent => parse_node(cursor, next_indent)?,
                _ => YamlValue::Null,
            };
            items.push(value);
            continue;
        }
        if let Some((key_part, raw_value)) = split_key_value(&after) {
            let key = unquote_scalar(key_part.trim())?;
            let value = parse_entry_value(cursor, indent, raw_value.trim().to_owned())?;
            let mut map = BTreeMap::new();
            map.insert(key, value);
            // Remaining keys of this list item are indented deeper than the dash.
            let item_map = parse_map(cursor, indent + 2, None)?;
            if let YamlValue::Map(extra) = item_map {
                for (k, v) in extra {
                    map.insert(k, v);
                }
            }
            items.push(YamlValue::Map(map));
            continue;
        }
        items.push(parse_inline_value(&after)?);
    }
    Ok(YamlValue::List(items))
}

fn parse_entry_value(
    cursor: &mut Cursor<'_>,
    parent_indent: usize,
    raw: String,
) -> Result<YamlValue, String> {
    if raw == "|" || raw == ">" || raw == "|-" || raw == ">-" {
        return parse_block_scalar(
            cursor,
            parent_indent,
            raw.starts_with('>'),
            raw.ends_with('-'),
        );
    }
    if raw.is_empty() {
        let next = cursor.peek();
        return match next {
            Some((next_indent, _)) if next_indent > parent_indent => {
                parse_node(cursor, next_indent)
            }
            _ => Ok(YamlValue::Null),
        };
    }
    parse_inline_value(&raw)
}

fn parse_block_scalar(
    cursor: &mut Cursor<'_>,
    parent_indent: usize,
    folded: bool,
    strip_trailing: bool,
) -> Result<YamlValue, String> {
    let mut collected: Vec<String> = Vec::new();
    let mut block_indent: Option<usize> = None;
    while cursor.pos < cursor.lines.len() {
        let line = *cursor.lines.get(cursor.pos).unwrap_or(&"");
        if line.trim().is_empty() {
            collected.push(String::new());
            cursor.pos += 1;
            continue;
        }
        let indent = line.chars().take_while(|c| *c == ' ').count();
        if indent <= parent_indent {
            break;
        }
        let base = *block_indent.get_or_insert(indent);
        let slice = line.get(indent.min(base)..).unwrap_or(line);
        let start = base.min(indent);
        let text = line.get(start..).unwrap_or(slice).to_owned();
        collected.push(text);
        cursor.pos += 1;
    }
    while collected.last().is_some_and(|l| l.is_empty()) {
        collected.pop();
    }
    let mut joined = if folded {
        collected.join(" ")
    } else {
        collected.join("\n")
    };
    if !strip_trailing {
        joined.push('\n');
    }
    Ok(YamlValue::String(joined))
}

fn split_key_value(input: &str) -> Option<(&str, &str)> {
    let mut in_quote: Option<char> = None;
    let mut escaped = false;
    for (idx, ch) in input.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if ch == '\\' && in_quote == Some('"') {
            escaped = true;
            continue;
        }
        if let Some(q) = in_quote {
            if ch == q {
                in_quote = None;
            }
            continue;
        }
        if ch == '\'' || ch == '"' {
            in_quote = Some(ch);
            continue;
        }
        if ch == ':' {
            let rest = input.get(idx + 1..).unwrap_or("");
            if rest.is_empty() || rest.starts_with(' ') {
                return Some((input.get(..idx).unwrap_or(""), rest));
            }
        }
    }
    None
}

fn strip_inline_comment(input: &str) -> String {
    let mut in_quote: Option<char> = None;
    let mut escaped = false;
    let mut out = String::new();
    let mut prev_space = true;
    for ch in input.chars() {
        if escaped {
            out.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && in_quote == Some('"') {
            out.push(ch);
            escaped = true;
            continue;
        }
        if let Some(q) = in_quote {
            out.push(ch);
            if ch == q {
                in_quote = None;
            }
            prev_space = false;
            continue;
        }
        if ch == '\'' || ch == '"' {
            in_quote = Some(ch);
            out.push(ch);
            prev_space = false;
            continue;
        }
        if ch == '#' && prev_space {
            break;
        }
        prev_space = ch.is_whitespace();
        out.push(ch);
    }
    out.trim().to_owned()
}

fn parse_inline_value(raw: &str) -> Result<YamlValue, String> {
    let cleaned = strip_inline_comment(raw);
    if cleaned.is_empty() {
        return Ok(YamlValue::Null);
    }
    if cleaned.starts_with('[') {
        let mut parser = FlowParser::new(&cleaned);
        let value = parser.parse_value()?;
        parser.skip_ws();
        if parser.pos < parser.chars.len() {
            return Err(format!(
                "unexpected trailing characters in flow list: {cleaned}"
            ));
        }
        return Ok(value);
    }
    if cleaned.starts_with('{') {
        let mut parser = FlowParser::new(&cleaned);
        let value = parser.parse_value()?;
        parser.skip_ws();
        if parser.pos < parser.chars.len() {
            return Err(format!(
                "unexpected trailing characters in flow map: {cleaned}"
            ));
        }
        return Ok(value);
    }
    if cleaned.starts_with('"') || cleaned.starts_with('\'') {
        return Ok(YamlValue::String(unquote_scalar(&cleaned)?));
    }
    Ok(scalar_value(&cleaned))
}

pub(super) fn unquote_scalar(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if let Some(inner) = trimmed.strip_prefix('"') {
        let Some(rest) = inner.strip_suffix('"') else {
            return Err("unterminated double-quoted YAML scalar".to_owned());
        };
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('r') => out.push('\r'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => return Err("dangling escape in YAML string".to_owned()),
                }
            } else {
                out.push(ch);
            }
        }
        Ok(out)
    } else if let Some(inner) = trimmed.strip_prefix('\'') {
        let Some(rest) = inner.strip_suffix('\'') else {
            return Err("unterminated single-quoted YAML scalar".to_owned());
        };
        Ok(rest.replace("''", "'"))
    } else {
        Ok(trimmed.to_owned())
    }
}

pub(super) fn scalar_value(cleaned: &str) -> YamlValue {
    match cleaned.to_ascii_lowercase().as_str() {
        "null" | "~" => return YamlValue::Null,
        "true" | "yes" | "on" => return YamlValue::Bool(true),
        "false" | "no" | "off" => return YamlValue::Bool(false),
        _ => {}
    }
    if let Ok(n) = cleaned.parse::<i64>() {
        return YamlValue::Number(n);
    }
    YamlValue::String(cleaned.to_owned())
}

#[cfg(test)]
#[path = "mini_yaml_tests.rs"]
mod tests;
