//! Channel manager operations: notify, read-thread and attention diagnostics.

use std::sync::Arc;

use coffer_domain::channel::{ChannelAttentionItem, ChannelHealthState};
use coffer_ipc::channel::{
    ChannelNotifyRequest, ChannelNotifyResponse, ChannelPlaceView, ChannelReadThreadRequest,
    ChannelReadThreadResponse, ChannelThreadMessage,
};

use super::{ChannelControl, ChannelManager};
use crate::CofferPaths;
use crate::channel_store;
use coffer_ipc::channel::ChannelSummary;

impl ChannelManager {
    pub async fn notify(
        &self,
        request: ChannelNotifyRequest,
    ) -> Result<ChannelNotifyResponse, String> {
        let body = request.text.trim();
        if body.is_empty() {
            return Err("`text` is required".to_owned());
        }
        if body.chars().count() > 4000 {
            return Err("`text` exceeds 4000 characters".to_owned());
        }
        if request.files.len() > 10 {
            return Err("send at most 10 files at once".to_owned());
        }
        let controls: Vec<Arc<ChannelControl>> = self.controls.read().await.clone();
        let mut candidates: Vec<(Arc<ChannelControl>, String)> = Vec::new();
        for control in controls {
            if let Some(requested) = request.channel.as_deref() {
                if control.config.uid != requested && control.config.name != requested {
                    continue;
                }
            }
            let Some(adapter) = &control.adapter else {
                continue;
            };
            let peers = channel_store::peers_for(&self.paths.local_dir(), &control.config.uid);
            if let Some(owner) = channel_store::owner_peer(&peers) {
                candidates.push((Arc::clone(&control), owner.chat_id.clone()));
                let _ = adapter;
            }
        }
        if candidates.is_empty() {
            return Err(match request.channel.as_deref() {
                Some(reference) => format!("No running, paired channel named {reference:?}."),
                None => "No chat channel is running and paired yet.".to_owned(),
            });
        }
        if candidates.len() > 1 && request.channel.is_none() {
            let names = candidates
                .iter()
                .map(|(control, _)| control.config.name.clone())
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "Several channels are paired ({names}); pass `channel`."
            ));
        }
        let (control, chat_id) = candidates.remove(0);
        let adapter = control
            .adapter
            .as_ref()
            .ok_or_else(|| "channel adapter is not running".to_owned())?;
        let message = match request
            .title
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            Some(title) => format!("{title}\n\n{body}"),
            None => body.to_owned(),
        };
        adapter
            .send_text("direct", &chat_id, "", &message, None, None)
            .await
            .map_err(|e| format!("notify failed: {e}"))?;
        for path in &request.files {
            if !path.starts_with('/') {
                return Err(format!("file path must be absolute: {path}"));
            }
            let metadata =
                std::fs::metadata(path).map_err(|e| format!("file not readable: {path} ({e})"))?;
            if !metadata.is_file() {
                return Err(format!("not a regular file: {path}"));
            }
            if metadata.len() > coffer_domain::channel::reply_rewrite::MAX_MEDIA_FILE_BYTES {
                return Err(format!("file exceeds 50MB limit: {path}"));
            }
            let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
            let as_photo = matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "gif" | "webp");
            adapter
                .send_media("direct", &chat_id, "", path, None, as_photo)
                .await
                .map_err(|e| format!("media send failed: {e}"))?;
        }
        let _ = request.key;
        Ok(ChannelNotifyResponse {
            sent: true,
            channel: control.config.name.clone(),
        })
    }

    pub async fn read_thread(
        &self,
        request: ChannelReadThreadRequest,
        header_token: Option<&str>,
    ) -> Result<ChannelReadThreadResponse, String> {
        let token = request
            .token
            .as_deref()
            .or(header_token)
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| "COFFER_CHANNEL_TURN_TOKEN is required to read a thread".to_owned())?;
        let context = self
            .turn_registry
            .lookup(token)
            .ok_or_else(|| "unknown or expired COFFER_CHANNEL_TURN_TOKEN".to_owned())?;
        if let Some(requested) = request.channel.as_deref() {
            if requested != context.channel_uid && requested != context.channel_name {
                return Err(format!(
                    "channel {requested:?} does not match the current turn"
                ));
            }
        }
        let control = self.find_control(&context.channel_uid).await?;
        let adapter = control
            .adapter
            .as_ref()
            .ok_or_else(|| "channel adapter is not running".to_owned())?;
        let chat_id = request
            .chat_id
            .clone()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or(context.chat_id);
        let chat_kind = request
            .chat_kind
            .clone()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or(context.chat_kind);
        if chat_kind != "direct" && chat_kind != "group" {
            return Err("`chat_kind` must be `direct` or `group`.".to_owned());
        }
        let thread_id = request
            .thread_id
            .clone()
            .filter(|v| !v.trim().is_empty())
            .unwrap_or(context.thread_id);
        let limit = request.limit.unwrap_or(20).clamp(1, 100);
        let mut messages = adapter
            .fetch_thread(&chat_id, &thread_id, &chat_kind)
            .await?;
        if let Some(before) = request
            .before
            .as_deref()
            .map(str::trim)
            .filter(|v| !v.is_empty())
        {
            let index = messages
                .iter()
                .position(|message| message.message_id == before)
                .ok_or_else(|| format!("No message {before:?} in this thread."))?;
            messages.truncate(index);
        }
        let has_more = messages.len() > limit;
        let start = messages.len().saturating_sub(limit);
        let page: Vec<ChannelThreadMessage> = messages
            .into_iter()
            .skip(start)
            .map(|message| ChannelThreadMessage {
                message_id: message.message_id,
                sender: message.sender,
                sent_at: message.sent_at,
                from_bot: message.from_bot,
                text: message.text,
                files: message.files,
            })
            .collect();
        let next_before = if has_more {
            page.first().map(|message| message.message_id.clone())
        } else {
            None
        };
        Ok(ChannelReadThreadResponse {
            messages: page,
            has_more,
            next_before,
        })
    }

    pub async fn place_for_conversation(&self, conversation_id: &str) -> Option<ChannelPlaceView> {
        let (uid, chat_id, thread_id, chat_kind) = self
            .db
            .place_for_conversation(conversation_id)
            .await
            .ok()
            .flatten()?;
        let controls = self.controls.read().await;
        let name = controls
            .iter()
            .find(|control| control.config.uid == uid)
            .map(|control| control.config.name.clone())
            .unwrap_or_else(|| uid.clone());
        Some(ChannelPlaceView {
            channel_uid: uid,
            channel_name: name,
            chat_id,
            chat_kind,
            thread_id,
        })
    }

    pub async fn attention_items(&self) -> Vec<ChannelAttentionItem> {
        let controls = self.controls.read().await;
        let mut items: Vec<ChannelAttentionItem> = controls
            .iter()
            .filter_map(|control| {
                let (state, detail) = control.health.get();
                if state.is_attention() {
                    Some(attention_item(control, state, detail))
                } else {
                    None
                }
            })
            .collect();
        items.sort_by(|a, b| a.channel_name.cmp(&b.channel_name));
        items
    }
}

pub(super) fn attention_item(
    control: &ChannelControl,
    state: ChannelHealthState,
    detail: String,
) -> ChannelAttentionItem {
    let hint = match state {
        ChannelHealthState::Kicked => {
            "Another process connected with the same bot; waiting 60s before reconnecting."
                .to_owned()
        }
        ChannelHealthState::Rejected => {
            "Check the bot credentials; retry after 30s or restart the channel.".to_owned()
        }
        ChannelHealthState::SdkMissing => {
            "Install the SeaTalk SDK into ~/.coffer/vendor or set sdk_dir.".to_owned()
        }
        ChannelHealthState::SecretPendingApproval => {
            "Approve the channel secret binding in Coffer.app.".to_owned()
        }
        ChannelHealthState::SecretRefused => {
            "Check the secret reference and stored value.".to_owned()
        }
        _ => "Coffer will retry with backoff.".to_owned(),
    };
    ChannelAttentionItem {
        channel_uid: control.config.uid.clone(),
        channel_name: control.config.name.clone(),
        state,
        detail,
        hint,
    }
}

pub(super) fn summary_of(control: &ChannelControl, paths: &CofferPaths) -> ChannelSummary {
    let (state, detail) = control.health.get();
    let peers = channel_store::peers_for(&paths.local_dir(), &control.config.uid);
    let paired_owners = peers.iter().filter(|p| p.chat_id == p.sender_id).count();
    ChannelSummary {
        uid: control.config.uid.clone(),
        name: control.config.name.clone(),
        channel_type: control.config.channel_type.clone(),
        enabled: control.config.enabled,
        health_state: state,
        health_detail: detail,
        paired_owners,
    }
}
