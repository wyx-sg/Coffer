//! Four-signal knowledge search: identifier exact match, KnowledgeSearch BM25 fields,
//! bilingual aliases and 1-hop link-graph propagation (pure, zero I/O).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::kb_links::normalize_kb_key;
pub use crate::kb_markdown::{build_link_maps, derive_summary, extract_headings};
use crate::kb_search_index::{
    alias_score, boundary_match, build_fulltext, expand_kb_query, extract_identifiers,
    translate_alias_query,
};

pub const W_ID: f64 = 12.0;
pub(super) const W_ALIAS_EXACT: f64 = 10.0;
pub(super) const W_ALIAS_PARTIAL: f64 = 4.0;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KbDocInput {
    pub path: String,
    pub collection: String,
    pub title: String,
    pub summary: String,
    pub aliases: Vec<String>,
    pub headings: Vec<String>,
    pub body: String,
    pub verified_at: Option<String>,
    pub stale: bool,
    pub out_links: Vec<String>,
    pub in_links: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct KbHitLinks {
    pub out: Vec<String>,
    #[serde(rename = "in")]
    pub incoming: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KbSearchHit {
    pub path: String,
    pub collection: String,
    pub title: String,
    pub summary: String,
    pub verified_at: Option<String>,
    pub stale: bool,
    pub matched_by: Vec<String>,
    pub score: f64,
    pub links: KbHitLinks,
}

pub(super) const KB_SYNONYMS: &[(&str, &[&str])] = &[
    ("login", &["登录"]),
    ("登录", &["login"]),
    ("config", &["配置"]),
    ("配置", &["config"]),
    ("release", &["deploy", "发布", "部署"]),
    ("deploy", &["release", "发布", "部署"]),
    ("发布", &["release", "deploy"]),
    ("部署", &["release", "deploy"]),
    ("incident", &["故障"]),
    ("故障", &["incident"]),
    ("debug", &["排查", "troubleshoot"]),
    ("排查", &["debug", "troubleshoot"]),
    ("troubleshoot", &["debug", "排查"]),
    ("permission", &["权限", "auth"]),
    ("权限", &["permission", "auth"]),
    ("auth", &["permission", "权限", "认证"]),
    ("token", &["令牌"]),
    ("令牌", &["token"]),
    ("expired", &["过期"]),
    ("过期", &["expired"]),
    ("rate", &["限流"]),
    ("限流", &["rate"]),
];

/// Translate common Chinese/English knowledge terms in a query for alias comparison.
pub(super) const ALIAS_TERMS: &[(&str, &str)] = &[
    ("账号", "account"),
    ("账户", "account"),
    ("恢复", "recovery"),
    ("找回", "recovery"),
    ("登录", "login"),
    ("注册", "register"),
    ("注销", "deactivate"),
    ("令牌", "token"),
    ("认证", "auth"),
    ("权限", "permission"),
    ("配置", "config"),
    ("发布", "release"),
    ("部署", "deploy"),
    ("故障", "incident"),
    ("排查", "troubleshoot"),
    ("缓存", "cache"),
    ("限流", "rate limit"),
    ("灰度", "canary"),
    ("时钟偏差", "clock skew"),
    ("服务", "service"),
    ("订单", "order"),
    ("退款", "refund"),
];

/// Four-signal knowledge search across the provided (already filtered) docs.
#[must_use]
pub fn search_kb(docs: &[KbDocInput], query: &str, limit: usize) -> Vec<KbSearchHit> {
    if docs.is_empty() || limit == 0 {
        return Vec::new();
    }
    let query_terms = expand_kb_query(query);
    let query_norm = normalize_kb_key(query);
    let query_compact: String = query_norm.chars().filter(|c| !c.is_whitespace()).collect();
    let translated = translate_alias_query(query);
    let identifiers = extract_identifiers(query);
    let (scores, matched) = score_documents(
        docs,
        &query_terms,
        &identifiers,
        &query_norm,
        &query_compact,
        &translated,
    );
    let (out_edges, in_edges) = build_adjacency(docs);
    let boosts = propagate_boosts(docs.len(), &scores, &out_edges, &in_edges);
    let max_seed = max_seed_score(&scores);
    let cap = 0.4 * max_seed;
    let mut hits = Vec::new();
    for (idx, doc) in docs.iter().enumerate() {
        let base = scores.get(idx).copied().unwrap_or(0.0);
        let boost = boosts.get(idx).copied().unwrap_or(0.0).min(cap);
        let mut tags = matched.get(idx).cloned().unwrap_or_default();
        let mut total = base;
        if boost > 0.0 {
            total += boost;
            tags.push("link_graph");
        }
        if total <= 0.0 {
            continue;
        }
        let out_links = edges_to_paths(out_edges.get(idx), docs);
        let in_links = edges_to_paths(in_edges.get(idx), docs);
        hits.push(KbSearchHit {
            path: doc.path.clone(),
            collection: doc.collection.clone(),
            title: doc.title.clone(),
            summary: doc.summary.clone(),
            verified_at: doc.verified_at.clone(),
            stale: doc.stale,
            matched_by: tags.into_iter().map(str::to_owned).collect(),
            score: (total * 100.0).round() / 100.0,
            links: KbHitLinks {
                out: out_links,
                incoming: in_links,
            },
        });
    }
    hits.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.path.cmp(&b.path))
    });
    hits.truncate(limit);
    hits
}

fn score_documents(
    docs: &[KbDocInput],
    query_terms: &[(String, f64)],
    identifiers: &[String],
    query_norm: &str,
    query_compact: &str,
    translated: &str,
) -> (Vec<f64>, Vec<Vec<&'static str>>) {
    let ft = build_fulltext(docs);
    let mut scores = vec![0.0f64; docs.len()];
    let mut matched: Vec<Vec<&'static str>> = vec![Vec::new(); docs.len()];
    for (idx, doc) in docs.iter().enumerate() {
        let haystack = format!(
            "{} {} {} {} {}",
            doc.title,
            doc.aliases.join(" "),
            doc.path,
            doc.headings.join(" "),
            doc.body
        )
        .to_lowercase()
        .replace('\n', " ");
        let mut id_score = 0.0f64;
        for ident in identifiers {
            if boundary_match(&haystack, ident) {
                id_score += W_ID;
            } else if haystack.contains(ident) {
                id_score += W_ID * 0.5;
            }
        }
        let ft_score = fulltext_score(&ft, idx, query_terms);
        let alias = alias_score(doc, query_norm, query_compact, translated);
        let mut total = id_score;
        if id_score > 0.0
            && let Some(list) = matched.get_mut(idx)
        {
            list.push("identifier");
        }
        if ft_score > 0.0 {
            total += ft_score;
            if let Some(list) = matched.get_mut(idx) {
                list.push("fulltext");
            }
        }
        if alias > 0.0 {
            total += alias;
            if let Some(list) = matched.get_mut(idx) {
                list.push("alias");
            }
        }
        if let Some(slot) = scores.get_mut(idx) {
            *slot = total;
        }
    }
    (scores, matched)
}

fn fulltext_score(
    ft: &crate::kb_search_index::FulltextIndex,
    idx: usize,
    query_terms: &[(String, f64)],
) -> f64 {
    let Some(tf) = ft.tf.get(idx) else {
        return 0.0;
    };
    let dl = ft.dl.get(idx).copied().unwrap_or(1.0);
    let mut score = 0.0f64;
    for (term, weight) in query_terms {
        let Some(freq) = tf.get(term.as_str()).copied() else {
            continue;
        };
        let Some(idf) = ft.idf.get(term.as_str()).copied() else {
            continue;
        };
        let denom = freq + 1.5 * (1.0 - 0.75 + 0.75 * (dl / ft.avg_dl));
        score += weight * idf * (freq * (1.5 + 1.0) / denom);
    }
    score
}

fn build_adjacency(docs: &[KbDocInput]) -> (Vec<Vec<usize>>, Vec<Vec<usize>>) {
    let mut path_index: HashMap<&str, usize> = HashMap::new();
    for (idx, doc) in docs.iter().enumerate() {
        path_index.insert(doc.path.as_str(), idx);
    }
    let mut out_edges: Vec<Vec<usize>> = vec![Vec::new(); docs.len()];
    let mut in_edges: Vec<Vec<usize>> = vec![Vec::new(); docs.len()];
    for (idx, doc) in docs.iter().enumerate() {
        for target in &doc.out_links {
            if target == &doc.path {
                continue;
            }
            let Some(&to) = path_index.get(target.as_str()) else {
                continue;
            };
            if !out_edges.get(idx).is_some_and(|e| e.contains(&to)) {
                if let Some(edge) = out_edges.get_mut(idx) {
                    edge.push(to);
                }
                if let Some(back) = in_edges.get_mut(to) {
                    back.push(idx);
                }
            }
        }
        for target in &doc.in_links {
            if target == &doc.path {
                continue;
            }
            let Some(&from) = path_index.get(target.as_str()) else {
                continue;
            };
            if !in_edges.get(idx).is_some_and(|e| e.contains(&from)) {
                if let Some(edge) = in_edges.get_mut(idx) {
                    edge.push(from);
                }
                if let Some(out) = out_edges.get_mut(from) {
                    out.push(idx);
                }
            }
        }
    }
    (out_edges, in_edges)
}

fn propagate_boosts(
    doc_count: usize,
    scores: &[f64],
    out_edges: &[Vec<usize>],
    in_edges: &[Vec<usize>],
) -> Vec<f64> {
    let mut order: Vec<usize> = (0..doc_count).collect();
    order.sort_by(|a, b| {
        scores
            .get(*b)
            .unwrap_or(&0.0)
            .total_cmp(scores.get(*a).unwrap_or(&0.0))
            .then_with(|| a.cmp(b))
    });
    let seeds: Vec<usize> = order
        .iter()
        .copied()
        .filter(|idx| scores.get(*idx).copied().unwrap_or(0.0) > 0.0)
        .take(10)
        .collect();
    let mut boosts = vec![0.0f64; doc_count];
    for seed in seeds {
        let seed_score = scores.get(seed).copied().unwrap_or(0.0);
        let mut neighbors: Vec<usize> = Vec::new();
        for edge in out_edges.get(seed).into_iter().flatten() {
            if *edge != seed && !neighbors.contains(edge) {
                neighbors.push(*edge);
            }
        }
        for edge in in_edges.get(seed).into_iter().flatten() {
            if *edge != seed && !neighbors.contains(edge) {
                neighbors.push(*edge);
            }
        }
        let contribution = 0.25 * seed_score / (neighbors.len().max(1) as f64).sqrt();
        for neighbor in neighbors {
            if let Some(slot) = boosts.get_mut(neighbor) {
                *slot += contribution;
            }
        }
    }
    boosts
}

fn max_seed_score(scores: &[f64]) -> f64 {
    let mut sorted: Vec<f64> = scores.iter().copied().filter(|s| *s > 0.0).collect();
    sorted.sort_by(|a, b| b.total_cmp(a));
    sorted.first().copied().unwrap_or(0.0)
}

fn edges_to_paths(edges: Option<&Vec<usize>>, docs: &[KbDocInput]) -> Vec<String> {
    edges
        .map(|list| {
            list.iter()
                .filter_map(|e| docs.get(*e).map(|d| d.path.clone()))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "kb_search_tests.rs"]
mod tests;
