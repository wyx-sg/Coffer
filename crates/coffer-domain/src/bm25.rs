//! Pure CJK-aware BM25 tool ranker (zero I/O, deterministic tie-breaking).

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

/// Tokenize ASCII words (lowercased, split on non-alphanumeric) and CJK unigrams + bigrams.
#[must_use]
pub fn tokenize_cjk(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut ascii_buf = String::new();
    let mut cjk_run: Vec<char> = Vec::new();

    for ch in input.chars() {
        if ch.is_ascii_alphanumeric() {
            flush_cjk(&mut cjk_run, &mut tokens);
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
    if !buf.is_empty() {
        out.push(std::mem::take(buf));
    }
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

/// Rank documents against `query` using Okapi BM25, returning up to `limit` positive hits.
#[must_use]
pub fn rank_bm25(docs: &[Bm25Document], query: &str, limit: usize) -> Vec<Bm25Hit> {
    if docs.is_empty() || limit == 0 {
        return Vec::new();
    }
    let query_terms: Vec<String> = tokenize_cjk(query);
    if query_terms.is_empty() {
        return Vec::new();
    }

    let tokenized: Vec<Vec<String>> = docs.iter().map(|d| tokenize_cjk(&d.text)).collect();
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
        for q in &query_terms {
            let Some(&freq) = tf.get(q.as_str()) else {
                continue;
            };
            let n_q = df.get(q.as_str()).copied().unwrap_or(0) as f64;
            let idf = ((total_docs - n_q + 0.5) / (n_q + 0.5) + 1.0).ln();
            let f = freq as f64;
            let denom = f + K1 * (1.0 - B + B * (dl / avg_dl.max(1.0)));
            score += idf * (f * (K1 + 1.0) / denom);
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
    fn ranks_english_and_chinese_queries_accurately() {
        let docs = vec![
            Bm25Document {
                id: "jira:get_issue".to_owned(),
                text: "jira get_issue 查询 Jira 工单详情 issue details".to_owned(),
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

        let en_hits = rank_bm25(&docs, "github pull requests", 3);
        assert_eq!(en_hits[0].id, "github:list_prs");

        let zh_hits = rank_bm25(&docs, "删除工单", 3);
        assert_eq!(zh_hits[0].id, "jira:delete_issue");
    }
}
