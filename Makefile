# Variables
BINARY_NAME=lnk
INSTALL_DIR=/usr/local/bin
RUST_TARGET_DIR=$(or $(CARGO_TARGET_DIR),target)/release
CARGO_ZIGBUILD_VERSION=0.22.3

# Colors for pretty output
RED=\033[0;31m
GREEN=\033[0;32m
YELLOW=\033[0;33m
BLUE=\033[0;34m
NC=\033[0m # No Color

.PHONY: help build test test-v clean install uninstall fmt lint run dev check rust-fmt rust-lint rust-test rust-build rust-check release-deps-check release goreleaser-check goreleaser-snapshot deps

## help: Show this help message
help:
	@echo "$(BLUE)Lnk CLI - Available targets:$(NC)"
	@echo ""
	@echo "$(GREEN)Development:$(NC)"
	@echo "  build       Build the Rust binary"
	@echo "  test        Run Rust tests"
	@echo "  test-v      Run Rust tests with verbose output"
	@echo "  run         Run the application"
	@echo "  dev         Development mode with file watching"
	@echo ""
	@echo "$(GREEN)Code Quality:$(NC)"
	@echo "  fmt         Check Rust formatting"
	@echo "  lint        Run Rust clippy"
	@echo "  check       Run all Rust quality checks"
	@echo ""
	@echo "$(GREEN)Installation:$(NC)"
	@echo "  install     Install binary to $(INSTALL_DIR)"
	@echo "  uninstall   Remove binary from $(INSTALL_DIR)"
	@echo ""
	@echo "$(GREEN)Release:$(NC)"
	@echo "  goreleaser-check    Validate .goreleaser.yml config"
	@echo "  goreleaser-snapshot Build snapshot release with GoReleaser"
	@echo "  release             Build snapshot release artifacts"
	@echo ""
	@echo "$(GREEN)Utilities:$(NC)"
	@echo "  clean       Clean build artifacts"
	@echo "  deps        Install cargo-zigbuild and print required release tools"

## build: Build the Rust release binary
build: rust-build

## test: Run Rust tests
test: rust-test

## test-v: Run Rust tests with verbose output
test-v:
	@echo "$(BLUE)Running Rust tests (verbose)...$(NC)"
	@cargo test -- --nocapture

## run: Run the application
run:
	@cargo run --

## dev: Development mode with file watching (requires entr)
dev:
	@echo "$(YELLOW)Development mode - watching for changes...$(NC)"
	@echo "$(YELLOW)Install 'entr' if not available: brew install entr$(NC)"
	@find src tests Cargo.toml -type f | entr -r cargo run --

## fmt: Check Rust formatting
fmt: rust-fmt

## lint: Run Rust clippy
lint: rust-lint

## check: Run all Rust quality checks
check: rust-check

## rust-fmt: Check Rust formatting
rust-fmt:
	@echo "$(BLUE)Checking Rust formatting...$(NC)"
	@cargo fmt --all -- --check
	@echo "$(GREEN)✓ Rust formatting clean$(NC)"

## rust-lint: Run Rust clippy
rust-lint:
	@echo "$(BLUE)Running Rust clippy...$(NC)"
	@cargo clippy --all-targets --all-features -- -D warnings
	@echo "$(GREEN)✓ Rust linting complete$(NC)"

## rust-test: Run Rust tests
rust-test:
	@echo "$(BLUE)Running Rust tests...$(NC)"
	@cargo test
	@echo "$(GREEN)✓ Rust tests passed$(NC)"

## rust-build: Build Rust release binary
rust-build:
	@echo "$(BLUE)Building Rust release binary...$(NC)"
	@LNK_VERSION="$${LNK_VERSION:-$$(git describe --tags --always --dirty 2>/dev/null || echo 0.10.0)}" cargo build --release
	@echo "$(GREEN)✓ Rust release build complete: $(RUST_TARGET_DIR)/$(BINARY_NAME)$(NC)"

## rust-check: Run all Rust checks
rust-check: rust-fmt rust-lint rust-test rust-build
	@echo "$(GREEN)✓ All Rust checks passed$(NC)"

## install: Install binary to /usr/local/bin
install: build
	@echo "$(BLUE)Installing $(BINARY_NAME) to $(INSTALL_DIR)...$(NC)"
	@sudo cp "$(RUST_TARGET_DIR)/$(BINARY_NAME)" "$(INSTALL_DIR)/"
	@echo "$(GREEN)✓ $(BINARY_NAME) installed$(NC)"

## uninstall: Remove binary from /usr/local/bin
uninstall:
	@echo "$(BLUE)Uninstalling $(BINARY_NAME)...$(NC)"
	@sudo rm -f "$(INSTALL_DIR)/$(BINARY_NAME)"
	@echo "$(GREEN)✓ $(BINARY_NAME) uninstalled$(NC)"

## clean: Clean build artifacts
clean:
	@echo "$(BLUE)Cleaning...$(NC)"
	@cargo clean
	@rm -rf dist/
	@echo "$(GREEN)✓ Clean complete$(NC)"

## deps: Install cargo-zigbuild and print required release tools
deps:
	@echo "$(BLUE)Installing cargo-zigbuild...$(NC)"
	@cargo install --locked cargo-zigbuild --version $(CARGO_ZIGBUILD_VERSION)
	@command -v zig >/dev/null 2>&1 || echo "$(YELLOW)⚠ install Zig before release snapshots$(NC)"
	@command -v goreleaser >/dev/null 2>&1 || echo "$(YELLOW)⚠ install GoReleaser before release snapshots$(NC)"
	@echo "$(GREEN)✓ Rust release dependency check complete$(NC)"

## release-deps-check: Check release tool availability
release-deps-check:
	@command -v goreleaser >/dev/null 2>&1 || { echo "$(RED)GoReleaser is required. Install it first.$(NC)"; exit 1; }
	@command -v zig >/dev/null 2>&1 || { echo "$(RED)Zig is required for cargo-zigbuild cross builds.$(NC)"; exit 1; }
	@command -v cargo-zigbuild >/dev/null 2>&1 || { echo "$(RED)cargo-zigbuild is required. Run: make deps$(NC)"; exit 1; }

## goreleaser-check: Validate GoReleaser configuration
goreleaser-check:
	@echo "$(BLUE)Validating GoReleaser configuration...$(NC)"
	@goreleaser check; status=$$?; \
	if [ $$status -eq 2 ]; then \
		echo "$(YELLOW)⚠ GoReleaser configuration is valid, but uses deprecated options$(NC)"; \
	elif [ $$status -ne 0 ]; then \
		echo "$(RED)GoReleaser configuration is invalid$(NC)"; exit $$status; \
	else \
		echo "$(GREEN)✓ GoReleaser configuration is valid$(NC)"; \
	fi

## goreleaser-snapshot: Build snapshot release with GoReleaser
goreleaser-snapshot: release-deps-check goreleaser-check
	@echo "$(BLUE)Building snapshot release with GoReleaser...$(NC)"
	@goreleaser release --snapshot --clean
	@echo "$(GREEN)✓ Snapshot release built in dist/$(NC)"

## release: Build snapshot release artifacts
release: goreleaser-snapshot

# Default target
all: check build
