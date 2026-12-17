//! Managed `<!-- coffer:global:start -->` block rendering, byte-preserving
//! injection/removal and drift classification (pure string algorithms).

pub const GLOBAL_START: &str = "<!-- coffer:global:start -->";
pub const GLOBAL_END: &str = "<!-- coffer:global:end -->";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GlobalDeliveryMode {
    Reference,
    InlineCopy,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BlockError {
    #[error("{0}")]
    Malformed(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockStatus {
    Synced,
    Missing,
    Outdated,
    Malformed,
}

/// Build the controlled block body (without trailing newline after end marker).
#[must_use]
pub fn render_global_block(mode: GlobalDeliveryMode, content_or_ref: &str) -> String {
    let inner = match mode {
        GlobalDeliveryMode::Reference => {
            let trimmed = content_or_ref.trim();
            if trimmed.is_empty() {
                String::new()
            } else {
                format!("{trimmed}\n")
            }
        }
        GlobalDeliveryMode::InlineCopy => {
            let trimmed = content_or_ref.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                String::new()
            } else {
                format!("{trimmed}\n")
            }
        }
        GlobalDeliveryMode::Unsupported => String::new(),
    };
    if inner.is_empty() {
        format!("{GLOBAL_START}\n{GLOBAL_END}")
    } else {
        format!("{GLOBAL_START}\n{inner}{GLOBAL_END}")
    }
}

fn line_matches(line: &str, marker: &str) -> bool {
    line.trim_end_matches(['\r', '\n']) == marker
}

fn marker_counts(content: &str) -> (usize, usize, bool) {
    let start_total = content.matches(GLOBAL_START).count();
    let end_total = content.matches(GLOBAL_END).count();
    let mut start_lines = 0usize;
    let mut end_lines = 0usize;
    let mut exact = true;
    for line in content.split_inclusive('\n') {
        if line_matches(line, GLOBAL_START) {
            start_lines += 1;
        } else if line.contains(GLOBAL_START) {
            exact = false;
        }
        if line_matches(line, GLOBAL_END) {
            end_lines += 1;
        } else if line.contains(GLOBAL_END) {
            exact = false;
        }
    }
    let valid = start_lines == start_total
        && end_lines == end_total
        && start_total == end_lines
        && start_lines <= 1
        && end_lines <= 1;
    (start_lines, end_lines, valid && exact)
}

fn find_marker_line(lines: &[&str], marker: &str) -> Option<usize> {
    lines.iter().position(|line| line_matches(line, marker))
}

/// Inject or update the managed block. Returns `(new_content, changed)`.
pub fn inject_global_block(
    existing: Option<&str>,
    block: &str,
) -> Result<(String, bool), BlockError> {
    let normalized_block = block.trim_end_matches(['\r', '\n']);
    if let Some(content) = existing {
        let (starts, ends, exact) = marker_counts(content);
        if starts > 0 || ends > 0 || content.contains(GLOBAL_START) || content.contains(GLOBAL_END)
        {
            if !exact || starts != 1 || ends != 1 {
                return Err(BlockError::Malformed(
                    "managed global block markers are malformed".to_owned(),
                ));
            }
            let lines: Vec<&str> = content.split_inclusive('\n').collect();
            let Some(start_idx) = find_marker_line(&lines, GLOBAL_START) else {
                return Err(BlockError::Malformed("missing start marker".to_owned()));
            };
            let Some(end_idx) = find_marker_line(&lines, GLOBAL_END) else {
                return Err(BlockError::Malformed("missing end marker".to_owned()));
            };
            if end_idx < start_idx {
                return Err(BlockError::Malformed(
                    "end marker precedes start".to_owned(),
                ));
            }
            let start_offset: usize = lines.iter().take(start_idx).map(|l| l.len()).sum();
            let end_line_len = lines.get(end_idx).map(|l| l.len()).unwrap_or(0);
            let end_line_no_nl = lines
                .get(end_idx)
                .map(|l| l.trim_end_matches(['\r', '\n']).len())
                .unwrap_or(0);
            let end_offset =
                lines.iter().take(end_idx).map(|l| l.len()).sum::<usize>() + end_line_no_nl;
            let _ = end_line_len;
            let prefix = content.get(..start_offset).unwrap_or("");
            let suffix = content.get(end_offset..).unwrap_or("");
            let updated = format!("{prefix}{normalized_block}{suffix}");
            return Ok((updated.clone(), updated != content));
        }
        if content.is_empty() {
            let updated = format!("{normalized_block}\n");
            return Ok((updated, true));
        }
        let mut updated = content.to_owned();
        if !updated.ends_with('\n') {
            updated.push('\n');
        }
        updated.push('\n');
        updated.push_str(normalized_block);
        updated.push('\n');
        return Ok((updated.clone(), updated != content));
    }
    Ok((format!("{normalized_block}\n"), true))
}

/// Remove the managed block. Returns `Ok(None)` when the file became whitespace-only.
pub fn remove_global_block(existing: Option<&str>) -> Result<(Option<String>, bool), BlockError> {
    let Some(content) = existing else {
        return Ok((None, false));
    };
    let (starts, ends, exact) = marker_counts(content);
    if starts == 0 && ends == 0 && !content.contains(GLOBAL_START) && !content.contains(GLOBAL_END)
    {
        return Ok((Some(content.to_owned()), false));
    }
    if !exact || starts != 1 || ends != 1 {
        return Err(BlockError::Malformed(
            "managed global block markers are malformed".to_owned(),
        ));
    }
    let lines: Vec<&str> = content.split_inclusive('\n').collect();
    let Some(start_idx) = find_marker_line(&lines, GLOBAL_START) else {
        return Err(BlockError::Malformed("missing start marker".to_owned()));
    };
    let Some(end_idx) = find_marker_line(&lines, GLOBAL_END) else {
        return Err(BlockError::Malformed("missing end marker".to_owned()));
    };
    if end_idx < start_idx {
        return Err(BlockError::Malformed(
            "end marker precedes start".to_owned(),
        ));
    }
    let mut remove_start = start_idx;
    if start_idx > 0
        && let Some(prev) = lines.get(start_idx - 1)
        && prev.trim().is_empty()
    {
        remove_start = start_idx - 1;
    }
    let mut remaining = String::new();
    for (idx, line) in lines.iter().enumerate() {
        if idx >= remove_start && idx <= end_idx {
            continue;
        }
        remaining.push_str(line);
    }
    if remaining.trim().is_empty() {
        return Ok((None, true));
    }
    Ok((Some(remaining), true))
}

/// Classify a host instruction file against the expected managed block.
#[must_use]
pub fn global_block_status(expected_block: &str, existing: Option<&str>) -> BlockStatus {
    let Some(content) = existing else {
        return BlockStatus::Missing;
    };
    let (starts, ends, exact) = marker_counts(content);
    if starts > 0 || ends > 0 || content.contains(GLOBAL_START) || content.contains(GLOBAL_END) {
        if !exact || starts != 1 || ends != 1 {
            return BlockStatus::Malformed;
        }
        let lines: Vec<&str> = content.split_inclusive('\n').collect();
        let Some(start_idx) = find_marker_line(&lines, GLOBAL_START) else {
            return BlockStatus::Malformed;
        };
        let Some(end_idx) = find_marker_line(&lines, GLOBAL_END) else {
            return BlockStatus::Malformed;
        };
        if end_idx < start_idx {
            return BlockStatus::Malformed;
        }
        let start_offset: usize = lines.iter().take(start_idx).map(|l| l.len()).sum();
        let end_offset = lines.iter().take(end_idx).map(|l| l.len()).sum::<usize>()
            + lines
                .get(end_idx)
                .map(|l| l.trim_end_matches(['\r', '\n']).len())
                .unwrap_or(0);
        let current = content.get(start_offset..end_offset).unwrap_or("");
        let expected = expected_block.trim_end_matches(['\r', '\n']);
        if current.replace("\r\n", "\n") == expected {
            BlockStatus::Synced
        } else {
            BlockStatus::Outdated
        }
    } else {
        BlockStatus::Missing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inject_update_remove_preserve_surrounding_bytes_and_crlf() {
        let existing = "user line 1\r\nuser line 2\r\n";
        let block1 = render_global_block(GlobalDeliveryMode::InlineCopy, "global rule 1\n");
        let (content1, changed) = inject_global_block(Some(existing), &block1).unwrap();
        assert!(changed);
        assert_eq!(content1, format!("{existing}\n{block1}\n"));
        let (content_again, changed) = inject_global_block(Some(&content1), &block1).unwrap();
        assert!(!changed && content_again == content1);

        let block2 = render_global_block(GlobalDeliveryMode::InlineCopy, "global rule 2\n");
        let (updated, changed) = inject_global_block(Some(&content1), &block2).unwrap();
        assert!(changed);
        assert!(updated.starts_with("user line 1\r\nuser line 2\r\n"));
        assert!(updated.contains("global rule 2"));
        assert_eq!(
            global_block_status(&block2, Some(&updated)),
            BlockStatus::Synced
        );

        let (restored, changed) = remove_global_block(Some(&updated)).unwrap();
        assert!(changed);
        assert_eq!(restored.as_deref(), Some(existing));
    }

    #[test]
    fn malformed_markers_refuse_overwrite_and_empty_file_is_deleted() {
        let broken = format!("user\n{GLOBAL_START}\nno end\n");
        assert!(inject_global_block(Some(&broken), "x").is_err());
        assert_eq!(
            global_block_status("x", Some(&broken)),
            BlockStatus::Malformed
        );
        let created = "<!-- coffer:global:start -->\n@~/x\n<!-- coffer:global:end -->\n";
        let (removed, changed) = remove_global_block(Some(created)).unwrap();
        assert!(changed && removed.is_none());
        let reference = render_global_block(
            GlobalDeliveryMode::Reference,
            "@~/.coffer-v2/vault/instructions/global.md",
        );
        assert!(reference.contains("@~/.coffer-v2/vault/instructions/global.md"));
    }
}
