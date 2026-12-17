//! Long-reply detection, single-rewrite prompt and `MEDIA:` protocol parsing.

pub const REWRITE_LINE_LIMIT: usize = 20;
pub const REWRITE_CHAR_LIMIT: usize = 1500;
pub const MAX_DETAILS_LINES_EXEMPT: usize = 200;
pub const MAX_MEDIA_FILE_BYTES: u64 = 50 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaLine {
    pub path: String,
    pub caption: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RewriteDecision {
    pub too_long: bool,
    pub reason: String,
}

/// Detect a reply that is too long: > 20 non-empty lines or > 1500 chars,
/// excluding `MEDIA:` lines and a collapsible `## Details` section.
#[must_use]
pub fn should_rewrite(text: &str) -> RewriteDecision {
    let mut non_empty_lines = 0usize;
    let mut chars = 0usize;
    let mut in_details = false;
    let mut details_lines = 0usize;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("MEDIA:") {
            continue;
        }
        if let Some(heading) = trimmed.strip_prefix("## ") {
            in_details = heading.trim().eq_ignore_ascii_case("details");
            continue;
        }
        if in_details {
            details_lines += 1;
            if details_lines > MAX_DETAILS_LINES_EXEMPT {
                in_details = false;
            } else {
                continue;
            }
        }
        if !trimmed.is_empty() {
            non_empty_lines += 1;
            chars += trimmed.chars().count();
        }
    }
    if non_empty_lines > REWRITE_LINE_LIMIT {
        return RewriteDecision {
            too_long: true,
            reason: format!("{non_empty_lines} lines"),
        };
    }
    if chars > REWRITE_CHAR_LIMIT {
        return RewriteDecision {
            too_long: true,
            reason: format!("{chars} characters"),
        };
    }
    RewriteDecision {
        too_long: false,
        reason: String::new(),
    }
}

/// Prompt for the single automatic rewrite pass.
#[must_use]
pub fn rewrite_prompt(lines: usize, previous_reply: &str) -> String {
    format!(
        "[Coffer] Your last reply ({lines} lines) is too long for a chat message. \
         Rewrite it shorter and clearer. Keep any MEDIA: lines unchanged.\n\n{previous_reply}"
    )
}

/// Extract `MEDIA:/abs/path [| caption]` lines, returning the remaining text and
/// the parsed media lines in order. Relative paths are ignored (never sent).
#[must_use]
pub fn extract_media_lines(text: &str) -> (String, Vec<MediaLine>) {
    let mut kept: Vec<&str> = Vec::new();
    let mut media: Vec<MediaLine> = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("MEDIA:") {
            let rest = rest.trim();
            let (path, caption) = match rest.split_once('|') {
                Some((p, c)) => (p.trim(), Some(c.trim().to_owned())),
                None => (rest, None),
            };
            if path.starts_with('/') && !path.is_empty() {
                media.push(MediaLine {
                    path: path.to_owned(),
                    caption: caption.filter(|c| !c.is_empty()),
                });
                continue;
            }
        }
        kept.push(line);
    }
    let joined = kept.join("\n").trim().to_owned();
    (joined, media)
}

#[must_use]
pub fn attachment_lines(files: &[MediaLine]) -> String {
    files
        .iter()
        .map(|file| {
            let name = file.path.rsplit('/').next().unwrap_or(&file.path);
            match &file.caption {
                Some(caption) => format!("📎 {name} — {caption}"),
                None => format!("📎 {name}"),
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrite_detection_ignores_media_and_details() {
        let mut text = String::new();
        for idx in 0..25 {
            text.push_str(&format!("line {idx}\n"));
        }
        text.push_str("## Details\n");
        for idx in 0..100 {
            text.push_str(&format!("detail {idx}\n"));
        }
        assert!(should_rewrite(&text).too_long);
        let short = "hello\nMEDIA:/tmp/a.png | pic\n".to_owned();
        assert!(!should_rewrite(&short).too_long);
    }

    #[test]
    fn extracts_only_absolute_media_paths() {
        let (clean, media) =
            extract_media_lines("hello\nMEDIA:/tmp/a.png | pic\nMEDIA:relative.png\n");
        assert_eq!(clean, "hello\nMEDIA:relative.png");
        assert_eq!(media.len(), 1);
        assert_eq!(media[0].path, "/tmp/a.png");
        assert_eq!(media[0].caption.as_deref(), Some("pic"));
    }
}
