//! Markdown heading/summary extraction helpers (pure).

use std::collections::BTreeMap;

/// Extract `# Headings` from Markdown body (ignoring fenced code blocks).
#[must_use]
pub fn extract_headings(body: &str) -> Vec<String> {
    let mut headings = Vec::new();
    let mut in_fence: Option<char> = None;
    for line in body.lines() {
        let trimmed = line.trim_start();
        if let Some(first) = trimmed.chars().next()
            && (first == '`' || first == '~')
            && trimmed.chars().take_while(|c| *c == first).count() >= 3
        {
            in_fence = match in_fence {
                Some(open) if open == first => None,
                None => Some(first),
                other => other,
            };
            continue;
        }
        if in_fence.is_some() {
            continue;
        }
        if let Some(heading) = trimmed.strip_prefix('#') {
            let text = heading.trim_start_matches('#').trim();
            if !text.is_empty() {
                headings.push(text.to_owned());
            }
        }
    }
    headings
}

/// Build a concise summary: frontmatter description, else first paragraph after headings.
#[must_use]
pub fn derive_summary(description: Option<&str>, body: &str) -> String {
    if let Some(desc) = description.map(str::trim).filter(|d| !d.is_empty()) {
        return desc.chars().take(240).collect();
    }
    let mut paragraph = String::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('#') {
            if !paragraph.is_empty() {
                break;
            }
            continue;
        }
        if trimmed.is_empty() {
            if !paragraph.is_empty() {
                break;
            }
            continue;
        }
        if !paragraph.is_empty() {
            paragraph.push(' ');
        }
        paragraph.push_str(trimmed);
        if paragraph.chars().count() >= 240 {
            break;
        }
    }
    paragraph.chars().take(240).collect()
}

/// Compute out/in links JSON friendly helper for indexing.
#[must_use]
pub fn build_link_maps(docs: &[(String, Vec<String>)]) -> BTreeMap<String, Vec<String>> {
    let mut incoming: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (from, targets) in docs {
        for to in targets {
            incoming.entry(to.clone()).or_default().push(from.clone());
        }
    }
    incoming
}
