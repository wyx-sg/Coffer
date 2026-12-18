"""The experimental-feature registry: its one key, and what it owns."""

from __future__ import annotations

import pytest

from coffer.domain.features import (
    EXPERIMENTAL_FEATURES,
    GRADUATED_FEATURES,
    RETIRED_FEATURES,
    ExperimentalFeature,
    FeatureDisabled,
    FeaturePinned,
    FeatureUnknown,
    feature_for_kind,
    feature_for_path,
    feature_keys,
    get_feature,
)
from tests.support.features import FAKE_FEATURE, replace_registry


@pytest.mark.acceptance(
    spec="experimental-features",
    scenario="the registry names the one experimental feature",
)
def test_the_registry_names_the_one_experimental_feature() -> None:
    assert feature_keys() == ("knowledge",)
    assert feature_for_kind("knowledge") == "knowledge"
    assert feature_for_kind("scheduled_task") is None
    # Everything else is always there: channels, conversations, and the
    # graduated sync and models features (the ``provider`` kind) included.
    for kind in ("agent", "skill", "mcp_server", "secret", "channel", "provider"):
        assert feature_for_kind(kind) is None
    assert feature_for_path("/api/v1/chat/conversations") is None
    assert feature_for_path("/api/v1/channels/abc") is None
    assert feature_for_path("/api/v1/knowledge/collections") == "knowledge"
    # The memory and scheduled_tasks features were retired with their routes.
    assert feature_for_path("/api/v1/memory/partitions") is None
    assert feature_for_path("/api/v1/scheduled-tasks/t-1/runs") is None
    # Always-on routes, the routes the agent pages and the internal engine use,
    # and the graduated sync and models routes.
    for path in (
        "/api/v1/sync/status",
        "/api/v1/providers/price-list",
        "/api/v1/models/list-models",
        "/api/v1/proxy/status",
        "/api/v1/usage/summary",
        "/api/v1/agents",
        "/api/v1/agent-providers",
        "/api/v1/internal-engine-config",
        "/api/v1/vault/status",
        "/api/v1/skills",
        "/api/v1/secrets",
    ):
        assert feature_for_path(path) is None
    assert {f.key for f in EXPERIMENTAL_FEATURES} == set(feature_keys())
    for gone in ("sync", "models", "scheduled_tasks", "memory"):
        with pytest.raises(FeatureUnknown):
            get_feature(gone)
    assert {g.key for g in GRADUATED_FEATURES} >= {"sync", "models"}
    assert {r.key for r in RETIRED_FEATURES} >= {"memory", "scheduled_tasks"}


def test_a_registered_feature_is_found_by_key_kind_and_path(
    monkeypatch: pytest.MonkeyPatch,
) -> None:
    (feature,) = replace_registry(
        monkeypatch,
        ExperimentalFeature(
            key=FAKE_FEATURE,
            route_prefixes=("/api/v1/fake", "/api/v1/other"),
            kinds=("fake_kind",),
        ),
    )
    assert feature_keys() == (FAKE_FEATURE,)
    assert get_feature(FAKE_FEATURE) is feature
    assert feature_for_kind("fake_kind") == FAKE_FEATURE
    assert feature_for_kind("skill") is None
    assert feature_for_path("/api/v1/fake") == FAKE_FEATURE
    assert feature_for_path("/api/v1/other/{uid}") == FAKE_FEATURE
    # A prefix is a path segment, not a string prefix.
    assert feature_for_path("/api/v1/fakery") is None


def test_features_are_listed_in_registry_order(monkeypatch: pytest.MonkeyPatch) -> None:
    replace_registry(
        monkeypatch,
        ExperimentalFeature(key="b_feature", route_prefixes=()),
        ExperimentalFeature(key="a_feature", route_prefixes=()),
    )
    assert feature_keys() == ("b_feature", "a_feature")


def test_an_unregistered_key_is_refused() -> None:
    with pytest.raises(FeatureUnknown) as exc:
        get_feature("workflow")
    assert exc.value.code == "FEATURE_UNKNOWN"
    assert exc.value.feature == "workflow"


def test_the_disabled_error_names_the_setting_that_switches_it_on() -> None:
    err = FeatureDisabled(FAKE_FEATURE)
    assert err.code == "FEATURE_DISABLED"
    assert err.feature == FAKE_FEATURE
    assert "Settings › Features" in str(err)  # noqa: RUF001


def test_the_pinned_error_names_its_key() -> None:
    err = FeaturePinned(FAKE_FEATURE)
    assert err.code == "FEATURE_PINNED"
    assert err.feature == FAKE_FEATURE


@pytest.mark.acceptance(
    spec="experimental-features",
    scenario="the lifecycle tables never name a live feature",
)
def test_the_lifecycle_tables_never_name_a_live_feature() -> None:
    gone = [g.key for g in GRADUATED_FEATURES] + [r.key for r in RETIRED_FEATURES]
    assert not set(gone) & set(feature_keys())
    assert len(gone) == len(set(gone))
