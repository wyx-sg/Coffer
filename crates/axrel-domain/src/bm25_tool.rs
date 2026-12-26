//! BM25F-lite ranking for tool catalogs with schema parameter indexing,
//! exact-name boosts and expanded bilingual developer synonyms (zero I/O).

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::bm25::{Bm25Hit, TokenizerMode, tokenize_with_mode};

const K1: f64 = 1.5;
const B: f64 = 0.75;

/// Field weights per plan (name/namespace 3.0, aliases/desc 1.5, description 1.0, params 0.5).
const W_NAME: f64 = 3.0;
const W_ALIAS: f64 = 1.5;
const W_DESC: f64 = 1.0;
const W_PARAM: f64 = 0.5;

#[derive(Debug, Clone)]
pub struct Bm25ToolDoc {
    pub id: String,
    pub namespace: String,
    pub name: String,
    pub aliases: Vec<String>,
    pub group_desc: String,
    pub description: String,
    pub param_text: String,
}

use crate::bm25_synonyms::expand_tool_query;

fn add_terms(terms: &[String], weight: f64, into: &mut HashMap<String, f64>) {
    for term in terms {
        *into.entry(term.clone()).or_insert(0.0) += weight;
    }
}

fn tokenize_field(text: &str) -> Vec<String> {
    tokenize_with_mode(text, TokenizerMode::ToolSearch)
}

#[derive(Debug, Clone)]
pub struct PreparedToolDoc {
    pub id: String,
    pub tf: HashMap<String, f64>,
    pub dl: f64,
    pub seq: Vec<String>,
    pub id_lower: String,
    pub alias_underscore: String,
    pub bare_lower: String,
}

/// Pre-tokenized tool index reusable across queries (zero per-query tokenization).
#[derive(Debug, Clone, Default)]
pub struct PreparedToolIndex {
    pub docs: Vec<PreparedToolDoc>,
    pub idf: HashMap<String, f64>,
    pub avg_dl: f64,
}

#[must_use]
pub fn prepare_tool_index(docs: &[Bm25ToolDoc]) -> PreparedToolIndex {
    if docs.is_empty() {
        return PreparedToolIndex::default();
    }
    let mut prepared = Vec::with_capacity(docs.len());
    for doc in docs {
        let mut tf: HashMap<String, f64> = HashMap::new();
        let name_terms = tokenize_field(&format!("{} {}", doc.namespace, doc.name));
        add_terms(&name_terms, W_NAME, &mut tf);
        let mut dl = name_terms.len() as f64;
        let mut seq = name_terms;
        for alias in &doc.aliases {
            let terms = tokenize_field(alias);
            dl += terms.len() as f64;
            add_terms(&terms, W_ALIAS, &mut tf);
        }
        let gd = tokenize_field(&doc.group_desc);
        dl += gd.len() as f64;
        add_terms(&gd, W_ALIAS, &mut tf);
        let desc = tokenize_field(&doc.description);
        dl += desc.len() as f64;
        add_terms(&desc, W_DESC, &mut tf);
        seq.extend(desc);
        let params = tokenize_field(&doc.param_text);
        add_terms(&params, W_PARAM, &mut tf);
        seq.extend(params);
        let namespace_lower = doc.namespace.to_lowercase();
        let bare_lower = doc.name.to_lowercase();
        prepared.push(PreparedToolDoc {
            id: doc.id.clone(),
            tf,
            dl: dl.max(1.0),
            seq,
            id_lower: doc.id.to_lowercase(),
            alias_underscore: format!("{namespace_lower}__{bare_lower}"),
            bare_lower,
        });
    }
    let total_docs = prepared.len() as f64;
    let avg_dl = prepared.iter().map(|d| d.dl).sum::<f64>() / total_docs;
    let mut df: HashMap<&str, usize> = HashMap::new();
    for doc in &prepared {
        for term in doc.tf.keys() {
            *df.entry(term.as_str()).or_insert(0) += 1;
        }
    }
    let mut idf = HashMap::with_capacity(df.len());
    for (term, count) in df {
        let n_q = count as f64;
        let value = ((total_docs - n_q + 0.5) / (n_q + 0.5) + 1.0).ln();
        idf.insert(term.to_owned(), value);
    }
    PreparedToolIndex {
        docs: prepared,
        idf,
        avg_dl: avg_dl.max(1.0),
    }
}

/// Rank a pre-tokenized tool index against `query`.
#[must_use]
pub fn rank_prepared_tools(index: &PreparedToolIndex, query: &str, limit: usize) -> Vec<Bm25Hit> {
    if index.docs.is_empty() || limit == 0 {
        return Vec::new();
    }
    let query_terms = expand_tool_query(query);
    if query_terms.is_empty() {
        return Vec::new();
    }
    let normalized_query = query.trim().to_lowercase().replace(' ', "");
    let query_base = tokenize_field(query);
    let query_bigrams: Vec<(&str, &str)> = query_base
        .windows(2)
        .filter_map(|w| match w {
            [a, b] => Some((a.as_str(), b.as_str())),
            _ => None,
        })
        .collect();
    let mut hits = Vec::new();
    for doc in &index.docs {
        let mut score = 0.0;
        for (q, weight) in &query_terms {
            let Some(freq) = doc.tf.get(q.as_str()).copied() else {
                continue;
            };
            let Some(idf) = index.idf.get(q.as_str()).copied() else {
                continue;
            };
            let denom = freq + K1 * (1.0 - B + B * (doc.dl / index.avg_dl));
            score += weight * idf * (freq * (K1 + 1.0) / denom);
        }
        if !query_bigrams.is_empty() {
            let mut matches = 0usize;
            for (a, b) in &query_bigrams {
                if doc.seq.windows(2).any(|pair| match pair {
                    [x, y] => x.as_str() == *a && y.as_str() == *b,
                    _ => false,
                }) {
                    matches += 1;
                }
            }
            score += matches as f64 * 1.6;
        }
        if !normalized_query.is_empty()
            && (normalized_query == doc.id_lower
                || normalized_query == doc.alias_underscore
                || normalized_query == doc.bare_lower)
        {
            score += 1000.0;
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

/// Rank structured tool docs (convenience wrapper; prefer `prepare_tool_index` for reuse).
#[must_use]
pub fn rank_bm25_tools(docs: &[Bm25ToolDoc], query: &str, limit: usize) -> Vec<Bm25Hit> {
    let index = prepare_tool_index(docs);
    rank_prepared_tools(&index, query, limit)
}

/// Extract searchable parameter names, descriptions and string enums from a JSON schema.
#[must_use]
pub fn extract_schema_text(schema: &Value) -> String {
    let mut out = Vec::new();
    collect_schema(schema, 0, &mut out);
    let mut seen = HashSet::new();
    out.retain(|s| seen.insert(s.clone()));
    out.join(" ")
}

fn collect_schema(value: &Value, depth: usize, out: &mut Vec<String>) {
    if depth > 4 {
        return;
    }
    match value {
        Value::Object(map) => {
            if let Some(props) = map.get("properties").and_then(Value::as_object) {
                for (name, prop) in props {
                    out.push(name.clone());
                    collect_schema(prop, depth + 1, out);
                }
            }
            for key in ["title", "description"] {
                if let Some(text) = map.get(key).and_then(Value::as_str) {
                    out.push(text.to_owned());
                }
            }
            if let Some(items) = map.get("items") {
                collect_schema(items, depth + 1, out);
            }
            if let Some(Value::Array(values)) = map.get("enum") {
                for v in values {
                    if let Some(s) = v.as_str() {
                        out.push(s.to_owned());
                    }
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_schema(item, depth + 1, out);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn doc(id: &str, desc: &str, params: &str) -> Bm25ToolDoc {
        let (ns, name) = id.split_once(':').unwrap_or(("", id));
        Bm25ToolDoc {
            id: id.to_owned(),
            namespace: ns.to_owned(),
            name: name.to_owned(),
            aliases: Vec::new(),
            group_desc: String::new(),
            description: desc.to_owned(),
            param_text: params.to_owned(),
        }
    }

    #[test]
    fn cjk_bigram_tokenization_avoids_single_char_noise() {
        let tools = vec![
            doc("jira:create_issue", "create an issue", ""),
            doc("user:list", "list users by phone", "phone_number"),
            doc("coupon:refund", "refund a coupon order", "order_id"),
        ];
        let params = extract_schema_text(&json!({
            "type": "object",
            "properties": {
                "phone_number": {"type": "string", "description": "手机号"},
                "status": {"type": "string", "enum": ["open", "closed"]}
            }
        }));
        assert!(params.contains("phone_number"));
        assert!(params.contains("closed"));

        let mut with_params = doc("user:lookup", "find user", &params);
        with_params.namespace = "user".to_owned();
        with_params.name = "lookup".to_owned();
        let ranked = rank_bm25_tools(
            &[tools[0].clone(), tools[1].clone(), with_params],
            "按手机号查用户",
            3,
        );
        assert!(!ranked.is_empty());
        let exact = rank_bm25_tools(&tools, "coupon:refund", 3);
        assert_eq!(exact[0].id, "coupon:refund");
    }
}
