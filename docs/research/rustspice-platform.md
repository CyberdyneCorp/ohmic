# RustSpice platform audit: backends, bindings, tests, health

A record from December 2026, before the first code of Ohmic, and not updated since. The [plan](../plan.md) has the present state.

Source: `<ref>/RustSpice` @ `c4bbb8b` (62 commits, one author). Host: Linux x86_64, 4 shared cores, no GPU, no `ngspice`, no macOS.
Toolchain: the pinned `1.100.0` (`rust-toolchain.toml`), installed in an isolated `RUSTUP_HOME`. Paths below are relative to the repo; `crates/` prefix omitted where obvious.
Evidence labels: **ran** = executed here; **read** = established from source only; **claimed** = repo docs only, not verified here.

## 1. Backends and bindings: real status

| Crate | LOC (src files) | Real status | What actually executes | Evidence |
|---|---:|---|---|---|
| `rustspice-backend-cpu` / SIMD | 414 | Implemented, name overstates it | Scalar per-device loops inside `pulp::Arch::dispatch`; relies on LLVM autovectorisation. No explicit `pulp` vector type or op anywhere (`use pulp::Arch` is the only use). Covers diode + MOS; other devices are host `f64` code in core | `backend-cpu/src/simd.rs:4,115-160,170-296`; read |
| `rustspice-backend-cpu` / JIT | 815 | Partial (tiny circuits only) | Cranelift code is generated only when the symbolic LU has **<= 32 micro-ops**; above that `jit_fn: None` and an interpreted op stream runs. JIT status code ignored; stability checked afterwards with fallback | `jit.rs:577-598` (`MAX_JIT_OPS = 32`), `:791-812`; read |
| `rustspice-backend-cpu` / batch | 51 | Implemented | Rayon, clones whole topology per corner | `batch.rs:32-51`; ran via tests |
| `rustspice-backend-metal` / `MetalUmaBackend` | 423 | **CPU emulation** | Software double-float (`Df64`) on the CPU. `UmaSharedBuffer` is a plain `Vec`. Selecting `--backend metal` works on Linux with no GPU | `backend-metal/src/lib.rs:36-40,101-377`; ran |
| `rustspice-backend-metal` / `MetalBatchSolver` | 1476 | Implemented, macOS only, unverified here | Real Metal batched-DC Newton, raw `objc_msgSend` FFI | `batch_metal.rs:1-60,232,408`; type-checks for `aarch64-apple-darwin` (ran `cargo clippy --target`); speeds claimed |
| `rustspice-backend-metal` / Ozaki-II DGEMM | 960 + 1402 | Implemented as a **standalone benchmark**; not used by any SPICE analysis | FP64 GEMM emulation, only `bench-ozaki` | `ozaki.rs`, `metal_gpu.rs:501`; `cli/src/main.rs:581`; docs admit "100% CPU" for normal runs (`docs/development-status.md`, sec. 2) |
| `rustspice-backend-cuda-simt` / batch | 900 + 432 + 834 kernel + 3923 PTX | Implemented, needs NVIDIA GPU, unverified here | Batched DC Newton, runtime `libcuda`; committed PTX. Same Rust source compiled for CPU (`cpu_ref`) which **ran** and passed | `batch.rs:28,737,773`, `driver.rs:77-200`; GPU test prints skip and passes (`solver/tests/batch_dc.rs:648-660`) |
| `rustspice-backend-cuda-simt` / `CudaSimtBackend` | 181 | **CPU delegate** | `evaluate_devices` and `stamp_jacobian` forward to `CpuSimdBackend`; "SIMT PCG" is a rayon loop | `cuda-simt/src/lib.rs:73-75,85-145,152-163` |
| ... its "Valid ... SpMV" PTX | | **Stub that is wrong** | Kernel loads the pointers and then stores constant `0.0` to `y[row]`; no multiply at all. No caller found | `cuda-simt/src/lib.rs:20-60` (`mov.f64 %fd1, 0d0..; st.global.f64`) |
| `rustspice-backend-cuda-tile` | 156 | **Stub** | Probes `libcuda`, builds kernel source strings, runs CPU. Reports itself as `nvidia-cuda-tile-rtx` when a driver exists | `cuda-tile/src/lib.rs:102-156` |
| `rustspice-backend-wasm` | 93 | **Stub, does not build for wasm** | WGSL strings; dispatches to CPU or CPU `Df64`. No `wasm32` cfg, no `wasm-bindgen`, no JS API | `wasm/src/lib.rs:60-93`; build failure below |
| `rustspice-py` | 275 | Partial (DC only) | `PySimulator`: `set_parameter`, `solve_dc_dlpack`, `solve_dc_adjoint_dlpack`. **No** `.tran/.ac/.noise/.sp/.hb`, no names map, no files. CPU `f64` only; export **clones** the data despite "zero copy" wording | `py/src/lib.rs:174-238`, clone at `:164`; module built and `tests/divider.py` passed (ran) |

Only batched DC over **diodes, level-1 MOS, R and V/I** can reach a GPU at all: `solver/src/batch_dc.rs:46-100` (`Target` enum). Reached from `bench-batch` and the library, not from `rustspice run`.
`run --device cuda|gpu` silently selects the CPU delegate and prints backend `nvidia-cuda-simt-ptx`: `cli/src/main.rs:196-240`. Observed here on a GPU-less machine; all five `--backend` values gave the same `V(out) = 0.672924412 V`, so backend agreement tests mostly compare CPU code with itself (both CUDA backends forward to `CpuSimdBackend`; `wasm` uses either that or the same `Df64` code as `metal`).

### Codegen correctness (`rustspice-ir/src/codegen.rs`)

| Target | Status | Defects (read; emitted text inspected) |
|---|---|---|
| Rust | Implemented | `exp` argument clamped to +-80 while the solver uses 600 (`:675`) |
| MSL / WGSL `df64` | Partial | `sin`, `cos`, `tanh`, `pow` drop to single precision (`:154-172`, `:337-355`) |
| CUDA "tile" | Partial | Plain CUDA C++, no tiling (`:397-492`) |
| CUDA PTX | **Wrong** | `Sin/Cos/Tanh` emit a copy of the argument (`:577-579`); `Pow` emits a multiply (`:610-612`); `exp`/`ln` are single-precision approximations (`:560-576`). The built-in models only hit the `exp`/`ln` case |

## 2. Build and test health (all **ran**)

| Step (as in `.github/workflows/ci.yml`) | Result |
|---|---|
| `cargo fmt --all -- --check` | pass |
| `cargo build --locked --workspace` | pass, 4m28s dev at 3 jobs under load; 1 Cargo warning (`unused dependency rustspice-backend-metal` in the solver off macOS) |
| `cargo clippy --locked --workspace --all-targets -- -D warnings` | pass, **0 rustc/clippy warnings** |
| `cargo build --release -p rustspice-cli` | pass, 11.2 MB binary |
| `cargo test --workspace --no-fail-fast` | **496 passed, 1 failed, 17 ignored** (exit 101) |
| Python extension + `tests/divider.py` | pass |
| `check_sources.py` | `Verified 878 cases, 7 libraries, 3 sidecars, 10 patch files and 909 input hashes.` |
| `cargo check -p rustspice-backend-wasm --target wasm32-unknown-unknown` | **fails** |
| `cargo clippy -p rustspice-backend-metal --target aarch64-apple-darwin` | pass (type check only, nothing linked or run) |

WASM failure quote:
```
error: failed to run custom build command for `cranelift-codegen v0.115.1`
error when identifying target: "no supported isa found for arch `wasm32`"
```

### Tests per crate

| Crate | Passed | Failed | Ignored | Notes |
|---|---:|---:|---:|---|
| backend-cpu | 0 | 0 | 0 | no own tests |
| backend-cuda-simt | 0 | 0 | 0 | covered from solver `batch_dc.rs` |
| backend-cuda-tile | 0 | 0 | 0 | none |
| backend-metal | 3 | 0 | 0 | Ozaki CPU path; the Metal test is macOS only |
| backend-wasm | 0 | 0 | 0 | none |
| cli | 325 | 0 | 17 | 266 unit, 34 + 11 + 7 + 7 integration; almost all test the benchmark harness |
| core | 57 | 0 | 0 | |
| ir | 3 | 0 | 0 | |
| macros | 0 | 0 | 0 | none |
| py | 1 | 0 | 0 | |
| solver | 107 | 1 | 0 | |
| **Total** | **496** | **1** | **17** | 0 doc-tests in the whole workspace |

The failure is a missing external artefact, not a numerical error:
```
thread 'session_osdi_psp103_tentative_step_rollback_matches_direct_integration' panicked at crates/rustspice-solver/tests/transient_session_rollback.rs:282:9:
expected staged OSDI binary at /home/user/.work/osdi/psp103.osdi
```
CI skips exactly this test when the file is absent (`ci.yml`, last step).

**The pass count overstates coverage.** Tests that need `ngspice` or a GPU print a skip and return success: **25** skip lines from `bench_engine` (`tests/bench_engine.rs:15-21`, 34 tests) and 1 from `batch_dc`, counted with `--nocapture`. CI installs no ngspice, so upstream CI has the same hole and never runs the differential suite. CI is Ubuntu only: no macOS, wasm or GPU job. Ignored tests: developer/ngspice tools in `bench/{fuzz,oracle,families,rawfile,mod}.rs`, and the live foundry test (`foundry_osdi_qualification.rs:801`).

## 3. Code quality metrics

Counts from a brace-aware script that removes comments and strings and separates `#[cfg(test)]` / `#[test]` / `tests/` code (`target-rustspice-platform/metrics.py`). Cross-checked with clippy restriction lints, which agree closely.

| Crate | Code lines, non-test | Test | unwrap non-test / test | expect non-test / test | panic! non-test / test |
|---|---:|---:|---:|---:|---:|
| backend-cpu | 1064 | 0 | 2 / 0 | 2 / 0 | 0 / 0 |
| cuda-simt | 1972 | 0 | 0 / 0 | 0 / 0 | 0 / 0 |
| cuda-tile | 127 | 0 | 0 / 0 | 0 / 0 | 0 / 0 |
| metal | 2520 | 157 | 0 / 0 | 12 / 1 | 0 / 0 |
| wasm | 75 | 0 | 0 / 0 | 0 / 0 | 0 / 0 |
| cli | 23278 | 11887 | 33 / 677 | 0-1 / 21 | 0 / 24 |
| core | 17873 | 1116 | 8 / 43 | 1 (10 textual, 9 are a method named `expect`) / 10 | 0 / 8 |
| ir | 1986 | 66 | 0 / 1 | 0 / 0 | 0 / 0 |
| macros | 404 | 0 | 0 / 0 | 0 / 0 | 0 / 0 |
| py | 194 | 24 | 0 / 0 | 0 / 0 | 0 / 0 |
| solver | 11033 | 3898 | 10-11 / 259 | 5 / 87 | 0 / 5 |
| **Total** | **60526** | **17148** | **~53 / 980** | **~20 / 119** | **0 / 37** |

Clippy on Linux (non-test): `unwrap_used` 53, `expect_used` 8, `panic` 0; the metal crate on the macOS target adds 12 `expect`. Low counts; **panics are not RustSpice's main weakness**. Non-test `unreachable!`: 2; `assert!`: 9; raw indexing `x[..]`: about 3,860 sites, each a latent panic. `todo!/unimplemented!/TODO/FIXME`: 0.

### Unsafe (non-test, textual heuristic; function-pointer types excluded)

| Crate | `unsafe {}` blocks | of which with SAFETY comment | without | clippy `undocumented_unsafe_blocks` |
|---|---:|---:|---:|---:|
| metal | 128 | 22 | 106 | ~107 blocks + impls (macOS target) |
| core (all in `osdi.rs`) | 50 | 42 | 8 | 9 |
| cuda-simt (incl. kernel) | 29 | 18 | 11 | 12 |
| cli (`bench/rustsim.rs` process control, mostly) | 24 | 7 | 17 | 17 |
| solver | 4 | 4 | 0 | 0 |
| cuda-tile / cpu / py | 2 / 2 / 2 | 0 | 6 | 2 / 3 / 2 |
| **Total** | **241** | **93** | **148** | 45 on Linux |

Concrete soundness and resource issues:
* `CraneliftTopologyJit::factor_and_solve` is a **safe** public function that passes four raw pointers to native code without checking slice lengths (`jit.rs:791-806`): short slices are out-of-bounds writes from safe code.
* JIT memory is never freed. `cranelift-jit 0.115.1` `memory.rs:269-277` deliberately leaks on drop unless `free_memory` is called, and `free_memory` is never called: each compiled topology leaks pages (matters in batches and servers).
* Singular matrices make `faer` panic; the solver hides it with `catch_unwind` (`solver/src/linear.rs:479`), but the panic text still reaches stderr. `rob_cv_sing_vsrc_self_short_op.sp` printed the panic 12 times before `Error: SingularMatrix { index: 0 }`; 14 of 878 decks showed "panicked" in the stderr tail. The error names no node. A `panic = "abort"` build would crash.

### Largest non-test functions

| Lines | Function | Location |
|---:|---|---|
| 1963 | `compile_netlist` | `core/src/soa.rs:1000` |
| 1673 | `parse_statement` | `core/src/netlist.rs:4943` |
| 750 | `parse_model_card` | `core/src/netlist.rs:3676` |
| 617 | `optimize_graph` | `ir/src/opt.rs:41` |
| 591 | `run_deck_inner` | `cli/src/main.rs:1007` |
| 506 | `run_case_inner` | `cli/src/bench/mod.rs:1178` |
| 503 | `run_spec` | `solver/src/transient.rs:631` |
| 502 | `parse_hierarchy` | `core/src/netlist.rs:2164` |
| 488 | `build` | `cuda-simt/src/batch.rs:155` |
| 466 | `compile_behavior_expr` | `core/src/devices_ext.rs:1007` |

1,681 non-test functions: 110 over 100 lines, 38 over 200, 10 over 400. Largest files: `cli/src/bench/legacy.rs` 7,329; `core/src/netlist.rs` 6,732; `bench/mod.rs` 4,848; `bench/oracle.rs` 4,306. The harness (`cli/src/bench/`) is 33,046 lines inside the shipped CLI binary, over a third of all Rust.
Stricter lints not enabled upstream (Linux): pedantic + restriction + `missing_docs` gave 3,459 messages, including **1,504 missing public docs**, 239 possible truncating casts, 96 `too_many_lines`, 27 `cognitive_complexity`. 48 `allow(...)` attributes, 34 of them `too_many_arguments`. No `[workspace.lints]` table.

## 4. Dependencies

Lockfile: 182 packages. Direct: `thiserror`, `serde`, `serde_json`, `rustc-hash`, `pulp 0.21`, `rayon`, `faer 0.20`, `num-complex`, `toml`, `cranelift-{codegen,frontend,jit,module,native} 0.115`, `syn`, `quote`, `proc-macro2`, `clap`, `libloading`, `libc`, `pyo3 0.29 (abi3-py39)`.

| Item | Detail |
|---|---|
| Git dependency | `rusteda-compute` from `github.com/lab-emi/RustEDA-Common` rev `f971fb6...` (`Cargo.toml:35`), pulling `rusteda-core` too. Resolved here. Blocks publishing to crates.io. ~17k lines, used in two files only for `select_device` (`cli/src/main.rs:17`, `bench/batch_gpu.rs:15`) |
| Second git source | `cuda-rust` rev `a4a939a...`, only in the non-member kernel crate `cuda-simt/kernels/gpu/Cargo.toml` |
| Duplicates | `bitflags`, `dyn-stack`, `equator`, `equator-macro`, `hashbrown` x3, `pulp` (0.18 via faer + 0.21), `syn`, `target-lexicon`, `thiserror`, `windows-sys` x3 |
| Version lag | `faer 0.20` and `cranelift 0.115` pinned; newer release lines exist in the local registry (cranelift-jit 0.139.1, pulp 0.22.3) |
| Licences checked | faer MIT, pulp MIT, cranelift Apache-2.0 WITH LLVM-exception, libloading ISC, pyo3 MIT OR Apache-2.0 |
| Layering | the solver depends on the metal and CUDA crates directly (`solver/Cargo.toml:18-19`), so a CPU-only library user compiles them all; no cargo features select backends |
| MSRV | `rust-version = 1.100.0` = the pinned toolchain |

## 5. Benchmark corpus

878 decks in `benchmarks/cases` (8.3 MB) + 7 `.lib` + 3 `.meta` sidecars. The suite reports 951 cases: 878 decks, extra work-precision series members, and 23 generated family cases at small scale (`benchmarks/README.md`).

| Group | Decks | Prefixes |
|---|---:|---|
| capability | 378 | `cap_lang` 163, `cap_dev` 124, `cap_el` 72, `cap_xm` 12, `cap_cli` 7 |
| accuracy | 157 | `acc_dc` 84, `acc_tr` 62, `acc_rel` 7, `acc_ord` 4 |
| robustness | 295 | `rob_hs` 208, `rob_cv` 75, `rob_ord` 12 |
| performance | 48 | `perf_med` 13, `perf_scal` 12, `perf_lin` 8, others 15 |

| Property | Count |
|---|---:|
| expect `match` (465 explicit + 224 default) | 689 |
| expect `loud_error` (125 in deck + 3 in sidecars) / `either` | 128 / 61 |
| decks with an independent oracle key | 193 |
| decks still tagged `known_gap` | 0 |
| cards: `.op` / `.tran` / `.dc` | 448 / 251 / 173 |
| cards: `.ac`, `.noise`, `.tf`, `.pz`, `.sens`, `.disto`, `.four`, `.meas`, `.step`, `.control` | **1 each** |
| `.sp`, `.hb`, `.pss` | **0** |
| decks using device letter R / V / C / D / M / L | 707 / 834 / 219 / 182 / 173 / 46 |
| decks using Q, J, Z, S, W, T, O, K, B, E, F, H | 2 to 5 each |

So the corpus is strong for DC/transient with R, C, L, diode and level-1 MOS, for parsing and for hostile input, and nearly empty for frequency-domain analyses, BJT/JFET/BSIM, lines, XSPICE, measurement and scripting.

**Metadata** (`SUITE_SPEC.md` sec. 2): `* bench.<key>:` comments: `id, group, title, probes, tol.rel/abs/norm, floor, expect, known_gap, gap.note, ng.options, ng.solver, ref, ref.tmax, oracle, series.tstep, size, tags, timing, est_rss_mib, note`.
**Protocol** (sec. 3-5): ngspice as a black-box subprocess, a second tight reference run, RustSpice subprocess with timeout and RSS cap, interleaved timing against SPARSE and KLU, optional 5% element mutation (`--teeth`) to prove a comparison is sensitive. Fixed verdict vocabulary; missing ngspice is `unverified`, never a pass. Oracles: `dc_linear`, `dc_nonlinear`, `tran_lti`, ladder recursion (sec. 12). Sections 9-11 and 14 are internal builder instructions, not reusable spec.

**Independent sweep here (ran):** every deck through the release binary, 60 s limit, 6 GB address limit, 3 at a time: 878 decks in 5.7 s, **0 crashes, 0 timeouts**.

| Expectation | Exit 0 | Refused |
|---|---:|---:|
| match | 689 | 0 |
| loud_error | **1** | 127 |
| either | 32 | 29 |

The one deviation is `cap_lang_ana_step.sp`: the deck expects refusal, but `.step` is now accepted. By the rules in `SUITE_SPEC.md` sec. 5 that should be `fail_silent` (inference; the suite itself cannot judge without ngspice). It contradicts the published "0 fail" and `docs/development-status.md:45` ("`.step` remain refused loudly"). The `.step` run also printed only `[param_step] 3 points, 0 unconverged, optimum null`, with no voltages.
This sweep checks exit status only. **Numerical accuracy versus ngspice is unverified here**; upstream's "874 pass / 77 info" and all speed ratios are claims from an Apple M6. All supplied correctness scripts tried need `ngspice`, `scipy` or `mpmath`, none installed.

`benchmarks/checks/` holds standalone scripts for card-order invariance, thread determinism, convergence order, conservation, adjoints and codegen. Neither `bench-suite` nor CI runs them.

### Licensing restrictions

| Material | Terms | Consequence for us |
|---|---|---|
| Project code | Apache-2.0; keep `NOTICE` | Reuse possible with attribution |
| 878 decks, 7 libs, `examples/cmos_ring_oscillator.sp` | "have no individual license headers. Keep them ... out of distribution bundles pending confirmation of origin and model permissions" (`THIRD_PARTY_NOTICES.md:36-39`); left out of the `REUSE.toml` annotation | **Do not copy into our repository.** Run in place from an external path, or write our own decks |
| 3 `.meta`, patches, check scripts, two Rust harnesses | Apache-2.0 per `REUSE.toml` | Usable |
| `batch_newton.ptx` | "Withhold PTX-bearing releases until both checks are complete" (rebuild match; NVIDIA libdevice/EULA) (`:48`) | Do not ship |
| OpenVAF, OSDI modules, PDK and compact models | Upstream terms, not included | User-supplied |

The hashes of all inputs are in `third-party/inputs.csv` (909 entries).

## 6. `benchmarks/proposed-fixes`

Ten files, seven root causes. The README says all are **already merged** (2026-10-28); they are history, not pending work. Only four apply cleanly to the pre-fix parent (`THIRD_PARTY_NOTICES.md:32`). I confirmed the presence of several fixes in the sources (budgeted LU compile, `factors_are_stable`, `limits.rs`, `diag.rs`, `limiter_active`), not every hunk.

| Patch | Defect it documents | Fix | Lesson for a new engine |
|---|---|---|---|
| `RC-lu-pivot` | Pivot order frozen at x = 0 with caps open; growth to 1e20-1e34 in transients | threshold 1e-3 to 0.1, prefer diagonal, growth check, fallback to pivoting LU | Never trust a frozen order without a growth or residual check |
| `RC-time-grid` (+ `_dc_exact_grid` variant) | accumulated `t += h`: sliver last step, lost last sweep point | integer-counted grid | Count points, do not accumulate; the exact-grid variant broke 2 ngspice-calibrated decks |
| `RC-newton-clamp` | node voltages clamped to a source-derived box, exponent cut at 80 | release box, extend exponent to 600 linearly, scaled KCL test, limiter reference = last solution | Junction limiting plus scaled residuals from the start |
| `RC-newton-limit` (+ experimental MOS limiter) | convergence declared while `pnjlim` was active; static homotopy | block convergence while limiting, adaptive gmin and source stepping, cut-set check | Limiter state must be part of convergence |
| `RC-faer-slow` (+ AMD experiment) | symbolic analysis redone per iteration, discarded LU plan | budgeted analysis, cached symbolic LU | Separate analyse / factor / refactor in the API |
| `RC-resource-budget` | unbounded recursion and allocation, `1e999` accepted | `ResourceLimits`, finite checks, cycle detection | Budgets in the public API from day one |
| `RC-parser-silent` | unknown cards and parameters dropped silently | `Diagnostic` sink, `--strict` | Diagnostics type first, no silent default arm |

## 7. Not verified

GPU execution (Metal, CUDA), all published speed and accuracy figures, live OSDI/PDK qualification, `check_*.py` results, fuzz and mutant runs, Windows, macOS linking.
