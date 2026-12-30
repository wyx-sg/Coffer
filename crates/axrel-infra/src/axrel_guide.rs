//! Deterministic rendering of `vault/skills/axrel-guide/SKILL.md`.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

use crate::reconciler::list_knowledge_docs;

fn is_collection_private(knowledge_dir: &Path, collection: &str) -> bool {
    let readme = knowledge_dir.join(collection).join("README.md");
    let cfg = fs::read_to_string(readme)
        .map(|content| axrel_domain::kb_frontmatter::parse_collection_config(&content))
        .unwrap_or_default();
    cfg.allow_group_chat == Some(false)
        || cfg
            .visibility
            .as_deref()
            .is_some_and(|v| v.eq_ignore_ascii_case("private"))
}

pub fn render_axrel_guide(knowledge_dir: &Path, vault_display: &str) -> io::Result<String> {
    let docs = list_knowledge_docs(knowledge_dir)?;
    let mut content = String::from(
        "---\nname: axrel-guide\ndescription: Discover Axrel tools and local Markdown knowledge on demand.\n---\n\n\
         # Axrel Guide\n\n\
         Use the `axrel` CLI on demand instead of loading unused schemas:\n\
         - Search tools (returns top matches + compact schemas): `axrel tool search \"<query>\" --json`\n\
         - Invoke a tool: `printf '%s' '{\"key\":\"VALUE\"}' | axrel tool call <group:tool> --stdin --json`\n\
         - Preview without sending: `axrel tool call <group:tool> --args '{...}' --dry-run`\n\
         - Stateful MCP sessions: `eval \"$(axrel session start)\"` sets `AXREL_TOOL_SESSION`\n\
         - Search local knowledge: `axrel kb search \"<query>\" --json` or the `axrel__kb_search` tool\n\
         - Fallback when daemon is offline (exit `4` / `daemon_unreachable`): read Markdown directly under `",
    );
    content.push_str(vault_display);
    content.push_str("/knowledge/`\n- Diagnostics: `axrel doctor --json`\n\n");
    content.push_str(
        "Write safety: check `request_state` (`not_sent` | `sent_unknown` | `completed`). Never auto-retry writes.\n\
         Approvals: if a call exits `3` (`approval_required`), ask the human to approve in Axrel.app, wait via `axrel approval status <id>`, then re-run with `--approval-id <id>`.\n",
    );
    let mut by_collection: BTreeMap<String, usize> = BTreeMap::new();
    for doc in &docs {
        let collection = doc.path.split('/').next().unwrap_or("root");
        if is_collection_private(knowledge_dir, collection) {
            continue;
        }
        *by_collection.entry(collection.to_owned()).or_insert(0) += 1;
    }
    if !by_collection.is_empty() {
        content.push_str("\n## Local Knowledge Collections\n");
        for (collection, count) in by_collection.iter().take(24) {
            content.push_str(&format!("- `{collection}/` ({count} docs)\n"));
        }
        content
            .push_str("Use `axrel kb search \"<query>\" --json` to search documents on demand.\n");
    }
    Ok(content)
}

/// Write `axrel-guide/SKILL.md` only when bytes change; returns `(knowledge_docs, changed)`.
pub fn write_axrel_guide(
    skills_dir: &Path,
    knowledge_dir: &Path,
    vault_display: &str,
) -> io::Result<(usize, bool)> {
    let docs = list_knowledge_docs(knowledge_dir)?;
    let content = render_axrel_guide(knowledge_dir, vault_display)?;
    let guide_dir = skills_dir.join("axrel-guide");
    fs::create_dir_all(&guide_dir)?;
    let path = guide_dir.join("SKILL.md");
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let changed = existing != content;
    if changed {
        fs::write(&path, content)?;
    }
    Ok((docs.len(), changed))
}
