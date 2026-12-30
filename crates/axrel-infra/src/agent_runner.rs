//! Local coding agent subprocess executor (`claude` / `codex` / `gemini`),
//! including line-by-line Codex JSONL parsing, `--resume`, per-turn
//! `AXREL_CHANNEL_TURN_TOKEN` injection and invalid-session self-healing.

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use thiserror::Error;
use tokio::io::AsyncReadExt;
use tokio::process::Command;

const MAX_STDOUT_BYTES: usize = 4 * 1024 * 1024;
const MAX_STDERR_BYTES: usize = 1024 * 1024;
const DEFAULT_AGENT_TIMEOUT_SECONDS: u64 = 600;

#[derive(Debug, Error)]
pub enum AgentRunnerError {
    #[error("unsupported agent: {0}")]
    UnsupportedAgent(String),
    #[error("failed to execute agent subprocess: {0}")]
    Io(#[from] std::io::Error),
    #[error("agent subprocess timed out after {0}s")]
    Timeout(u64),
    #[error("agent exited with status {0}")]
    NonZeroExit(i32),
}

fn agent_timeout_seconds() -> u64 {
    std::env::var("AXREL_AGENT_TIMEOUT_SECS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .map(|secs| secs.max(1))
        .unwrap_or(DEFAULT_AGENT_TIMEOUT_SECONDS)
}

async fn read_capped<R: AsyncReadExt + Unpin>(
    mut reader: R,
    cap: usize,
) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        let read = reader.read(&mut buf).await?;
        if read == 0 {
            break;
        }
        let chunk = buf.get(..read).unwrap_or_default();
        let remaining = cap.saturating_sub(out.len());
        if remaining > 0 {
            let take = chunk.len().min(remaining);
            out.extend(chunk.iter().take(take).copied());
        }
    }
    Ok(out)
}

async fn run_command_bounded(
    mut command: Command,
    timeout_seconds: u64,
) -> Result<(Vec<u8>, Vec<u8>, i32), AgentRunnerError> {
    let mut child = command.spawn()?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let run = async move {
        let stdout_fut = async move {
            match stdout {
                Some(reader) => read_capped(reader, MAX_STDOUT_BYTES).await,
                None => Ok(Vec::new()),
            }
        };
        let stderr_fut = async move {
            match stderr {
                Some(reader) => read_capped(reader, MAX_STDERR_BYTES).await,
                None => Ok(Vec::new()),
            }
        };
        let (stdout_bytes, stderr_bytes) = tokio::join!(stdout_fut, stderr_fut);
        let status = child.wait().await?;
        Ok::<_, std::io::Error>((stdout_bytes?, stderr_bytes?, status.code().unwrap_or(-1)))
    };
    match tokio::time::timeout(Duration::from_secs(timeout_seconds), run).await {
        Ok(Ok((stdout, stderr, code))) => Ok((stdout, stderr, code)),
        Ok(Err(err)) => Err(AgentRunnerError::Io(err)),
        Err(_) => Err(AgentRunnerError::Timeout(timeout_seconds)),
    }
}

#[derive(Debug, Clone)]
pub struct AgentTurnOutput {
    pub native_session_id: String,
    pub reply_text: String,
}

#[derive(Debug, Clone)]
pub struct ChannelAgentRequest {
    pub agent: String,
    pub prompt: String,
    pub cwd: String,
    pub resume_session_id: String,
    pub model: String,
    pub turn_token: String,
    pub is_group_turn: bool,
    pub read_only: bool,
    pub agent_sock_override: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ChannelAgentResult {
    pub reply_text: String,
    pub native_session_id: String,
    pub exit_code: i32,
    pub stderr: String,
}

/// Legacy single-turn helper kept for non-channel callers (no resume/model).
pub async fn run_agent_turn(
    agent: &str,
    prompt: &str,
    cwd: &Path,
    source: &str,
    _db: Option<&crate::sqlite::RunsDb>,
) -> Result<AgentTurnOutput, AgentRunnerError> {
    let result = run_channel_agent(ChannelAgentRequest {
        agent: agent.to_owned(),
        prompt: prompt.to_owned(),
        cwd: cwd.display().to_string(),
        resume_session_id: String::new(),
        model: String::new(),
        turn_token: String::new(),
        is_group_turn: false,
        read_only: false,
        agent_sock_override: None,
    })
    .await?;
    let _ = source;
    Ok(AgentTurnOutput {
        native_session_id: result.native_session_id,
        reply_text: result.reply_text,
    })
}

/// Run one channel turn, self-healing once if a resumed session vanished.
pub async fn run_channel_agent(
    req: ChannelAgentRequest,
) -> Result<ChannelAgentResult, AgentRunnerError> {
    let mut resume = req.resume_session_id.clone();
    let mut attempt = 0u8;
    loop {
        let (program, args) = build_command(&req, &resume)?;
        let cwd = if req.cwd.trim().is_empty() {
            std::env::current_dir()?
        } else {
            std::path::PathBuf::from(&req.cwd)
        };
        let mut command = Command::new(program);
        command
            .args(&args)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if !req.turn_token.is_empty() {
            command.env("AXREL_CHANNEL_TURN_TOKEN", &req.turn_token);
        }
        if let Some(sock) = req
            .agent_sock_override
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            command.env("AXREL_AGENT_SOCK", sock);
        }
        let (stdout_bytes, stderr_bytes, exit_code) =
            run_command_bounded(command, agent_timeout_seconds()).await?;
        let stdout = String::from_utf8_lossy(&stdout_bytes).trim().to_owned();
        let stderr = String::from_utf8_lossy(&stderr_bytes).trim().to_owned();
        if exit_code != 0
            && attempt == 0
            && !resume.is_empty()
            && session_missing_in_stderr(&stderr)
        {
            resume.clear();
            attempt = attempt.saturating_add(1);
            continue;
        }
        let (sid, reply) = parse_agent_output(&req.agent, &stdout);
        let native_session_id = if sid.is_empty() {
            if exit_code == 0 {
                resume_or_fallback(&resume, &stdout)
            } else {
                String::new()
            }
        } else {
            sid
        };
        return Ok(ChannelAgentResult {
            reply_text: reply,
            native_session_id,
            exit_code,
            stderr,
        });
    }
}

fn resume_or_fallback(resume: &str, stdout: &str) -> String {
    if !resume.is_empty() {
        return resume.to_owned();
    }
    let mut fallback = String::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('{')
            && let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed)
            && let Some(sid) = value.get("session_id").and_then(serde_json::Value::as_str)
        {
            fallback = sid.to_owned();
            break;
        }
    }
    fallback
}

fn build_command(
    req: &ChannelAgentRequest,
    resume: &str,
) -> Result<(&'static str, Vec<String>), AgentRunnerError> {
    let safe_resume = resume.trim();
    let safe_resume = if safe_resume.starts_with('-') {
        ""
    } else {
        safe_resume
    };
    let mut args: Vec<String> = Vec::new();
    let program = match req.agent.as_str() {
        "claude" => {
            args.push("-p".to_owned());
            args.push("--output-format".to_owned());
            args.push("json".to_owned());
            if req.read_only || req.is_group_turn {
                args.push("--permission-mode".to_owned());
                args.push("plan".to_owned());
            }
            if !req.model.trim().is_empty() {
                args.push("--model".to_owned());
                args.push(req.model.trim().to_owned());
            }
            if !safe_resume.is_empty() {
                args.push("--resume".to_owned());
                args.push(safe_resume.to_owned());
            }
            args.push("--".to_owned());
            args.push(req.prompt.clone());
            "claude"
        }
        "codex" => {
            args.push("exec".to_owned());
            args.push("--json".to_owned());
            if req.is_group_turn || req.read_only {
                args.push("--sandbox".to_owned());
                args.push("read-only".to_owned());
            }
            if !req.model.trim().is_empty() {
                args.push("-m".to_owned());
                args.push(req.model.trim().to_owned());
            }
            if !safe_resume.is_empty() {
                args.push("resume".to_owned());
                args.push("--".to_owned());
                args.push(safe_resume.to_owned());
                args.push(req.prompt.clone());
            } else {
                args.push("--".to_owned());
                args.push(req.prompt.clone());
            }
            "codex"
        }
        "gemini" => {
            if req.read_only || req.is_group_turn {
                return Err(AgentRunnerError::UnsupportedAgent(
                    "gemini is disabled for read-only and group-chat turns (no verified read-only sandbox)".to_owned(),
                ));
            }
            args.push("-p".to_owned());
            if !req.model.trim().is_empty() {
                args.push("--model".to_owned());
                args.push(req.model.trim().to_owned());
            }
            args.push("--".to_owned());
            args.push(req.prompt.clone());
            "gemini"
        }
        other => return Err(AgentRunnerError::UnsupportedAgent(other.to_owned())),
    };
    Ok((program, args))
}

/// True when stderr indicates a stale native session id that Axrel can safely
/// recover from by opening a fresh session once.
#[must_use]
pub fn session_missing_in_stderr(stderr: &str) -> bool {
    let lower = stderr.to_lowercase();
    let mentions_session =
        lower.contains("session") || lower.contains("conversation") || lower.contains("thread");
    let missing = lower.contains("not found")
        || lower.contains("no conversation")
        || lower.contains("does not exist")
        || lower.contains("unknown session")
        || lower.contains("no such session")
        || lower.contains("invalid session");
    mentions_session && missing
}

/// Extract `(session_id, reply_text)` from Claude JSON or Codex JSONL output.
#[must_use]
pub fn parse_agent_output(agent: &str, stdout: &str) -> (String, String) {
    if agent == "codex" {
        return parse_codex_jsonl(stdout);
    }
    extract_session_and_reply(stdout)
}

fn parse_codex_jsonl(stdout: &str) -> (String, String) {
    let mut session_id = String::new();
    let mut reply = String::new();
    let mut saw_json = false;
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) else {
            continue;
        };
        saw_json = true;
        match value.get("type").and_then(serde_json::Value::as_str) {
            Some("thread.started") => {
                if let Some(id) = value.get("thread_id").and_then(serde_json::Value::as_str) {
                    session_id = id.to_owned();
                }
            }
            Some("item.completed") => {
                let item = value.get("item");
                let is_message = item
                    .and_then(|i| i.get("type"))
                    .and_then(serde_json::Value::as_str)
                    == Some("agent_message");
                if is_message
                    && let Some(text) = item
                        .and_then(|i| i.get("text"))
                        .and_then(serde_json::Value::as_str)
                {
                    reply.push_str(text);
                }
            }
            _ => {}
        }
    }
    if !saw_json {
        return (String::new(), stdout.trim().to_owned());
    }
    (session_id, reply)
}

/// Extract `(session_id, result_text)` from structured JSON output or fall back to raw text.
#[must_use]
pub fn extract_session_and_reply(stdout: &str) -> (String, String) {
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(stdout) {
        let session = val
            .get("session_id")
            .or_else(|| val.get("thread_id"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or("")
            .to_owned();
        let reply = val
            .get("result")
            .or_else(|| val.get("text"))
            .and_then(serde_json::Value::as_str)
            .unwrap_or(stdout)
            .to_owned();
        return (session, reply);
    }
    (String::new(), stdout.to_owned())
}

#[cfg(test)]
#[path = "agent_runner_tests.rs"]
mod tests;
