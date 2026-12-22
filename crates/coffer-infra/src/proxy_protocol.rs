//! Length-prefixed JSON frame protocol over the anonymous `socketpair()` between
//! daemon and zero-keychain `coffer-proxy` child process (max frame 4 MiB).

use std::collections::HashMap;
use std::fmt;
use std::io;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use zeroize::Zeroizing;

use crate::proxy::ProviderAuthMode;
use crate::sqlite::ProxyUsageRecord;

pub const MAX_FRAME_BYTES: usize = 4 * 1024 * 1024;

pub(crate) mod zeroizing_string {
    use serde::{Deserialize, Deserializer, Serializer};
    use zeroize::Zeroizing;

    pub fn serialize<S>(val: &Zeroizing<String>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(val.as_str())
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Zeroizing<String>, D::Error>
    where
        D: Deserializer<'de>,
    {
        String::deserialize(deserializer).map(Zeroizing::new)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct RouteSpec {
    pub name: String,
    pub upstream_base: String,
    #[serde(with = "zeroizing_string")]
    pub api_key: Zeroizing<String>,
    pub auth_mode: ProviderAuthMode,
}

impl fmt::Debug for RouteSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RouteSpec")
            .field("name", &self.name)
            .field("upstream_base", &self.upstream_base)
            .field("api_key", &"[REDACTED]")
            .field("auth_mode", &self.auth_mode)
            .finish()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProxyControlMessage {
    ConfigSnapshot {
        listen_addr: String,
        local_tokens: HashMap<String, String>,
        routes: HashMap<String, RouteSpec>,
    },
    Shutdown,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProxyEvent {
    Ready { bound_addr: String },
    Usage(ProxyUsageRecord),
}

pub async fn write_frame<W, T>(writer: &mut W, value: &T) -> io::Result<()>
where
    W: AsyncWrite + Unpin,
    T: Serialize,
{
    let payload =
        serde_json::to_vec(value).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    if payload.len() > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "control frame too large",
        ));
    }
    let len = u32::try_from(payload.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "frame length overflow"))?;
    writer.write_all(&len.to_be_bytes()).await?;
    writer.write_all(&payload).await?;
    writer.flush().await
}

pub async fn read_frame<R, T>(reader: &mut R) -> io::Result<T>
where
    R: AsyncRead + Unpin,
    T: for<'de> Deserialize<'de>,
{
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf).await?;
    let len = usize::try_from(u32::from_be_bytes(len_buf))
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "frame length overflow"))?;
    if len > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "control frame too large",
        ));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).await?;
    serde_json::from_slice(&buf).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn frames_roundtrip_over_duplex() {
        let (mut a, mut b) = tokio::io::duplex(1024);
        let msg = ProxyEvent::Ready {
            bound_addr: "127.0.0.1:5555".to_owned(),
        };
        write_frame(&mut a, &msg).await.unwrap();
        let decoded: ProxyEvent = read_frame(&mut b).await.unwrap();
        match decoded {
            ProxyEvent::Ready { bound_addr } => assert_eq!(bound_addr, "127.0.0.1:5555"),
            _ => panic!("unexpected event"),
        }
    }
}
