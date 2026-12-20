# WORTH build targets
#
# Usage:
#   make platform      - build the root platform crates
#   make platform-test - run the root platform crate tests
#   make test          - run workspace tests

WORTH_LOG        ?= compact
WORTH_TRACE_DIR  ?=

# -- Platform crate targets (default target dir) ------------------------------

.PHONY: platform
platform:
	cargo build $(ARGS)

.PHONY: platform-test
platform-test:
	WORTH_LOG=$(WORTH_LOG) \
	WORTH_TRACE_DIR=$(WORTH_TRACE_DIR) \
	cargo test $(ARGS)

# Every suite, or SUITES=relational,bank for a rerun. See the script's header.
.PHONY: query-gate
query-gate:
	python3 scripts/ci/query_gate.py $(SUITES)

.PHONY: platform-check
platform-check:
	cargo check $(ARGS)

# -- Combined -----------------------------------------------------------------

.PHONY: test
test: platform-test

.PHONY: check
check: platform-check determinism-golden signal-runtime-guards line-caps boundary-check agent-context-check

# -- Guards -------------------------------------------------------------------

.PHONY: determinism-golden
determinism-golden:
	bash scripts/ci/check_determinism_golden.sh

.PHONY: signal-runtime-guards
signal-runtime-guards:
	bash scripts/ci/check_signal_runtime_guards.sh

.PHONY: line-caps
line-caps:
	bash scripts/ci/check_workspace_rust_line_caps.sh

.PHONY: boundary-check
boundary-check:
	cargo run --manifest-path tools/boundary-check/Cargo.toml -- --root . --config tools/boundary-check/config/road1.toml

.PHONY: agent-context-check
agent-context-check:
	cargo run --manifest-path tools/agent-context/Cargo.toml -- check --root . --config tools/boundary-check/config/road1.toml

# -- Helpers ------------------------------------------------------------------

.PHONY: clean
clean:
	cargo clean
