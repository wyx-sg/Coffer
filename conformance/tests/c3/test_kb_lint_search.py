"""C3: knowledge lint and four-signal search (CLI, HTTP, MCP, group privacy, incremental cache)."""

from __future__ import annotations

import json
import os
import subprocess
from pathlib import Path

from capabilities import requires

REPO_ROOT = Path(__file__).resolve().parents[3]


def _write(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)


@requires("kb.lint")
def test_kb_lint_rules_links_frontmatter_and_exit_codes(driver) -> None:
    knowledge = driver.vault() / "knowledge"
    # Collection with various frontmatter and link findings.
    acct = knowledge / "acct"
    _write(
        acct / "README.md",
        "---\n"
        "rules: ../shared/rules.md\n"
        "entry: ../missing-entry.md\n"
        "uploads: sources\n"
        "stale_days: 30\n"
        "visibility: private\n"
        "allow_group_chat: false\n"
        "---\n# Acct\n",
    )
    _write(knowledge / "shared" / "rules.md", "# shared rules\n")
    _write(
        acct / "pages" / "known-issue" / "auth-token-skew.md",
        "---\n"
        "title: 认证 Token 时钟偏差\n"
        "aliases: [账号恢复, account recovery, account recovery]\n"
        "sources: [wiki]\n"
        "applies_to: live\n"
        "verified_at: 2026-12-01\n"
        "---\n"
        "# Auth Token\n"
        "ERR_AUTH_001 fails at /api/v2/account/login. [[auth-svc]]\n",
    )
    _write(
        acct / "pages" / "service" / "auth-svc.md",
        "---\n"
        "title: auth-svc 服务\n"
        "verified: 2025-01-01\n"
        "aliases: [dup-alias]\n"
        "---\n"
        "# auth-svc\nauth service.\n"
        "```md\n[[ignored-wiki]] [ignored](./missing.md)\n```\n",
    )
    _write(
        acct / "pages" / "other" / "bad-frontmatter.md",
        "---\ntitle: [unclosed\n---\nbody\n",
    )
    _write(
        acct / "pages" / "other" / "broken-links.md",
        "---\n"
        "title: Broken Links\n"
        "aliases: [dup-alias]\n"
        "sources: [manual]\n"
        "applies_to: test\n"
        "verified_at: 2026-12-01\n"
        "---\n"
        "# Broken\n"
        "[[missing-wiki]] [dead](./nope.md) [outside](../../../../outside.md)\n"
        "[hidden](./.hidden/x.md) [ref]: ./also-nope.md\n",
    )
    _write(
        acct / "pages" / "other" / "no-title.md",
        "---\nsources: []\n---\nbody without heading\n",
    )
    # sources/ cache contents must be ignored by lint.
    _write(
        acct / "sources" / "raw.md",
        "---\ntitle: Raw\n---\n[[ignored-source-link]]\n",
    )
    # Duplicate stem in different dirs -> ambiguous wiki link.
    _write(
        acct / "pages" / "a" / "dup.md",
        "---\ntitle: Dup A\nverified_at: 2026-12-01\nsources: [x]\napplies_to: x\n---\n# Dup A\n",
    )
    _write(
        acct / "pages" / "b" / "dup.md",
        "---\ntitle: Dup B\nverified_at: 2026-12-01\nsources: [x]\napplies_to: x\n---\n# Dup B\n",
    )
    _write(
        acct / "pages" / "c" / "amb.md",
        "---\ntitle: Amb\nverified_at: 2026-12-01\nsources: [x]\napplies_to: x\n---\n# Amb\n[[dup]]\n",
    )
    # Collection without README -> missing_readme error.
    _write(knowledge / "noreadme" / "doc.md", "# Doc\n")

    res = driver.cli("kb", "lint", "--json")
    assert res.exit_code == 1
    data = res.json()
    assert data["collections_checked"] >= 2
    assert data["error_count"] > 0
    kinds = {f["kind"] for f in data["findings"]}
    assert {
        "missing_readme",
        "invalid_readme_declaration",
        "malformed_frontmatter",
        "dead_link",
        "ambiguous_link",
        "outside_link",
        "missing_title",
    } <= kinds
    assert "duplicate_alias" in kinds
    assert "legacy_verified_field" in kinds
    assert "stale_document" in kinds
    assert "missing_sources" in kinds
    assert "missing_applies_to" in kinds
    malformed = [f for f in data["findings"] if f["kind"] == "malformed_frontmatter"]
    assert any("bad-frontmatter.md" in (f.get("path") or "") for f in malformed)
    amb = [f for f in data["findings"] if f["kind"] == "ambiguous_link"]
    assert any(len(f.get("candidates") or []) == 2 for f in amb)
    # sources/ contents were skipped.
    assert not any("sources/raw.md" in (f.get("path") or "") for f in data["findings"])
    # Filter one clean collection.
    clean = knowledge / "clean"
    _write(clean / "README.md", "# Clean\n")
    _write(
        clean / "good.md",
        "---\ntitle: Good\nsources: [manual]\napplies_to: local\nverified_at: 2026-12-01\n---\n# Good\n",
    )
    filtered = driver.cli("kb", "lint", "clean", "--json")
    assert filtered.exit_code == 0, filtered.stderr
    assert filtered.json()["error_count"] == 0
    assert filtered.json()["collections_checked"] == 1


@requires("kb.search")
def test_kb_search_four_signals_filters_cache_and_mcp(driver, isolated_home: Path) -> None:
    knowledge = driver.vault() / "knowledge"
    acct = knowledge / "acct"
    _write(
        acct / "README.md",
        "---\nvisibility: team\nallow_group_chat: true\n---\n# Acct\n",
    )
    _write(
        acct / "pages" / "known-issue" / "auth-token-skew.md",
        "---\n"
        "title: 认证 Token 时钟偏差导致 ERR_AUTH_001\n"
        "aliases: [账号恢复, account recovery]\n"
        "sources: [wiki]\n"
        "applies_to: live\n"
        "verified_at: 2026-12-01\n"
        "---\n"
        "# Auth Token\n"
        "当节点时钟偏差超过 30s 时 auth-svc 拒绝签发并返回 ERR_AUTH_001。\n"
        "路径 /api/v2/account/login 登录失败。\n"
        "[[auth-svc]]\n",
    )
    _write(
        acct / "pages" / "service" / "auth-svc.md",
        "---\n"
        "title: auth-svc 服务说明\n"
        "verified: 2026-12-01\n"
        "sources: [wiki]\n"
        "applies_to: live\n"
        "---\n"
        "# auth-svc\n"
        "Core account-auth-svc authentication service.\n",
    )
    private_col = knowledge / "private"
    _write(
        private_col / "README.md",
        "---\nvisibility: private\nallow_group_chat: false\n---\n# Private\n",
    )
    _write(
        private_col / "secret-doc.md",
        "# Private Secret\nERR_AUTH_001 secretword private only.\n",
    )
    # Public page links to private page: excluded collections must not leak via links.
    _write(
        knowledge / "public" / "README.md",
        "# Public\n",
    )
    _write(
        knowledge / "public" / "leak.md",
        "# Leak\nERR_AUTH_001 public page links [[secret-doc]].\n",
    )

    # Identifier exact match wins.
    by_id = driver.cli("kb", "search", "ERR_AUTH_001", "--json")
    assert by_id.exit_code == 0, by_id.stderr
    data = by_id.json()
    assert data["total_candidates"] >= 3
    hit = data["hits"][0]
    assert hit["path"] == "acct/pages/known-issue/auth-token-skew.md"
    assert "identifier" in hit["matched_by"]
    for field in ("path", "collection", "title", "summary", "verified_at", "stale", "matched_by", "score", "links"):
        assert field in hit
    assert hit["verified_at"] == "2026-12-01"
    assert hit["stale"] is False
    # Backwards-compatible docs alias.
    assert by_id.json()["docs"][0]["path"] == hit["path"]
    # Link graph neighbor present.
    paths = [h["path"] for h in data["hits"]]
    assert "acct/pages/service/auth-svc.md" in paths
    graph_hit = next(h for h in data["hits"] if h["path"] == "acct/pages/service/auth-svc.md")
    assert "link_graph" in graph_hit["matched_by"]
    assert hit["links"]["out"] == ["acct/pages/service/auth-svc.md"]

    # API path identifier.
    by_path = driver.cli("kb", "search", "POST /api/v2/account/login", "--json").json()
    assert by_path["hits"][0]["path"] == "acct/pages/known-issue/auth-token-skew.md"
    # Service identifier.
    by_service = driver.cli("kb", "search", "account-auth-svc", "--json").json()
    assert by_service["hits"][0]["path"] == "acct/pages/service/auth-svc.md"
    # Chinese alias and English alias both resolve.
    for query in ("账号恢复", "account recovery"):
        res = driver.cli("kb", "search", query, "--json").json()
        assert res["hits"][0]["path"] == "acct/pages/known-issue/auth-token-skew.md"
        assert "alias" in res["hits"][0]["matched_by"]
    # Fulltext Chinese query.
    zh = driver.cli("kb", "search", "登录失败", "--json").json()
    assert zh["hits"][0]["path"] == "acct/pages/known-issue/auth-token-skew.md"
    # Legacy verified fallback on service page.
    verified_hit = next(
        h for h in driver.cli("kb", "search", "authentication service", "--json").json()["hits"]
        if h["path"] == "acct/pages/service/auth-svc.md"
    )
    assert verified_hit["verified_at"] == "2026-12-01"
    assert verified_hit["stale"] is False

    # Collection whitelist/exclude filter; excluded private docs never leak via links.
    only_public = driver.cli(
        "kb", "search", "ERR_AUTH_001", "--collection", "public", "--json"
    ).json()
    assert only_public["hits"]
    assert all(h["collection"] == "public" for h in only_public["hits"])
    assert all(
        "private" not in json.dumps(h) for h in only_public["hits"]
    )
    excluded = driver.cli(
        "kb", "search", "ERR_AUTH_001", "--exclude-collection", "private", "--json"
    ).json()
    assert all(h["collection"] != "private" for h in excluded["hits"])
    # HTTP UDS direct endpoint returns same structure.
    import httpx

    sock = driver.vault().parent / "run" / "daemon.sock"
    with httpx.Client(transport=httpx.HTTPTransport(uds=str(sock)), base_url="http://localhost") as http:
        resp = http.post("/v1/knowledge/search", json={"query": "ERR_AUTH_001", "limit": 5})
        assert resp.status_code == 200
        assert resp.json()["hits"][0]["path"] == "acct/pages/known-issue/auth-token-skew.md"
        collections = http.get("/v1/knowledge/collections")
        assert collections.status_code == 200
        by_col = {c["name"]: c for c in collections.json()["collections"]}
        assert by_col["private"]["private_for_group"] is True
        assert by_col["acct"]["private_for_group"] is False

    # Disk edit visible without daemon restart, and deleting cache rebuilds.
    _write(
        knowledge / "public" / "fresh-doc.md",
        "# Fresh\nbrandnewkeyword appears after editing.\n",
    )
    fresh = driver.cli("kb", "search", "brandnewkeyword", "--json").json()
    assert fresh["hits"][0]["path"] == "public/fresh-doc.md"
    cache = driver.vault().parent / "local" / "kb-index.db"
    assert cache.exists()
    cache.unlink()
    rebuilt = driver.cli("kb", "search", "brandnewkeyword", "--json").json()
    assert rebuilt["hits"][0]["path"] == "public/fresh-doc.md"
    assert cache.exists()

    # MCP shim coffer__kb_search meta-tool.
    env = {"HOME": str(isolated_home), "PATH": os.environ.get("PATH", "/usr/bin:/bin")}
    messages = [
        {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}},
        {
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": {"name": "coffer__kb_search", "arguments": {"query": "ERR_AUTH_001"}},
        },
    ]
    proc = subprocess.run(
        [str(REPO_ROOT / "target" / "debug" / "coffer"), "mcp-shim"],
        input="\n".join(json.dumps(m) for m in messages) + "\n",
        capture_output=True, text=True, timeout=20, env=env, check=False,
    )
    assert proc.returncode == 0, proc.stderr
    lines = [json.loads(l) for l in proc.stdout.splitlines() if l.strip()]
    tool_result = next(l for l in lines if l.get("id") == 2)
    content = tool_result["result"]["content"][0]["text"]
    payload = json.loads(content)
    output = payload["output"]
    assert output["hits"][0]["path"] == "acct/pages/known-issue/auth-token-skew.md"
    # list tools definitions include coffer__kb_search with collections schema.
    tools = subprocess.run(
        [str(REPO_ROOT / "target" / "debug" / "coffer"), "mcp-shim"],
        input=json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/list"}) + "\n",
        capture_output=True, text=True, timeout=20, env=env, check=False,
    )
    names = {t["name"] for t in json.loads(tools.stdout.splitlines()[0])["result"]["tools"]}
    assert {"coffer__search_tools", "coffer__call_tool", "coffer__kb_search"} <= names
