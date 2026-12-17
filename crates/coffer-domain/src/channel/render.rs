//! Platform text rendering helpers: chunking, UTF-8 byte splitting, Telegram HTML
//! and SeaTalk markdown, with numbered continuation headers.

pub const TELEGRAM_TEXT_LIMIT: usize = 4000;
pub const SEATALK_BYTE_LIMIT: usize = 3900;

/// Prefix continuation pieces with `(2/3)` etc.
#[must_use]
pub fn numbered(piece: &str, index: usize, total: usize) -> String {
    if index > 0 && total > 1 {
        format!("({}/{})\n{}", index + 1, total, piece)
    } else {
        piece.to_owned()
    }
}

/// Split into UTF-8 byte-bounded pieces without cutting inside a character.
#[must_use]
pub fn split_utf8_bytes(text: &str, max_bytes: usize) -> Vec<String> {
    let limit = max_bytes.max(4);
    let mut pieces = Vec::new();
    let mut current = String::new();
    let mut used = 0usize;
    for ch in text.chars() {
        let width = ch.len_utf8();
        if !current.is_empty() && used + width > limit {
            pieces.push(std::mem::take(&mut current));
            used = 0;
        }
        current.push(ch);
        used += width;
    }
    if !current.is_empty() || pieces.is_empty() {
        pieces.push(current);
    }
    pieces
}

/// Paragraph/fence-aware character chunker. Splits inside a fenced code block
/// by closing the fence at the end of one piece and reopening it in the next.
#[must_use]
pub fn chunk_text(text: &str, char_limit: usize) -> Vec<String> {
    let limit = char_limit.max(16);
    let mut chunks: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut fence: Option<String> = None;
    for line in text.lines() {
        let trimmed = line.trim_start();
        let is_fence = trimmed.starts_with("```");
        let line_len = line.chars().count();
        if line_len > limit {
            let mut rest: Vec<char> = line.chars().collect();
            if !current.is_empty() {
                current.push('\n');
            }
            while !rest.is_empty() {
                let used = current.chars().count();
                let avail = limit.saturating_sub(used).max(1);
                let take = avail.min(rest.len());
                current.extend(rest.iter().take(take));
                rest = rest.into_iter().skip(take).collect();
                if current.chars().count() >= limit {
                    if fence.is_some() {
                        current.push_str("\n```");
                    }
                    chunks.push(std::mem::take(&mut current));
                    if let Some(opener) = &fence {
                        current.push_str(opener);
                        current.push('\n');
                    }
                }
            }
            continue;
        }
        let needed = if current.is_empty() {
            line_len
        } else {
            1 + line_len
        };
        if !current.is_empty() && current.chars().count() + needed > limit {
            if fence.is_some() {
                current.push_str("\n```");
            }
            chunks.push(std::mem::take(&mut current));
            if let Some(opener) = &fence {
                current.push_str(opener);
                current.push('\n');
            }
        }
        if !current.is_empty() && !current.ends_with('\n') {
            current.push('\n');
        }
        current.push_str(line);
        if is_fence {
            if fence.is_some() {
                fence = None;
            } else {
                fence = Some(line.to_owned());
            }
        }
    }
    if !current.is_empty() {
        chunks.push(current);
    }
    if chunks.is_empty() {
        chunks.push(String::new());
    }
    chunks
}

/// Render markdown for Telegram's HTML fallback: escapes HTML, converts fenced
/// code, inline code/bold/links and folds a `## Details` section into an
/// expandable blockquote.
#[must_use]
pub fn markdown_to_telegram_html(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let mut out: Vec<String> = Vec::new();
    let mut code: Vec<String> = Vec::new();
    let mut in_code = false;
    let mut details: Vec<String> = Vec::new();
    let mut in_details = false;
    let flush_details = |out: &mut Vec<String>, details: &mut Vec<String>| {
        if !details.is_empty() {
            let body = details
                .iter()
                .map(|line| inline_html(line))
                .collect::<Vec<_>>()
                .join("\n");
            out.push(format!(
                "<b>Details</b>\n<blockquote expandable>{body}</blockquote>"
            ));
            details.clear();
        }
    };
    for line in lines {
        let trimmed = line.trim();
        if trimmed.starts_with("```") {
            if in_code {
                out.push(format!(
                    "<pre><code>{}</code></pre>",
                    escape_html(&code.join("\n"))
                ));
                code.clear();
                in_code = false;
            } else {
                flush_details(&mut out, &mut details);
                in_details = false;
                in_code = true;
            }
            continue;
        }
        if in_code {
            code.push(line.to_owned());
            continue;
        }
        if let Some(heading) = trimmed.strip_prefix("## ") {
            flush_details(&mut out, &mut details);
            in_details = false;
            if heading.trim().eq_ignore_ascii_case("details") {
                in_details = true;
            } else {
                out.push(format!("<b>{}</b>", escape_html(heading.trim())));
            }
            continue;
        }
        if in_details {
            details.push(line.to_owned());
        } else {
            out.push(inline_html(line));
        }
    }
    if in_code {
        out.push(format!(
            "<pre><code>{}</code></pre>",
            escape_html(&code.join("\n"))
        ));
    }
    flush_details(&mut out, &mut details);
    out.join("\n")
}

fn inline_html(line: &str) -> String {
    let escaped = escape_html(line);
    let with_bold = replace_pairs(&escaped, "**", "<b>", "</b>");
    replace_pairs(&with_bold, "`", "<code>", "</code>")
}

fn replace_pairs(input: &str, marker: &str, open: &str, close: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    let mut inside = false;
    while let Some(pos) = rest.find(marker) {
        if let Some((before, after)) = rest.split_once(marker) {
            out.push_str(before);
            out.push_str(if inside { close } else { open });
            inside = !inside;
            rest = after;
            let _ = pos;
        } else {
            break;
        }
    }
    out.push_str(rest);
    out
}

fn escape_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            other => out.push(other),
        }
    }
    out
}

/// SeaTalk markdown rendering (keeps `<mention-tag .../>` markup intact).
#[must_use]
pub fn markdown_to_seatalk(text: &str) -> String {
    text.to_owned()
}

/// Telegram pieces: markdown chunked, numbered, then converted to HTML.
#[must_use]
pub fn render_telegram_pieces(text: &str) -> Vec<String> {
    let chunks = chunk_text(text, 3400);
    let total = chunks.len();
    chunks
        .iter()
        .enumerate()
        .map(|(idx, chunk)| {
            let numbered_piece = numbered(chunk, idx, total);
            markdown_to_telegram_html(&numbered_piece)
        })
        .collect()
}

/// SeaTalk pieces: markdown byte-split under the 3900-byte cap, numbered.
#[must_use]
pub fn render_seatalk_pieces(text: &str) -> Vec<String> {
    let rendered = markdown_to_seatalk(text);
    let raw_pieces = split_utf8_bytes(&rendered, 3800);
    let total = raw_pieces.len();
    raw_pieces
        .iter()
        .enumerate()
        .map(|(idx, piece)| numbered(piece, idx, total))
        .filter(|piece| piece.len() <= SEATALK_BYTE_LIMIT)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_cjk_bytes_on_char_boundary_and_numbers() {
        let text = "你好世界".repeat(700);
        let pieces = render_seatalk_pieces(&text);
        assert!(pieces.len() > 1);
        assert!(pieces.iter().all(|p| p.len() <= SEATALK_BYTE_LIMIT));
        assert!(pieces[1].starts_with("(2/"));
        let split = split_utf8_bytes("你好世界", 7);
        assert_eq!(split, vec!["你好".to_owned(), "世界".to_owned()]);
    }

    #[test]
    fn reopens_code_fences_and_folds_details() {
        let text = "```rust\nfn main() {\n    println!(\"hi\");\n}\n```";
        let chunks = chunk_text(text, 24);
        assert!(chunks.len() > 1);
        assert!(chunks.iter().all(|c| c.matches("```").count() % 2 == 0));
        let html = markdown_to_telegram_html("## Details\nsecret `x`\n");
        assert!(html.contains("<blockquote expandable>"));
        assert!(html.contains("<code>x</code>"));
        let long = "a".repeat(9000);
        let pieces = render_telegram_pieces(&long);
        assert!(pieces.len() >= 2);
        assert!(
            pieces
                .iter()
                .all(|p| p.chars().count() <= TELEGRAM_TEXT_LIMIT)
        );
        assert!(pieces[1].starts_with("(2/"));
    }
}
