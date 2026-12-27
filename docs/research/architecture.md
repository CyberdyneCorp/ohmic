# Architecture proposal

A record from December 2026, before the first code of Ohmic, and not updated since. The [plan](../plan.md) has the present state.

Sources audited, read-only: RustSpice `c4bbb8b`, RustEDA `95662d0`, ngspice `69fd6d4`, Termite `5e58a69`.
`RS/` = `<ref>/RustSpice/crates/`, `NG/` = `<ref>/ngspice/src/`, `TM/` = `<ref>/termite/`, `ED/` = `<ref>/RustEDA/apps/`.
Crate names use the placeholder prefix `sim-`; the product name is an open user decision.
Two throwaway probes back the main choices (section 13). Line counts are `wc -l`, comments included.

## 1. Decisions at a glance

| # | Question | Decision |
|---|---|---|
| D1 | Device contract | A device returns static residual `f`, charge `q`, and Jacobians `G = df/dx`, `C = dq/dx`. The engine alone integrates. One `eval` serves op, dc, tran, ac, pz, noise bias, HB, PSS |
| D2 | Storage | One homogeneous `Batch<Model>` per device type behind an object-safe `DeviceBatch`. No global struct of device arrays |
| D3 | Netlist | Three separate forms: spanned AST, elaborated `Circuit` description, compiled runtime. Text is parsed once |
| D4 | Linear solver | In-house KLU-style solver first (BTF + AMD + Gilbert-Peierls + pivot-reusing refactor). faer supernodal second, for high-fill meshes. Nothing else in v1 |
| D5 | Verilog-A | Load OSDI 0.3, 0.4 and 0.5 binaries through an optional crate, the main home of `unsafe`. In-house Verilog-A compiler is a later, gated milestone |
| D6 | Mixed signal | In-tree event kernel, integer time, conservative lock-step with analog trial/accept/reject |
| D7 | Unsafe | `forbid` everywhere except `sim-osdi`, `sim-capi`, `sim-py`, `sim-gpu` |
| D8 | Numerics | ngspice default tolerances, plus a residual check ngspice does not have. Same binary and machine give identical bits at any thread count |
| D9 | GPU, JIT | Out of the core dependency graph. Last wave |
| D10 | Parallel work | Freeze six interfaces and create all crate skeletons first, then disjoint crates |

## 2. What the existing programs teach

| Observation | Evidence | Consequence |
|---|---|---|
| RustSpice has no per-device trait. The only backend trait takes a whole `DeviceSoaBuffer` | RS/rustspice-core/src/backend.rs:8-26; every `pub trait` in the workspace is `ComputeBackend` or `TranSink` | D1, D2 |
| Adding a device touches the flat netlist, the buffer, the "ext" struct and every analysis | RS/rustspice-core/src/netlist.rs:1271-1377, soa.rs:123, ext.rs:585-609; `cap_geq` appears in 5 files across 4 crates | D2 |
| Integration companions live inside devices, so AC is assembled separately | `cap_geq`, `ind_req` in soa.rs:170,186; `ComplexAcSystem` in RS/rustspice-solver/src/ac.rs:317 | D1 |
| ngspice needs `DEVload`, `DEVacLoad`, `DEVpzLoad`, `DEVtrunc`, `DEVdisto` per device, written by hand | NG/include/ngspice/devdefs.h:57,67,71,87,104; 217 lines in devices mention `NIintegrate` | D1 removes most of these |
| OSDI already uses the split form | `load_residual_resist/react`, `load_jacobian_resist/react` in NG/osdi/osdi.h | D1 matches OSDI directly |
| Parser functions are huge | `parse_statement` netlist.rs:4943-6615 (1,673 lines), `parse_model_card` 3676-4425 (750) | Card table plus one small function per card |
| Solver crate depends on Metal and CUDA crates | RS/rustspice-solver/Cargo.toml | D9 |
| Parser crate loads shared libraries | `OsdiLoadedLibrary::load`, RS/rustspice-core/src/osdi.rs:649-669 | D5 separate crate |
| Six linear solver kinds plus a demotion path | RS/rustspice-solver/src/linear.rs:36-49 | D4 keeps two |
| faer is wrapped in `catch_unwind` | linear.rs:479 | Validate input and hide faer behind our trait |
| No cancellation or progress in the solver | grep for cancel, interrupt, progress in `rustspice-solver/src` finds only maths comments; `TranSink::row` can stop a run by returning an error (transient.rs:158) | First-class observer |
| Good transient session API | `propose_step`, `accept_trial`, `reject_trial`, RS/rustspice-solver/src/transient.rs:2262,2550,2563 | Copy the idea |
| Resource budgets checked before allocation | RS/rustspice-core/src/limits.rs:1-60 | Keep |
| Coded diagnostics instead of silent drops | RS/rustspice-core/src/diag.rs:22-70 | Keep, add spans |
| Benchmark harness is 91 % of the CLI crate and ships in the binary | `rustspice-cli/src/bench/` | Separate tool crate |
| RustSpice CI runs fmt, clippy, build, tests, licence checks. No dependency audit, fuzz job, coverage or benchmark gate; the PSP103 test is skipped without external models | `.github/workflows/ci.yml` | Section 11 |
| ngspice time loop is one function with `goto` and three nested build-flag variants | NG/spicelib/analysis/dctran.c:625-1070 | Explicit step state machine |
| ngspice golden check compares filtered text; lines containing "time", "Error", "Data", "est" are deleted | `<ref>/ngspice/tests/bin/check.sh:20-37` | Compare raw vectors numerically |

RustSpice code is Apache-2.0, so ideas and pieces may be reused with attribution. Its value to us is mainly algorithms and its oracle style, not its structure.

## 3. Workspace

Dependencies point down only. No crate may depend on a crate in its own row unless listed.

| Layer | Crate | Owns | Depends on |
|---|---|---|---|
| 0 | `sim-base` | ids, spans, diagnostics, errors, units, SI numbers, limits, cancel token, maths wrapper | none |
| 1 | `sim-syntax` | lexer, dialects, includes, spanned AST, formatter | base |
| 1 | `sim-expr` | one expression language: parse, evaluate, differentiate | base |
| 1 | `sim-linalg` | patterns, ordering, sparse LU, real and complex | base, faer |
| 1 | `sim-event` | digital event queue, node types, resolution | base |
| 1 | `sim-results` | tables, sinks, store, rawfile, CSV, decimation pyramid | base |
| 2 | `sim-device-api` | `DeviceModel`, `DeviceBatch`, `Layout`, `Stamps`, parameter descriptors, registry, conformance kit | base |
| 3 | `sim-circuit` | parameters, subcircuits, models, binning, elaborated circuit, compile to batches | syntax, expr, device-api |
| 3 | `sim-dev-basic` | R C L K, V I, E F G H, B, switches, diode | device-api, expr |
| 3 | `sim-dev-bipolar` | BJT, VBIC, JFET, MES, MESA, HFET | device-api |
| 3 | `sim-dev-mos` | MOS 1 2 3 6 9, VDMOS, BSIM1-4 versions | device-api |
| 3 | `sim-dev-soi-hv` | BSIM-SOI family, SOI3, HiSIM2, HiSIM-HV | device-api |
| 3 | `sim-dev-line` | T, O, U, P (cpl), Y (txl), Touchstone | device-api |
| 3 | `sim-osdi` | OSDI host (unsafe) | device-api |
| 3 | `sim-xspice` | code model trait and all built-in A models | device-api, event |
| 3 | `sim-cider` | 1-D and 2-D numerical devices | device-api, linalg |
| 4 | `sim-engine` | Newton, homotopy, integrator, op, dc, tran, mixed-signal coordinator, `Analysis` trait | circuit, linalg, event, results |
| 5 | `sim-smallsig` | ac, noise, sp, tf, pz, sens, disto | engine |
| 5 | `sim-rf` | PSS, HB, quasi-periodic, load-pull, stability, SOA | engine, smallsig |
| 5 | `sim-adjoint` | parameter gradients | engine, smallsig |
| 5 | `sim-measure` | `.meas`, `.four`, FFT, vector maths | results, expr |
| 6 | `sim-session` | facade: load, run, step, alter, resume; registers devices and analyses | all of layers 3-5 |
| 7 | `sim-control` | `.control` and nutmeg commands | session, measure |
| 8 | `sim-cli`, `sim-tui`, `sim-capi`, `sim-py` | front ends; `capi` mirrors `sharedspice.h` | session, control |
| 8 | `sim-gpu` | batched evaluation, optional | session |
| tool | `tools/golden`, `tools/bench`, `fuzz/` | never shipped | session |

28 library and binary crates. Create only those a wave needs beyond the skeletons; merging later is cheaper than splitting.
`sim-tui` depends on `termite-tui`, imported as `termite`. Leave its `syntax` feature off: it pulls Tree-sitter grammars that compile C. Default features showed no `cc`, `bindgen` or `cmake` in `cargo tree`.

## 4. Central types

The sketch in `<audit>/apiprobe/src/lib.rs` compiles with `forbid(unsafe_code)` and passes its tests. Shortened:

```rust
pub trait DeviceModel: Send + Sync + 'static {
    type Card; type Instance;
    fn setup(card, terminals: &[Unknown], layout: &mut dyn Layout) -> SimResult<Self::Instance>;
    fn set_temperature(card, inst: &mut Self::Instance, temp_k: f64) -> SimResult<()>;
    fn eval(card, inst: &Self::Instance, cx: &EvalCtx<'_>, out: &mut Stamps<'_>); // f, q, G, C
    fn noise(..); fn next_breakpoint(..); fn max_step(..);                       // default: nothing
}
pub trait DeviceBatch: Send + Sync { /* object-safe mirror, one virtual call per type */ }
pub trait SparseLu<T>: Send { factor; refactor -> bool; solve; solve_transpose }
pub trait Analysis: Send + Sync { fn name(&self); fn run(&self, &mut Circuit, &mut Run<'_>) }
pub struct Run<'a> { sink: &'a mut dyn ResultSink, observer: &'a mut dyn Observer, cancel: &'a CancelToken }
```

| Topic | Decision |
|---|---|
| Ids | Newtypes over `u32` (`Unknown`, `MatrixSlot`, `StateSlot`). Slot 0 is ground, so stamping has no branch |
| AST | Every node has a `Span`. Unresolved cards stay typed as `Unknown card` with a diagnostic. Expressions remain trees until elaboration; numbers are never printed back to text |
| Elaborated circuit | Interned hierarchical names, resolved parameters, origin span per instance. This is what `alter`, `.step`, Monte Carlo and the TUI tree read |
| Parameters | One descriptor table per model: name, alias, unit, default, range, given flag. Drives parsing, unknown-parameter errors, `showmod`, `@m1[gm]`, docs |
| Newton form | Residual form `J dx = -F`. RustSpice found it reaches a lower floor (RS/rustspice-solver/src/nonlinear.rs:313) |
| Limiting | Device linearises at a limited voltage, adds the correction to `f` and sets `limited`. Newton cannot converge while it is set |
| Non-conserving charge | Meyer capacitors update charge from the last accepted value (NG/spicelib/devices/mos1/mos1load.c:822). `EvalCtx::accepted_state` covers this |
| Delay and history | Lines and `absdelay` need accepted history: `accept(cx)` plus a history buffer |
| Results | Rows stream to a `ResultSink`. The store is column blocks with a min/max pyramid. Memory limits apply before allocation |
| Diagnostics | Stable code, severity, message, primary span, related spans, help. Rendering lives in the CLI and TUI |

**Still to add before the device interface is frozen** (absent from the probe): frequency-dependent admittance for Touchstone and AC lines, correlated noise, reference to another instance's branch (F, H, K), node collapse, parameter query and alter, accept hook, parameter derivatives.

### TUI interface

Termite's `Session` is bound to its owner thread (`owner_thread: PhantomData<Rc<()>>`, TM/crates/termite/src/lib.rs:775). `Waker` is `Send + Sync` and coalesces wakes (event_loop.rs:232-247). So:

1. The UI thread owns `Session`. A worker thread owns the simulator.
2. The worker's sink writes into a shared store, then calls `wake`. Rows are never posted as messages.
3. The UI reads decimated data at most 30 times per second.
4. `CancelToken` is checked every Newton iteration and every accepted point. Pause is a condition variable in the observer.
5. The simulator never blocks on the UI. A slow UI loses frames, never samples.

## 5. Linear solver

faer 0.24.4 (MIT), read from its source, `src/sparse/linalg/lu.rs`:

- `factorize_simplicial_numeric_lu` (1635-1760) repeats the reach search and picks the largest pivot in each column. There is no diagonal preference and no way to reuse a pivot order.
- `factorize_symbolic_lu` (2190) always orders with COLAMD.
- There is no block-triangular step.

Newton solves the same pattern thousands of times, so pivot reuse is the feature that matters. Median time per numeric factorisation, single thread, shared machine at load 10, two runs agreeing within about 30 %:

| Matrix | faer simplicial | faer supernodal | Own factor | Own refactor |
|---|---:|---:|---:|---:|
| 802 unknowns, cells on a supply rail | 7.6 ms | 1.46 ms | 0.31 ms | **0.044 ms** |
| 2,402, same | 68 ms | 18 ms | 1.3 ms | **0.20 ms** |
| 8,002, same | 2,907 ms | 260 ms | 5.0 ms | **0.83 ms** |
| Mesh 32 x 32 | 1.8 ms | 0.86 ms | 1.4 ms | **0.28 ms** |
| Mesh 64 x 64 | 19.9 ms | 5.2 ms | 15.1 ms | **3.0 ms** |
| Mesh 100 x 100 | 76 ms | **16.0 ms** | 60 ms | 20.3 ms |

Synthetic matrices; residuals of all methods were at or below 2e-14. Our probe has AMD ordering and no block-triangular step. These numbers justify the direction, not a performance claim.

**Decision.** `sim-linalg` implements: maximum transversal, Tarjan blocks, AMD, Gilbert-Peierls with diagonal preference 1e-3, refactor with growth check and automatic full factor. faer supernodal is selected at analysis time from predicted fill. Complex uses the same generic code. Start with faer's public AMD.
RustSpice reached the same conclusion: its KLU-class solver replaced faer on slow cases (docs/development-status.md; RS/rustspice-solver/src/klu.rs:1-15).

**Licence.** Write it from the published algorithms.

| Crate or source | Why not |
|---|---|
| ngspice KLU | LGPLv2 (`<ref>/ngspice/COPYING`) and C |
| `gridoxide-sparse` 0.7.0 | Pure-Rust KLU port, licence includes LGPL-2.1-or-later |
| `gemmstone-sparse` 0.1.0 | AGPL-3.0-or-later |
| `klu-rs` 0.4.0 | Binding to C |
| `rsparse` 1.2.1 | MIT; not evaluated further |

## 6. OSDI and "fully in Rust"

| Fact | Evidence |
|---|---|
| Models are native shared libraries with a C function table | NG/osdi/osdi.h; NG/osdi/osdiregistry.c:30-50 |
| ngspice accepts 0.3, 0.4 and 0.5 | osdiregistry.c:385-430 |
| RustSpice accepts minors 3 to 5 but its table is the 0.3/0.4 prefix; `unsafe impl Send/Sync` | RS/rustspice-core/src/osdi.rs:624,694,999 |
| 0.5 adds absolute delay | `OsdiAbsDelay`, osdi.h |
| The OpenVAF front-end crate is GPL-3.0 | `cargo info open-vaf` |

**Decision.** `sim-osdi` is a feature of the front ends, on by default in released binaries, off in the core library. It checks version, descriptor size, every offset against instance and model size, and node indices before use. Model evaluation runs in process. A bad model can still crash the program; no Rust wrapper prevents that.

**Accurate claim:** "All simulator code is Rust. No C, C++ or Fortran is compiled or linked by our build. Users may load compiled Verilog-A models, which are native code." Enforce the second sentence with a `cargo-deny` ban on `cc`, `cmake`, `bindgen` and `pkg-config` build dependencies. Operating system libraries remain.

**Later gate:** an in-house Verilog-A subset compiler in Rust, emitting the same `f/q/G/C` form through Cranelift. This removes the external compiler and native model files. It may not copy OpenVAF code unless the project becomes GPL. Decide after BSIM4 and PSP run through OSDI.

XSPICE `.cm` binaries depend on a C interface (NG/xspice/icm/dlmain.h). Port the built-in models to Rust. Do not load `.cm` files in v1; list this as a known difference. `d_cosim` (external digital simulators) needs its own shared-library bridge, placed beside `sim-osdi`.

## 7. Device models

ngspice's device directory is 466,307 lines. BSIM versions repeat most of the text.

| Group | Lines in ngspice | Approach |
|---|---:|---|
| Basic, diode, BJT, JFET, MOS1 | about 47,000 | Port by hand, first |
| MOS 2 3 6 9, VDMOS, VBIC, MES family | about 59,000 | Port by hand |
| BSIM1, 2, 3 (4 versions) | about 62,000 | One BSIM3 with version switches |
| BSIM4 (4 versions) | about 105,000 | One BSIM4 with version switches |
| BSIM-SOI family, SOI3 | about 86,000 | After BSIM4 |
| HiSIM2, HiSIM-HV 1 and 2 | about 78,000 | Last; prefer Verilog-A through OSDI until then |

Counts are `.c` and `.h` files, including `ngspice/src/spicelib/devices/<name>` boilerplate that descriptors and D1 remove.

**Derivatives.** Write large models generic over a `Real` trait and evaluate them with forward dual numbers. Keep hand derivatives only where profiling demands it, checked against the dual version. This avoids porting thousands of hand-written derivative lines. Cost for BSIM4 is unmeasured: probe it before the MOS stream starts. Where ngspice's own derivatives are approximate, DC results agree but AC may differ slightly.

**Model licences.** Keep notices with the port: BSIM terms (`B4TERMS_OF_USE`), HiSIM statement (hisim2/hsm2ld.c header). Clean-room only: `numparam` (LGPLv2+), `xspice/icm/table` (GPLv2+), KLU (LGPLv2), per `COPYING`.

## 8. Mixed-signal coupling

| | ngspice | RustEDA `rusteda-ams` | Ours |
|---|---|---|---|
| Time | `double` | 1 fs `u64` | `u64` ticks, 1 fs default, resolution option |
| Order | Digital runs ahead to the projected step, then is backed up on rejection (dctran.c:690-725, `EVTbackup` 1010-1027) | Digital follows an accepted or localised analog step | Digital follows |
| Crossings | Model asks for a breakpoint, step is retried | Illinois plus bisection (scheduler.rs:4-6) | Same as RustEDA |
| Start | Alternate analog and event solutions until stable (`EVTop`, evtop.c) | n/a | Same as ngspice, with an iteration limit |

Loop: ask the kernel for the next event time; propose an analog step bounded by it; detect threshold crossings; reject and shorten to the earliest; accept analog; run digital delta cycles at that tick; restart integration at order 1 after a bridge changes.
Events are keyed by `(tick, delta, sequence)`, so order is deterministic. Delta cycles are capped with a diagnostic naming the nodes.
User-defined node types (`create`, `copy`, `compare`, `resolve`, `invert`, NG/include/ngspice/evtudn.h:34-46) become a Rust trait.
Risk: event times differ from ngspice within a step, so compare edge times with tolerance, never event by event.

## 9. Errors, tolerances, determinism, unsafe

**Errors**

- User mistakes are `Diagnostic`s. Collect many, up to a cap. Never ignore a construct silently; `--strict` turns warnings into failure.
- Runtime failures are the `SimError` enum. No `Result<_, String>` and no `Box<dyn Error>` below the front ends.
- Convergence errors name the worst node and the device last limited.
- Panics are bugs. No `catch_unwind` around solver code.
- Partial results stay readable after failure or cancel, marked incomplete.
- Exit codes: 0 success, 1 simulation failure, 2 usage or netlist error, 130 interrupted.

**Tolerances**

| Option | ngspice default (cktntask.c:103-130, cktinit.c) | Ours |
|---|---|---|
| reltol, abstol, vntol | 1e-3, 1e-12, 1e-6 | same |
| chgtol, trtol, gmin | 1e-14, 7, 1e-12 | same |
| itl1, itl2, itl4 | 100, 100, 100 | same |
| pivrel, pivtol | 1e-3, 1e-13 | 1e-3; absolute floor scaled to the column |
| Residual test | none by default; compares successive iterates (niconv.c). An optional line search uses a residual merit (niiter.c:109-133) | also require each row residual below `reltol * sum of terms + abstol` |

RustSpice separates tighter Newton limits (reltol 1e-6, vntol 1e-10, nonlinear.rs:43-55) from step control (1e-3). We expose `newton_reltol` and similar as optional overrides.

**Determinism**

- Parallel evaluation writes private buffers. Accumulation is serial in netlist order.
- Solver paths contain no hash-map iteration, clocks or thread-dependent choices.
- Random numbers use a named, versioned generator and a printed seed.
- Results may differ between CPU types because faer selects SIMD at run time and `exp` comes from the platform. All maths goes through `sim-base::math`; a `reproducible` option switches to pure-Rust `libm` and disables faer.

**Unsafe**

RustSpice has about 200 lines mentioning `unsafe` in the Metal backend, 65 in core and 40 in CUDA. Its core and CLI modules use `deny(unsafe_code)` in only a few files.
Workspace default is `forbid`. The four exception crates declare their own lint table with `undocumented_unsafe_blocks` and `unsafe_op_in_unsafe_fn` denied, wrap handles in safe types, and test under Miri or sanitizers where the foreign code allows.

## 10. Lints and house rules

```toml
[workspace.package]
edition = "2024"
rust-version = "1.100"

[workspace.lints.rust]
unsafe_code = "forbid"
missing_docs = "deny"
unreachable_pub = "warn"
missing_debug_implementations = "warn"

[workspace.lints.clippy]
all = { level = "deny", priority = -1 }
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"
todo = "deny"
dbg_macro = "deny"
print_stdout = "deny"
print_stderr = "deny"
float_cmp = "warn"
too_many_arguments = "deny"
too_many_lines = "deny"
cognitive_complexity = "warn"
```

- Tests may unwrap (`clippy.toml`). `allow` needs a reason (`allow_attributes_without_reason`). Front ends allow printing.
- Function limit 100 lines, file limit 800 lines, checked by a `just` recipe. Exception: numeric model `eval`, with a written reason.
- `just` is the only entry point; CI calls the same recipes. Copy Termite's groups and naming (TM/justfile).
- `cargo-deny` from day one, modelled on TM/deny.toml.
- Docs: rustdoc on all public items, mdBook user guide, one page per analysis and device generated from descriptors, decision records. A difference list against ngspice is maintained by hand and tested by decks.

Current versions checked with `cargo info` on 2026-12-25: faer 0.24.4, libloading 0.9.1, thiserror 2.0.24, clap 4.6.10, proptest 1.12.0, criterion 0.8.2, insta 1.49.0, cargo-fuzz 0.13.2, cargo-nextest 0.9.154, cargo-deny 0.22.3, cargo-mutants 27.1.0, rayon 1.12.0, rustfft 6.4.1, num-complex 0.4.6, cranelift-jit 0.139.1, mdbook 0.5.4. RustSpice is on faer 0.20, whose memory-stack API (`GlobalPodBuffer`) is different in 0.24, so expect churn and keep faer private to one crate.

## 11. Testing and gates

| Layer | Content | Runs |
|---|---|---|
| Unit and snapshot | Lexer, AST, diagnostics (`insta`) | every PR |
| Device conformance | For every model and random bias: dual or difference check of G and C, KCL sum zero, charge consistency, temperature sweep, no NaN | every PR |
| Analytic | Dividers, RC, RLC, order of convergence, diode closed form, line reflections | every PR |
| Property | Card order, node renaming, series/parallel equivalence, time scaling, LU residual, AC against small-signal transient | every PR |
| Golden | Raw vectors from pinned ngspice, compared by numeric tolerance, breakpoint-aligned interpolation | every PR for the committed subset; full nightly |
| Mutation of tests | Change a device value and require failure (RustSpice `--teeth`) | nightly |
| Fuzz | Lexer, parser, expressions, rawfile, OSDI descriptor validation, whole small decks | short per PR, long nightly |
| TUI | Termite headless snapshots and pilot | every PR |
| Benchmarks | Solver, eval, whole decks; instruction counts for gating, time for trends | PR on core crates, nightly all |

Golden manifest per deck: ngspice commit, options, input hash, tolerance, reason for any waiver. ngspice is not installed here and we did not build it; building the pinned commit is an early task. `tests/` holds 140 `.cir` decks. Where ngspice is doubtful, an analytic or high-precision reference wins.

PR gate: format, clippy, docs without warnings, tests, `cargo-deny`, size limits, golden subset, no new unsafe crate. Coverage is reported, with a floor of 85 % on engine and syntax crates once the first slice lands.

## 12. Workstreams

### Frozen first (wave 0, one owner, sequential)

| Id | Interface | Crate |
|---|---|---|
| F1 | Ids, spans, diagnostics, errors, limits, cancel | `sim-base` |
| F2 | AST and expression tree | `sim-syntax`, `sim-expr` |
| F3 | Device traits, layout, stamps, descriptors, conformance kit | `sim-device-api` |
| F4 | Sparse pattern and LU trait | `sim-linalg` |
| F5 | Table info, sink, observer, store read interface | `sim-results`, `sim-base` |
| F6 | Analysis trait, transient step session, event kernel boundary | `sim-engine`, `sim-event` |

Wave 0 also creates every crate skeleton, all shared dependency versions, lints, `justfile` and CI. Otherwise parallel streams collide in the root `Cargo.toml` and `Cargo.lock`.
**Exit test:** a resistor, capacitor, diode and source deck runs `.op`, `.tran` and `.ac` from text to a raw file through all six interfaces. Changes after that need a decision record and one owner.

### Parallel streams

| Id | Stream | Crates owned | Needs | Can use a stand-in for |
|---|---|---|---|---|
| A | Language | syntax, expr, circuit | F1-F3 | devices: descriptor stubs |
| B | Solver | linalg | F4 | engine: matrix corpus |
| C | Engine | engine | F3-F6 | B: dense or faer |
| D | Basic devices | dev-basic, dev-line | F3 | engine: conformance kit |
| E | Results and measure | results, measure | F1, F5 | engine: synthetic waves |
| F | TUI | tui | F5 | session: replayed data |
| G | CLI, session, docs | session, cli, book | F1, F5, F6 | |
| H | Quality | golden, bench, fuzz | F5 | |
| I | Small signal | smallsig | C | |
| J | Bipolar and FET | dev-bipolar | F3 | conformance kit |
| K | MOS and BSIM | dev-mos | F3, dual probe | conformance kit |
| L | OSDI | osdi | F3 | dummy modules in ngspice `tests/osdi` |
| M | Mixed signal | event, xspice | F3, F6, C's step session | scripted analog |
| N | Scripting | control | A, E, G | |
| O | RF and gradients | rf, adjoint | C, I | |
| P | SOI and high voltage | dev-soi-hv | K | |
| Q | Numerical devices | cider | F3, B | |
| R | Bindings and GPU | capi, py, gpu | G | |

```text
W0 freeze
 |-- A language ----------------\
 |-- B solver --\                \
 |-- C engine ---+-- I small-signal -- O RF, gradients
 |-- D basic --/ |                 \
 |-- E results --+-- G session/CLI --+-- N scripting -- R bindings, GPU
 |-- F TUI ------/                  /
 |-- H quality (continuous) -------/
 |-- J bipolar
 |-- K MOS/BSIM -- P SOI/HV
 |-- L OSDI
 |-- Q CIDER (after B)
 '-- M event/XSPICE (coordinator after C)
```

Critical path: W0, C, I, N. Longest single stream: K then P.

| Wave | Streams | Release meaning |
|---|---|---|
| 0 | Freeze, vertical slice | internal |
| 1 | A B C D E F G H | Usable SPICE for op, dc, tran with TUI |
| 2 | I J K L, finish A | RustSpice parity except RF and gradients; foundry models |
| 3 | M N O | RustSpice parity; mixed signal; scripts |
| 4 | P Q R | Full ngspice list |

On a four-core machine, run at most three or four compiling streams at once, each with its own target directory. More streams wait on the compiler.

## 13. Evidence probes

| Probe | Path | Result |
|---|---|---|
| Interfaces | `<audit>/apiprobe` | 2 of 2 tests pass. One `eval` per device solved a diode operating point, gave the AC pole within 1e-9, and stepped backward Euler, with no analysis-specific device code |
| Solver | `<audit>/faerprobe` | Table in section 5 |

Run either with `CARGO_TARGET_DIR=<audit>/target-architecture`.

## 14. Risks

| Risk | Response |
|---|---|
| ngspice parity is open ended (compatibility modes, 150 commands, BSIM versions) | Publish a parity matrix; every item has a deck and a status |
| Dual-number BSIM4 may be too slow | Measure before stream K commits; hand derivatives remain possible |
| Interface F3 frozen too early | Prototype MOS1 (Meyer), a delay line and an OSDI module against it in wave 0 |
| f/q form differs from ngspice step by step | Compare converged waveforms, not steps |
| Own LU has numerical corner cases | Residual check, full re-factor, faer as a second opinion in tests |
| faer API changes | One private wrapper |
| Native OSDI crash | Validation, plus a documented option to run the engine in a child process later |
| Termite chart is not a waveform viewer | See `termite-tui.md`; our own widget over the pyramid |

## 15. Open decisions for the user

1. Product and crate name.
2. Licence. Recommended: MIT OR Apache-2.0, with model notices kept separately.
3. Whether loading compiled Verilog-A by default fits "fully in Rust".
4. Whether loading existing XSPICE `.cm` binaries is needed.
5. Whether CIDER and GPU batches are required for 1.0.

Existing Rust simulators on crates.io include `ngspice-rs` 0.4.0, `thevenin` 0.5.0 and `dune-core` 0.12.1 (BSD-3-Clause, the last also ECL-2.0). Their claims and quality were **not checked**. A short look before wave 0 is worthwhile; the plan does not depend on them.

## 16. Not verified

- ngspice was not built or run; statements come from its source.
- RustSpice was not built here. Its performance figures were not reproduced.
- No parallel, complex or block-triangular solver measurement.
- No cost estimate for dual-number BSIM models.
- GPU, Python and Windows builds were not examined.
