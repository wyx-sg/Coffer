//! Wire DTOs for server-persisted desktop preferences.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreferencesResponse {
    pub editor: String,
    pub terminal: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreferencesUpdateRequest {
    #[serde(default)]
    pub editor: Option<String>,
    #[serde(default)]
    pub terminal: Option<String>,
}
