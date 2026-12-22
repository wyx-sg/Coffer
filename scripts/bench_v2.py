#!/usr/bin/env python3
"""Reproducible offline performance & resource benchmark suite for Coffer v2.

Measures against real compiled Rust binaries in an isolated temporary HOME:
  1. `coffer status --json` CLI cold-start latency (P50 / P95 ms)
  2. `coffer-proxy` local streaming SSE passthrough added latency (P50 / P95 / P99 ms)
  3. Daemon + Proxy idle resident RSS memory (KB / MB)
  4. Summary from `evals/rust_v2_eval.py` (Recall@3, P50 search latency, Token savings %)

Outputs both JSON and a Markdown summary table.
"""

from __future__ import annotations

import argparse
import http.client
import http.server
import json
import math
import os
import pathlib
import socket
import subprocess
import sys
import tempfile
import threading
import time

ROOT = pathlib.Path(__file__).resolve().parent.parent
TEST_KEY_HEX = "00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff"


def percentile(samples: list[float], pct: float) -> float:
    if not samples:
        return 0.0
    ordered = sorted(samples)
    rank = max(0, min(len(ordered) - 1, math.ceil((pct / 100.0) * len(ordered)) - 1))
    return ordered[rank]


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return int(s.getsockname()[1])


def process_rss_kb(pid: int) -> int:
    try:
        out = subprocess.check_output(
            ["ps", "-o", "rss=", "-p", str(pid)], text=True, stderr=subprocess.DEVNULL
        ).strip()
        return int(out) if out else 0
    except Exception:
        return 0


def uds_http(sock_path: pathlib.Path, method: str, path: str, body: dict | None = None) -> tuple[int, str]:
    payload = json.dumps(body).encode("utf-8") if body is not None else b""
    req = (
        f"{method} {path} HTTP/1.1\r\n"
        f"Host: localhost\r\n"
        f"Content-Type: application/json\r\n"
        f"Content-Length: {len(payload)}\r\n"
        f"Connection: close\r\n\r\n"
    ).encode("utf-8") + payload
    with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as s:
        s.settimeout(5.0)
        s.connect(str(sock_path))
        s.sendall(req)
        chunks = []
        while True:
            chunk = s.recv(65536)
            if not chunk:
                break
            chunks.append(chunk)
    raw = b"".join(chunks).decode("utf-8", errors="replace")
    head, _, rest = raw.partition("\r\n\r\n")
    status_line = head.splitlines()[0] if head else "HTTP/1.1 500"
    parts = status_line.split()
    code = int(parts[1]) if len(parts) >= 2 and parts[1].isdigit() else 500
    # Handle chunked transfer encoding if returned by hyper/axum.
    if "transfer-encoding: chunked" in head.lower():
        decoded = []
        rem = rest
        while rem:
            size_line, _, rem = rem.partition("\r\n")
            size = int(size_line.split(";")[0].strip() or "0", 16)
            if size == 0:
                break
            decoded.append(rem[:size])
            rem = rem[size + 2 :]
        rest = "".join(decoded)
    return code, rest


class _MockSseHandler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    SSE_BODY = (
        b"event: message_start\n"
        b'data: {"type":"message_start","message":{"usage":{"input_tokens":120,"cache_read_input_tokens":80}}}\n\n'
        b"event: content_block_delta\n"
        b'data: {"type":"content_block_delta","delta":{"type":"text_delta","text":"ok"}}\n\n'
        b"event: message_delta\n"
        b'data: {"type":"message_delta","usage":{"output_tokens":12}}\n\n'
        b"event: message_stop\n"
        b'data: {"type":"message_stop"}\n\n'
    )

    def do_POST(self) -> None:  # noqa: N802
        length = int(self.headers.get("Content-Length", "0"))
        if length > 0:
            _ = self.rfile.read(length)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.send_header("Content-Length", str(len(self.SSE_BODY)))
        self.end_headers()
        self.wfile.write(self.SSE_BODY)

    def log_message(self, format: str, *args: object) -> None:  # noqa: A002
        return


def resolve_binary(cli_arg: str | None) -> pathlib.Path:
    if cli_arg:
        p = pathlib.Path(cli_arg).resolve()
        if not p.is_file():
            raise SystemExit(f"binary not found: {p}")
        return p
    for candidate in (ROOT / "target" / "release" / "coffer", ROOT / "target" / "debug" / "coffer"):
        if candidate.is_file():
            return candidate
    raise SystemExit("build `coffer` and `coffer-proxy` first (`cargo build -p coffer-cli -p coffer-proxy`)")


def measure_http_latencies(host: str, port: int, path: str, headers: dict[str, str], iterations: int) -> list[float]:
    body = b'{"model":"bench-model","stream":true,"messages":[{"role":"user","content":"ping"}]}'
    conn = http.client.HTTPConnection(host, port, timeout=5.0)
    samples: list[float] = []
    try:
        for i in range(iterations + 3):
            t0 = time.perf_counter()
            conn.request("POST", path, body=body, headers=headers)
            resp = conn.getresponse()
            _ = resp.read()
            dt_ms = (time.perf_counter() - t0) * 1000.0
            if resp.status != 200:
                raise RuntimeError(f"unexpected HTTP {resp.status} on {path}")
            if i >= 3:
                samples.append(dt_ms)
    finally:
        conn.close()
    return samples


def run_eval_summary() -> dict:
    eval_script = ROOT / "evals" / "rust_v2_eval.py"
    if not eval_script.is_file():
        return {"skipped": True, "reason": "evals/rust_v2_eval.py missing"}
    proc = subprocess.run(
        [sys.executable, str(eval_script)],
        cwd=str(ROOT),
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        return {"skipped": True, "reason": proc.stderr.strip() or f"exit {proc.returncode}"}
    data = json.loads(proc.stdout)
    cost = data.get("mixed_5turn_equivalent_uncached_cost", {})
    return {
        "catalog_tools": data.get("catalog_tools"),
        "queries_evaluated": data.get("queries_evaluated"),
        "recall_at_3_pct": data.get("rust_bm25_recall_at_3_pct"),
        "search_p50_ms": data.get("cli_over_uds_p50_ms"),
        "token_savings_vs_full_pct": cost.get("cli_vs_full_savings_pct"),
        "token_savings_vs_tiering_pct": cost.get("cli_vs_tiering_savings_pct"),
    }


def render_markdown(report: dict) -> str:
    cli = report["cli_status_cold_start_ms"]
    proxy = report["proxy_streaming_passthrough_ms"]
    rss = report["idle_rss"]
    ev = report["eval_summary"]
    lines = [
        "# Coffer v2 Performance & Resource Benchmark",
        "",
        f"- Binary: `{report['binary']}` (`{report['profile']}`)",
        f"- Iterations: CLI `{cli['iterations']}`, Proxy `{proxy['iterations']}`",
        "",
        "| Metric | Value |",
        "|---|---:|",
        f"| `coffer status --json` cold start (P50 / P95) | {cli['p50_ms']:.2f} ms / {cli['p95_ms']:.2f} ms |",
        f"| `coffer-proxy` streaming overhead (P50 / P95 / P99) | +{proxy['overhead_p50_ms']:.2f} ms / +{proxy['overhead_p95_ms']:.2f} ms / +{proxy['overhead_p99_ms']:.2f} ms |",
        f"| Daemon idle RSS | {rss['daemon_kb']} KB ({rss['daemon_mb']:.2f} MB) |",
        f"| Proxy idle RSS | {rss['proxy_kb']} KB ({rss['proxy_mb']:.2f} MB) |",
        f"| Combined Daemon + Proxy idle RSS | {rss['total_kb']} KB ({rss['total_mb']:.2f} MB) |",
    ]
    if not ev.get("skipped"):
        lines.extend(
            [
                f"| Eval Recall@3 ({ev.get('catalog_tools')} tools) | {ev.get('recall_at_3_pct')}% |",
                f"| Eval Search P50 (CLI over UDS) | {ev.get('search_p50_ms')} ms |",
                f"| Eval 5-turn Token Savings (vs Full / vs Tiering) | {ev.get('token_savings_vs_full_pct')}% / {ev.get('token_savings_vs_tiering_pct')}% |",
            ]
        )
    return "\n".join(lines) + "\n"


def main() -> int:
    parser = argparse.ArgumentParser(description="Coffer v2 offline performance & resource benchmark")
    parser.add_argument("--bin", dest="binary", help="Path to coffer binary")
    parser.add_argument("--iterations", type=int, default=25, help="Measured iterations per benchmark")
    parser.add_argument("--skip-eval", action="store_true", help="Skip evals/rust_v2_eval.py")
    parser.add_argument("--json-out", help="Optional path to write JSON report")
    parser.add_argument("--md-out", help="Optional path to write Markdown table")
    args = parser.parse_args()

    coffer_bin = resolve_binary(args.binary)
    profile = "release" if "release" in coffer_bin.parts else "debug"
    mock_port = free_port()
    proxy_port = free_port()

    server = http.server.ThreadingHTTPServer(("127.0.0.1", mock_port), _MockSseHandler)
    srv_thread = threading.Thread(target=server.serve_forever, daemon=True)
    srv_thread.start()

    try:
        with tempfile.TemporaryDirectory(prefix="cf-bench-") as tmp:
            home = pathlib.Path(tmp)
            env = {
                "HOME": str(home),
                "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
                "COFFER_TEST_KEY_HEX": TEST_KEY_HEX,
                "COFFER_PROXY_PORT": str(proxy_port),
                "COFFER_HEALTH_INTERVAL_SECS": "0",
                "COFFER_WAKE_CHECK_SECS": "0",
                "NO_PROXY": "127.0.0.1,localhost",
                "no_proxy": "127.0.0.1,localhost",
            }
            daemon = subprocess.Popen(
                [str(coffer_bin), "daemon"],
                cwd=tmp,
                env=env,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            try:
                coffer_home = home / (".coffer-v2" if profile == "debug" else ".coffer")
                admin_sock = coffer_home / "run" / "admin.sock"
                legacy_sock = coffer_home / "run" / "daemon.sock"
                ready_sock = None
                for _ in range(120):
                    cand = admin_sock if admin_sock.exists() else legacy_sock
                    if cand.exists():
                        try:
                            code, _ = uds_http(cand, "GET", "/v1/status")
                            if code == 200:
                                ready_sock = cand
                                break
                        except OSError:
                            pass
                    time.sleep(0.05)
                if ready_sock is None:
                    raise RuntimeError("isolated benchmark daemon did not become ready")

                # 1. Measure idle RSS of daemon + managed coffer-proxy.
                time.sleep(0.5)
                _, status_body = uds_http(ready_sock, "GET", "/v1/status")
                status_snap = json.loads(status_body)
                proxy_info = status_snap.get("proxy") or {}
                proxy_pid = int(proxy_info.get("pid") or 0)
                daemon_rss_kb = process_rss_kb(daemon.pid)
                proxy_rss_kb = process_rss_kb(proxy_pid) if proxy_pid else 0

                # 2. Measure `coffer status --json` CLI cold-start latency.
                cli_latencies: list[float] = []
                for i in range(args.iterations + 3):
                    t0 = time.perf_counter()
                    proc = subprocess.run(
                        [str(coffer_bin), "status", "--json"],
                        cwd=tmp,
                        env=env,
                        capture_output=True,
                        text=True,
                        check=True,
                    )
                    dt_ms = (time.perf_counter() - t0) * 1000.0
                    _ = json.loads(proc.stdout)
                    if i >= 3:
                        cli_latencies.append(dt_ms)

                # 3. Configure mock provider + approve binding, then measure proxy SSE overhead.
                code, _ = uds_http(
                    ready_sock,
                    "POST",
                    "/v1/providers",
                    {
                        "name": "bench",
                        "kind": "anthropic",
                        "base_url": f"http://127.0.0.1:{mock_port}",
                        "secret": "secret://bench_key",
                        "secret_value": "sk-bench-upstream-dummy-key",
                        "enabled": True,
                        "models": ["bench-model"],
                    },
                )
                if code not in (200, 201):
                    raise RuntimeError(f"failed to upsert bench provider: HTTP {code}")
                _, apr_body = uds_http(ready_sock, "GET", "/v1/approvals")
                for item in json.loads(apr_body).get("pending", []):
                    uds_http(ready_sock, "POST", f"/v1/approvals/{item['id']}/resolve", {"approved": True})

                # Allow hot config push to reach coffer-proxy.
                token_proc = subprocess.run(
                    [str(coffer_bin), "proxy", "token", "--agent", "claude", "--json"],
                    cwd=tmp,
                    env=env,
                    capture_output=True,
                    text=True,
                    check=True,
                )
                proxy_token = json.loads(token_proc.stdout)["token"]
                time.sleep(0.25)

                direct_ms = measure_http_latencies(
                    "127.0.0.1",
                    mock_port,
                    "/v1/messages",
                    {"Content-Type": "application/json", "x-api-key": "sk-bench-upstream-dummy-key"},
                    args.iterations,
                )
                proxy_ms = measure_http_latencies(
                    "127.0.0.1",
                    proxy_port,
                    "/bench/v1/messages",
                    {"Content-Type": "application/json", "x-api-key": proxy_token},
                    args.iterations,
                )
            finally:
                daemon.terminate()
                try:
                    daemon.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    daemon.kill()
                    daemon.wait(timeout=5)
    finally:
        server.shutdown()
        server.server_close()

    eval_summary = {"skipped": True} if args.skip_eval else run_eval_summary()
    d_p50, d_p95, d_p99 = percentile(direct_ms, 50), percentile(direct_ms, 95), percentile(direct_ms, 99)
    p_p50, p_p95, p_p99 = percentile(proxy_ms, 50), percentile(proxy_ms, 95), percentile(proxy_ms, 99)
    total_kb = daemon_rss_kb + proxy_rss_kb

    report = {
        "binary": str(coffer_bin),
        "profile": profile,
        "cli_status_cold_start_ms": {
            "iterations": args.iterations,
            "p50_ms": round(percentile(cli_latencies, 50), 2),
            "p95_ms": round(percentile(cli_latencies, 95), 2),
        },
        "proxy_streaming_passthrough_ms": {
            "iterations": args.iterations,
            "direct_p50_ms": round(d_p50, 2),
            "direct_p95_ms": round(d_p95, 2),
            "direct_p99_ms": round(d_p99, 2),
            "proxy_p50_ms": round(p_p50, 2),
            "proxy_p95_ms": round(p_p95, 2),
            "proxy_p99_ms": round(p_p99, 2),
            "overhead_p50_ms": round(max(0.0, p_p50 - d_p50), 2),
            "overhead_p95_ms": round(max(0.0, p_p95 - d_p95), 2),
            "overhead_p99_ms": round(max(0.0, p_p99 - d_p99), 2),
        },
        "idle_rss": {
            "daemon_kb": daemon_rss_kb,
            "daemon_mb": round(daemon_rss_kb / 1024.0, 2),
            "proxy_kb": proxy_rss_kb,
            "proxy_mb": round(proxy_rss_kb / 1024.0, 2),
            "total_kb": total_kb,
            "total_mb": round(total_kb / 1024.0, 2),
        },
        "eval_summary": eval_summary,
    }
    md = render_markdown(report)
    if args.json_out:
        pathlib.Path(args.json_out).write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    if args.md_out:
        pathlib.Path(args.md_out).write_text(md, encoding="utf-8")
    print(json.dumps(report, indent=2))
    print("\n" + md)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
