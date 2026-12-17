.PHONY: fmt lint test verify-fast verify deny

fmt:
	cargo fmt --all -- --check

lint:
	cargo clippy --all-targets -- -D warnings
	python3 scripts/check_specs.py
	python3 scripts/check_platform_cfg.py
	python3 scripts/check_file_sizes.py

test:
	@if cargo nextest --version >/dev/null 2>&1; then \
		cargo nextest run; \
	else \
		cargo test; \
	fi

# Target: < 30s feedback loop (excludes Tauri desktop shell).
verify-fast: fmt lint test

deny:
	@if cargo deny --version >/dev/null 2>&1; then \
		cargo deny check; \
	else \
		echo "SKIP: cargo-deny not installed locally (enforced in CI)"; \
	fi

verify: verify-fast deny

# Black-box conformance suites (not part of verify-fast; see conformance/README.md)
conformance-v2:
	uv run --project conformance pytest conformance --impl v2 -v

conformance-v1:
	@test -n "$$COFFER_V1_ROOT" || (echo "COFFER_V1_ROOT must point at a main-branch worktree" && exit 1)
	uv run --project conformance pytest conformance --impl v1 -v
