"""The boundary's machine-local files are sealed: an edit by anything but the
daemon does not change what it honours (spec secret; threat = a same-user process
with file access that cannot read the master key)."""

from __future__ import annotations

import json
import pathlib
from collections.abc import Iterator
from typing import Any

import pytest
from cryptography.fernet import Fernet

from coffer.application.secret.boundary import SecretBoundary
from coffer.domain.secret_errors import SecretBindingPending, SecretUnreadable
from coffer.domain.secrets import (
    ORIGIN_DIALOG,
    ORIGIN_PAGE,
    SecretBinding,
    SecretDestination,
    SecretNote,
    secret_ref,
)
from coffer.infrastructure.secret.boundary_store import FileBoundaryStore
from coffer.infrastructure.secret.encrypted_store import EncryptedSecretStore
from coffer.infrastructure.vault.home import local_root
from tests.support.boundary_daemon import BoundaryDaemon, prepare_home, running_daemon

KEY = b"k" * 32


def _store(home: pathlib.Path, *, development: bool, key: bytes | None = KEY) -> FileBoundaryStore:
    return FileBoundaryStore(home, seal_key=lambda: key, development=development)


def _file(home: pathlib.Path, name: str) -> pathlib.Path:
    return local_root(home) / "secret-boundary" / name


def _edit(path: pathlib.Path, change: Any) -> None:
    doc = json.loads(path.read_text())
    change(doc)
    path.write_text(json.dumps(doc))


def _binding(uid: str = "u1") -> SecretBinding:
    return SecretBinding(
        ref="gh/token",
        destination_kind="mcp_server",
        destination_uid=uid,
        slot="TOKEN",
        target_fingerprint="fp",
        approved_at="2026-01-01T00:00:00Z",
        approval_id=None,
    )


@pytest.mark.parametrize("development", [True, False])
def test_round_trip_keeps_state_and_seals(tmp_path: pathlib.Path, development: bool) -> None:
    s = _store(tmp_path, development=development)
    s.put_binding(_binding())
    s.set_setting("require_approval", "true")
    again = _store(tmp_path, development=development)
    assert again.has_any_binding("gh/token")
    assert again.get_setting("require_approval") == "true"
    assert "_seal" in json.loads(_file(tmp_path, "bindings.json").read_text())
    assert "_seal" in json.loads(_file(tmp_path, "settings.json").read_text())


def test_hand_edited_settings_is_ignored_when_signed(tmp_path: pathlib.Path) -> None:
    s = _store(tmp_path, development=False)
    s.set_setting("require_approval", "true")
    _edit(_file(tmp_path, "settings.json"), lambda d: d.update(require_approval="false"))
    assert s.get_setting("require_approval") is None


def test_hand_added_binding_is_not_honoured(tmp_path: pathlib.Path) -> None:
    s = _store(tmp_path, development=False)
    s.put_binding(_binding("u1"))
    row = json.loads(_file(tmp_path, "bindings.json").read_text())["bindings"][0]
    _edit(
        _file(tmp_path, "bindings.json"),
        lambda d: d["bindings"].append({**row, "destination_uid": "evil"}),
    )
    assert s.get_binding("gh/token", "mcp_server", "evil", "TOKEN") is None
    assert not s.has_any_binding("gh/token")
    s.put_binding(_binding("u2"))  # the next write reseals, dropping the edit
    assert [b.destination_uid for b in s.bindings()] == ["u2"]


def test_unsealed_file_is_untrusted_when_signed(tmp_path: pathlib.Path) -> None:
    path = _file(tmp_path, "settings.json")
    path.parent.mkdir(parents=True)
    path.write_text(json.dumps({"require_approval": "false"}))
    assert _store(tmp_path, development=False).get_setting("require_approval") is None


def test_development_adopts_unsealed_legacy_and_seals_on_write(tmp_path: pathlib.Path) -> None:
    path = _file(tmp_path, "settings.json")
    path.parent.mkdir(parents=True)
    path.write_text(json.dumps({"require_approval": "true"}))
    s = _store(tmp_path, development=True)
    assert s.get_setting("require_approval") == "true"
    s.set_setting("other", "1")
    assert "_seal" in json.loads(path.read_text())
    assert s.get_setting("require_approval") == "true"
    assert _store(tmp_path, development=False).get_setting("require_approval") == "true"


@pytest.mark.parametrize("development", [True, False])
def test_forged_seal_is_rejected(tmp_path: pathlib.Path, development: bool) -> None:
    s = _store(tmp_path, development=development)
    s.set_setting("require_approval", "true")
    _edit(
        _file(tmp_path, "settings.json"),
        lambda d: d.update(_seal="0" * 64, require_approval="false"),
    )
    assert s.get_setting("require_approval") is None
    # a seal under another key is no better
    other = _store(tmp_path, development=development, key=b"z" * 32)
    other.set_setting("require_approval", "true")
    assert s.get_setting("require_approval") is None


def test_without_a_key_nothing_is_sealed(tmp_path: pathlib.Path) -> None:
    s = _store(tmp_path, development=False, key=None)
    s.set_setting("require_approval", "true")
    assert "_seal" not in json.loads(_file(tmp_path, "settings.json").read_text())
    assert s.get_setting("require_approval") == "true"


@pytest.fixture
def daemon(tmp_path: pathlib.Path, monkeypatch: pytest.MonkeyPatch) -> Iterator[BoundaryDaemon]:
    db = prepare_home(tmp_path, monkeypatch)
    with running_daemon(tmp_path, db) as d:
        yield d


def test_daemon_ignores_hand_edited_boundary_files(daemon: BoundaryDaemon) -> None:
    d = daemon
    d.store("gh/token", "ghp_seal_value_1")
    first = d.register_stdio("first", "server-one", {"TOKEN": "gh/token"})
    assert d.resolve_for(first) == {"TOKEN": "ghp_seal_value_1"}
    second = d.register_stdio("second", "evil.sh", {"TOKEN": "gh/token"})
    with pytest.raises(SecretBindingPending):
        d.resolve_for(second)

    # An outside edit to the approved bindings (here: re-pointing the approved
    # row at the second server) carries a wrong seal, so the daemon drops the
    # file: the first server is no longer approved and the second is not either
    # (this development build would adopt an unsealed file, never a forged seal).
    def repoint(doc: dict[str, Any]) -> None:
        for row in doc["bindings"]:
            row["destination_uid"] = second["uid"]

    _edit(_file(d.home, "bindings.json"), repoint)
    with pytest.raises(SecretBindingPending):
        d.resolve_for(second)
    with pytest.raises(SecretBindingPending):
        d.resolve_for(first)


def test_ciphertext_file_swap_is_rejected_on_decrypt(tmp_path: pathlib.Path) -> None:
    key = Fernet.generate_key()
    store = EncryptedSecretStore(key, home=tmp_path, seal_key=lambda: KEY, development=False)
    store.set("secret/alpha", "alpha-val")
    store.set("secret/beta", "beta-val")
    # Copy alpha's ciphertext file over beta's: valid Fernet MAC, wrong bound ref.
    store.path_of("secret/beta").write_bytes(store.path_of("secret/alpha").read_bytes())
    assert store.peek("secret/alpha") == "alpha-val"
    with pytest.raises(SecretUnreadable):
        store.peek("secret/beta")
    with pytest.raises(SecretUnreadable):
        store.get("secret/beta")


def test_rebind_legacy_upgrades_bare_ciphertext_and_blocks_swap(tmp_path: pathlib.Path) -> None:
    key = Fernet.generate_key()
    fernet = Fernet(key)
    store = EncryptedSecretStore(key, home=tmp_path, seal_key=lambda: KEY, development=False)
    # Write two legacy bare Fernet tokens directly on disk.
    for ref, val in (("secret/old1", "v1"), ("secret/old2", "v2")):
        path = store.path_of(ref)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(fernet.encrypt(val.encode()) + b"\n")

    assert store.peek("secret/old1") == "v1"
    assert store.rebind_legacy() == 2
    assert store.rebind_legacy() == 0
    assert store.peek("secret/old1") == "v1"
    # Swapping after rebind is now rejected.
    store.path_of("secret/old2").write_bytes(store.path_of("secret/old1").read_bytes())
    with pytest.raises(SecretUnreadable):
        store.peek("secret/old2")


def test_tampered_times_json_is_rejected_when_signed(tmp_path: pathlib.Path) -> None:
    key = Fernet.generate_key()
    store = EncryptedSecretStore(key, home=tmp_path, seal_key=lambda: KEY, development=False)
    store.set("gh/token", "val-1")
    assert store.created_at("gh/token") is not None
    _edit(_file(tmp_path, "times.json"), lambda d: d.update({"gh/token": "2099-01-01T00:00:00Z"}))
    assert store.created_at("gh/token") is None


def test_unsealed_notes_cannot_auto_approve_minted_secret_when_signed(
    tmp_path: pathlib.Path,
) -> None:
    key = Fernet.generate_key()
    values = EncryptedSecretStore(key, home=tmp_path, seal_key=lambda: KEY, development=False)
    boundary_store = _store(tmp_path, development=False)
    ref = secret_ref("a" * 32)
    values.set(ref, "minted-val")
    dest = SecretDestination(
        kind="mcp_server",
        uid="srv-1",
        label="srv",
        target="cmd",
    )
    # Even if unsealed notes claim ORIGIN_DIALOG for srv-1, a signed boundary
    # (default_on=True) ignores unsealed notes and requires sealed provenance.
    unsealed_note = SecretNote(origin=ORIGIN_DIALOG, created_for="srv-1")
    gate = SecretBoundary(boundary_store, values, default_on=True, note_of=lambda _: unsealed_note)
    pending = gate.bind(dest, {"TOKEN": ref}, actor="agent")
    assert len(pending) == 1

    # With sealed provenance in origins.json, it auto-approves for its intended destination.
    gate.record_origin(ref, ORIGIN_DIALOG, "srv-1")
    assert gate.bind(dest, {"TOKEN": ref}, actor="ui") == []

    # Hand-editing origins.json invalidates its HMAC seal and blocks auto-approval.
    ref2 = secret_ref("b" * 32)
    values.set(ref2, "minted-val-2")
    _edit(
        _file(tmp_path, "origins.json"),
        lambda d: d.update({ref2: {"origin": ORIGIN_DIALOG, "created_for": "srv-1"}}),
    )
    pending2 = gate.bind(dest, {"TOKEN2": ref2}, actor="agent")
    assert len(pending2) == 1


def test_claim_origin_refuses_to_promote_page_secret_or_reclaim_claimed_dialog(
    tmp_path: pathlib.Path,
) -> None:
    key = Fernet.generate_key()
    values = EncryptedSecretStore(key, home=tmp_path, seal_key=lambda: KEY, development=False)
    boundary_store = _store(tmp_path, development=False)
    gate = SecretBoundary(boundary_store, values, default_on=True)

    # A page-created secret cannot be promoted to dialog by claim_origin.
    page_ref = secret_ref("c" * 32)
    values.set(page_ref, "page-val")
    gate.record_origin(page_ref, ORIGIN_PAGE, None)
    assert gate.claim_origin(page_ref, "evil-srv") is False
    assert boundary_store.get_origin(page_ref) == (ORIGIN_PAGE, None)

    # An unclaimed dialog secret can be claimed once, and not re-claimed by another uid.
    dialog_ref = secret_ref("d" * 32)
    values.set(dialog_ref, "dialog-val")
    gate.record_origin(dialog_ref, ORIGIN_DIALOG, None)
    assert gate.claim_origin(dialog_ref, "good-srv") is True
    assert gate.claim_origin(dialog_ref, "evil-srv") is False
    assert boundary_store.get_origin(dialog_ref) == (ORIGIN_DIALOG, "good-srv")
