//! Markdown link and `[[wiki]]` extraction, code-region masking, path resolution
//! and NFKC alias normalization (pure, zero I/O).

use std::path::Component;

use regex::Regex;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WikiLink {
    pub target: String,
    pub label: Option<String>,
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkdownLink {
    pub target: String,
    pub is_image: bool,
    pub line: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtractedLinks {
    pub wiki: Vec<WikiLink>,
    pub markdown: Vec<MarkdownLink>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkResolveError {
    OutsideKnowledgeRoot,
    HiddenPath,
    Invalid,
}

/// Replace fenced code blocks and inline code spans with spaces, preserving newlines.
#[must_use]
pub fn strip_code_regions(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut in_fence: Option<char> = None;
    for line in body.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if let Some(first) = trimmed.chars().next()
            && (first == '`' || first == '~')
        {
            let run = trimmed.chars().take_while(|c| *c == first).count();
            if run >= 3 {
                match in_fence {
                    Some(open) if open == first => {
                        in_fence = None;
                        out.push_str(&mask_chars(line));
                        continue;
                    }
                    None => {
                        in_fence = Some(first);
                        out.push_str(&mask_chars(line));
                        continue;
                    }
                    _ => {}
                }
            }
        }
        if in_fence.is_some() {
            out.push_str(&mask_chars(line));
            continue;
        }
        out.push_str(&mask_inline_code(line));
    }
    out
}

fn mask_chars(line: &str) -> String {
    line.chars()
        .map(|c| if c == '\n' || c == '\r' { c } else { ' ' })
        .collect()
}

fn mask_inline_code(line: &str) -> String {
    let chars: Vec<char> = line.chars().collect();
    let mut out = String::with_capacity(line.len());
    let mut i = 0usize;
    while i < chars.len() {
        if chars.get(i) == Some(&'`') {
            let mut tick_count = 0usize;
            while chars.get(i + tick_count) == Some(&'`') {
                tick_count += 1;
            }
            let start = i;
            let mut j = i + tick_count;
            let mut closed = false;
            while j < chars.len() {
                if chars.get(j) == Some(&'`') {
                    let mut close_count = 0usize;
                    while chars.get(j + close_count) == Some(&'`') {
                        close_count += 1;
                    }
                    if close_count == tick_count {
                        j += close_count;
                        closed = true;
                        break;
                    }
                    j += close_count;
                    continue;
                }
                j += 1;
            }
            if closed {
                for _ in start..j {
                    out.push(' ');
                }
                i = j;
                continue;
            }
        }
        if let Some(ch) = chars.get(i) {
            out.push(*ch);
        }
        i += 1;
    }
    out
}

/// Extract `[[wiki]]` links and standard Markdown links/images/reference definitions.
#[must_use]
fn line_of_offset(masked: &str, offset: usize) -> usize {
    masked
        .get(..offset)
        .map(|prefix| prefix.bytes().filter(|b| *b == b'\n').count() + 1)
        .unwrap_or(1)
}

#[must_use]
pub fn extract_links(body: &str) -> ExtractedLinks {
    let masked = strip_code_regions(body);
    let mut links = ExtractedLinks::default();
    let Ok(wiki_re) = Regex::new(r"\[\[([^\]|#]+)(?:#[^\]|]*)?(?:\|([^\]]*))?\]\]") else {
        return links;
    };
    for cap in wiki_re.captures_iter(&masked) {
        let target = cap
            .get(1)
            .map(|m| m.as_str().trim().to_owned())
            .unwrap_or_default();
        if target.is_empty() {
            continue;
        }
        let label = cap
            .get(2)
            .map(|m| m.as_str().trim().to_owned())
            .filter(|s| !s.is_empty());
        let line = cap
            .get(0)
            .map(|m| line_of_offset(&masked, m.start()))
            .unwrap_or(1);
        links.wiki.push(WikiLink {
            target,
            label,
            line,
        });
    }
    let Ok(md_re) = Regex::new(r"(!?)\[[^\]]*\]\(([^)\s]+)(?:\s+[^)]*)?\)") else {
        return links;
    };
    for cap in md_re.captures_iter(&masked) {
        if let Some(target) = cap.get(2) {
            let raw = target.as_str().trim();
            if !is_external_link(raw) {
                let line = cap
                    .get(0)
                    .map(|m| line_of_offset(&masked, m.start()))
                    .unwrap_or(1);
                links.markdown.push(MarkdownLink {
                    target: raw.to_owned(),
                    is_image: cap.get(1).is_some_and(|m| m.as_str() == "!"),
                    line,
                });
            }
        }
    }
    let Ok(ref_re) = Regex::new(r"(?m)^\s*\[[^\]]+\]:\s*(\S+)") else {
        return links;
    };
    for cap in ref_re.captures_iter(&masked) {
        if let Some(target) = cap.get(1) {
            let raw = target.as_str().trim();
            if !is_external_link(raw) {
                let line = cap
                    .get(0)
                    .map(|m| line_of_offset(&masked, m.start()))
                    .unwrap_or(1);
                links.markdown.push(MarkdownLink {
                    target: raw.to_owned(),
                    is_image: false,
                    line,
                });
            }
        }
    }
    links
}

#[must_use]
pub fn is_external_link(raw: &str) -> bool {
    if raw.starts_with('#') || raw.starts_with("//") {
        return true;
    }
    if raw.starts_with("mailto:") || raw.starts_with("tel:") || raw.starts_with("data:") {
        return true;
    }
    let mut chars = raw.chars();
    let Some(first) = chars.next() else {
        return true;
    };
    if first.is_ascii_alphabetic() {
        let scheme: String = raw
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'))
            .collect();
        if raw.get(scheme.len()..).is_some_and(|r| r.starts_with(':')) {
            return true;
        }
    }
    false
}

/// NFKC + trim + lowercase normalization for aliases / wiki keys.
#[must_use]
pub fn normalize_kb_key(raw: &str) -> String {
    raw.nfkc().collect::<String>().trim().to_lowercase()
}

fn url_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes.get(i) == Some(&b'%')
            && let (Some(h1), Some(h2)) = (bytes.get(i + 1), bytes.get(i + 2))
            && let Ok(val) = u8::from_str_radix(&format!("{}{}", *h1 as char, *h2 as char), 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        if let Some(b) = bytes.get(i) {
            out.push(*b);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Resolve a Markdown link target from `current_path` (relative to knowledge root)
/// in `collection` to a normalized path relative to the knowledge root.
pub fn resolve_markdown_target(
    current_path: &str,
    collection: &str,
    raw_target: &str,
) -> Result<String, LinkResolveError> {
    let mut target = raw_target.trim().to_owned();
    if let Some(hash) = target.find('#') {
        target.truncate(hash);
    }
    if let Some(q) = target.find('?') {
        target.truncate(q);
    }
    let target = url_decode(&target);
    let target = target.trim();
    if target.is_empty() {
        return Err(LinkResolveError::Invalid);
    }
    let base: Vec<&str> = if target.starts_with('/') {
        vec![collection]
    } else {
        let mut parts: Vec<&str> = current_path.split('/').collect();
        parts.pop();
        parts
    };
    let mut stack: Vec<&str> = base;
    let raw_tail = target.trim_start_matches('/');
    if raw_tail.is_empty() {
        return Ok(stack.join("/"));
    }
    for segment in raw_tail.split('/') {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            if stack.is_empty() {
                return Err(LinkResolveError::OutsideKnowledgeRoot);
            }
            stack.pop();
            continue;
        }
        if segment.starts_with('.') {
            return Err(LinkResolveError::HiddenPath);
        }
        stack.push(segment);
    }
    if stack.is_empty() {
        return Err(LinkResolveError::OutsideKnowledgeRoot);
    }
    // Normalize with std::path to double-check no escape/absolute components.
    let joined = stack.join("/");
    for comp in std::path::Path::new(&joined).components() {
        match comp {
            Component::Normal(_) => {}
            Component::CurDir => {}
            _ => return Err(LinkResolveError::OutsideKnowledgeRoot),
        }
    }
    Ok(joined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_links_while_ignoring_code_and_external_targets() {
        let body = "---\nSee [[auth-svc|Auth]] and [[ref]].\n```md\n[[inside-code]]\n[ref]: /not/a/link\n```\nInline `[[ignored]]` here.\n[doc](../pages/service/a.md#section) ![img](/assets/x.png) [ext](https://example.com)\n[ref]: ./guide.md\n";
        let links = extract_links(body);
        assert_eq!(links.wiki.len(), 2);
        assert_eq!(
            links.wiki.first().map(|w| w.target.as_str()),
            Some("auth-svc")
        );
        assert!(links.markdown.iter().any(|l| l.target.contains("a.md")));
        assert!(links.markdown.iter().any(|l| l.is_image));
        assert!(links.markdown.iter().any(|l| l.target == "./guide.md"));
        assert!(
            !links
                .markdown
                .iter()
                .any(|l| l.target.contains("example.com"))
        );
    }

    #[test]
    fn resolves_markdown_targets_and_detects_escape() {
        let resolved = resolve_markdown_target("col/pages/a.md", "col", "../service/b.md").unwrap();
        assert_eq!(resolved, "col/service/b.md");
        assert_eq!(
            resolve_markdown_target("col/a.md", "col", "/dir/x.md").unwrap(),
            "col/dir/x.md"
        );
        assert_eq!(
            resolve_markdown_target("col/a.md", "col", "../../outside.md"),
            Err(LinkResolveError::OutsideKnowledgeRoot)
        );
        assert_eq!(
            resolve_markdown_target("col/a.md", "col", "./.hidden/x.md"),
            Err(LinkResolveError::HiddenPath)
        );
        assert_eq!(normalize_kb_key("  ＡＢＣ "), "abc");
    }
}
