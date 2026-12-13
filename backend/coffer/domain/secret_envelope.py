"""Ref-bound plaintext envelope for Fernet-encrypted secrets.

Fernet authenticates that a ciphertext was produced by the master key, but not
which secret ref it belongs to. Binding ``ref`` inside the authenticated
plaintext prevents a same-user process with filesystem access from copying one
secret's ``.enc`` file over another ref that is already approved for an
attacker-chosen destination.

Legacy bare-value ciphertexts written before this envelope are decoded as
unbound so startup can re-encrypt them once in place.
"""

from __future__ import annotations

import json

from coffer.domain.secret_errors import SecretUnreadable

#: NUL-prefixed header distinguishing bound envelopes from legacy bare values.
ENVELOPE_PREFIX = b"\x00coffer-secret-v1\n"


def encode_secret_payload(ref: str, value: str) -> bytes:
    """Serialize ``(ref, value)`` into a bound envelope for Fernet encryption."""
    body = json.dumps({"ref": ref, "v": value}, separators=(",", ":"), ensure_ascii=False)
    return ENVELOPE_PREFIX + body.encode("utf-8")


def decode_secret_payload(raw: bytes, expected_ref: str) -> tuple[str, bool]:
    """Decode a decrypted secret payload and verify its bound ``ref``.

    Returns ``(value, is_bound)``. Raises :class:`SecretUnreadable` if a bound
    envelope is malformed or names a different ref (a swapped ``.enc`` file).
    """
    if raw.startswith(ENVELOPE_PREFIX):
        try:
            payload = json.loads(raw[len(ENVELOPE_PREFIX) :].decode("utf-8"))
        except (UnicodeDecodeError, ValueError) as exc:
            raise SecretUnreadable(expected_ref) from exc
        if (
            not isinstance(payload, dict)
            or payload.get("ref") != expected_ref
            or not isinstance(payload.get("v"), str)
        ):
            raise SecretUnreadable(expected_ref)
        return payload["v"], True
    try:
        return raw.decode("utf-8"), False
    except UnicodeDecodeError as exc:
        raise SecretUnreadable(expected_ref) from exc


__all__ = ["ENVELOPE_PREFIX", "decode_secret_payload", "encode_secret_payload"]
