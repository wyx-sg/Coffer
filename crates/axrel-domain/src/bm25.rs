//! Pure CJK-aware BM25 tool ranker with camelCase splitting, light stemming,
//! field weighting, and compact developer synonym expansion (zero I/O).

use std::collections::{HashMap, HashSet};

const K1: f64 = 1.5;
const B: f64 = 0.75;

#[derive(Debug, Clone)]
pub struct Bm25Document {
    pub id: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bm25Hit {
    pub id: String,
    pub score: f64,
}

const SYNONYMS: &[(&str, &[&str])] = &[
    ("ticket", &["issue", "jira"]),
    ("bug", &["issue"]),
    ("crash", &["issue", "bug"]),
    ("pr", &["pull", "request"]),
    ("mr", &["pull", "request", "merge"]),
    ("repo", &["repository", "github"]),
    ("email", &["mail", "gmail", "message"]),
    ("mail", &["email", "gmail"]),
    ("meeting", &["event", "calendar"]),
    ("schedule", &["create", "event", "calendar"]),
    ("ci", &["workflow", "job", "action"]),
    ("pipeline", &["workflow", "job"]),
    ("doc", &["document", "file", "page"]),
    ("folder", &["directory", "drive"]),
    ("db", &["database", "sql", "query"]),
    ("diff", &["review", "pull", "request"]),
    ("fold", &["merge"]),
    ("history", &["search", "list", "log"]),
    ("工单", &["issue", "ticket", "jira"]),
    ("邮件", &["email", "gmail", "message"]),
    ("会议", &["event", "calendar"]),
    ("代码", &["code", "repository"]),
];

/// Tokenizer specialization: tool search drops CJK unigrams inside runs >= 2 and
/// filters common stopwords; knowledge search keeps unigram + bigram + trigram recall.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenizerMode {
    ToolSearch,
    KnowledgeSearch,
}

const CJK_STOPWORDS: &[&str] = &[
    "的", "了", "个", "一", "帮", "看", "下", "和", "与", "在", "是", "把", "给", "我", "你", "他",
];

fn is_cjk_stopword(token: &str) -> bool {
    CJK_STOPWORDS.contains(&token)
}

const ASCII_STOPWORDS: &[&str] = &[
    "a", "an", "the", "of", "to", "in", "on", "for", "and", "or", "is", "are", "was", "were", "be",
    "been", "by", "with", "at", "from", "as", "this", "that", "these", "those", "it", "its", "my",
    "our", "your", "me", "us", "them", "do", "does", "did", "can", "could", "should", "would",
    "will", "shall", "may", "might", "have", "has", "had", "not", "no", "just", "so", "if", "then",
    "than", "when", "where", "which", "what", "how", "about", "into", "over", "under", "after",
    "before", "between", "up", "down", "out", "off", "again", "more", "most", "some", "any", "all",
    "both", "each", "few", "other", "such", "only", "own", "same", "too", "very", "i", "s", "t",
    "d", "ll", "m", "o", "re", "ve", "y",
];

fn is_ascii_stopword(word: &str) -> bool {
    ASCII_STOPWORDS.contains(&word)
}

fn flush_ascii_mode(buf: &mut String, out: &mut Vec<String>, mode: TokenizerMode) {
    if buf.is_empty() {
        return;
    }
    let word = std::mem::take(buf);
    let chars: Vec<char> = word.chars().collect();
    let mut current = String::new();
    for (idx, &ch) in chars.iter().enumerate() {
        if idx > 0 {
            let prev = chars.get(idx - 1).copied().unwrap_or(ch);
            let next = chars.get(idx + 1).copied();
            let split = (prev.is_ascii_lowercase() && ch.is_ascii_uppercase())
                || (prev.is_ascii_uppercase()
                    && ch.is_ascii_uppercase()
                    && next.is_some_and(|c| c.is_ascii_lowercase()));
            if split && !current.is_empty() {
                let part = std::mem::take(&mut current);
                if !(mode == TokenizerMode::ToolSearch && is_ascii_stopword(&part)) {
                    out.push(light_stem(&part));
                }
            }
        }
        current.push(ch.to_ascii_lowercase());
    }
    if !(current.is_empty() || (mode == TokenizerMode::ToolSearch && is_ascii_stopword(&current))) {
        out.push(light_stem(&current));
    }
}

/// Tokenize according to an explicit mode.
#[must_use]
pub fn tokenize_with_mode(input: &str, mode: TokenizerMode) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut ascii_buf = String::new();
    let mut cjk_run: Vec<char> = Vec::new();
    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            flush_cjk_mode(&mut cjk_run, &mut tokens, mode);
            ascii_buf.push(ch);
        } else if is_cjk(ch) {
            flush_ascii_mode(&mut ascii_buf, &mut tokens, mode);
            cjk_run.push(ch);
        } else {
            flush_ascii_mode(&mut ascii_buf, &mut tokens, mode);
            flush_cjk_mode(&mut cjk_run, &mut tokens, mode);
        }
    }
    flush_ascii_mode(&mut ascii_buf, &mut tokens, mode);
    flush_cjk_mode(&mut cjk_run, &mut tokens, mode);
    tokens
}

fn flush_cjk_mode(run: &mut Vec<char>, out: &mut Vec<String>, mode: TokenizerMode) {
    if run.is_empty() {
        return;
    }
    match mode {
        TokenizerMode::KnowledgeSearch => {
            for &ch in run.iter() {
                let unigram = ch.to_string();
                if !is_cjk_stopword(&unigram) {
                    out.push(unigram);
                }
            }
            for pair in run.windows(2) {
                if let [a, b] = pair {
                    out.push(format!("{a}{b}"));
                }
            }
            for triple in run.windows(3) {
                if let [a, b, c] = triple {
                    out.push(format!("{a}{b}{c}"));
                }
            }
        }
        TokenizerMode::ToolSearch => {
            if run.len() == 1 {
                if let Some(&ch) = run.first() {
                    let unigram = ch.to_string();
                    if !is_cjk_stopword(&unigram) {
                        out.push(unigram);
                    }
                }
            } else {
                for pair in run.windows(2) {
                    if let [a, b] = pair {
                        let bigram = format!("{a}{b}");
                        if !is_cjk_stopword(&bigram) {
                            out.push(bigram);
                        }
                    }
                }
            }
        }
    }
    run.clear();
}

/// Tokenize ASCII words (splitting camelCase & punctuation, light stemming) and CJK unigrams/bigrams.
#[must_use]
pub fn tokenize_cjk(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut ascii_buf = String::new();
    let mut cjk_run: Vec<char> = Vec::new();

    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            flush_cjk(&mut cjk_run, &mut tokens);
            if ch.is_ascii_uppercase() && !ascii_buf.is_empty() {
                flush_ascii(&mut ascii_buf, &mut tokens);
            }
            ascii_buf.push(ch.to_ascii_lowercase());
        } else if is_cjk(ch) {
            flush_ascii(&mut ascii_buf, &mut tokens);
            cjk_run.push(ch);
        } else {
            flush_ascii(&mut ascii_buf, &mut tokens);
            flush_cjk(&mut cjk_run, &mut tokens);
        }
    }
    flush_ascii(&mut ascii_buf, &mut tokens);
    flush_cjk(&mut cjk_run, &mut tokens);
    tokens
}

fn flush_ascii(buf: &mut String, out: &mut Vec<String>) {
    if buf.is_empty() {
        return;
    }
    let word = std::mem::take(buf);
    let stemmed = light_stem(&word);
    out.push(stemmed);
}

pub(crate) fn light_stem(word: &str) -> String {
    if word.len() <= 3 {
        return word.to_owned();
    }
    if let Some(stem) = word.strip_suffix("ies")
        && stem.len() >= 2
    {
        return format!("{stem}y");
    }
    if let Some(stem) = word.strip_suffix("ing")
        && stem.len() >= 3
    {
        return stem.to_owned();
    }
    if let Some(stem) = word.strip_suffix("es")
        && stem.len() >= 3
        && (stem.ends_with("ch")
            || stem.ends_with("sh")
            || stem.ends_with('s')
            || stem.ends_with('x'))
    {
        return stem.to_owned();
    }
    if let Some(stem) = word.strip_suffix('s')
        && !word.ends_with("ss")
        && stem.len() >= 3
    {
        return stem.to_owned();
    }
    if let Some(stem) = word.strip_suffix("ed")
        && stem.len() >= 3
    {
        return stem.to_owned();
    }
    word.to_owned()
}

fn flush_cjk(run: &mut Vec<char>, out: &mut Vec<String>) {
    if run.is_empty() {
        return;
    }
    for &ch in run.iter() {
        out.push(ch.to_string());
    }
    for pair in run.windows(2) {
        if let [a, b] = pair {
            let mut bigram = String::with_capacity(a.len_utf8() + b.len_utf8());
            bigram.push(*a);
            bigram.push(*b);
            out.push(bigram);
        }
    }
    run.clear();
}

fn is_cjk(ch: char) -> bool {
    matches!(
        ch as u32,
        0x4E00..=0x9FFF | 0x3400..=0x4DBF | 0xF900..=0xFAFF | 0x3040..=0x30FF | 0xAC00..=0xD7AF
    )
}

fn expand_query_terms(query: &str) -> Vec<(String, f64)> {
    let base = tokenize_cjk(query);
    let mut weighted: Vec<(String, f64)> = base.iter().map(|t| (t.clone(), 1.0)).collect();
    for term in &base {
        for &(key, alts) in SYNONYMS {
            if term == key {
                for &alt in alts {
                    weighted.push((light_stem(alt), 0.75));
                }
            }
        }
    }
    weighted
}

/// Rank documents against `query` using Okapi BM25 with identifier boost & synonym expansion.
#[must_use]
pub fn rank_bm25(docs: &[Bm25Document], query: &str, limit: usize) -> Vec<Bm25Hit> {
    if docs.is_empty() || limit == 0 {
        return Vec::new();
    }
    let query_terms = expand_query_terms(query);
    if query_terms.is_empty() {
        return Vec::new();
    }

    let tokenized: Vec<Vec<String>> = docs
        .iter()
        .map(|d| {
            let mut terms = tokenize_cjk(&d.id);
            let id_boost = terms.clone();
            terms.extend(id_boost);
            terms.extend(tokenize_cjk(&d.text));
            terms
        })
        .collect();
    let total_docs = docs.len() as f64;
    let avg_dl = tokenized.iter().map(Vec::len).sum::<usize>() as f64 / total_docs;

    let mut df: HashMap<String, usize> = HashMap::new();
    for terms in &tokenized {
        let unique: HashSet<&str> = terms.iter().map(String::as_str).collect();
        for term in unique {
            *df.entry(term.to_owned()).or_insert(0) += 1;
        }
    }

    let mut hits = Vec::new();
    for (doc, terms) in docs.iter().zip(tokenized.iter()) {
        let dl = terms.len() as f64;
        let mut tf: HashMap<&str, usize> = HashMap::new();
        for term in terms {
            *tf.entry(term.as_str()).or_insert(0) += 1;
        }
        let mut score = 0.0;
        for (q, weight) in &query_terms {
            let Some(&freq) = tf.get(q.as_str()) else {
                continue;
            };
            let n_q = df.get(q.as_str()).copied().unwrap_or(0) as f64;
            let idf = ((total_docs - n_q + 0.5) / (n_q + 0.5) + 1.0).ln();
            let f = freq as f64;
            let denom = f + K1 * (1.0 - B + B * (dl / avg_dl.max(1.0)));
            score += weight * idf * (f * (K1 + 1.0) / denom);
        }
        if score > 0.0 {
            hits.push(Bm25Hit {
                id: doc.id.clone(),
                score,
            });
        }
    }

    hits.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.id.cmp(&b.id)));
    hits.truncate(limit);
    hits
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_english_synonyms_and_chinese_queries_accurately() {
        let docs = vec![
            Bm25Document {
                id: "jira:create_issue".to_owned(),
                text: "jira create_issue Create a new Jira issue".to_owned(),
            },
            Bm25Document {
                id: "github:list_prs".to_owned(),
                text: "github list_prs list pull requests".to_owned(),
            },
            Bm25Document {
                id: "jira:delete_issue".to_owned(),
                text: "jira delete_issue 删除 Jira 工单".to_owned(),
            },
        ];

        let syn_hits = rank_bm25(&docs, "create a jira ticket", 3);
        assert_eq!(syn_hits[0].id, "jira:create_issue");

        let zh_hits = rank_bm25(&docs, "删除工单", 3);
        assert_eq!(zh_hits[0].id, "jira:delete_issue");
    }
}
