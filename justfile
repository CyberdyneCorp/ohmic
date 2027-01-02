# Ohmic development tasks. Run `just` to list them.

set shell := ["bash", "-euo", "pipefail", "-c"]

# Rust version the workspace promises to build with (`rust-version` in Cargo.toml).
msrv := "1.88.0"

# What the tests of the Go package need, in the folder `go`.
go_env := 'PKG_CONFIG_PATH="$PWD/../crates/ohmic-capi/pkgconfig" OHMIC="$PWD/../target/release/ohmic" OHMIC_REQUIRE_PROGRAM=1'

# List every recipe.
default:
    @just --list --unsorted

# Build the whole workspace (debug).
[group('build')]
build:
    cargo build --locked --workspace

# Build the whole workspace with optimizations.
[group('build')]
release:
    cargo build --locked --workspace --release

# Type-check on the minimum supported Rust version.
[group('build')]
msrv:
    RUSTUP_TOOLCHAIN={{ msrv }} cargo check --locked --workspace --all-features --all-targets

# Format all Rust code.
[group('quality')]
fmt:
    cargo fmt --all

# Fail if any Rust code is unformatted.
[group('quality')]
fmt-check:
    cargo fmt --all -- --check

# Run clippy on every crate, target and feature, failing on warnings.
[group('quality')]
lint:
    cargo clippy --locked --workspace --all-targets --all-features -- -D warnings

# Build the API documentation, failing on warnings and broken links.
[group('quality')]
doc-check:
    RUSTDOCFLAGS="-D warnings" cargo doc --locked --workspace --no-deps --all-features

# Run every test, documentation examples included, also after a failure.
[group('test')]
test:
    cargo test --locked --workspace --all-features --no-fail-fast

# Compare every example deck with ngspice, which must be on PATH or named by NGSPICE.
[group('test')]
compare-ngspice *args:
    cargo build --locked --release -p ohmic
    python3 tools/compare_ngspice.py --ohmic "${CARGO_TARGET_DIR:-target}/release/ohmic" {{ args }}

# Compare netlists of others, also with scripts, with ngspice, e.g. `just compare-decks ngspice-47/examples/filters/*.cir`.
[group('test')]
compare-decks *args:
    cargo build --locked --release -p ohmic
    python3 tools/compare_decks.py --ohmic "${CARGO_TARGET_DIR:-target}/release/ohmic" {{ args }}

# Count which netlists of the ngspice distribution run: `just survey-ngspice ngspice-47 --ngspice ngspice`.
[group('test')]
survey-ngspice *args:
    cargo build --locked --release -p ohmic
    python3 tools/survey_ngspice.py --ohmic "${CARGO_TARGET_DIR:-target}/release/ohmic" {{ args }}

# Run and compare all netlists of the ngspice distribution, or write the page about them: see `tools/ngspice_examples.py`.
[group('test')]
ngspice-examples *args:
    cargo build --locked --release -p ohmic
    python3 tools/ngspice_examples.py {{ args }}

# Check what Ohmic does with every item of the manual of ngspice, or write the page about it: see `tools/ngspice_manual.py`.
[group('test')]
ngspice-manual *args:
    cargo build --locked --release -p ohmic
    python3 tools/ngspice_manual.py {{ args }}

# Compare the BSIM models with ngspice, e.g. `just compare-bsim ngspice-47/tests/bsim4 --filter nmos`.
[group('test')]
compare-bsim *args:
    cargo build --locked --release -p ohmic
    python3 tools/compare_bsim.py --ohmic "${CARGO_TARGET_DIR:-target}/release/ohmic" {{ args }}

# Compare a model with ngspice on random cards, e.g. `just compare-random bsimsoi4 --cards 200`.
[group('test')]
compare-random *args:
    cargo build --locked --release -p ohmic
    python3 tools/compare_random.py --ohmic "${CARGO_TARGET_DIR:-target}/release/ohmic" {{ args }}

# Compare the transistors of an installed PDK with ngspice, e.g. `just compare-pdk ~/pdk/sky130A --only ring`.
[group('test')]
compare-pdk *args:
    cargo build --locked --release -p ohmic
    python3 tools/compare_pdk.py --ohmic "${CARGO_TARGET_DIR:-target}/release/ohmic" {{ args }}

# Compare verdicts on layouts with those of Netgen, e.g. `just compare-lvs --cases 1000`, or with `--docker IMAGE`.
[group('test')]
compare-lvs *args:
    cargo build --locked --release -p ohmic
    python3 tools/compare_lvs.py --ohmic "${CARGO_TARGET_DIR:-target}/release/ohmic" {{ args }}

# Compare verdicts on drawn layouts with the known answers, Netgen and KLayout, e.g. `just compare-lvs-layouts --work /tmp/lvs --sky130 DIR --cases 1000 --only-ohmic`.
[group('test')]
compare-lvs-layouts *args:
    cargo build --locked --release -p ohmic
    python3 tools/compare_lvs_layouts.py --ohmic "${CARGO_TARGET_DIR:-target}/release/ohmic" {{ args }}

# Take designs through OpenROAD in its Docker image and compare them with Ohmic, e.g. `just compare-openroad layout nets --work /tmp/counter --models DIR --cells FILE`.
[group('test')]
compare-openroad *args:
    cargo build --locked --release -p ohmic
    python3 tools/compare_openroad.py --ohmic "${CARGO_TARGET_DIR:-target}/release/ohmic" {{ args }}

# Compare published models in Verilog-A with ngspice: `just compare-verilog models/ compiled/ --model psp`.
[group('test')]
compare-verilog *args:
    cargo build --locked --release -p ohmic
    python3 tools/compare_verilog.py --ohmic "${CARGO_TARGET_DIR:-target}/release/ohmic" {{ args }}

# Write and simulate a netlist in the terminal interface, e.g. `just tui examples/rectifier.cir`.
[group('run')]
tui *deck:
    cargo run --locked --release -p ohmic -- tui {{ deck }}

# Serve simulations over HTTP on this computer, e.g. `just serve --port 9000`.
[group('run')]
serve *options:
    cargo run --locked --release -p ohmic -- serve {{ options }}

# Check whether the GPUs of this machine compute exactly; send the output back.
[group('run')]
gpu-probe:
    cargo run --locked --release -p ohmic-gpu --example probe

# Time one frame of the waveform view.
[group('test')]
bench:
    cargo run --locked --release -p ohmic-tui --example frame_time

# Time transient analyses of built-in circuits: `just bench-speed [RUNS] [DECK...]`
[group('test')]
bench-speed *args:
    cargo run --locked --release -p ohmic-session --example speed -- {{ args }}

# Compare speed and accuracy with ngspice and RustSpice, named by NGSPICE and
# RUSTSPICE or on PATH: `just bench-compare [CIRCUIT...]`, then a parameter sweep.
[group('test')]
bench-compare *args:
    cargo build --locked --release -p ohmic
    python3 tools/bench_compare.py --ohmic "${CARGO_TARGET_DIR:-target}/release/ohmic" {{ args }}
    python3 tools/bench_sweep.py --ohmic "${CARGO_TARGET_DIR:-target}/release/ohmic"

# Install what the web page needs besides Rust and Node.
[group('web')]
web-setup:
    rustup target add wasm32-unknown-unknown
    cargo install --locked wasm-bindgen-cli --version "$(sed -n '/^name = "wasm-bindgen"$/{n;s/version = "\(.*\)"/\1/p}' Cargo.lock)"
    npm --prefix web ci

# Build the web page with the simulator into web/dist.
[group('web')]
web-build:
    npm --prefix web run build

# Serve the built web page at http://localhost:4173/ohmic/.
[group('web')]
web-preview:
    npm --prefix web run preview

# Lint the WebAssembly interface, which the other checks do not compile.
[group('web')]
web-lint:
    cargo clippy --locked -p ohmic-wasm --target wasm32-unknown-unknown -- -D warnings

# Test the web page: types, units, and WebAssembly against the native simulator.
[group('web')]
web-test:
    npm --prefix web run wasm
    npm --prefix web run check
    npm --prefix web test
    npm --prefix web run test:wasm

# Build the web page and test it in Chromium.
[group('web')]
web-e2e: web-build
    cd web && npx playwright install chromium && npm run test:e2e

# Add the API documentation of the crates to web/dist, after `just web-build`.
[group('web')]
web-api:
    npm --prefix web run api

# Everything for the web page, as CI runs it.
[group('web')]
web-ci: web-lint web-test web-e2e web-api

# Lint the Python package, which has a workspace of its own.
[group('python')]
python-lint:
    cargo fmt --all --check --manifest-path python/Cargo.toml
    cargo clippy --locked --all-targets --manifest-path python/Cargo.toml -- -D warnings

# Build the Python package and install it into python/.venv, with what its tests need.
[group('python')]
python-build:
    python3 -m venv python/.venv
    python/.venv/bin/pip install --quiet --upgrade pip
    python/.venv/bin/pip install --quiet --group python/pyproject.toml:test
    python/.venv/bin/pip install --force-reinstall --no-deps ./python

# Test the Python package: against closed forms, the command line program, and its guide.
[group('python')]
python-test: python-build
    cargo test --locked --manifest-path python/Cargo.toml
    cargo build --locked --release -p ohmic
    cd python && .venv/bin/mypy
    cd python && OHMIC="${CARGO_TARGET_DIR:-../target}/release/ohmic" .venv/bin/pytest

# Everything for the Python package, as CI runs it.
[group('python')]
python-ci: python-lint python-test

# Build the libraries for C and C++ into target/release. The headers are in crates/ohmic-capi/include.
[group('capi')]
capi:
    cargo build --locked --release -p ohmic-capi

# Test the interface for C and C++, and fail without a C and C++ compiler, CMake and pkg-config.
[group('capi')]
capi-test:
    OHMIC_REQUIRE_CC=1 cargo test --locked -p ohmic-capi --no-fail-fast

# Make target/apple/Ohmic.xcframework for macOS and iOS, which needs Xcode, or print the commands with `--dry-run`.
[group('capi')]
xcframework *args:
    tools/xcframework.sh {{ args }}

# Test what `just xcframework` has made: on macOS, and in a simulator of iOS that is made for it and deleted again.
[group('capi')]
xcframework-test *args:
    python3 tools/test_apple.py {{ args }}

# Check the format of the Go package, and look for mistakes.
[group('go')]
go-lint: capi
    test -z "$(gofmt -l go | tee /dev/stderr)"
    cd go && PKG_CONFIG_PATH="$PWD/../crates/ohmic-capi/pkgconfig" go vet ./...

# Test the Go package: against the command line program, its guide, with the race detector, and with all checks of cgo.
[group('go')]
go-test: capi
    cargo build --locked --release -p ohmic
    cd go && {{ go_env }} go test -count=1 .
    cd go && {{ go_env }} go test -count=1 -short -race .
    cd go && {{ go_env }} GOEXPERIMENT=cgocheck2 GODEBUG=cgocheck=1 go test -count=1 -short .

# The same with the sanitizer for addresses, which needs GCC or Clang on Linux.
[group('go')]
go-asan: capi
    cargo build --locked --release -p ohmic
    cd go && {{ go_env }} go test -count=1 -short -asan .

# Everything for the Go package, as CI runs it.
[group('go')]
go-ci: go-lint go-test

# Pack the crates as for crates.io, without publishing or building them.
package:
    cargo package --locked --workspace --exclude ohmic-wasm --no-verify --allow-dirty

# Test the parts of the comparison tools that need no other program.
[group('test')]
test-tools:
    python3 tools/test_compare_openroad.py
    python3 tools/test_test_apple.py

# Everything CI runs, in the order that fails fastest.
[group('quality')]
ci: fmt-check test-tools lint test doc-check package
