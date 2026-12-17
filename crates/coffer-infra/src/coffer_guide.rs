//! Deterministic rendering of `vault/skills/coffer-guide/SKILL.md`.

use std::fs;
use std::io;
use std::path::Path;

use crate::reconciler::list_knowledge_docs;

pub fn render_coffer_guide(knowledge_dir: &Path, vault_display: &str) -> io::Result<String> {
    let docs = list_knowledge_docs(knowledge_dir)?;
    let mut content = String::from(
        "---\nname: coffer-guide\ndescription: Discover Coffer tools and local Markdown knowledge on demand.\n---\n\n\
         # Coffer Guide\n\n\
         Use the `coffer` CLI on demand instead of loading unused schemas:\n\
         - Search tools (returns top matches + compact schemas): `coffer tool search \"<query>\" --json`\n\
         - Invoke a tool: `printf '%s' '{\"key\":\"VALUE\"}' | coffer tool call <group:tool> --stdin --json`\n\
         - Preview without sending: `coffer tool call <group:tool> --args '{...}' --dry-run`\n\
         - Search local knowledge: `coffer kb search \"<query>\" --json` or the `coffer__kb_search` tool\n\
         - Fallback when daemon is offline: read Markdown directly under `",
    );
    content.push_str(vault_display);
    content.push_str("/knowledge/`\n- Diagnostics: `coffer doctor --json`\n\n");
    content.push_str(
        "Write safety: check `request_state` (`not_sent` | `sent_unknown` | `completed`). Never auto-retry writes.\n",
    );
    if !docs.is_empty() {
        content.push_str("\n## Local Knowledge\n");
        for doc in &docs {
            content.push_str(&format!("- `{}` — {}\n", doc.path, doc.title));
        }
    }
    Ok(content)
}

/// Write `coffer-guide/SKILL.md` only when bytes change; returns `(knowledge_docs, changed)`.
pub fn write_coffer_guide(
    skills_dir: &Path,
    knowledge_dir: &Path,
    vault_display: &str,
) -> io::Result<(usize, bool)> {
    let docs = list_knowledge_docs(knowledge_dir)?;
    let content = render_coffer_guide(knowledge_dir, vault_display)?;
    let guide_dir = skills_dir.join("coffer-guide");
    fs::create_dir_all(&guide_dir)?;
    let path = guide_dir.join("SKILL.md");
    let existing = fs::read_to_string(&path).unwrap_or_default();
    let changed = existing != content;
    if changed {
        fs::write(&path, content)?;
    }
    Ok((docs.len(), changed))
}
