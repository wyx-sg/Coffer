//! Agent turn job execution and prompt assembly for channel turns.

use coffer_domain::channel::InboundMessage;
use coffer_domain::channel::rich_content::{
    OriginInfo, build_origin_block, render_merged_messages,
};
use tokio::sync::oneshot;

use crate::agent_runner::{ChannelAgentRequest, run_channel_agent};

#[derive(Debug, Clone)]
pub struct TurnJob {
    pub agent: String,
    pub model: String,
    pub cwd: String,
    pub resume_session_id: String,
    pub turn_token: String,
    pub prompt: String,
    pub is_group_turn: bool,
    pub read_only: bool,
    pub agent_sock_override: Option<String>,
}

#[derive(Debug, Clone)]
pub enum TurnOutcome {
    Completed {
        reply_text: String,
        native_session_id: String,
    },
    Cancelled,
    Failed(String),
}

pub async fn run_turn_job(job: TurnJob, cancel_rx: oneshot::Receiver<()>) -> TurnOutcome {
    tokio::select! {
        biased;
        _ = cancel_rx => TurnOutcome::Cancelled,
        result = run_channel_agent(ChannelAgentRequest {
            agent: job.agent,
            prompt: job.prompt,
            cwd: job.cwd,
            resume_session_id: job.resume_session_id,
            model: job.model,
            turn_token: job.turn_token,
            is_group_turn: job.is_group_turn,
            read_only: job.read_only,
            agent_sock_override: job.agent_sock_override,
        }) => match result {
            Ok(res) if res.exit_code == 0 => TurnOutcome::Completed {
                reply_text: res.reply_text,
                native_session_id: res.native_session_id,
            },
            Ok(res) => TurnOutcome::Failed(format!(
                "agent exited with status {}: {}",
                res.exit_code,
                res.stderr
            )),
            Err(err) => TurnOutcome::Failed(err.to_string()),
        },
    }
}

/// Compose the full channel prompt: reply style, origin block, quoted/forwarded
/// context, attachments and merged user messages.
#[must_use]
pub fn build_turn_prompt(origin: &OriginInfo, style: &str, messages: &[InboundMessage]) -> String {
    let mut sections: Vec<String> = Vec::new();
    sections.push(format!("[Reply style]\n{style}"));
    sections.push(build_origin_block(origin));
    let mut quoted_lines: Vec<String> = Vec::new();
    let mut forwarded_lines: Vec<String> = Vec::new();
    let mut attachment_lines: Vec<String> = Vec::new();
    for message in messages {
        if !message.quoted_text.trim().is_empty() {
            quoted_lines.push(message.quoted_text.trim().to_owned());
        } else if !message.quoted_message_id.trim().is_empty() {
            quoted_lines.push(format!("(message id {})", message.quoted_message_id));
        }
        for forwarded in &message.forwarded_texts {
            if !forwarded.trim().is_empty() {
                forwarded_lines.push(forwarded.trim().to_owned());
            }
        }
        for attachment in &message.attachments {
            attachment_lines.push(format!(
                "- {} {} ({}) at {}",
                attachment.kind, attachment.filename, attachment.mime, attachment.path
            ));
        }
    }
    if !quoted_lines.is_empty() {
        sections.push(format!("[Quoted message]\n{}", quoted_lines.join("\n")));
    }
    if !forwarded_lines.is_empty() {
        sections.push(format!(
            "[Forwarded messages]\n{}",
            forwarded_lines.join("\n")
        ));
    }
    if !attachment_lines.is_empty() {
        sections.push(format!("[Attachments]\n{}", attachment_lines.join("\n")));
    }
    let texts: Vec<String> = messages
        .iter()
        .map(|message| {
            if message.text.trim().is_empty() && !message.attachments.is_empty() {
                message
                    .attachments
                    .iter()
                    .map(|a| format!("[{}] {}", a.kind, a.filename))
                    .collect::<Vec<_>>()
                    .join("\n")
            } else {
                message.text.trim().to_owned()
            }
        })
        .collect();
    sections.push(render_merged_messages(&texts));
    sections.join("\n\n")
}
