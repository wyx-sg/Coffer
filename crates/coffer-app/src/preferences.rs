//! Preferences update rules shared by daemon mutations and app tests.

use coffer_ipc::PreferencesUpdateRequest;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreferencesValues {
    pub editor: String,
    pub terminal: String,
}

pub const DEFAULT_EDITOR: &str = "system";
pub const DEFAULT_TERMINAL: &str = "Terminal";
const MAX_FIELD_CHARS: usize = 80;

fn sanitize(raw: &str, default: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(default.to_owned());
    }
    if trimmed.chars().count() > MAX_FIELD_CHARS {
        return Err(format!("value is longer than {MAX_FIELD_CHARS} characters"));
    }
    if trimmed.chars().any(char::is_control) {
        return Err("value contains control characters".to_owned());
    }
    Ok(trimmed.to_owned())
}

/// Apply an optional partial update over the existing preferences and validate it.
pub fn apply_update(
    current: PreferencesValues,
    req: &PreferencesUpdateRequest,
) -> Result<PreferencesValues, String> {
    Ok(PreferencesValues {
        editor: sanitize(
            req.editor.as_deref().unwrap_or(&current.editor),
            DEFAULT_EDITOR,
        )?,
        terminal: sanitize(
            req.terminal.as_deref().unwrap_or(&current.terminal),
            DEFAULT_TERMINAL,
        )?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn applies_partial_updates_and_rejects_control_chars() {
        let current = PreferencesValues {
            editor: "system".to_owned(),
            terminal: "Terminal".to_owned(),
        };
        let updated = apply_update(
            current.clone(),
            &PreferencesUpdateRequest {
                editor: Some(" Zed ".to_owned()),
                terminal: None,
            },
        )
        .unwrap();
        assert_eq!(updated.editor, "Zed");
        assert_eq!(updated.terminal, "Terminal");
        assert!(
            apply_update(
                current,
                &PreferencesUpdateRequest {
                    editor: Some("bad\nvalue".to_owned()),
                    terminal: None,
                }
            )
            .is_err()
        );
    }
}
