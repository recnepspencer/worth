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

.PHONY: platform-check
platform-check:
	cargo check $(ARGS)

# -- Combined -----------------------------------------------------------------

.PHONY: test
test: platform-test

.PHONY: check
check: platform-check line-caps

# -- Guards -------------------------------------------------------------------

.PHONY: line-caps
line-caps:
	bash scripts/ci/check_workspace_rust_line_caps.sh

# -- Helpers ------------------------------------------------------------------

.PHONY: clean
clean:
	cargo clean
