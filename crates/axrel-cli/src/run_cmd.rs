//! `axrel run`: controlled one-shot secret injection with streaming output masking.

use std::collections::BTreeMap;
use std::process::Stdio;

use axrel_domain::{MIN_MASKED_LENGTH, RequestState, StreamMasker};
use axrel_infra::AxrelPaths;
use axrel_ipc::AgentErrorEnvelope;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use zeroize::Zeroizing;

use crate::uds_client;

pub struct RunOptions {
    pub secrets: Vec<String>,
    pub env_file: Option<String>,
    pub no_masking: bool,
    pub command: Vec<String>,
}

fn err(code: &str, message: String, next: &str) -> AgentErrorEnvelope {
    AgentErrorEnvelope {
        error_code: code.to_owned(),
        message,
        request_state: RequestState::NotSent,
        next_action: next.to_owned(),
    }
}

fn valid_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || first == '_') {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn normalize_secret_name(raw: &str) -> String {
    raw.strip_prefix("secret://").unwrap_or(raw).to_owned()
}

fn parse_binding(spec: &str) -> Result<(String, String), AgentErrorEnvelope> {
    let Some((name, secret)) = spec.split_once('=') else {
        return Err(err(
            "invalid_secret_binding",
            format!("expected ENV=secret://<name>, got '{spec}'"),
            "Use `--secret DB_PASSWORD=secret://db-password`",
        ));
    };
    if !valid_env_name(name) {
        return Err(err(
            "invalid_env_name",
            format!("invalid environment variable name: '{name}'"),
            "Use ASCII letters, digits and '_' (not starting with a digit)",
        ));
    }
    let secret = normalize_secret_name(secret.trim());
    if secret.is_empty() {
        return Err(err(
            "invalid_secret_binding",
            format!("empty secret name for {name}"),
            "Provide a secret name after `=`",
        ));
    }
    Ok((name.to_owned(), secret))
}

pub fn collect_bindings(
    options: &RunOptions,
) -> Result<BTreeMap<String, String>, AgentErrorEnvelope> {
    if options.command.is_empty() {
        return Err(err(
            "missing_command",
            "no command specified after `--`".to_owned(),
            "Run `axrel run --secret KEY=secret://name -- <command>`",
        ));
    }
    if options
        .command
        .first()
        .map(|c| c.trim().is_empty())
        .unwrap_or(true)
    {
        return Err(err(
            "missing_command",
            "empty command".to_owned(),
            "Provide a command",
        ));
    }
    let mut bindings = BTreeMap::new();
    // Lowest priority: ambient env entries whose value is `secret://...`.
    for (key, value) in std::env::vars() {
        if let Some(secret) = value.strip_prefix("secret://")
            && valid_env_name(&key)
        {
            bindings.insert(key, secret.to_owned());
        }
    }
    if let Some(file) = &options.env_file {
        let raw = std::fs::read_to_string(file).map_err(|e| {
            err(
                "env_file_read_failed",
                format!("{file}: {e}"),
                "Check the --env-file path and UTF-8 encoding",
            )
        })?;
        for (line_idx, line) in raw.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let Some((name, value)) = trimmed.split_once('=') else {
                return Err(err(
                    "invalid_env_file",
                    format!("{file}:{}: expected KEY=value", line_idx + 1),
                    "Use one KEY=secret://name binding per line",
                ));
            };
            let name = name.trim();
            if !valid_env_name(name) {
                return Err(err(
                    "invalid_env_name",
                    format!("{file}:{}: invalid variable name '{name}'", line_idx + 1),
                    "Use ASCII variable names",
                ));
            }
            let secret = normalize_secret_name(value.trim());
            if secret.is_empty() {
                return Err(err(
                    "invalid_env_file",
                    format!("{file}:{}: empty secret name for '{name}'", line_idx + 1),
                    "Use one KEY=secret://name binding per line",
                ));
            }
            bindings.insert(name.to_owned(), secret);
        }
    }
    for spec in &options.secrets {
        let (name, secret) = parse_binding(spec)?;
        bindings.insert(name, secret);
    }
    Ok(bindings)
}

pub async fn run(options: RunOptions, paths: &AxrelPaths) -> Result<i32, AgentErrorEnvelope> {
    let bindings = collect_bindings(&options)?;
    let mut secret_values: Vec<(String, Zeroizing<String>)> = Vec::new();
    if !bindings.is_empty() {
        let names: Vec<String> = bindings.values().cloned().collect();
        let argv0 = options.command.first().cloned().unwrap_or_default();
        let cwd = std::env::current_dir()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let payload = json!({ "names": names, "argv0": argv0, "cwd": cwd }).to_string();
        let (code, body) = uds_client::send_json(
            &paths.agent_sock(),
            "POST",
            "/v1/secrets/resolve",
            Some(payload),
        )
        .await
        .map_err(crate::uds_error_envelope)?;
        if !(200..300).contains(&code) {
            if let Ok(env) = serde_json::from_str::<AgentErrorEnvelope>(&body) {
                return Err(env);
            }
            return Err(err(
                "secret_resolve_failed",
                format!("HTTP {code}: {body}"),
                "Check the secret references",
            ));
        }
        let parsed: Value = serde_json::from_str(&body)
            .map_err(|e| err("invalid_daemon_response", e.to_string(), "Retry"))?;
        let values_obj = parsed
            .get("values")
            .and_then(Value::as_object)
            .ok_or_else(|| {
                err(
                    "invalid_daemon_response",
                    "missing values".to_owned(),
                    "Retry",
                )
            })?;
        for (env_name, secret_name) in &bindings {
            let plain = values_obj
                .get(secret_name)
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    err(
                        "secret_missing",
                        format!("daemon response omitted secret://{secret_name}"),
                        "Store the secret and retry",
                    )
                })?;
            secret_values.push((env_name.clone(), Zeroizing::new(plain.to_owned())));
        }
    }

    let patterns: Vec<Vec<u8>> = secret_values
        .iter()
        .map(|(_, v)| v.as_bytes().to_vec())
        .collect();
    if !options.no_masking {
        for (env_name, value) in &secret_values {
            if value.len() < MIN_MASKED_LENGTH {
                eprintln!(
                    "axrel run: not masking {env_name} (shorter than {MIN_MASKED_LENGTH} bytes)"
                );
            }
        }
    }

    let program = options
        .command
        .first()
        .map(String::as_str)
        .unwrap_or_default();
    let mut cmd = tokio::process::Command::new(program);
    if let Some(rest) = options.command.get(1..) {
        cmd.args(rest);
    }
    for (env_name, value) in &secret_values {
        cmd.env(env_name, value.as_str());
    }
    cmd.stdin(Stdio::inherit());
    if options.no_masking {
        cmd.stdout(Stdio::inherit()).stderr(Stdio::inherit());
        let status = child_status(cmd, program).await?;
        return Ok(exit_code_from(status));
    }
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| {
        err(
            "spawn_failed",
            format!("failed to start '{program}': {e}"),
            "Check the command path and permissions",
        )
    })?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let out_patterns = patterns.clone();
    let err_patterns = patterns;
    let stdout_task = tokio::spawn(async move {
        if let Some(stream) = stdout {
            pump_masked(stream, tokio::io::stdout(), out_patterns).await;
        }
    });
    let stderr_task = tokio::spawn(async move {
        if let Some(stream) = stderr {
            pump_masked(stream, tokio::io::stderr(), err_patterns).await;
        }
    });

    let pid = child.id();
    let status = wait_with_signals(&mut child, pid).await?;
    let _ = stdout_task.await;
    let _ = stderr_task.await;
    Ok(exit_code_from(status))
}

async fn child_status(
    mut cmd: tokio::process::Command,
    program: &str,
) -> Result<std::process::ExitStatus, AgentErrorEnvelope> {
    let mut child = cmd.spawn().map_err(|e| {
        err(
            "spawn_failed",
            format!("failed to start '{program}': {e}"),
            "Check the command path and permissions",
        )
    })?;
    let pid = child.id();
    wait_with_signals(&mut child, pid).await
}

async fn wait_with_signals(
    child: &mut tokio::process::Child,
    pid: Option<u32>,
) -> Result<std::process::ExitStatus, AgentErrorEnvelope> {
    loop {
        tokio::select! {
            status = child.wait() => {
                return status.map_err(|e| err("wait_failed", e.to_string(), "Retry the command"));
            }
            _ = tokio::signal::ctrl_c() => {
                forward_signal(pid, 2);
            }
            _ = terminate_signal() => {
                forward_signal(pid, 15);
            }
        }
    }
}

async fn terminate_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            term.recv().await;
            return;
        }
    }
    std::future::pending::<()>().await;
}

fn forward_signal(pid: Option<u32>, signal: i32) {
    #[cfg(unix)]
    if let Some(pid) = pid {
        // SAFETY: `pid` is the live direct child PID owned by `axrel run`; sending SIGINT/SIGTERM is safe.
        #[allow(unsafe_code)]
        unsafe {
            libc::kill(pid as libc::pid_t, signal);
        }
    }
    #[cfg(not(unix))]
    let _ = (pid, signal);
}

fn exit_code_from(status: std::process::ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return 128 + sig;
        }
    }
    1
}

async fn pump_masked<R, W>(mut reader: R, mut writer: W, patterns: Vec<Vec<u8>>)
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    let mut masker = StreamMasker::new(&patterns);
    let mut buf = vec![0u8; 8192];
    loop {
        match reader.read(&mut buf).await {
            Ok(0) => break,
            Ok(n) => {
                let chunk = buf.get(..n).unwrap_or(&[]);
                let out = masker.feed(chunk);
                if !out.is_empty() && writer.write_all(&out).await.is_err() {
                    break;
                }
                let _ = writer.flush().await;
            }
            Err(_) => break,
        }
    }
    let tail = masker.flush();
    if !tail.is_empty() {
        let _ = writer.write_all(&tail).await;
    }
    let _ = writer.flush().await;
}
