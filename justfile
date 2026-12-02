# Development tasks for @firefoxic/release-it.
#
# `just` is a development tool: `pnpm install` installs it
# (via the `rust-just` devDependency) and `pnpm just <recipe>` runs it.
# The published package ships the prebuilt `bin/release-it`;
# the `prepack` hook runs `just build` to produce it before packing.

# List the available recipes.
default:
    @just --list

# Run the Rust unit and integration tests.
test:
    cargo test

# Generate an HTML coverage report (needs `cargo llvm-cov` installed).
coverage:
    cargo llvm-cov --html

# Build the release binary and stage it as the npm bin.
build:
    cargo build --release
    mkdir -p bin
    cp target/release/release-it bin/release-it

# Type-check the crate.
check:
    cargo check

# Lint every target, denying warnings.
clippy:
    cargo clippy --all-targets -- -D warnings

# Check formatting without rewriting any file.
fmt:
    cargo fmt --check

# Rewrite the code with rustfmt.
fmt-fix:
    cargo fmt

# Run all checks of the project.
verify: check fmt clippy test

# Release this project (stages packages, creates GitHub releases).
release: verify build
    ./target/release/release-it
