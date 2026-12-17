//! Reply delivery: mention prefix, text chunks, MEDIA uploads and rewrite merge.

use coffer_domain::channel::reply_rewrite::{MediaLine, extract_media_lines};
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
            session.last_reply_ids.extend(ids);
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

async fn send_media_line(
    runtime: &EngineRuntime,
    context: &TurnContextData,
    file: &MediaLine,
) -> Result<Vec<String>, String> {
    let metadata = std::fs::metadata(&file.path)
        .map_err(|e| format!("Media file is missing or unreadable: {} ({e})", file.path))?;
    if metadata.len() > coffer_domain::channel::reply_rewrite::MAX_MEDIA_FILE_BYTES {
        return Err(format!("Media file exceeds 50MB: {}", file.path));
    }
    let ext = file.path.rsplit('.').next().unwrap_or("").to_lowercase();
    let as_photo = matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "gif" | "webp");
    let sent = runtime
        .adapter
        .send_media(
            context.chat_kind.as_str(),
            &context.chat_id,
            &context.send_thread_id,
            &file.path,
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
