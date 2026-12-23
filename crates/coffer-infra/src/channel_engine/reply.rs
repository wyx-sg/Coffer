//! Reply delivery: mention prefix, text chunks, MEDIA uploads and rewrite merge.

use std::path::{Path, PathBuf};

use coffer_domain::channel::reply_rewrite::{MAX_MEDIA_FILE_BYTES, MediaLine, extract_media_lines};
use coffer_domain::channel::{ChatKind, ChoiceButton};

use super::engine::{EngineRuntime, RunningTurn, TurnContextData};
use crate::sqlite_channels::ChannelReplyRow;

impl EngineRuntime {
    pub(super) async fn send_ctx_text(
        &self,
        context: &TurnContextData,
        text: &str,
        buttons: Option<Vec<ChoiceButton>>,
    ) -> Option<String> {
        let markdown = self.with_mention(
            context.chat_kind,
            &context.sender_display,
            &context.sender_mention_id,
            text,
        );
        self.adapter
            .send_text(
                context.chat_kind.as_str(),
                &context.chat_id,
                &context.send_thread_id,
                &markdown,
                buttons,
                context.reply_to.as_deref(),
            )
            .await
            .ok()
            .map(|sent| sent.message_id)
    }

    pub(super) async fn send_final_reply(
        &mut self,
        context: &TurnContextData,
        markdown: &str,
        running: &RunningTurn,
    ) {
        let (clean, media) = extract_media_lines(markdown);
        let mut ids: Vec<String> = Vec::new();
        if !clean.trim().is_empty() {
            let display = self.with_mention(
                context.chat_kind,
                &context.sender_display,
                &context.sender_mention_id,
                clean.trim(),
            );
            if let Ok(sent) = self
                .adapter
                .send_text(
                    context.chat_kind.as_str(),
                    &context.chat_id,
                    &context.send_thread_id,
                    &display,
                    None,
                    context.reply_to.as_deref(),
                )
                .await
            {
                if sent.message_ids.is_empty() {
                    if !sent.message_id.is_empty() {
                        ids.push(sent.message_id);
                    }
                } else {
                    ids.extend(sent.message_ids);
                }
            }
        }
        for file in &media {
            match send_media_line(self, context, file).await {
                Ok(sent_ids) => ids.extend(sent_ids),
                Err(message) => {
                    let notice = format!("⚠️ {message}");
                    let _ = self.send_ctx_text(context, &notice, None).await;
                }
            }
        }
        if ids.is_empty() {
            return;
        }
        let reply_id = format!("rep-{}-{}", context.conversation_id, running.run_id);
        let encoded = serde_json::to_string(&ids).unwrap_or_else(|_| "[]".to_owned());
        let _ = self.db.record_channel_reply(ChannelReplyRow {
            reply_id,
            channel_uid: self.config.uid.clone(),
            chat_id: context.chat_id.clone(),
            thread_id: context.thread_key.clone(),
            chat_kind: context.chat_kind.as_str().to_owned(),
            message_ids_json: encoded,
        });
        let key = (context.chat_id.clone(), context.thread_key.clone());
        if let Some(session) = self.state.sessions.get_mut(&key) {
            session.last_reply_ids = ids;
        }
    }

    pub(super) fn with_mention(
        &self,
        chat_kind: ChatKind,
        sender_display: &str,
        sender_mention_id: &str,
        text: &str,
    ) -> String {
        if chat_kind != ChatKind::Group {
            return text.to_owned();
        }
        let mention = match self.adapter.platform_label() {
            "Telegram" => format!(
                "[{}](tg://user?id={})",
                sender_display.trim_start_matches('@'),
                sender_mention_id
            ),
            "SeaTalk" => format!(
                "<mention-tag target=\"seatalk://user?id={}\"/>",
                sender_mention_id
            ),
            _ => format!("@{sender_display}"),
        };
        if text.trim().is_empty() {
            mention
        } else {
            format!("{mention}\n{text}")
        }
    }
}

fn canonical_or_self(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
}

pub(super) fn validate_media_target(
    raw_path: &str,
    read_only: bool,
    allowed_dirs: &[String],
    media_dir: &Path,
    coffer_home: &Path,
    user_home: &Path,
) -> Result<PathBuf, String> {
    if read_only {
        return Err("MEDIA file uploads are disabled for read-only turns.".to_owned());
    }
    let raw_meta = std::fs::symlink_metadata(raw_path)
        .map_err(|e| format!("Media file is missing or unreadable: {raw_path} ({e})"))?;
    let canonical = std::fs::canonicalize(raw_path)
        .map_err(|e| format!("Media file is missing or unreadable: {raw_path} ({e})"))?;
    let media_root = canonical_or_self(media_dir);
    let sensitive = [
        user_home.join(".coffer"),
        user_home.join(".coffer-v2"),
        user_home.join(".ssh"),
        user_home.join(".gnupg"),
        user_home.join(".aws"),
        coffer_home.to_path_buf(),
    ];
    if !canonical.starts_with(&media_root)
        && sensitive
            .iter()
            .any(|root| canonical.starts_with(canonical_or_self(root)))
    {
        return Err("Media file is inside a protected directory.".to_owned());
    }
    let matched_root = if canonical.starts_with(&media_root) {
        Some(media_root)
    } else {
        allowed_dirs
            .iter()
            .map(|dir| canonical_or_self(Path::new(dir)))
            .find(|root| canonical.starts_with(root))
    };
    let Some(root) = matched_root else {
        return Err(format!(
            "Media file is outside the allowed directories: {raw_path}"
        ));
    };
    if raw_meta.file_type().is_symlink() {
        return Err(format!("Media path must not be a symlink: {raw_path}"));
    }
    if let Ok(rel) = canonical.strip_prefix(&root)
        && rel.components().any(|comp| {
            matches!(comp, std::path::Component::Normal(part) if part.to_string_lossy().starts_with('.'))
        })
    {
        return Err(format!("Media path must not reference hidden dotfiles: {raw_path}"));
    }
    let metadata = std::fs::metadata(&canonical)
        .map_err(|e| format!("Media file is unreadable: {raw_path} ({e})"))?;
    if !metadata.is_file() {
        return Err(format!("Media path is not a regular file: {raw_path}"));
    }
    if metadata.len() > MAX_MEDIA_FILE_BYTES {
        return Err(format!("Media file exceeds 50MB: {raw_path}"));
    }
    Ok(canonical)
}

async fn send_media_line(
    runtime: &EngineRuntime,
    context: &TurnContextData,
    file: &MediaLine,
) -> Result<Vec<String>, String> {
    let allowed_dirs: Vec<String> = if runtime.config.directories.is_empty() {
        vec![super::cwd::pick_cwd(
            &runtime.paths,
            None,
            &[],
            context.chat_kind == ChatKind::Group,
        )]
    } else {
        runtime.config.directories.clone()
    };
    let canonical = validate_media_target(
        &file.path,
        context.read_only,
        &allowed_dirs,
        &runtime.paths.media_dir(&runtime.config.uid),
        runtime.paths.home(),
        &crate::reconciler::user_home_dir(),
    )?;
    let path = canonical.to_string_lossy().into_owned();
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    let as_photo = matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "gif" | "webp");
    let sent = runtime
        .adapter
        .send_media(
            context.chat_kind.as_str(),
            &context.chat_id,
            &context.send_thread_id,
            &path,
            file.caption.as_deref(),
            as_photo,
        )
        .await?;
    if sent.message_ids.is_empty() {
        Ok(vec![sent.message_id])
    } else {
        Ok(sent.message_ids)
    }
}

pub(super) fn merge_rewrite_reply(original: &str, rewritten: &str) -> String {
    let (clean_orig, media_orig) = extract_media_lines(original);
    let (clean_new, media_new) = extract_media_lines(rewritten);
    let text = if clean_new.trim().is_empty() {
        clean_orig.trim().to_owned()
    } else {
        clean_new.trim().to_owned()
    };
    let mut merged: Vec<MediaLine> = Vec::new();
    for file in media_new.into_iter().chain(media_orig) {
        if !merged.iter().any(|existing| existing.path == file.path) {
            merged.push(file);
        }
    }
    let mut out = text;
    for file in merged {
        if !out.is_empty() {
            out.push('\n');
        }
        match file.caption {
            Some(caption) => out.push_str(&format!("MEDIA:{} | {}", file.path, caption)),
            None => out.push_str(&format!("MEDIA:{}", file.path)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(label: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "coffer-media-test-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn rejects_read_only_and_paths_outside_allowed_dirs() {
        let root = temp_root("basic");
        let user_home = root.join("home");
        let allowed = root.join("workspace");
        let media_dir = root.join("cofffer").join("local/media/ch");
        let outside = root.join("outside.txt");
        let ssh_file = user_home.join(".ssh/id_rsa");
        for dir in [&allowed, &media_dir, &user_home.join(".ssh")] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(&outside, "secret").unwrap();
        std::fs::write(&ssh_file, "secret").unwrap();
        let allowed_file = allowed.join("ok.txt");
        std::fs::write(&allowed_file, "hello").unwrap();
        let media_file = media_dir.join("received.txt");
        std::fs::write(&media_file, "hello").unwrap();
        let allowed_dirs = vec![allowed.display().to_string()];
        assert!(
            validate_media_target(
                allowed_file.to_str().unwrap(),
                true,
                &allowed_dirs,
                &media_dir,
                &root.join("cofffer"),
                &user_home,
            )
            .is_err()
        );
        assert!(
            validate_media_target(
                allowed_file.to_str().unwrap(),
                false,
                &allowed_dirs,
                &media_dir,
                &root.join("cofffer"),
                &user_home,
            )
            .is_ok()
        );
        assert!(
            validate_media_target(
                media_file.to_str().unwrap(),
                false,
                &allowed_dirs,
                &media_dir,
                &root.join("cofffer"),
                &user_home,
            )
            .is_ok()
        );
        assert!(
            validate_media_target(
                outside.to_str().unwrap(),
                false,
                &allowed_dirs,
                &media_dir,
                &root.join("cofffer"),
                &user_home,
            )
            .is_err()
        );
        // Even when the home directory itself is allowed, protected dirs stay blocked.
        let home_dirs = vec![user_home.display().to_string()];
        assert!(
            validate_media_target(
                ssh_file.to_str().unwrap(),
                false,
                &home_dirs,
                &media_dir,
                &root.join("cofffer"),
                &user_home,
            )
            .is_err()
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_escaping_allowed_directory() {
        let root = temp_root("symlink");
        let allowed = root.join("workspace");
        std::fs::create_dir_all(&allowed).unwrap();
        let outside = root.join("secret.txt");
        std::fs::write(&outside, "secret").unwrap();
        let link = allowed.join("link.txt");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        let err = validate_media_target(
            link.to_str().unwrap(),
            false,
            &[allowed.display().to_string()],
            &root.join("media"),
            &root.join("coffer"),
            &root.join("home"),
        )
        .unwrap_err();
        assert!(err.contains("outside the allowed directories"));
        let _ = std::fs::remove_dir_all(&root);
    }
}
