//! CLI handlers for `coffer kb list|lint|search` (daemon-first with offline fallback).

use std::time::{SystemTime, UNIX_EPOCH};

use clap::Subcommand;
use coffer_domain::RequestState;
use coffer_domain::kb_frontmatter::{is_page_stale, stale_threshold_days};
use coffer_infra::CofferPaths;
use coffer_infra::kb_index::KbIndex;
use coffer_infra::kb_store::{
    collect_collection_pages, lint_knowledge, list_collection_summaries, list_collections,
    parse_page,
};
use coffer_ipc::{
    AgentErrorEnvelope, KbCollectionsResponse, KbLintResponse, KbSearchRequest, KbSearchResponse,
};
use serde_json::json;

use crate::uds_client;

#[derive(Subcommand)]
pub enum KbCommand {
    /// List knowledge collections and documents
    List {
        #[arg(long)]
        collection: Option<String>,
    },
    /// Validate collection README, frontmatter and internal links
    Lint {
        collection: Option<String>,
        #[arg(long)]
        strict: bool,
    },
    /// Four-signal knowledge search
    Search {
        query: String,
        #[arg(long = "collection")]
        collections: Vec<String>,
        #[arg(long = "exclude-collection")]
        exclude_collections: Vec<String>,
        #[arg(long, default_value_t = 10)]
        limit: usize,
        #[arg(long)]
        include_sources: bool,
    },
}

fn envelope(code: &str, message: String, next: &str) -> AgentErrorEnvelope {
    AgentErrorEnvelope {
        error_code: code.to_owned(),
        message,
        request_state: RequestState::NotSent,
        next_action: next.to_owned(),
    }
}

fn from_body(code: u16, body: &str) -> AgentErrorEnvelope {
    serde_json::from_str::<AgentErrorEnvelope>(body).unwrap_or_else(|_| {
        envelope(
            "daemon_http_error",
            format!("HTTP {code}: {body}"),
            "Run `coffer doctor --json`",
        )
    })
}

fn today_days() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs() / 86_400).unwrap_or(0))
        .unwrap_or(0)
}

pub async fn run_kb_cmd(
    action: KbCommand,
    paths: &CofferPaths,
    json: bool,
) -> Result<i32, AgentErrorEnvelope> {
    match action {
        KbCommand::List { collection } => {
            let collections = list_collections(&paths.knowledge_dir());
            let today = today_days();
            let mut docs = Vec::new();
            for col in &collections {
                if let Some(filter) = &collection
                    && filter != &col.name
                {
                    continue;
                }
                for file in collect_collection_pages(col) {
                    if let Some(page) = parse_page(&paths.knowledge_dir(), &col.name, &file) {
                        let stale = is_page_stale(
                            page.verified_at.as_deref(),
                            stale_threshold_days(&page.rel_path, &col.config),
                            today,
                        );
                        docs.push(json!({
                            "path": page.rel_path,
                            "collection": page.collection,
                            "title": page.title,
                            "verified_at": page.verified_at,
                            "stale": stale,
                        }));
                    }
                }
            }
            let mut summaries = list_collection_summaries(paths);
            if let Some(filter) = &collection {
                summaries.retain(|c| &c.name == filter);
            }
            let payload = json!({"collections": summaries, "docs": docs});
            if json {
                println!(
                    "{}",
                    serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_owned())
                );
            } else {
                for doc in payload
                    .get("docs")
                    .and_then(|v| v.as_array())
                    .unwrap_or(&Vec::new())
                {
                    println!(
                        "{}  —  {}",
                        doc.get("path").and_then(|v| v.as_str()).unwrap_or(""),
                        doc.get("title").and_then(|v| v.as_str()).unwrap_or("")
                    );
                }
            }
            Ok(0)
        }
        KbCommand::Lint { collection, strict } => {
            let payload = json!({"collection": collection, "strict": strict}).to_string();
            let result: KbLintResponse = match uds_client::send_json(
                &paths.daemon_sock(),
                "POST",
                "/v1/knowledge/lint",
                Some(payload),
            )
            .await
            {
                Ok((code, body)) if (200..300).contains(&code) => serde_json::from_str(&body)
                    .map_err(|e| envelope("decode_failed", e.to_string(), "Retry"))?,
                Ok((code, body)) => return Err(from_body(code, &body)),
                Err(_) => lint_knowledge(paths, collection.as_deref(), today_days()),
            };
            if json {
                println!(
                    "{}",
                    serde_json::to_string(&result).unwrap_or_else(|_| "{}".to_owned())
                );
            } else {
                for finding in &result.findings {
                    println!(
                        "[{}] {} {} {} — {}",
                        finding.severity,
                        finding.kind,
                        finding.path.clone().unwrap_or_default(),
                        finding.target.clone().unwrap_or_default(),
                        finding.message
                    );
                }
                println!(
                    "collections={} docs={} errors={} warnings={}",
                    result.collections_checked,
                    result.docs_checked,
                    result.error_count,
                    result.warning_count
                );
            }
            let failed = result.error_count > 0 || (strict && result.warning_count > 0);
            Ok(if failed { 1 } else { 0 })
        }
        KbCommand::Search {
            query,
            collections,
            exclude_collections,
            limit,
            include_sources,
        } => {
            let request = KbSearchRequest {
                query,
                collections: (!collections.is_empty()).then_some(collections),
                exclude_collections: (!exclude_collections.is_empty())
                    .then_some(exclude_collections),
                limit: Some(limit),
                include_sources,
            };
            let payload = serde_json::to_string(&request)
                .map_err(|e| envelope("encode_failed", e.to_string(), "Retry"))?;
            let mut headers: Vec<(&str, String)> = Vec::new();
            if let Ok(token) = std::env::var("COFFER_CHANNEL_TURN_TOKEN") {
                if !token.trim().is_empty() {
                    headers.push(("x-coffer-channel-turn-token", token));
                }
            }
            let response: KbSearchResponse = match uds_client::send_json_with_headers(
                &paths.daemon_sock(),
                "POST",
                "/v1/knowledge/search",
                Some(payload),
                &headers,
            )
            .await
            {
                Ok((code, body)) if (200..300).contains(&code) => serde_json::from_str(&body)
                    .map_err(|e| envelope("decode_failed", e.to_string(), "Retry"))?,
                Ok((code, body)) => return Err(from_body(code, &body)),
                Err(_) => {
                    let index = KbIndex::open(&paths.local_dir()).map_err(|e| {
                        envelope("kb_index_failed", e, "Check ~/.coffer/local permissions")
                    })?;
                    index
                        .search(paths, &request, false)
                        .map_err(|e| envelope("kb_search_failed", e, "Check knowledge files"))?
                }
            };
            if json {
                println!(
                    "{}",
                    serde_json::to_string(&response).unwrap_or_else(|_| "{}".to_owned())
                );
            } else {
                for hit in &response.hits {
                    println!(
                        "{:.2}  {}  —  {}  [{}]",
                        hit.score,
                        hit.path,
                        hit.title,
                        hit.matched_by.join(",")
                    );
                }
            }
            Ok(0)
        }
    }
}

#[allow(dead_code)]
fn _keep(_: KbCollectionsResponse) {}
