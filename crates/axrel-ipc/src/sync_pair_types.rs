//! Wire DTOs for device-key pairing and vault-key sharing.

use serde::{Deserialize, Serialize};

use crate::sync_types::SyncStatusResponse;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPairCode {
    pub machine_id: String,
    pub name: String,
    pub code: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPairRequestResponse {
    pub ok: bool,
    pub request_id: String,
    pub machine_id: String,
    pub codes: Vec<SyncPairCode>,
    pub status: SyncStatusResponse,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPairRequestView {
    pub request_id: String,
    pub machine_id: String,
    pub name: String,
    pub created_at: i64,
    pub code: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPairListResponse {
    pub requests: Vec<SyncPairRequestView>,
    pub self_machine_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPairApproveResponse {
    pub ok: bool,
    pub request_id: String,
    pub code: String,
    pub keyshare_path: String,
    pub status: SyncStatusResponse,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncPairConsumeResponse {
    pub ok: bool,
    pub consumed: bool,
    #[serde(default)]
    pub fingerprint: Option<String>,
    pub status: SyncStatusResponse,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRotateKeyResponse {
    pub ok: bool,
    pub fingerprint: String,
    pub previous_fingerprint: String,
    pub secrets_reencrypted: usize,
    pub status: SyncStatusResponse,
}
