//! Adapter construction, outbound URL validation and secret binding checks.

use std::sync::Arc;

use coffer_app::channel::ports::{ChannelAdapter, HealthCell};
use coffer_domain::SecretRef;
use coffer_domain::channel::ChannelHealthState;
use coffer_ipc::channel::ChannelConfig;

use super::{BuildFailure, ChannelManager};
use crate::channel_telegram::TelegramAdapter;

impl ChannelManager {
    pub fn resolve_secret(&self, reference: &str) -> Result<String, BuildFailure> {
        let parsed = SecretRef::parse(reference)
            .map_err(|e| (ChannelHealthState::SecretRefused, e.to_string()))?;
        let bytes = self.secrets.get(parsed.name()).map_err(|e| {
            (
                ChannelHealthState::SecretRefused,
                format!("secret not available: {e}"),
            )
        })?;
        Ok(String::from_utf8_lossy(&bytes).trim().to_owned())
    }

    pub(super) fn resolve_bound_secret(
        &self,
        config: &ChannelConfig,
        reference: &str,
    ) -> Result<String, BuildFailure> {
        if let Some(url) = config
            .api_base_url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
        {
            coffer_app::outbound_url::validate_outbound_url(url, true, false, None)
                .map_err(|e| (ChannelHealthState::Rejected, e.to_string()))?;
        }
        let parsed = SecretRef::parse(reference)
            .map_err(|e| (ChannelHealthState::SecretRefused, e.to_string()))?;
        let target = coffer_app::secret_policy::channel_target(
            &config.uid,
            &config.channel_type,
            config.api_base_url.as_deref(),
        );
        if !self.bindings.is_bound(parsed.name(), &target) {
            return Err((
                ChannelHealthState::SecretRefused,
                format!(
                    "secret://{} is not bound to channel destination {target}",
                    parsed.name()
                ),
            ));
        }
        self.resolve_secret(reference)
    }

    pub(super) async fn build_adapter(
        &self,
        config: &ChannelConfig,
        health: &HealthCell,
    ) -> Result<Arc<dyn ChannelAdapter>, BuildFailure> {
        match config.channel_type.as_str() {
            "telegram" => {
                let reference = config.bot_token_secret.as_deref().ok_or_else(|| {
                    (
                        ChannelHealthState::SecretRefused,
                        "telegram channel has no bot_token_secret".to_owned(),
                    )
                })?;
                let token = self.resolve_bound_secret(config, reference)?;
                let adapter = TelegramAdapter::new(
                    config.clone(),
                    token,
                    health.clone(),
                    self.paths.media_dir(&config.uid),
                    Some(self.db.clone()),
                )
                .await
                .map_err(|err| (ChannelHealthState::Rejected, err))?;
                Ok(Arc::new(adapter))
            }
            "seatalk" => {
                #[cfg(feature = "seatalk")]
                {
                    let app_id = config
                        .app_id
                        .clone()
                        .filter(|value| !value.trim().is_empty())
                        .ok_or_else(|| {
                            (
                                ChannelHealthState::SecretRefused,
                                "seatalk channel requires app_id".to_owned(),
                            )
                        })?;
                    let reference = config.app_secret_ref.as_deref().ok_or_else(|| {
                        (
                            ChannelHealthState::SecretRefused,
                            "seatalk channel has no app_secret_ref".to_owned(),
                        )
                    })?;
                    let secret = self.resolve_bound_secret(config, reference)?;
                    let adapter = coffer_channel_seatalk::SeaTalkAdapter::new(
                        config.clone(),
                        app_id,
                        secret,
                        health.clone(),
                        self.paths.media_dir(&config.uid),
                    )
                    .map_err(|err| (ChannelHealthState::Rejected, err))?;
                    Ok(Arc::new(adapter) as Arc<dyn ChannelAdapter>)
                }
                #[cfg(not(feature = "seatalk"))]
                {
                    let _ = (config, health);
                    Err((
                        ChannelHealthState::SdkMissing,
                        "SeaTalk support is disabled in this build".to_owned(),
                    ))
                }
            }
            "external_bridge" => {
                let adapter = crate::channel_bridge::ExternalBridgeAdapter::new(
                    config.clone(),
                    health.clone(),
                );
                Ok(Arc::new(adapter) as Arc<dyn ChannelAdapter>)
            }
            other => Err((
                ChannelHealthState::Rejected,
                format!("unsupported channel_type: {other}"),
            )),
        }
    }
}
