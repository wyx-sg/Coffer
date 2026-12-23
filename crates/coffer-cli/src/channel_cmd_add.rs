//! Clap arguments for `coffer channel add` and ChannelConfig construction.

use clap::Args;
use coffer_infra::channel_store::default_channel;
use coffer_ipc::channel::ChannelConfig;

#[derive(Args)]
pub struct AddOptions {
    #[arg(long)]
    uid: Option<String>,
    #[arg(long)]
    agent: Option<String>,
    #[arg(long)]
    bot_token_secret: Option<String>,
    #[arg(long)]
    api_base_url: Option<String>,
    #[arg(long)]
    app_id: Option<String>,
    #[arg(long)]
    app_secret_ref: Option<String>,
    #[arg(long)]
    sdk_dir: Option<String>,
    #[arg(long)]
    bridge_command: Option<String>,
    #[arg(long = "bridge-arg")]
    bridge_args: Vec<String>,
    #[arg(long = "directory")]
    directories: Vec<String>,
    #[arg(long = "no-require-mention")]
    no_require_mention: bool,
    #[arg(long = "others-can-ask")]
    others_can_ask: bool,
    #[arg(long = "no-others-can-ask")]
    no_others_can_ask: bool,
    #[arg(long = "disabled")]
    disabled: bool,
    #[arg(long = "wait-text")]
    wait_text: Option<f64>,
    #[arg(long = "wait-forward")]
    wait_forward: Option<f64>,
    #[arg(long = "idle-hours")]
    idle_hours: Option<f64>,
    #[arg(long = "direct-reply-style")]
    direct_reply_style: Option<String>,
    #[arg(long = "group-reply-style")]
    group_reply_style: Option<String>,
    #[arg(long = "transcribe-provider")]
    transcribe_provider: Option<String>,
    #[arg(long = "transcribe-model")]
    transcribe_model: Option<String>,
}

pub fn build(name: String, channel_type: String, options: AddOptions) -> ChannelConfig {
    let mut config = default_channel(options.uid.as_deref().unwrap_or(""), &name, &channel_type);
    if let Some(agent) = options.agent {
        config.default_agent = agent;
    }
    config.bot_token_secret = options.bot_token_secret;
    config.api_base_url = options.api_base_url;
    config.app_id = options.app_id;
    config.app_secret_ref = options.app_secret_ref;
    config.sdk_dir = options.sdk_dir;
    config.bridge_command = options.bridge_command;
    config.bridge_args = options.bridge_args;
    config.directories = options.directories;
    config.require_mention = !options.no_require_mention;
    config.others_can_ask = options.others_can_ask && !options.no_others_can_ask;
    config.enabled = !options.disabled;
    if let Some(value) = options.wait_text {
        config.wait_after_text_seconds = value;
    }
    if let Some(value) = options.wait_forward {
        config.wait_after_forward_seconds = value;
    }
    if let Some(value) = options.idle_hours {
        config.new_conversation_after_idle_hours = value;
    }
    if let Some(value) = options.direct_reply_style {
        config.direct_reply_style = value;
    }
    if let Some(value) = options.group_reply_style {
        config.group_reply_style = value;
    }
    config.transcribe_provider = options.transcribe_provider;
    config.transcribe_model = options.transcribe_model;
    config
}
