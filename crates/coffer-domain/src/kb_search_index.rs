//! Full-text BM25 fields, bilingual alias matching helpers for knowledge search.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;

use crate::bm25::{TokenizerMode, light_stem, tokenize_with_mode};
use crate::kb_links::normalize_kb_key;
use crate::kb_search::{ALIAS_TERMS, KB_SYNONYMS, KbDocInput, W_ALIAS_EXACT, W_ALIAS_PARTIAL};

pub(super) fn cjk_count(token: &str) -> usize {
    token
        .chars()
        .filter(|c| matches!(*c as u32, 0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF))
        .count()
}

pub(super) fn query_token_weight(token: &str) -> f64 {
    match cjk_count(token) {
        0 => 1.0,
        1 => 0.35,
        2 => 1.0,
        _ => 1.2,
    }
}

pub(super) fn expand_kb_query(query: &str) -> Vec<(String, f64)> {
    let tokens = tokenize_with_mode(query, TokenizerMode::KnowledgeSearch);
    let mut best: HashMap<String, f64> = HashMap::new();
    for token in &tokens {
        let weight = query_token_weight(token);
        best.entry(token.clone())
            .and_modify(|w| *w = w.max(weight))
            .or_insert(weight);
    }
    for (key, alts) in KB_SYNONYMS {
        let key_tokens = tokenize_with_mode(key, TokenizerMode::KnowledgeSearch);
        if key_tokens.iter().any(|tok| tokens.contains(tok)) {
            for alt in *alts {
                for tok in tokenize_with_mode(alt, TokenizerMode::KnowledgeSearch) {
                    best.entry(tok)
                        .and_modify(|w| *w = w.max(0.5))
                        .or_insert(0.5);
                }
            }
        }
    }
    let mut out: Vec<(String, f64)> = best.into_iter().collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

pub(super) fn field_tokens(text: &str) -> Vec<String> {
    tokenize_with_mode(text, TokenizerMode::KnowledgeSearch)
}

pub(super) struct FulltextIndex {
    pub(super) tf: Vec<HashMap<String, f64>>,
    pub(super) dl: Vec<f64>,
    pub(super) avg_dl: f64,
    pub(super) idf: HashMap<String, f64>,
}

pub(super) fn build_fulltext(docs: &[KbDocInput]) -> FulltextIndex {
    let mut tf_list = Vec::with_capacity(docs.len());
    let mut dl_list = Vec::with_capacity(docs.len());
    for doc in docs {
        let mut tf: HashMap<String, f64> = HashMap::new();
        let mut dl = 0.0f64;
        let title = field_tokens(&doc.title);
        dl += title.len() as f64 * 3.0;
        for tok in title {
            *tf.entry(tok).or_insert(0.0) += 3.0;
        }
        let headings = field_tokens(&doc.headings.join(" "));
        dl += headings.len() as f64 * 2.0;
        for tok in headings {
            *tf.entry(tok).or_insert(0.0) += 2.0;
        }
        let stem = std::path::Path::new(&doc.path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        let stem_tokens = field_tokens(stem);
        dl += stem_tokens.len() as f64 * 1.5;
        for tok in stem_tokens {
            *tf.entry(tok).or_insert(0.0) += 1.5;
        }
        let body = field_tokens(&doc.body);
        dl += body.len() as f64;
        for tok in body {
            *tf.entry(tok).or_insert(0.0) += 1.0;
        }
        tf_list.push(tf);
        dl_list.push(dl.max(1.0));
    }
    let total = docs.len() as f64;
    let avg_dl = if total > 0.0 {
        dl_list.iter().sum::<f64>() / total
    } else {
        1.0
    };
    let mut df: HashMap<&str, usize> = HashMap::new();
    for tf in &tf_list {
        for term in tf.keys() {
            *df.entry(term.as_str()).or_insert(0) += 1;
        }
    }
    let mut idf = HashMap::new();
    for (term, count) in df {
        let n_q = count as f64;
        idf.insert(
            term.to_owned(),
            ((total - n_q + 0.5) / (n_q + 0.5) + 1.0).ln(),
        );
    }
    FulltextIndex {
        tf: tf_list,
        dl: dl_list,
        avg_dl: avg_dl.max(1.0),
        idf,
    }
}

pub(super) fn alias_score(
    doc: &KbDocInput,
    query_norm: &str,
    query_compact: &str,
    translated: &str,
) -> f64 {
    let stem = std::path::Path::new(&doc.path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let mut aliases: Vec<String> = doc
        .aliases
        .iter()
        .map(|a| normalize_kb_key(a))
        .filter(|a| !a.is_empty())
        .collect();
    let norm_stem = normalize_kb_key(stem);
    if !norm_stem.is_empty() {
        aliases.push(norm_stem);
    }
    let mut score = 0.0f64;
    let query_tokens: HashSet<String> = query_norm
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(light_stem)
        .collect();
    for alias in aliases {
        let alias_compact: String = alias.chars().filter(|c| !c.is_whitespace()).collect();
        let exact = alias == query_norm
            || alias == query_compact
            || alias_compact == query_compact
            || query_tokens.contains(&alias)
            || (!translated.is_empty()
                && (alias == translated || alias_compact == translated.replace(' ', "")));
        if exact {
            score = score.max(W_ALIAS_EXACT);
            continue;
        }
        let alias_cjk = cjk_count(&alias);
        let alias_len = alias.chars().count();
        let long_enough = alias_cjk >= 2 || alias_len >= 3;
        if long_enough
            && (query_norm.contains(&alias)
                || query_compact.contains(&alias_compact)
                || alias.contains(query_norm)
                || (!translated.is_empty() && translated.contains(&alias)))
        {
            score = score.max(W_ALIAS_PARTIAL);
        }
    }
    score
}

pub(super) fn translate_alias_query(query: &str) -> String {
    let lower = normalize_kb_key(query);
    let mut out = lower.clone();
    let mut changed = false;
    for (zh, en) in ALIAS_TERMS {
        if out.contains(zh) {
            out = out.replace(zh, en);
            changed = true;
        }
    }
    if changed {
        return normalize_kb_key(&out);
    }
    // Reverse direction: English query terms to Chinese aliases.
    let mut reverse = lower;
    for (zh, en) in ALIAS_TERMS {
        if reverse.contains(en) {
            reverse = reverse.replace(en, zh);
            changed = true;
        }
    }
    if changed {
        normalize_kb_key(&reverse)
    } else {
        String::new()
    }
}

static ID_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"\b[A-Z]{2,12}-\d{1,8}\b",
        r"/[A-Za-z0-9._~/-]{2,}",
        r"\b[A-Z][A-Z0-9_]{2,}\b",
        r"\b[a-z0-9]+(?:[-_.][a-z0-9]+)+\b",
    ]
    .iter()
    .filter_map(|pattern| Regex::new(pattern).ok())
    .collect()
});

pub(super) fn extract_identifiers(query: &str) -> Vec<String> {
    let mut found = Vec::new();
    for (idx, pattern) in ID_PATTERNS.iter().enumerate() {
        for mat in pattern.find_iter(query) {
            let raw = mat.as_str().trim_end_matches(['.', ',', '/']);
            let keep = match idx {
                2 => raw.contains('_') || raw.chars().any(|c| c.is_ascii_digit()),
                _ => raw.len() >= 2,
            };
            if keep {
                let lower = raw.to_lowercase();
                if !found.contains(&lower) {
                    found.push(lower);
                }
            }
        }
    }
    found
}

pub(super) fn boundary_match(haystack: &str, needle: &str) -> bool {
    let mut start = 0usize;
    while let Some(idx) = haystack.get(start..).and_then(|h| h.find(needle)) {
        let abs = start + idx;
        let before_ok = haystack
            .get(..abs)
            .and_then(|p| p.chars().next_back())
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-')));
        let after_pos = abs + needle.len();
        let after_ok = haystack
            .get(after_pos..)
            .and_then(|s| s.chars().next())
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-')));
        if before_ok && after_ok {
            return true;
        }
        start = after_pos.min(haystack.len());
        if start >= haystack.len() {
            break;
        }
    }
    false
}
