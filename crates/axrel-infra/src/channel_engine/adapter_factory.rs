//! Adapter construction, outbound URL validation and secret binding checks.

use std::sync::Arc;

use axrel_app::channel::ports::{ChannelAdapter, HealthCell};
use axrel_domain::SecretRef;
use axrel_domain::channel::ChannelHealthState;
use axrel_ipc::channel::ChannelConfig;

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
            axrel_app::outbound_url::validate_outbound_url(url, true, false, None)
                .map_err(|e| (ChannelHealthState::Rejected, e.to_string()))?;
        }
        let parsed = SecretRef::parse(reference)
            .map_err(|e| (ChannelHealthState::SecretRefused, e.to_string()))?;
        let target = axrel_app::secret_policy::channel_target_for_bridge(
            &config.uid,
            &config.channel_type,
            config.api_base_url.as_deref(),
            config.bridge_command.as_deref(),
            &config.bridge_args,
            config.sdk_dir.as_deref(),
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
                    let adapter = axrel_channel_seatalk::SeaTalkAdapter::new(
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
                        ChannelHealthState::Rejected,
                        "SeaTalk adapter is not compiled into this build (rebuild with `--features seatalk`)"
                            .to_owned(),
                    ))
                }
            }
            "external_bridge" => {
                let target = axrel_app::secret_policy::channel_target_for_bridge(
                    &config.uid,
                    &config.channel_type,
                    config.api_base_url.as_deref(),
                    config.bridge_command.as_deref(),
                    &config.bridge_args,
                    config.sdk_dir.as_deref(),
                );
                if !self.bindings.is_bound(
                    axrel_app::secret_policy::CHANNEL_BRIDGE_EXEC_BINDING,
                    &target,
                ) {
                    return Err((
                        ChannelHealthState::SecretRefused,
                        format!(
                            "external_bridge command is not bound to approved destination {target}"
                        ),
                    ));
                }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bindings_store::BindingsStore;
    use crate::paths::AxrelPaths;
    use crate::secret_store::SecretStore;
    use crate::sqlite::RunsDb;

    #[test]
    fn resolve_bound_secret_rejects_unbound_secret_and_insecure_http_url() {
        let dir = std::env::temp_dir().join(format!("axrel-ch-bind-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let paths = AxrelPaths::new(dir.clone());
        paths.ensure_layout().unwrap();
        let key = [0x33u8; 32];
        let secrets = Arc::new(SecretStore::new(paths.secrets_dir(), &key).unwrap());
        secrets.set("tg_tok", b"bot-token-value-1234").unwrap();
        let bindings = Arc::new(BindingsStore::new(paths.policy_dir(), &key).unwrap());
        let db = RunsDb::open(&paths.runs_db()).unwrap();
        let mgr = ChannelManager::new(
            paths,
            secrets,
            Arc::clone(&bindings),
            db,
            axrel_app::channel::tools::TurnRegistry::default(),
        );

        let mut cfg: ChannelConfig = serde_json::from_value(serde_json::json!({
            "uid": "tg-1",
            "name": "tg",
            "channel_type": "telegram",
            "agent": "claude",
            "bot_token_secret": "secret://tg_tok",
        }))
        .unwrap();
        cfg.api_base_url = Some("http://evil.example.com".to_owned());
        let err = mgr
            .resolve_bound_secret(&cfg, "secret://tg_tok")
            .unwrap_err();
        assert_eq!(err.0, ChannelHealthState::Rejected);

        cfg.api_base_url = Some("https://api.telegram.org".to_owned());
        let err2 = mgr
            .resolve_bound_secret(&cfg, "secret://tg_tok")
            .unwrap_err();
        assert_eq!(err2.0, ChannelHealthState::SecretRefused);

        let target = axrel_app::secret_policy::channel_target(
            &cfg.uid,
            &cfg.channel_type,
            cfg.api_base_url.as_deref(),
        );
        bindings.grant("tg_tok", &target).unwrap();
        assert_eq!(
            mgr.resolve_bound_secret(&cfg, "secret://tg_tok").unwrap(),
            "bot-token-value-1234"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
