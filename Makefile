.PHONY: fmt lint test verify-fast verify deny install-hooks

install-hooks:
	git config core.hooksPath .githooks
	@echo "Git hooks enabled (.githooks/pre-commit)"

fmt:
	cargo fmt --all -- --check

lint:
	cargo clippy --all-targets -- -D warnings
	python3 scripts/check_specs.py
	python3 scripts/check_docs.py
	python3 scripts/check_platform_cfg.py
	python3 scripts/check_file_sizes.py
	python3 scripts/check_harness_hygiene.py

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
		echo "ERROR: cargo-deny is not installed locally (install with: cargo install cargo-deny --locked)" >&2; \
		exit 1; \
	fi

verify: verify-fast deny

verify-desktop:
	cargo build -p coffer-proxy --bin coffer-proxy
	cargo build -p coffer-cli --bin coffer
	python3 scripts/check_ui_hygiene.py
	python3 scripts/check_i18n.py
	npm --prefix crates/coffer-desktop/ui run lint
	npm --prefix crates/coffer-desktop/ui run format:check
	npm --prefix crates/coffer-desktop/ui run test
	npm --prefix crates/coffer-desktop/ui run build
	cargo clippy -p coffer-desktop --all-targets -- -D warnings
	cargo test -p coffer-desktop
	cargo build -p coffer-desktop

verify-e2e:
	cargo build -p coffer-daemon -p coffer-cli --features e2e
	@if test ! -d crates/coffer-desktop/ui/node_modules; then npm --prefix crates/coffer-desktop/ui ci --prefer-offline --no-audit --no-fund; fi
	@if test ! -d crates/coffer-desktop/ui/e2e/node_modules; then npm --prefix crates/coffer-desktop/ui/e2e ci --prefer-offline --no-audit --no-fund; fi
	python3 scripts/run_desktop_e2e.py

# Black-box conformance suites (not part of verify-fast; see conformance/README.md)
conformance-v2:
	uv run --project conformance pytest conformance --impl v2 -v

conformance-v1:
	@test -n "$$COFFER_V1_ROOT" || (echo "COFFER_V1_ROOT must point at a main-branch worktree" && exit 1)
	uv run --project conformance pytest conformance --impl v1 -v
