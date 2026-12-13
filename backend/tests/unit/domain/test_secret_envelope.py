"""Unit tests for the ref-bound secret ciphertext payload envelope."""

from __future__ import annotations

import pytest

from coffer.domain.secret_envelope import (
    ENVELOPE_PREFIX,
    decode_secret_payload,
    encode_secret_payload,
)
from coffer.domain.secret_errors import SecretUnreadable


def test_bound_round_trip() -> None:
    raw = encode_secret_payload("github/token", "value-123")
    assert raw.startswith(ENVELOPE_PREFIX)
    value, is_bound = decode_secret_payload(raw, "github/token")
    assert value == "value-123"
    assert is_bound is True


def test_swapped_ref_is_rejected() -> None:
    raw = encode_secret_payload("github/token", "value-123")
    with pytest.raises(SecretUnreadable):
        decode_secret_payload(raw, "weather/key")


def test_malformed_envelope_is_rejected() -> None:
    with pytest.raises(SecretUnreadable):
        decode_secret_payload(ENVELOPE_PREFIX + b"{not-json", "github/token")
    with pytest.raises(SecretUnreadable):
        decode_secret_payload(ENVELOPE_PREFIX + b'{"ref":"github/token","v":42}', "github/token")


def test_legacy_bare_payload_decodes_as_unbound() -> None:
    value, is_bound = decode_secret_payload(b"legacy-plain-value", "github/token")
    assert value == "legacy-plain-value"
    assert is_bound is False
