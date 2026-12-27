# RustSpice engine audit: devices and numerics

A record from December 2026, before the first code of Ohmic, and not updated since. The [plan](../plan.md) has the present state.

Source: <ref>/RustSpice at c4bbb8b, about 90k lines of Rust (edition 2021). Paths are relative to `crates/`; `core/` = `rustspice-core/src/`, `solver/` = `rustspice-solver/src/`, `cpu/` = `rustspice-backend-cpu/src/`.

Status words: **implemented**, **partial** (runs, with named gaps), **stub** (placeholder), **absent**.
Evidence marks: [probe] = I ran a deck; [code] = read only; [doc] = project claim, not reproduced.

## 0. Method and limits

- Built `rustspice-cli` (dev, `--locked`, cargo stable 1.100.1; the pinned 1.100.0 toolchain directory had no cargo): pass, 5m33s.
- Ran the tests of core, ir, macros and solver. All pass except `session_osdi_psp103_tentative_step_rollback_matches_direct_integration`, which panics because `.work/osdi/psp103.osdi` is not in the checkout (`rustspice-solver/tests/transient_session_rollback.rs:282`). This is a missing fixture, not a numerical failure; the test fails instead of skipping. CLI, bench and GPU tests were not run.
- No ngspice binary was available: **no numerical comparison with ngspice was made**. "Missing versus ngspice" lists for BJT and diode were checked against the parameter tables in `ngspice/src/spicelib/devices/{bjt/bjt.c,dio/dio.c}`; MOS3/MOS6 points against `mos3load.c`, `mos6temp.c`, `mos6load.c`. Other ngspice comparisons come from model knowledge.
- GPU (CUDA, Metal) not run. OSDI not run (no `.osdi` library available). Speed claims not reproduced.
- Probe decks: <audit>/decks-engine

## 1. Built-in device models

| Device | Status | What is really there | Main gaps |
|---|---|---|---|
| R, C, L, K | implemented | tc1/tc2, R and C models, mutual coupling | `.model L` only warned and ignored; 0 ohm becomes 1e-9 (core/soa.rs:698) while the warning says 1e-6 [probe] |
| V, I | implemented | DC, AC, pulse, sin, exp, pwl, sffm, am, port | trnoise, trrandom, external: only the keywords were found (core/netlist.rs:4432); no waveform generator seen [code] |
| E F G H | implemented | linear and POLY(1) (core/netlist.rs:5585, 5692) | multi-dimensional POLY; VALUE/TABLE/LAPLACE forms not verified |
| B source | implemented | forward AD with `Dual` (heap Vec per node, core/devices_ext.rs:673) | no `ddt`, `idt`, `table`, `pwl` names found in its parser; identifiers are `time`, `pi`, `e` only (`temper` is substituted earlier by core/expr.rs:44) |
| S, W | implemented | hard hysteresis, smooth form for negative hysteresis (core/devices_ext.rs:491-560) | switching events are not breakpoints |
| T lossless | implemented | Bergeron with history (core/devices_ext.rs:1479) | |
| O (LTRA) | partial | Bessel convolution; RC case replaced by a fixed 32-section ladder (core/soa.rs ~1400) | control options (truncnr, compactrel...) accepted, never read (core/diag.rs:628-630) |
| Touchstone n-port | partial | Y stamp for .ac/.sp/.hb | `.tran` refused unless `--allow-dc-only-snp`; no vector fit |
| Diode | partial | section 1.1 | |
| BJT | partial | section 1.2 | |
| MOS 1 | implemented | section 1.3 | no KF/AF |
| MOS 2, 3, 4 (BSIM1), 6 | partial | current equation only, section 1.3 | |
| JFET, MESFET | partial | section 1.4 | |
| URC, TXL, CPL, VDMOS, HFET1/2, MESA, JFET2, MOS9, BSIM2, BSIM3 (all), BSIM4 (all), BSIMSOI, HiSIM2/HV, VBIC, XSPICE, CIDER | absent | unsupported MOS levels are refused (core/diag.rs:703-713) | BSIM3/4, VBIC, PSP reachable only through OSDI |

### 1.1 Diode (core/ext.rs:200-340, cpu/simd.rs:83)

Has: IS N RS CJO VJ M TT BV IBV IKF ISR NR FC EG XTI TNOM, sidewall JSW NS CJP PHP MJSW.

Missing versus dio.c: IKR, NBV, tunnelling (JTUN JTUNSW NTUN XTITUN KEG), TLEV/TLEVC with CTA CTP TPB TPHP TCV TRS TTT TM, KF/AF, RSW, soft recovery (VP QPSCALE), self-heating (RTH0 CTH0), metal and poly overlap (LM LP WM WP XOM...).

Two implementations of the same physics: plain SoA loop, and `Junction` once any of RS/CJO/... is set. A third copy of the depletion capacitance sits inline in AC (solver/ac.rs ~420).

### 1.2 BJT (core/devices_ext.rs:26-265)

Has: Gummel-Poon DC core: IS BF BR NF NR VAF VAR IKF IKR ISE NE ISC NC, constant RB RC RE, CJE/CJC depletion, TF TR, EG XTI TNOM.

Missing versus bjt.c: XTB, RBM/IRB (base resistance modulation), XTF VTF ITF PTF, XCJC, the substrate junction (CJS VJS MJS ISS NS), quasi-saturation (RCO VO GAMMA QCO), KF/AF, TLEV and all T* coefficients, areab/areac, NKF, self-heating.

| Defect | Evidence |
|---|---|
| Unmodelled parameters are warned and dropped; the run continues | [probe] XTB RBM IRB VTF XTF ITF CJS KF AF |
| `NPN level=9` without an OSDI library runs silently as Gummel-Poon | [probe] no warning; `level` whitelisted in core/diag.rs, fall-through at core/netlist.rs:3731-3741 |
| TF charge Jacobian leaves out dQbe/dVbc in tran and AC, but HB adds it by finite difference, so the analyses are not fully consistent | [code] `charges_at`, solver/hb/devices.rs |
| Leakage temperature law uses the diode formula and no BF scaling | [code] |

### 1.3 MOSFET

| Level | Current | Derivatives | Charge | Noise | Verdict |
|---|---|---|---|---|---|
| 1 | full Shichman-Hodges, body effect, NSUB/TOX derivation (cpu/simd.rs:164-300, core/soa.rs:886) | analytic | Meyer (core/ext.rs:552) + junctions + overlap | thermal only | close to SPICE |
| 2 | re-derived from papers; VMAX vdsat by 48 bisection steps (core/mos_models.rs:582) | finite difference | Meyer | thermal | approximation |
| 3 | re-derived (Dang), clamps on fs and dL (core/mos_models.rs:745) | finite difference | Meyer | thermal | approximation |
| 4 BSIM1 | current only (core/mos_models.rs:869) | finite difference | **no gate capacitance** | thermal | not usable for AC or tran |
| 6 | alpha-power (core/mos_models.rs:933) | finite difference | Meyer | thermal | temperature law wrong |

- `evaluate` calls the current function 7 times with h = 1e-7 V, and a comment calls that "an exact Jacobian" (core/mos_models.rs:519-540). It also clamps gm and gds at zero.
- BSIM1 gate capacitance [probe]: gate driven through 1 Mohm at 10 MHz. Level 1 and level 3 give |V(g)| = 0.810; level 4 gives exactly 1.000, no gate load at all. Cause: `tox` is discarded for level 4 (core/netlist.rs:3822-3827), so the Meyer block is off.
- MOS6 temperature [probe]: drain current rises from 0.685 mA at 27 C to 0.747 mA at 125 C, while level 1 on a comparable bias falls from 0.422 to 0.320 mA. ngspice divides KC by T^1.5 (`mos6temp.c:164-166`); RustSpice applies only the level-1 threshold shift.
- `pbsw`, `xpart`, `wdf`, `dell` are listed as honoured (core/diag.rs:641,650) and never read; `pbsw` gives no warning [probe].
- "EKV" exists only as an IR code-generation example (`rustspice-ir/src/models.rs`), not as a simulatable device.

### 1.4 JFET and MESFET (core/devices_ext.rs:281-478)

- Shichman-Hodges / Statz current; junction and depletion capacitances. JFET parameter B warned as ignored; Statz charge not implemented.
- **No temperature scaling** [probe]: same deck at 27 C and 125 C gives an identical current (3.984080 mA). `temp`, `dtemp` and `tnom` are accepted without warning.
- `level=2` (Parker-Skellern in ngspice) runs silently as level 1 [probe].

## 2. OSDI and foundry support

| Item | Status | Evidence |
|---|---|---|
| Load OSDI 0.3 to 0.5 with dlopen | implemented | core/osdi.rs:645-855 |
| Parameters, aliases, setup, node collapse, DC/tran/AC/noise evaluation | implemented [code] | core/osdi.rs |
| `$limit` RHS correction | absent | `resist_limit_rhs_off`, `load_limit_rhs_*` declared, never used (core/osdi.rs:82-83, 292-293) |
| `$bound_step` | absent | `bound_step_offset` only declared (core/osdi.rs:282) |
| Operating-point variables | absent | skipped |
| Correlated noise | absent | node pairs only |
| Parameter derivatives | partial | central difference with full re-setup (core/osdi.rs:1410) |
| Evaluation reuse between similar devices | approximation | opt-in `--osdi-time-invariant`, 1e-6 V tolerance |
| `builtin_bsim4()`, `builtin_bsim_cmg()` | **stub** | core/osdi.rs:355, 458; `evaluate_compact` (557) is a toy velocity-saturation formula. Used only by a golden test (golden_verification.rs:309), but public |

Foundry-specific code inside the engine: level 8/49 to `bsim3_va`, 14/54 to `bsim4va`, BJT 9 to `vbic13_*` (core/netlist.rs:3696-3760); IHP SG13G2 limits compiled into the core watchdog (`ihp-sg13g2.soa.toml`); VBIC thermal pin found by name prefix (core/osdi.rs:1773); model-name matching in the HB code (solver/hb/adjoint/peaks.rs:32, solver/hb/devices.rs). docs/foundry-qualification.md reports 0.089% maximum deviation from ngspice [doc]; its live test is ignored by default.

## 3. Analyses

| Analysis | Status | Notes |
|---|---|---|
| .op | implemented | section 4 |
| .dc | implemented | secant predictor, per-point recovery |
| .tran | implemented | section 5 |
| .ac | implemented | dec/oct/lin, exact line models, OSDI capacitances |
| .noise | partial | one transposed solve; built-ins have thermal and shot only (solver/ac.rs:1606-1692), flicker only from OSDI, though the module header advertises flicker (solver/ac.rs:17); no per-source breakdown |
| .sp | implemented | S, K, MAG/MSG, NF, NFmin, Rn, Gopt, mixed mode |
| .hb | implemented | 1 or 2 tones, direct LU or GMRES (> 2000 unknowns), source continuation; 35 iterations, absolute tolerance 1e-10 |
| .pss (shooting) | partial | driven circuits only; dense monodromy by finite difference, n+1 full periods per Newton step |
| PAC, PNOISE, phase noise, oscillators | absent | |
| .tf .sens .pz .disto | absent | refused with a fatal error (core/diag.rs:371) |
| .meas .four .step, load-pull | CLI level | outside the engine crates |

### Sensitivities

| Path | Parameters | Notes |
|---|---|---|
| DC adjoint (solver/adjoint.rs) | R, MOS w l vto kp, plain diode, V/I, OSDI by FD | no BJT, JFET, B source, or diode with RS/CJO |
| .sp / .hb adjoint (solver/adjoint/parameters.rs) | R C L T V I port MOS diode BJT OSDI | device laws by finite difference |
| Transient adjoint | absent | none found by search |

Check [probe], MOS level 3: adjoint dV/dW = -4.99207e4 against -4.9921e4 from re-simulation, dV/dVTO = 0.33982 against 0.33982. Both agree. The CLI printed no L sensitivity; for levels above 1 the code uses `-Id/L` for L and `Id/KP` for KP (cpu/simd.rs ~225-235), which are not the true derivatives of those models [code].

## 4. DC convergence

| Technique | Status |
|---|---|
| Newton with exact KCL residual test and step test (solver/nonlinear.rs:41-54) | implemented |
| `pnjlim` | implemented |
| `fetlim` | defined at cpu/simd.rs:11, **never called**, yet documented as used (solver/nonlinear.rs:2, solver/lib.rs:4) |
| `limvds` | absent |
| Voltage box limit from source rails, released after 16 iterations | implemented |
| LU reuse (Shamanskii) | implemented |
| gmin stepping, then source stepping, both adaptive | implemented |
| `.nodeset` | implemented; `off` ignored |
| Line search, pseudo-transient, per-device gmin | absent (HB has backtracking) |

`.options reltol abstol vntol itl* maxord cshunt` are ignored with a warning and tolerances stay fixed (core/diag.rs:434-480) [probe]. Only method, temp, tnom, gmin, scale are honoured. This blocks ngspice compatibility.

## 5. Transient (solver/transient.rs)

- Methods: BDF1, trapezoidal (default), variable-step BDF2. Gear orders 3 to 6 absent.
- Step control: divided-difference LTE on capacitor voltages, inductor currents and charges; reltol 1e-3, trtol 7, chgtol 1e-14; maximum step min(tstep, span/50).
- After a breakpoint: two BDF1 steps, BDF2, then trapezoidal.
- Good ideas worth keeping: LU factor cache on a quantised step ladder for linear circuits, quadratic predictor, streaming output sink, resource budgets, a session API with propose / accept / reject.
- Problem: the main loop and `TransientSession` (from line 1637) are **two copies of the integrator**.
- `check_touchstone` writes to stderr from library code.

## 6. Linear solvers and batch

| Solver | Status | Notes |
|---|---|---|
| Unrolled symbolic / Cranelift JIT | implemented | up to 8192 unknowns, 500k operations (solver/linear.rs:620-622) |
| KLU-class: BTF, AMD, Gilbert-Peierls, refactor | implemented | solver/klu.rs, 1362 lines, own code |
| faer supernodal | implemented | larger matrices |
| Dense LU | implemented | up to 48 unknowns |
| PCG (two functions) | dead code | called only from a test; both return `Ok(max_iter)` when not converged (solver/linear.rs:1414, 1485) |
| Iterative refinement, condition estimate | absent | |

Diagnostics are weak: many failures report `SingularMatrix { index: 0 }`, so the user cannot see the faulty node.

Batch DC (solver/batch_dc.rs, 312 lines): R, sources, plain diodes, MOS 1 and bulk junctions; other devices are rejected (core/ext.rs:640); corners that do not converge are redone on the CPU. CPU reference path tested here; CUDA and Metal not verified.

"SIMD" in the CPU backend is `pulp` dispatch around scalar loops. The WASM and CUDA-tile backends are prototypes that execute on the CPU [doc: docs/development-status.md].

## 7. IR and macros

- `rustspice-ir`: SSA graph, forward and reverse AD, folding/CSE/DCE, emitters for Rust, Metal, WGSL, CUDA. `rustspice-macros`: `#[spice_device]` lowers a small Rust subset (one straight-line body, `if/else` expressions, no loops, calls or model structs) and emits derivative code.
- **The production solver does not use them.** The generated kernels are referenced only by a golden test and as shader strings in the Metal and WASM backends. The IR diode has constant CJO and no limiting; the IR MOS has no body effect.
- The idea (one equation source, automatic derivatives, several targets) is right; the execution stopped at the demo.

## 8. Code quality

| Area | Finding |
|---|---|
| Structure | `DeviceSoaBuffer` has about 150 public fields mixing parameters, solver state, waveforms and RF data (core/soa.rs:123-324). `compile_netlist` is one function of about 1960 lines (core/soa.rs:1000). `solve_sp_metrics` is about 400 lines |
| Coupling | `ComputeBackend` takes the whole buffer, so every backend knows every device. A new device touches parser, diag whitelist, soa, simd, ac, noise, hb, adjoint |
| Duplicated physics | diode and MOS 1 exist in CPU loops, `ext`, AC, batch kernels, Metal, HB and IR. Physical constants differ between files (q = 1.602176634e-19 and 1.6021918e-19) |
| Duplicated logic | two `find_dc_current_cutset` with different tolerances and VCCS rules (core/soa.rs:585, unused, and 724); two expression parsers (core/expr.rs and core/devices_ext.rs:1007-1470); two transient loops |
| Silent acceptance | the parameter whitelist in core/diag.rs is maintained by hand and has drifted from the models (sections 1.2 to 1.4) |
| False comments | `AlignedVec` claims 64-byte alignment and is a plain Vec (core/soa.rs:19-35); fetlim; "exact Jacobian"; flicker noise; "three-tier" solver with six kinds |
| Panics | few: about 25 `unwrap`/`expect`/`unreachable!` in non-test core and solver code. Most rest on local invariants; core/netlist.rs:2367, 3198, 3436 and core/rf.rs:263 sit in input parsing |
| Unsafe | concentrated: about 65 lines in core/osdi.rs (needed for C ABI, mostly commented), 2 each in solver/linear.rs and solver/ac.rs (`LuRef::new_unchecked`), 5 lines in cpu/jit.rs |
| Unsound safe API | public safe `CraneliftTopologyJit::factor_and_solve` passes four slices as raw pointers to generated code without checking lengths (cpu/jit.rs ~788-806). A short slice gives out-of-bounds access [code] |
| Global state | `LOADED` OSDI registry (core/osdi.rs:652), global `osdi_log`, `FAER_EPOCH` (solver/linear.rs:386), `KLU_EPOCH` (solver/klu.rs:182). No `static mut` |
| API | flat positional arguments: about 20 `allow(clippy::too_many_arguments)` in core and solver; nodes are bare `usize`/`u32`; element lookup is a linear case-insensitive scan |
| Good parts | structured errors, resource limits, `#![deny(unsafe_code)]` in RF modules, `--strict` mode, useful solver regression tests |

## 9. What the new simulator should do

1. One device interface (parameters, setup, temperature, load, charge, noise, limits); every analysis uses it, including HB and adjoints.
2. One equation source per model, with AD or tested analytic derivatives. No finite differences in Newton.
3. Port BJT, diode, MOS 1/2/3/6, BSIM1-4, BSIMSOI, HiSIM, VBIC, VDMOS from the ngspice equations, one model per work package, each with golden data from ngspice over bias, temperature and geometry for I, G, Q, C and noise.
4. Generate the accepted-parameter list from the model definition. An unread parameter, unknown level or missing library must warn or fail.
5. Honour all ngspice tolerances and options from the first release.
6. One integrator (trapezoidal, Gear 1-6) with an accept/reject API used by both batch and co-simulation.
7. DC ladder: Newton with pnjlim/fetlim/limvds, gmin stepping (dynamic and true), source stepping, pseudo-transient.
8. One factorisation trait with typed state; report failing node names; KLU-class solver first, JIT and GPU later as optional crates.
9. OSDI in its own crate, the only place with C ABI unsafe code, including `$limit`, `$bound_step`, opvars and correlated noise.
10. Foundry mappings and SOA limits as data files, outside the engine.
11. Tests that need external fixtures must skip with a reason, not fail.
