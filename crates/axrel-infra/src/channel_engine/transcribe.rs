//! Voice transcription for channel batches with binding enforcement, bounded
//! timeouts, async file reads and header-safe multipart encoding.

use std::time::Duration;

use axrel_domain::channel::InboundMessage;

use super::engine::EngineRuntime;

const TRANSCRIBE_TIMEOUT_SECONDS: u64 = 45;

fn escape_header_value(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '\r' | '\n' => {}
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            other => out.push(other),
        }
    }
    out
}

fn sanitize_form_value(raw: &str) -> String {
    raw.chars()
        .map(|ch| if matches!(ch, '\r' | '\n') { ' ' } else { ch })
        .collect()
}

impl EngineRuntime {
    pub(super) async fn maybe_transcribe(&self, messages: &mut [InboundMessage]) {
        if !messages.iter().any(|message| message.is_voice) {
            return;
        }
        let Some(model) = self
            .config
            .transcribe_model
            .clone()
            .filter(|value| !value.trim().is_empty())
        else {
            return;
        };
        let entries = match crate::providers::load_all_providers(&self.paths.vault_dir()) {
            Ok(entries) => entries,
            Err(_) => return,
        };
        let provider_name = self.config.transcribe_provider.clone().or_else(|| {
            entries
                .first()
                .filter(|_| entries.len() == 1)
                .map(|entry| entry.name.clone())
        });
        let Some(provider_name) = provider_name else {
            return;
        };
        let Some(entry) = entries
            .into_iter()
            .find(|entry| entry.name == provider_name && entry.enabled.unwrap_or(true))
        else {
            return;
        };
        let Ok(secret_ref) = axrel_domain::SecretRef::parse(&entry.secret) else {
            return;
        };
        let target = axrel_app::secret_policy::provider_target(&entry.name, &entry.base_url);
        if !self.bindings.is_bound(secret_ref.name(), &target) {
            return;
        }
        let Ok(key_bytes) = self.secrets.get(secret_ref.name()) else {
            return;
        };
        let api_key = String::from_utf8_lossy(&key_bytes).trim().to_owned();
        for message in messages.iter_mut() {
            if !message.is_voice {
                continue;
            }
            let Some(attachment) = message
                .attachments
                .iter()
                .find(|att| att.kind == "voice" || att.kind == "audio")
                .cloned()
            else {
                continue;
            };
            let read = tokio::time::timeout(
                Duration::from_secs(TRANSCRIBE_TIMEOUT_SECONDS),
                tokio::fs::read(&attachment.path),
            )
            .await;
            let Ok(Ok(bytes)) = read else {
                continue;
            };
            if bytes.is_empty() {
                continue;
            }
            let attempt = tokio::time::timeout(
                Duration::from_secs(TRANSCRIBE_TIMEOUT_SECONDS),
                transcribe_audio(
                    &entry.base_url,
                    entry.allow_insecure_http,
                    &api_key,
                    &model,
                    &attachment.filename,
                    &attachment.mime,
                    &bytes,
                ),
            )
            .await;
            let Ok(Ok(transcript)) = attempt else {
                continue;
            };
            if transcript.trim().is_empty() {
                continue;
            }
            if message.text.trim().is_empty() {
                message.text = transcript;
            } else {
                message.text = format!("{}\n[Voice transcript]\n{transcript}", message.text);
            }
        }
    }
}

async fn transcribe_audio(
    base_url: &str,
    allow_insecure_http: bool,
    api_key: &str,
    model: &str,
    filename: &str,
    mime: &str,
    bytes: &[u8],
) -> Result<String, String> {
    let url = format!("{}/v1/audio/transcriptions", base_url.trim_end_matches('/'));
    let listen_addr = crate::proxy_tokens::default_listen_addr();
    axrel_app::outbound_url::validate_outbound_url(
        &url,
        true,
        allow_insecure_http,
        Some(listen_addr.as_str()),
    )
    .map_err(|e| e.to_string())?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30))
        .dns_resolver(crate::outbound_dns::SafeDnsResolver::for_url(
            &url,
            Some(listen_addr.as_str()),
        ))
        .build()
        .map_err(|e| e.to_string())?;
    let boundary = format!(
        "----axrelaudio{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    );
    let model = sanitize_form_value(model);
    let filename = escape_header_value(filename);
    let mime = escape_header_value(mime);
    let mut body: Vec<u8> = Vec::new();
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"model\"\r\n\r\n{model}\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{filename}\"\r\nContent-Type: {mime}\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(bytes);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    let response = client
        .post(&url)
        .bearer_auth(api_key)
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(body)
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !response.status().is_success() {
        return Err(format!("transcription HTTP {}", response.status().as_u16()));
    }
    let text = crate::outbound_dns::read_bounded_response_text(response, 256 * 1024).await?;
    let payload: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(payload
        .get("text")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_multipart_header_values() {
        assert_eq!(escape_header_value("a\"b\r\nc"), "a\\\"bc");
        assert_eq!(sanitize_form_value("m\r\no"), "m  o");
    }
}
