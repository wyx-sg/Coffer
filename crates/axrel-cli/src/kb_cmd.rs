//! CLI handlers for `axrel kb list|lint|search|new|init|restore|migrate-legacy`.

use axrel_infra::AxrelPaths;
use axrel_infra::kb_docs::list_docs;
use axrel_infra::kb_index::KbIndex;
use axrel_infra::kb_lint::lint_knowledge_filtered;
use axrel_infra::kb_migrate::rewrite_legacy_verified_dir;
use axrel_infra::kb_mutations::{create_collection, create_document};
use axrel_infra::kb_summary::today_epoch_days;
use axrel_infra::kb_trash::restore_document;
use axrel_ipc::{
    AgentErrorEnvelope, KbNewCollectionRequest, KbNewDocRequest, KbSearchRequest, KbSearchResponse,
};
use clap::Subcommand;
use serde_json::json;

use crate::kb_cmd_util::{
    envelope, from_body, is_restricted_turn_env, op_err, print_created, print_docs_human,
    print_json, url_escape,
};
use crate::uds_client;

#[derive(Subcommand)]
pub enum KbCommand {
    /// List knowledge collections and document/source metadata
    List {
        #[arg(long)]
        collection: Option<String>,
        /// Filter kind: all | docs | sources
        #[arg(long, default_value = "all")]
        kind: String,
    },
    /// Validate collection README, frontmatter and internal links
    Lint {
        collection: Option<String>,
        /// Limit findings to one document path
        #[arg(long)]
        path: Option<String>,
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
        /// Simulate a group-chat turn (privacy filter verification only)
        #[arg(long)]
        simulate_group_turn: bool,
    },
    /// Create a new Markdown document without overwriting existing files
    New {
        collection: String,
        file_name: String,
        #[arg(long)]
        folder: Option<String>,
        #[arg(long)]
        title: Option<String>,
        #[arg(long = "type")]
        doc_type: Option<String>,
    },
    /// Create a new knowledge collection (README skeleton, group chat off by default)
    Init {
        name: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        allow_group_chat: bool,
    },
    /// Restore a document previously moved to `vault/.trash/`
    Restore { trash_id: String },
    /// Rewrite legacy frontmatter `verified:` keys to `verified_at:` (idempotent)
    MigrateLegacy,
}

#[allow(clippy::cognitive_complexity)]
pub async fn run_kb_cmd(
    action: KbCommand,
    paths: &AxrelPaths,
    json: bool,
) -> Result<i32, AgentErrorEnvelope> {
    match action {
        KbCommand::List { collection, kind } => {
            let mut query = format!("/v1/knowledge/docs?kind={}", url_escape(&kind));
            if let Some(filter) = collection.as_deref().filter(|v| !v.is_empty()) {
                query.push_str("&collection=");
                query.push_str(&url_escape(filter));
            }
            let (code, body) = uds_client::send_json(&paths.agent_sock(), "GET", &query, None)
                .await
                .unwrap_or((0, String::new()));
            if (200..300).contains(&code) {
                if json {
                    println!("{body}");
                } else {
                    print_docs_human(&body);
                }
                return Ok(0);
            }
            if code != 0 {
                return Err(from_body(code, &body));
            }
            if is_restricted_turn_env() {
                return Err(envelope(
                    "daemon_unreachable",
                    "daemon is unreachable during an isolated channel turn; refusing local KB fallback"
                        .to_owned(),
                    "Ensure Axrel daemon is running",
                ));
            }
            let index = KbIndex::open(&paths.local_dir())
                .map_err(|e| envelope("kb_index_failed", e, "Check ~/.axrel/local permissions"))?;
            let response = list_docs(&index, paths, collection.as_deref(), Some(&kind))
                .map_err(|e| envelope("knowledge_list_failed", e, "Check knowledge files"))?;
            if json {
                print_json(&response);
            } else {
                for doc in &response.docs {
                    println!("{}  —  {}  [{}]", doc.path, doc.title, doc.verification);
                }
            }
            Ok(0)
        }
        KbCommand::Lint {
            collection,
            path,
            strict,
        } => {
            let payload =
                json!({"collection": collection, "path": path, "strict": strict}).to_string();
            let result: axrel_ipc::KbLintResponse = match uds_client::send_json(
                &paths.agent_sock(),
                "POST",
                "/v1/knowledge/lint",
                Some(payload),
            )
            .await
            {
                Ok((code, body)) if (200..300).contains(&code) => serde_json::from_str(&body)
                    .map_err(|e| envelope("decode_failed", e.to_string(), "Retry"))?,
                Ok((code, body)) => return Err(from_body(code, &body)),
                Err(_) => {
                    if is_restricted_turn_env() {
                        return Err(envelope(
                            "daemon_unreachable",
                            "daemon is unreachable during an isolated channel turn; refusing local KB fallback".to_owned(),
                            "Ensure Axrel daemon is running",
                        ));
                    }
                    lint_knowledge_filtered(
                        paths,
                        collection.as_deref(),
                        path.as_deref(),
                        today_epoch_days(),
                    )
                }
            };
            if json {
                print_json(&result);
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
            simulate_group_turn,
        } => {
            let request = KbSearchRequest {
                query,
                collections: (!collections.is_empty()).then_some(collections),
                exclude_collections: (!exclude_collections.is_empty())
                    .then_some(exclude_collections),
                limit: Some(limit),
                include_sources,
                simulate_group_turn,
            };
            let payload = serde_json::to_string(&request)
                .map_err(|e| envelope("encode_failed", e.to_string(), "Retry"))?;
            let mut headers: Vec<(&str, String)> = Vec::new();
            if let Ok(token) = std::env::var("AXREL_CHANNEL_TURN_TOKEN")
                && !token.trim().is_empty()
            {
                headers.push(("x-axrel-channel-turn-token", token));
            }
            let response: KbSearchResponse = match uds_client::send_json_with_headers(
                &paths.agent_sock(),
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
                    if is_restricted_turn_env() {
                        return Err(envelope(
                            "daemon_unreachable",
                            "daemon is unreachable during an isolated channel turn; refusing local KB fallback".to_owned(),
                            "Ensure Axrel daemon is running",
                        ));
                    }
                    let index = KbIndex::open(&paths.local_dir()).map_err(|e| {
                        envelope("kb_index_failed", e, "Check ~/.axrel/local permissions")
                    })?;
                    index
                        .search(paths, &request, request.simulate_group_turn)
                        .map_err(|e| envelope("kb_search_failed", e, "Check knowledge files"))?
                }
            };
            if json {
                print_json(&response);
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
        KbCommand::New {
            collection,
            file_name,
            folder,
            title,
            doc_type,
        } => {
            let req = KbNewDocRequest {
                collection,
                folder,
                file_name,
                title,
                doc_type,
            };
            let payload = serde_json::to_string(&req)
                .map_err(|e| envelope("encode_failed", e.to_string(), "Retry"))?;
            match uds_client::send_json(
                &paths.admin_sock(),
                "POST",
                "/v1/knowledge/new",
                Some(payload),
            )
            .await
            {
                Ok((code, body)) if (200..300).contains(&code) => {
                    print_created(json, &body);
                }
                Ok((code, body)) => return Err(from_body(code, &body)),
                Err(_) => {
                    let rel = create_document(paths, &req).map_err(op_err)?;
                    if json {
                        println!("{}", json!({"ok": true, "path": rel}));
                    } else {
                        println!("created {rel}");
                    }
                }
            }
            Ok(0)
        }
        KbCommand::Init {
            name,
            title,
            allow_group_chat,
        } => {
            let req = KbNewCollectionRequest {
                name,
                title,
                allow_group_chat,
            };
            let payload = serde_json::to_string(&req)
                .map_err(|e| envelope("encode_failed", e.to_string(), "Retry"))?;
            match uds_client::send_json(
                &paths.admin_sock(),
                "POST",
                "/v1/knowledge/collections",
                Some(payload),
            )
            .await
            {
                Ok((code, body)) if (200..300).contains(&code) => {
                    if json {
                        println!("{body}");
                    } else {
                        println!("collection created");
                    }
                }
                Ok((code, body)) => return Err(from_body(code, &body)),
                Err(_) => {
                    let created = create_collection(paths, &req).map_err(op_err)?;
                    if json {
                        println!("{}", json!({"ok": true, "name": created}));
                    } else {
                        println!("collection created: {created}");
                    }
                }
            }
            Ok(0)
        }
        KbCommand::Restore { trash_id } => {
            let payload = json!({"trash_id": trash_id}).to_string();
            match uds_client::send_json(
                &paths.admin_sock(),
                "POST",
                "/v1/knowledge/restore",
                Some(payload),
            )
            .await
            {
                Ok((code, body)) if (200..300).contains(&code) => {
                    if json {
                        println!("{body}");
                    } else {
                        println!("restored");
                    }
                }
                Ok((code, body)) => return Err(from_body(code, &body)),
                Err(_) => {
                    let rel = restore_document(paths, &trash_id).map_err(op_err)?;
                    if json {
                        println!("{}", json!({"ok": true, "path": rel}));
                    } else {
                        println!("restored {rel}");
                    }
                }
            }
            Ok(0)
        }
        KbCommand::MigrateLegacy => {
            match uds_client::send_json(
                &paths.admin_sock(),
                "POST",
                "/v1/knowledge/migrate-legacy",
                Some("{}".to_owned()),
            )
            .await
            {
                Ok((code, body)) if (200..300).contains(&code) => {
                    if json {
                        println!("{body}");
                    } else {
                        let changed = serde_json::from_str::<serde_json::Value>(&body)
                            .ok()
                            .and_then(|v| v.get("changed").and_then(|c| c.as_u64()))
                            .unwrap_or(0);
                        println!("rewrote {changed} document(s)");
                    }
                }
                Ok((code, body)) => return Err(from_body(code, &body)),
                Err(_) => {
                    let changed =
                        rewrite_legacy_verified_dir(&paths.knowledge_dir()).map_err(|e| {
                            envelope("knowledge_migrate_failed", e, "Check knowledge permissions")
                        })?;
                    if json {
                        println!("{}", json!({"ok": true, "changed": changed}));
                    } else {
                        println!("rewrote {changed} document(s)");
                    }
                }
            }
            Ok(0)
        }
    }
}
