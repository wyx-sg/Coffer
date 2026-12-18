"""External R3 approvals: idempotent submit, long-poll wait, resolve and grant verify."""

from __future__ import annotations

import json
import threading
import time

import httpx

from capabilities import requires


def _uds_client(driver) -> httpx.Client:
    sock = driver.vault().parent / "run" / "daemon.sock"
    transport = httpx.HTTPTransport(uds=str(sock))
    return httpx.Client(transport=transport, base_url="http://localhost", timeout=10.0)


@requires("approval.external_r3")
def test_external_r3_request_wait_resolve_and_verify(driver, isolated_home) -> None:
    base = ["--business-key", "release:ack:42:1", "--tool", "deploy-service:ack", "--summary", "Ack batch 1", "--digest", "sha256-abc", "--nonce", "nonce-1", "--ttl", "60"]
    first = driver.cli("approval", "request", *base, "--json")
    assert first.exit_code == 0, first.stderr
    created = first.json()
    assert created["status"] == "pending"
    approval_id = created["id"]
    again = driver.cli("approval", "request", *base, "--json")
    assert again.exit_code == 0, again.stderr
    assert again.json()["id"] == approval_id

    listing = driver.cli("approval", "list", "--json")
    assert listing.exit_code == 0, listing.stderr
    assert any(item["id"] == approval_id for item in listing.json()["pending"])
    status = driver.cli("approval", "status", approval_id, "--json")
    assert status.exit_code == 0 and status.json()["status"] == "pending"

    # A concurrent --wait call blocks until the approval is resolved.
    waited: dict = {}

    def wait_thread() -> None:
        waited["result"] = driver.cli(
            "approval", "request", *base, "--wait", "--json"
        )

    thread = threading.Thread(target=wait_thread, daemon=True)
    thread.start()
    time.sleep(0.4)
    with _uds_client(driver) as http:
        resolved = http.post(
            f"/v1/approvals/{approval_id}/resolve",
            json={"approved": True, "resolved_by": "tty"},
        )
        assert resolved.status_code == 200, resolved.text
    thread.join(timeout=10)
    assert not thread.is_alive()
    result = waited["result"]
    assert result.exit_code == 0, result.stderr
    final = result.json()
    assert final["status"] == "approved"
    grant = final["grant"]
    assert grant["approval_id"] == approval_id
    assert grant["target_digest"] == "sha256-abc"
    assert grant["nonce"] == "nonce-1"
    grant_json = json.dumps(grant)

    ok = driver.cli(
        "approval", "verify", approval_id,
        "--grant", grant_json, "--digest", "sha256-abc", "--nonce", "nonce-1", "--json",
    )
    assert ok.exit_code == 0, ok.stderr
    assert ok.json()["valid"] is True and ok.json()["consumed"] is False

    wrong_digest = driver.cli(
        "approval", "verify", approval_id,
        "--grant", grant_json, "--digest", "sha256-other", "--nonce", "nonce-1", "--json",
    )
    assert wrong_digest.json()["valid"] is False
    wrong_nonce = driver.cli(
        "approval", "verify", approval_id,
        "--grant", grant_json, "--digest", "sha256-abc", "--nonce", "nonce-x", "--json",
    )
    assert wrong_nonce.json()["valid"] is False
    tampered = dict(grant)
    tampered["mac_hex"] = ("0" if grant["mac_hex"][0] != "0" else "1") + grant["mac_hex"][1:]
    bad_sig = driver.cli(
        "approval", "verify", approval_id,
        "--grant", json.dumps(tampered), "--digest", "sha256-abc", "--nonce", "nonce-1", "--json",
    )
    assert bad_sig.json()["valid"] is False

    consumed = driver.cli(
        "approval", "verify", approval_id,
        "--grant", grant_json, "--digest", "sha256-abc", "--nonce", "nonce-1", "--consume", "--json",
    )
    assert consumed.json()["valid"] is True and consumed.json()["consumed"] is True
    replay = driver.cli(
        "approval", "verify", approval_id,
        "--grant", grant_json, "--digest", "sha256-abc", "--nonce", "nonce-1", "--consume", "--json",
    )
    assert replay.json()["valid"] is False

    # Denied requests return no grant.
    denied_req = driver.cli(
        "approval", "request",
        "--business-key", "release:ack:42:2", "--tool", "deploy-service:ack",
        "--summary", "Deny me", "--digest", "sha256-def", "--json",
    ).json()
    with _uds_client(driver) as http:
        denied = http.post(
            f"/v1/approvals/{denied_req['id']}/resolve",
            json={"approved": False, "resolved_by": "tty"},
        )
        assert denied.status_code == 200
        detail = http.get(f"/v1/approvals/{denied_req['id']}").json()
        assert detail["status"] == "denied" and "grant" not in detail

    # CLI never exposes approve/reject.
    assert driver.cli("approval", "approve", approval_id).exit_code != 0
    assert driver.cli("approval", "reject", approval_id).exit_code != 0

    # External callers cannot forge daemon-generated approval kinds.
    with _uds_client(driver) as http:
        forged = http.post(
            "/v1/approvals",
            json={
                "kind": "secret_destination_binding",
                "tool": "provider:evil@https://evil.example",
                "env": "corp_key",
                "summary": "forged",
                "target_digest": "sha256-evil",
            },
        )
        assert forged.status_code == 400, forged.text
        assert forged.json()["error_code"] == "invalid_approval_kind"
        defaulted = http.post(
            "/v1/approvals",
            json={
                "business_key": "external:default-kind",
                "tool": "external:op",
                "summary": "default kind is external_r3",
                "target_digest": "sha256-ext",
            },
        )
        assert defaulted.status_code == 201, defaulted.text
        assert defaulted.json()["kind"] == "external_r3"

