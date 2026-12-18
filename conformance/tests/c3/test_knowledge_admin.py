"""C3: knowledge create-only, trash restore, metadata list, lint groups, global init."""

from __future__ import annotations

import json
import os
import time
from pathlib import Path

import httpx

from capabilities import requires


def _write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)


def _http(sock: Path):
    return httpx.Client(transport=httpx.HTTPTransport(uds=str(sock)), base_url="http://localhost", timeout=15.0)


@requires("kb.lint")
def test_knowledge_create_only_trash_metadata_and_lint_groups(
    driver, isolated_home: Path
) -> None:
    vault = driver.vault()
    knowledge = vault / "knowledge"
    sock = vault.parent / "run" / "daemon.sock"

    with _http(sock) as http:
        created = http.post(
            "/v1/knowledge/collections",
            json={"name": "acct", "title": "Account Notes", "allow_group_chat": False},
        )
        assert created.status_code == 200, created.text
        readme = knowledge / "acct" / "README.md"
        assert readme.exists()
        readme_text = readme.read_text()
        assert "allow_group_chat: false" in readme_text
        assert "visibility: private" in readme_text
        duplicate = http.post("/v1/knowledge/collections", json={"name": "acct"})
        assert duplicate.status_code == 409
        assert duplicate.json()["error_code"] == "knowledge_collection_exists"

        new_doc = http.post(
            "/v1/knowledge/new",
            json={
                "collection": "acct",
                "folder": "pages",
                "file_name": "login-flow",
                "title": "Login Flow",
                "type": "how-to",
            },
        )
        assert new_doc.status_code == 200, new_doc.text
        rel = new_doc.json()["path"]
        assert rel == "acct/pages/login-flow.md"
        doc_path = knowledge / rel
        original = doc_path.read_text()
        assert "title: \"Login Flow\"" in original
        assert "type: \"how-to\"" in original
        assert "verified_at:" in original
        again = http.post(
            "/v1/knowledge/new",
            json={"collection": "acct", "folder": "pages", "file_name": "login-flow", "title": "Other"},
        )
        assert again.status_code == 409
        assert again.json()["error_code"] == "knowledge_exists"
        assert doc_path.read_text() == original

        # Legacy collection listing shape was removed; /v1/knowledge is write-only.
        legacy_list = http.get("/v1/knowledge")
        assert legacy_list.status_code == 405
        # Old full-write POST now requires a conflict guard.
        guard = http.post("/v1/knowledge", json={"path": rel, "content": "overwrite\n"})
        assert guard.status_code == 400
        assert guard.json()["error_code"] == "conflict_guard_required"
        absent = http.post(
            "/v1/knowledge", json={"path": rel, "content": "overwrite\n", "if_absent": True}
        )
        assert absent.status_code == 409
        mtime = int(doc_path.stat().st_mtime)
        conflict = http.post(
            "/v1/knowledge",
            json={"path": rel, "content": "overwrite\n", "expected_mtime": mtime - 100},
        )
        assert conflict.status_code == 409
        updated = http.post(
            "/v1/knowledge",
            json={"path": rel, "content": original + "\nMore details.\n", "expected_mtime": mtime},
        )
        assert updated.status_code == 200, updated.text
        assert doc_path.read_text().endswith("More details.\n")

        # Legacy `verified:` migration is idempotent.
        legacy = knowledge / "acct" / "pages" / "legacy.md"
        _write(
            legacy,
            "---\ntitle: Legacy\naliases: [legacy-alias]\nverified: 2026-12-01\nsources: [x]\napplies_to: live\n---\n# Legacy\nBody.\n",
        )
        migrated = driver.cli("kb", "migrate-legacy", "--json")
        assert migrated.exit_code == 0, migrated.stderr
        assert migrated.json()["changed"] >= 1
        assert "verified_at: 2026-12-01" in legacy.read_text()
        second_migrate = driver.cli("kb", "migrate-legacy", "--json")
        assert second_migrate.exit_code == 0, second_migrate.stderr
        assert second_migrate.json()["changed"] == 0

        # Broken link on a known line -> finding line + prompt groups.
        broken = knowledge / "acct" / "pages" / "broken.md"
        _write(
            broken,
            "---\ntitle: Broken\nsources: [x]\napplies_to: live\nverified_at: 2026-12-01\n---\n# Broken\n\nSee [[missing-target]] and [missing](./nope.md).\n",
        )
        lint = http.post("/v1/knowledge/lint", json={"collection": "acct"})
        assert lint.status_code == 200, lint.text
        lint_data = lint.json()
        dead = [f for f in lint_data["findings"] if f["kind"] == "dead_link"]
        assert dead and all(f.get("line") == 9 for f in dead)
        groups = {g["kind"]: g for g in lint_data["groups"]}
        assert "dead_link" in groups
        assert groups["dead_link"]["count"] >= 2
        assert "coffer kb lint acct --json" in groups["dead_link"]["agent_prompt"]
        filtered = http.post("/v1/knowledge/lint", json={"collection": "acct", "path": "acct/pages/broken.md"})
        assert filtered.status_code == 200
        assert all(f["path"] == "acct/pages/broken.md" for f in filtered.json()["findings"])

        # Source metadata + attachments + docs list separation.
        _write(
            knowledge / "acct" / "sources" / "confluence-1" / "raw.md",
            "---\ntitle: Raw Import\norigin: confluence\nretrieved_at: 2026-12-01\n---\n# Raw\n",
        )
        (knowledge / "acct" / "sources" / "confluence-1" / "raw.pdf").write_bytes(b"%PDF")
        docs_resp = http.get("/v1/knowledge/docs?collection=acct&kind=docs")
        assert docs_resp.status_code == 200, docs_resp.text
        docs = docs_resp.json()["docs"]
        assert all(not d["is_source"] for d in docs)
        login = next(d for d in docs if d["path"] == rel)
        assert login["title"] == "Login Flow"
        assert login["type"] == "how-to"
        assert login["verification"] == "fresh"
        assert login["folder"] == "pages"
        assert login["malformed"] is False
        legacy_doc = next(d for d in docs if d["path"] == "acct/pages/legacy.md")
        assert legacy_doc["aliases"] == ["legacy-alias"]
        assert legacy_doc["verified_at"] == "2026-12-01"
        sources = http.get("/v1/knowledge/docs?collection=acct&kind=sources").json()["docs"]
        source = next(d for d in sources if d["path"].endswith("raw.md"))
        assert source["is_source"] is True
        assert source["origin"] == "confluence"
        assert source["retrieved_at"] == "2026-12-01"
        assert source["attachments"] == 1

        collections = http.get("/v1/knowledge/collections").json()["collections"]
        acct = next(c for c in collections if c["name"] == "acct")
        assert acct["title"] == "Account Notes"
        assert acct["doc_count"] == 3
        assert acct["source_count"] == 1
        assert acct["broken_link_count"] >= 2
        assert acct["stale_count"] == 0
        assert acct["private_for_group"] is True

        # Simulated group turn excludes the private collection and reports why.
        search = http.post(
            "/v1/knowledge/search",
            json={"query": "Login Flow", "simulate_group_turn": True, "limit": 5},
        )
        assert search.status_code == 200, search.text
        search_data = search.json()
        assert "acct" in search_data["excluded_collections"]
        assert search_data["elapsed_ms"] >= 0
        assert all(h["collection"] != "acct" for h in search_data["hits"])
        search_public = http.post(
            "/v1/knowledge/search",
            json={"query": "Login Flow", "simulate_group_turn": False, "limit": 5},
        ).json()
        assert any(h["path"] == rel for h in search_public["hits"])

        # Trash delete + restore, with `.trash/` gitignored.
        deleted = http.delete("/v1/knowledge", params={"path": rel})
        assert deleted.status_code == 200, deleted.text
        trash_id = deleted.json()["trash_id"]
        assert not doc_path.exists()
        assert ".trash/" in (vault / ".gitignore").read_text()
        missing = http.get("/v1/knowledge/doc", params={"path": rel})
        assert missing.status_code == 404
        restored = http.post("/v1/knowledge/restore", json={"trash_id": trash_id})
        assert restored.status_code == 200, restored.text
        assert restored.json()["path"] == rel
        assert doc_path.exists()
        assert "More details." in doc_path.read_text()

        # Detail metadata endpoint.
        detail = http.get("/v1/knowledge/doc", params={"path": rel})
        assert detail.status_code == 200
        detail_data = detail.json()
        assert detail_data["etag"]
        assert any(prop["key"] == "title" and prop["value"] == "Login Flow" for prop in detail_data["properties"])
        assert detail_data["mtime"] > 0

    # CLI metadata list and legacy migrate command are aligned.
    listed = driver.cli("kb", "list", "--collection", "acct", "--kind", "docs", "--json")
    assert listed.exit_code == 0, listed.stderr
    listed_docs = listed.json()["docs"]
    assert any(d["path"] == rel and d["type"] == "how-to" for d in listed_docs)
    assert all(not d["is_source"] for d in listed_docs)


@requires("agents.global_instructions")
def test_global_hosts_status_and_create_only_init(driver) -> None:
    vault = driver.vault()
    sock = vault.parent / "run" / "daemon.sock"
    with _http(sock) as http:
        status = http.get("/v1/agents/global")
        assert status.status_code == 200, status.text
        data = status.json()
        assert len(data["hosts"]) == 4
        modes = {h["id"]: h for h in data["hosts"]}
        assert modes["claude"]["mode"] == "reference"
        assert modes["codex"]["mode"] == "inline_copy"
        assert modes["antigravity"]["mode"] == "inline_copy"
        assert modes["opencode"]["mode"] == "inline_copy"
        init = http.post("/v1/agents/global/init", json={})
        assert init.status_code == 200, init.text
        assert init.json()["created"] is True
        assert (vault / "instructions" / "global.md").exists()
        init2 = http.post("/v1/agents/global/init", json={})
        assert init2.status_code == 200
        assert init2.json()["created"] is False
