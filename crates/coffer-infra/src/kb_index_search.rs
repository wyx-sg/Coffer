//! Knowledge search over the incremental SQLite index with collection filters.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use coffer_domain::kb_frontmatter::{VerificationState, stale_threshold_days, verification_state};
use coffer_domain::kb_search::{KbDocInput, search_kb};
use coffer_ipc::{KbSearchRequest, KbSearchResponse};

use crate::kb_index::KbIndex;
use crate::kb_store::{KbCollection, list_collections};
use crate::paths::CofferPaths;

fn today_epoch_days() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs() / 86_400).unwrap_or(0))
        .unwrap_or(0)
}

impl KbIndex {
    pub fn search(
        &self,
        paths: &CofferPaths,
        request: &KbSearchRequest,
        group_turn: bool,
    ) -> Result<KbSearchResponse, String> {
        let started = Instant::now();
        let effective_group_turn = group_turn || request.simulate_group_turn;
        let knowledge_dir = paths.knowledge_dir();
        self.sync(&knowledge_dir)?;
        let collections: BTreeMap<String, KbCollection> = list_collections(&knowledge_dir)
            .into_iter()
            .map(|c| (c.name.clone(), c))
            .collect();
        let whitelist: Option<BTreeSet<String>> = request
            .collections
            .as_ref()
            .and_then(|list| (!list.is_empty()).then(|| list.iter().cloned().collect()));
        let excluded: BTreeSet<String> = request
            .exclude_collections
            .clone()
            .unwrap_or_default()
            .into_iter()
            .collect();
        let today = today_epoch_days();
        let excluded_by_privacy: Vec<String> = collections
            .values()
            .filter(|col| {
                col.config.is_private_for_group()
                    && whitelist
                        .as_ref()
                        .is_none_or(|allowed| allowed.contains(&col.name))
                    && !excluded.contains(&col.name)
            })
            .map(|col| col.name.clone())
            .collect();
        let conn = self.lock_conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT path, collection, title, summary, aliases_json, headings_json, body,
                        verified_at, is_source, out_links_json FROM kb_docs ORDER BY path",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, Option<String>>(7)?,
                    row.get::<_, i64>(8)?,
                    row.get::<_, String>(9)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        let mut docs: Vec<KbDocInput> = Vec::new();
        for row in rows {
            let (
                path,
                collection,
                title,
                summary,
                aliases_json,
                headings_json,
                body,
                verified_at,
                is_source,
                out_links_json,
            ) = row.map_err(|e| e.to_string())?;
            if !request.include_sources && is_source != 0 {
                continue;
            }
            if let Some(allowed) = &whitelist
                && !allowed.contains(&collection)
            {
                continue;
            }
            if excluded.contains(&collection) {
                continue;
            }
            let config = collections.get(&collection).map(|c| &c.config);
            if effective_group_turn && config.is_some_and(|c| c.is_private_for_group()) {
                continue;
            }
            let threshold = config.map_or(180, |cfg| stale_threshold_days(&path, cfg));
            let stale = is_source == 0
                && matches!(
                    verification_state(verified_at.as_deref(), threshold, today),
                    VerificationState::Stale
                );
            let aliases: Vec<String> = serde_json::from_str(&aliases_json).unwrap_or_default();
            let headings: Vec<String> = serde_json::from_str(&headings_json).unwrap_or_default();
            let out_links: Vec<String> = serde_json::from_str(&out_links_json).unwrap_or_default();
            docs.push(KbDocInput {
                path,
                collection,
                title,
                summary,
                aliases,
                headings,
                body,
                verified_at,
                stale,
                out_links,
                in_links: Vec::new(),
            });
        }
        let allowed_paths: BTreeSet<String> = docs.iter().map(|d| d.path.clone()).collect();
        let mut incoming: HashMap<String, Vec<String>> = HashMap::new();
        for doc in &docs {
            for target in &doc.out_links {
                if allowed_paths.contains(target) && target != &doc.path {
                    incoming
                        .entry(target.clone())
                        .or_default()
                        .push(doc.path.clone());
                }
            }
        }
        for doc in &mut docs {
            if let Some(back) = incoming.get(&doc.path) {
                doc.in_links = back.clone();
            }
            doc.out_links.retain(|t| allowed_paths.contains(t));
        }
        let total_candidates = docs.len();
        let limit = request.limit.unwrap_or(10).clamp(1, 50);
        let hits = search_kb(&docs, &request.query, limit);
        Ok(KbSearchResponse {
            query: request.query.clone(),
            total_candidates,
            docs: hits.clone(),
            hits,
            excluded_collections: excluded_by_privacy,
            elapsed_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        })
    }
}
