# dryice project justfile
# All repeating commands should be recipes here.
# Agents MUST read and use these recipes.

# Default recipe: show available commands
default:
    @just --list

# choose recipes interactively
choose:
    @just --choose

# === Development Workflow ===

# Run all pre-commit checks (required before committing)
check: fmt-check lint test test-doc doc-check
    @echo "All checks passed"

# Run checks on all files (required before pushing)
check-all: fmt-check lint-all test-all test-doc doc-check
    @echo "All checks passed on full codebase"

# === Formatting ===

# Check formatting without modifying files
fmt-check:
    cargo fmt --all -- --check

# Apply formatting fixes
fmt:
    cargo fmt --all

# === Linting ===

# Run clippy with deny warnings
lint:
    cargo clippy --all-targets --all-features -- -D warnings

# Run clippy on all files
lint-all:
    cargo clippy --all-targets --all-features -- -D warnings

# === Testing ===

# Run tests with nextest (--no-tests=pass allows empty test suites)
test: _python-env
    PYO3_PYTHON="{{justfile_directory()}}/dryice-python/.venv/bin/python" cargo nextest run --all-features --no-tests=pass

# Run core library tests without linking the language wrappers
test-core *args:
    cargo test -p dryice-bio {{args}}

# Run core examples and compile-fail contracts omitted by nextest
test-doc: (test-core "--all-features" "--doc")

# Run all tests including ignored
test-all: _python-env
    PYO3_PYTHON="{{justfile_directory()}}/dryice-python/.venv/bin/python" cargo nextest run --all-features --run-ignored all --no-tests=pass

# Run tests with verbose output
test-verbose: _python-env
    PYO3_PYTHON="{{justfile_directory()}}/dryice-python/.venv/bin/python" cargo nextest run --all-features --no-capture --no-tests=pass

# === Building ===

# Build debug
build:
    cargo build

# Build release
build-release:
    cargo build --release

# Check compilation without building
check-compile:
    cargo check --all-targets --all-features

# === Documentation ===

# Check that documentation builds without errors
doc-check:
    cargo doc --no-deps --document-private-items

# Generate and open documentation
doc:
    cargo doc --no-deps --open

# === jj Workflow ===
# Since jj bypasses git hooks, use these recipes for enforcement.

# Prepare a commit: run all checks, then show status
prepare-commit: check
    @echo ""
    @echo "Ready to commit. Run: jj commit -m 'your message'"
    @jj status

# Prepare for push: run full checks
prepare-push: check-all
    @echo ""
    @echo "Ready to push. Run: jj git push"

# === Python Wrapper ===

_python-env:
    uv sync --project dryice-python --locked --inexact --group dev --no-install-project

# Build and install the Python wrapper for development
python-build: _python-env
    cd dryice-python && env -u CONDA_PREFIX VIRTUAL_ENV="{{justfile_directory()}}/dryice-python/.venv" .venv/bin/maturin develop --uv

# Run Python wrapper tests
python-test: python-build
    cd dryice-python && .venv/bin/pytest tests/ -v

# Run all checks including Python
check-python: check python-test
    @echo "All checks including Python passed"

# === Node Wrapper ===

_node-env:
    cd dryice-node && bun install --frozen-lockfile --ignore-scripts

# Build the Node wrapper native module
node-build: _node-env
    cd dryice-node && bun run build:debug

# Check the Node wrapper declarations and tests
node-typecheck: _node-env
    cd dryice-node && bun run typecheck

# Run Node wrapper tests
node-test: node-build node-typecheck
    cd dryice-node && bun test

# Run all checks including Node
check-node: check node-test
    @echo "All checks including Node passed"

# === Utility ===

# Clean build artifacts
clean:
    cargo clean

# Update dependencies
update:
    cargo update

# Count source lines of code (excluding blanks and comments)
sloc:
    @tokei --types=Rust --compact
