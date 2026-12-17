//! Pure channel domain rules: envelopes, slash commands, pairing, health,
//! rich-content formatting, reply rewriting and rendering.

pub mod commands;
pub mod envelopes;
pub mod health;
pub mod pairing;
pub mod render;
pub mod reply_rewrite;
pub mod rich_content;

pub use commands::{ParsedCommand, RetainedCommand, help_text, is_group_command, parse_command};
pub use envelopes::{
    ChatKind, ChoiceButton, InboundCallback, InboundLifecycle, InboundMessage, LifecycleKind,
    MediaAttachment, SentMessage,
};
pub use health::{
    ChannelAttentionItem, ChannelHealthState, backoff_seconds, stable_resets_backoff,
};
pub use pairing::{
    CLAIM_TTL_SECONDS, MAX_PAIRING_FAILURES, PairingState, extract_start_arg, generate_pairing_code,
};
pub use render::{
    chunk_text, markdown_to_seatalk, markdown_to_telegram_html, numbered, render_seatalk_pieces,
    render_telegram_pieces, split_utf8_bytes,
};
pub use reply_rewrite::{
    MAX_DETAILS_LINES_EXEMPT, MediaLine, REWRITE_CHAR_LIMIT, REWRITE_LINE_LIMIT, RewriteDecision,
    extract_media_lines, rewrite_prompt, should_rewrite,
};
pub use rich_content::{
    DEFAULT_DIRECT_REPLY_STYLE, DEFAULT_GROUP_REPLY_STYLE, OriginInfo, build_origin_block,
    render_merged_messages, reply_style_for,
};
