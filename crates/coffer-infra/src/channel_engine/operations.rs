//! Channel manager operations: notify, read-thread and attention diagnostics.

use std::collections::HashMap;
use std::sync::Arc;

use coffer_app::channel::operations::{
    NotifyCandidate, attention_item, compose_notify_message, media_as_photo, page_thread_messages,
    resolve_thread_target, select_notify_candidate, validate_notify_body,
};
use coffer_ipc::channel::{
    ChannelNotifyRequest, ChannelNotifyResponse, ChannelPlaceView, ChannelReadThreadRequest,
    ChannelReadThreadResponse, ChannelSummary,
};

use super::{ChannelControl, ChannelManager};
use crate::CofferPaths;
use crate::channel_store;

impl ChannelManager {
    pub async fn notify(
        &self,
        request: ChannelNotifyRequest,
    ) -> Result<ChannelNotifyResponse, String> {
        let body = validate_notify_body(&request.text, request.files.len())?;
        let controls: Vec<Arc<ChannelControl>> = self.controls.read().await.clone();
        let mut candidates: Vec<NotifyCandidate> = Vec::new();
        let mut by_uid: HashMap<String, Arc<ChannelControl>> = HashMap::new();
        for control in controls {
            if control.adapter.is_none() {
                continue;
            }
            let peers = channel_store::peers_for(&self.paths.local_dir(), &control.config.uid);
            let Some(owner) = channel_store::owner_peer(&peers) else {
                continue;
            };
            candidates.push(NotifyCandidate {
                uid: control.config.uid.clone(),
                name: control.config.name.clone(),
                chat_id: owner.chat_id.clone(),
            });
            by_uid.insert(control.config.uid.clone(), control);
        }
        let index = select_notify_candidate(&candidates, request.channel.as_deref())?;
        let candidate = candidates
            .get(index)
            .ok_or_else(|| "notify candidate disappeared".to_owned())?;
        let control = by_uid
            .get(&candidate.uid)
            .ok_or_else(|| "channel adapter is not running".to_owned())?;
        let adapter = control
            .adapter
            .as_ref()
            .ok_or_else(|| "channel adapter is not running".to_owned())?;
        let media_dir = self.paths.media_dir(&control.config.uid);
        let outbound_dir = self.paths.local_dir().join("outbound");
        let allowed_dirs: Vec<String> = if control.config.directories.is_empty() {
            vec![outbound_dir.display().to_string()]
        } else {
            let mut dirs = control.config.directories.clone();
            dirs.push(outbound_dir.display().to_string());
            dirs
        };
        let user_home = crate::reconciler::user_home_dir();
        let mut validated_files: Vec<String> = Vec::with_capacity(request.files.len());
        for path in &request.files {
            if !path.starts_with('/') {
                return Err(format!("file path must be absolute: {path}"));
            }
            let canonical = super::reply::validate_media_target(
                path,
                false,
                &allowed_dirs,
                &media_dir,
                self.paths.home(),
                &user_home,
            )?;
            validated_files.push(canonical.to_string_lossy().into_owned());
        }
        let message = compose_notify_message(request.title.as_deref(), &body);
        adapter
            .send_text("direct", &candidate.chat_id, "", &message, None, None)
            .await
            .map_err(|e| format!("notify failed: {e}"))?;
        for path in &validated_files {
            let as_photo = media_as_photo(path);
            adapter
                .send_media("direct", &candidate.chat_id, "", path, None, as_photo)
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
            .filter(|token| !token.is_empty())
            .ok_or_else(|| "COFFER_CHANNEL_TURN_TOKEN is required to read a thread".to_owned())?;
        let context = self
            .turn_registry
            .lookup(token)
            .ok_or_else(|| "unknown or expired COFFER_CHANNEL_TURN_TOKEN".to_owned())?;
        let target = resolve_thread_target(&request, Some(token), &context)?;
        let control = self.find_control(&context.channel_uid).await?;
        let adapter = control
            .adapter
            .as_ref()
            .ok_or_else(|| "channel adapter is not running".to_owned())?;
        let messages = adapter
            .fetch_thread(&target.chat_id, &target.thread_id, &target.chat_kind)
            .await?;
        let page = page_thread_messages(messages, request.before.as_deref(), target.limit)?;
        Ok(ChannelReadThreadResponse {
            messages: page.messages,
            has_more: page.has_more,
            next_before: page.next_before,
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

    pub async fn attention_items(&self) -> Vec<coffer_domain::channel::ChannelAttentionItem> {
        let controls = self.controls.read().await;
        let mut items: Vec<coffer_domain::channel::ChannelAttentionItem> = controls
            .iter()
            .filter_map(|control| {
                let (state, detail) = control.health.get();
                if state.is_attention() {
                    Some(attention_item(
                        &control.config.uid,
                        &control.config.name,
                        state,
                        detail,
                    ))
                } else {
                    None
                }
            })
            .collect();
        items.sort_by(|a, b| a.channel_name.cmp(&b.channel_name));
        items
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
