//! CLI handlers for `axrel secret key fingerprint|export|preview|import`.

use std::io::Read;

use axrel_domain::RequestState;
use axrel_infra::AxrelPaths;
use axrel_ipc::AgentErrorEnvelope;
use clap::Subcommand;
use serde_json::{Value, json};

use crate::uds_client;

#[derive(Subcommand)]
pub enum SecretKeyCommand {
    /// Show the current master key 12-char fingerprint
    Fingerprint,
    /// Export an encrypted `.cfk` v2 backup (Argon2id + XChaCha20-Poly1305)
    Export {
        #[arg(long)]
        out: Option<String>,
        #[arg(long)]
        force: bool,
        #[arg(long = "passphrase-stdin")]
        passphrase_stdin: bool,
    },
    /// Preview a backup file header and compare fingerprints without decrypting
    Preview { file: String },
    /// Import a `.cfk` backup, replacing the master key and reporting readable secrets
    Import {
        file: String,
        #[arg(long = "passphrase-stdin")]
        passphrase_stdin: bool,
    },
}

fn envelope(code: &str, message: String, next: &str) -> AgentErrorEnvelope {
    AgentErrorEnvelope {
        error_code: code.to_owned(),
        message,
        request_state: RequestState::NotSent,
        next_action: next.to_owned(),
    }
}

async fn post(paths: &AxrelPaths, uri: &str, payload: Value) -> Result<String, AgentErrorEnvelope> {
    let body = serde_json::to_string(&payload)
        .map_err(|e| envelope("encode_failed", e.to_string(), "Retry the command"))?;
    let (code, response) = uds_client::send_json(&paths.admin_sock(), "POST", uri, Some(body))
        .await
        .map_err(crate::uds_error_envelope)?;
    if (200..300).contains(&code) {
        return Ok(response);
    }
    if let Ok(env) = serde_json::from_str::<AgentErrorEnvelope>(&response) {
        return Err(env);
    }
    Err(envelope(
        "daemon_http_error",
        format!("HTTP {code}: {response}"),
        "Run `axrel doctor --json`",
    ))
}

fn read_passphrase(from_stdin_flag: bool) -> Result<String, AgentErrorEnvelope> {
    if from_stdin_flag {
        let mut buf = String::new();
        std::io::stdin()
            .read_to_string(&mut buf)
            .map_err(|e| envelope("stdin_failed", e.to_string(), "Pipe passphrase via stdin"))?;
        let trimmed = buf.trim_end_matches(['\r', '\n']).to_owned();
        if trimmed.is_empty() {
            return Err(envelope(
                "missing_passphrase",
                "passphrase from stdin was empty".to_owned(),
                "Pipe the backup passphrase via stdin",
            ));
        }
        return Ok(trimmed);
    }
    // Interactive /dev/tty prompt with terminal ECHO disabled via termios.
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::io::AsRawFd as _;
        if let Ok(mut tty) = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty")
        {
            let _echo_guard = TtyNoEchoGuard::new(tty.as_raw_fd());
            let _ = tty.write_all(b"Backup passphrase: ");
            let _ = tty.flush();
            let mut line = String::new();
            let _ = std::io::BufRead::read_line(&mut std::io::BufReader::new(&tty), &mut line);
            drop(_echo_guard);
            let _ = tty.write_all(b"\n");
            let trimmed = line.trim_end_matches(['\r', '\n']).to_owned();
            if !trimmed.is_empty() {
                return Ok(trimmed);
            }
        }
    }
    let mut buf = String::new();
    std::io::stdin().read_to_string(&mut buf).map_err(|e| {
        envelope(
            "passphrase_read_failed",
            e.to_string(),
            "Use --passphrase-stdin",
        )
    })?;
    let trimmed = buf.trim_end_matches(['\r', '\n']).to_owned();
    if trimmed.is_empty() {
        return Err(envelope(
            "missing_passphrase",
            "no passphrase provided".to_owned(),
            "Run interactively or pass --passphrase-stdin",
        ));
    }
    Ok(trimmed)
}

pub async fn run_key_cmd(
    action: SecretKeyCommand,
    paths: &AxrelPaths,
    json: bool,
) -> Result<(), AgentErrorEnvelope> {
    match action {
        SecretKeyCommand::Fingerprint => {
            let (code, body) = uds_client::send_json(
                &paths.admin_sock(),
                "GET",
                "/v1/secrets/key/fingerprint",
                None,
            )
            .await
            .map_err(crate::uds_error_envelope)?;
            if !(200..300).contains(&code) {
                return Err(parse_error(code, &body));
            }
            if json {
                println!("{body}");
            } else if let Ok(parsed) = serde_json::from_str::<Value>(&body) {
                println!(
                    "{}  tier={}",
                    parsed
                        .get("fingerprint")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                    parsed
                        .get("security_tier")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                );
            }
            Ok(())
        }
        SecretKeyCommand::Export {
            out,
            force,
            passphrase_stdin,
        } => {
            let passphrase = read_passphrase(passphrase_stdin)?;
            let response = post(
                paths,
                "/v1/secrets/key/export",
                json!({ "passphrase": passphrase, "out": out, "force": force }),
            )
            .await?;
            if json {
                println!("{response}");
            } else if let Ok(parsed) = serde_json::from_str::<Value>(&response) {
                let fp = parsed
                    .get("fingerprint")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                if let Some(path) = parsed.get("written_path").and_then(Value::as_str) {
                    println!("exported backup {path} (fingerprint {fp})");
                } else {
                    println!("{response}");
                }
            }
            Ok(())
        }
        SecretKeyCommand::Preview { file } => {
            let backup = std::fs::read_to_string(&file).map_err(|e| {
                envelope(
                    "backup_read_failed",
                    format!("{file}: {e}"),
                    "Check the backup file path",
                )
            })?;
            let response = post(
                paths,
                "/v1/secrets/key/preview",
                json!({ "backup": backup }),
            )
            .await?;
            if json {
                println!("{response}");
            } else if let Ok(parsed) = serde_json::from_str::<Value>(&response) {
                println!(
                    "file={} current={} matches={}",
                    parsed
                        .get("file_fingerprint")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                    parsed
                        .get("current_fingerprint")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                    parsed
                        .get("matches_current")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                );
            }
            Ok(())
        }
        SecretKeyCommand::Import {
            file,
            passphrase_stdin,
        } => {
            let backup = std::fs::read_to_string(&file).map_err(|e| {
                envelope(
                    "backup_read_failed",
                    format!("{file}: {e}"),
                    "Check the backup file path",
                )
            })?;
            let passphrase = read_passphrase(passphrase_stdin)?;
            let response = post(
                paths,
                "/v1/secrets/key/import",
                json!({ "passphrase": passphrase, "backup": backup }),
            )
            .await?;
            if json {
                println!("{response}");
            } else if let Ok(parsed) = serde_json::from_str::<Value>(&response) {
                println!(
                    "imported {} (replaced={}, readable={}, locked={})",
                    parsed
                        .get("fingerprint")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                    parsed
                        .get("replaced")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    parsed
                        .get("readable_count")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    parsed
                        .get("locked_refs")
                        .and_then(Value::as_array)
                        .map(Vec::len)
                        .unwrap_or(0)
                );
            }
            Ok(())
        }
    }
}

fn parse_error(code: u16, body: &str) -> AgentErrorEnvelope {
    serde_json::from_str(body).unwrap_or_else(|_| {
        envelope(
            "daemon_http_error",
            format!("HTTP {code}: {body}"),
            "Run `axrel doctor --json`",
        )
    })
}

#[cfg(unix)]
struct TtyNoEchoGuard {
    fd: std::os::unix::io::RawFd,
    original: Option<libc::termios>,
}

#[cfg(unix)]
impl TtyNoEchoGuard {
    fn new(fd: std::os::unix::io::RawFd) -> Self {
        let Some(orig) = get_termios(fd) else {
            return Self { fd, original: None };
        };
        let mut no_echo = orig;
        no_echo.c_lflag &= !libc::ECHO;
        if set_termios(fd, &no_echo) {
            Self {
                fd,
                original: Some(orig),
            }
        } else {
            Self { fd, original: None }
        }
    }
}

#[cfg(unix)]
impl Drop for TtyNoEchoGuard {
    fn drop(&mut self) {
        if let Some(orig) = &self.original {
            let _ = set_termios(self.fd, orig);
        }
    }
}

// SAFETY: `fd` is an open `/dev/tty` descriptor and `termios` is POD initialized by `tcgetattr`.
#[cfg(unix)]
#[allow(unsafe_code)]
fn get_termios(fd: std::os::unix::io::RawFd) -> Option<libc::termios> {
    let mut term = std::mem::MaybeUninit::<libc::termios>::zeroed();
    let rc = unsafe { libc::tcgetattr(fd, term.as_mut_ptr()) };
    if rc == 0 {
        Some(unsafe_assume_init_termios(term))
    } else {
        None
    }
}

// SAFETY: Only called immediately after `libc::tcgetattr` succeeded with return code 0.
#[cfg(unix)]
#[allow(unsafe_code)]
fn unsafe_assume_init_termios(term: std::mem::MaybeUninit<libc::termios>) -> libc::termios {
    unsafe { term.assume_init() }
}

// SAFETY: `fd` is an open `/dev/tty` descriptor and `term` is a valid `libc::termios`.
#[cfg(unix)]
#[allow(unsafe_code)]
fn set_termios(fd: std::os::unix::io::RawFd, term: &libc::termios) -> bool {
    unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, term) == 0 }
}
