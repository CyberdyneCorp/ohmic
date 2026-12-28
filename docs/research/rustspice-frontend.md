# RustSpice frontend audit

A record from December 2026, before the first code of Ohmic, and not updated since. The [plan](../plan.md) has the present state.

Source: `<ref>/RustSpice` at c4bbb8b. Paths abbreviated: `core/` = `crates/rustspice-core/src/`, `cli/` = `crates/rustspice-cli/src/`.
Method: source read, plus black-box runs of a debug `rustspice` binary built with Rust 1.100.1 (the pinned 1.100.0 toolchain has no cargo on this machine).
Probe decks: `<audit>/fe-decks`. **[ran]** marks behaviour observed by execution.
Not done: ngspice is not installed here, so no differential run; `bench-suite`, the unit tests, macOS/GPU paths and OSDI library loading were not executed.

Status words: implemented / partial / stub / absent. "Silent" = accepted, exit 0, no diagnostic, even with `--strict`.

## 1. Elements (`parse_statement`, core/netlist.rs:4943-6615)

| Letter | Form | Line | Status | Gaps |
|---|---|---|---|---|
| R | value, `r=`, model with `l= w=`; m tc1 tc2 temp dtemp | 5348 | implemented | R=0 becomes 1e-6 ohm with a warning; `ac scale noisy` ignored with warning, `tce` ignored with warning; behavioural `R='f(v())'` refused [ran]; model has only rsh/narrow/short/defw |
| C | value, `c=`, model; ic m scale tc1 tc2 temp dtemp | 5428 | implemented | no behavioural C / Q=; ic only under `uic` |
| L | value, `l=`; ic m tc1 tc2 temp dtemp | 5511 | partial | no inductor model (`.model L` ignored with a warning); nt, scale ignored |
| K | exactly two inductors | 5735 | partial | no K with 3+ inductors |
| E | linear, POLY(1) | 5580, 5642 | partial | POLY(n>1), `vol=`, `value=`, TABLE, LAPLACE refused [ran: misleading "unknown parameter `in`"] |
| G | linear with m, POLY(1) | 5580, 5776 | partial | as E |
| F, H | linear | 5678 | partial | POLY refused |
| V, I | DC, AC mag phase, waveform; V also portnum z0 | 5807, 5898 | implemented | see section 4 |
| P | RF port: portnum z0 (complex), type=dc/sine/twotone, freq/dbm/phase(2), z_hN, gamma_hN, z_file | 5837; core/rf.rs:140-218 | implemented | RustSpice-specific syntax |
| D | area pj m temp dtemp | 5926 | implemented | `off`, `ic` ignored with warning |
| M | 4 terminals, levels 1,2,3,4,6; w l m ad as pd ps nrd nrs temp dtemp; BSIM3/4 through OSDI | 5978 | partial | levels 8/49/14/54 need an external `.osdi`; no 5+ terminal MOS; `off`, `ic`, `delvto`, `geo` ignored with warning |
| Q | 3 or 4 terminals, area m; OSDI (VBIC) | 6076 | partial | Gummel-Poon subset only; `areab/areac/off/ic` ignored |
| J, Z | area m temp dtemp | 6177, 6228 | partial | single JFET / Statz MESFET model |
| S, W | model SW / CSW, on/off | 6278, 6312 | implemented | trailing junk silent [ran] |
| B | `V=` or `I=` | 6348; compiler core/devices_ext.rs:1007 | partial, defective | see section 5 |
| T | z0 with td or f/nl | 6396 | implemented | `ic=` and unknown keys silent [ran] |
| O | LTRA model | 6458 | implemented (parser) | model control flags honoured in name only |
| N | OSDI instance | 6492 | implemented | not executed |
| Y | Touchstone n-port `file=` | 6537 | implemented | unknown `k=v` silently skipped (6570); in ngspice Y is a TXL line |
| X | nested, params, m | 3116-3312 | implemented | integer m<=64 copies; larger or fractional m uses probe + CCCS scaling |
| A, U, P-as-CPL, `.model` VDMOS/URC/TXL/CPL, XSPICE | - | 4406, 6607 | absent | A/U refused; those model types ignored with warning |

Undefined models and duplicate names are refused (6710, 5339).

## 2. Models (`parse_model_card`, 3676-4425)

| Type | Parameters honoured (core/diag.rs:595-660) |
|---|---|
| D | is n rs cjo vj m tt eg xti tnom bv ibv ikf isr nr fc jsw ns cjp php mjsw |
| R | rsh narrow short defw. C: cj cjsw narrow short defw tc1 tc2 tnom |
| NPN/PNP | is bf br nf nr vaf var ikf ikr ise ne isc nc rb rc re cje vje mje cjc vjc mjc fc tf tr eg xti tnom. Missing among others: cjs, xtf/vtf/itf, ptf, irb/rbm, xcjc, xtb, kf/af |
| NJF/PJF | vto beta lambda rd rs is cgs cgd pb fc tnom; NMF/PMF adds b alpha |
| SW / CSW | vt vh / it ih, ron roff |
| LTRA | r l c g len; rel abs truncnr ... are listed as honoured (diag.rs:624) but never read by the reader (4375-4395): silent |
| NMOS/PMOS | levels 1,2,3,4(BSIM1),6; long list at diag.rs:643 |
| OSDI | any exported module; bsim3_va, bsim4va, vbic13* mapped by level (3696-3755); BSIM geometry binning (2844) |

`level`, `temp`, `xpart`, `wdf`, `dell`, `pbsw` are also accepted as honoured for MOS although no read site exists in the reader for the last five.

## 3. Dot cards

| Card | Status | Note |
|---|---|---|
| .op | implemented | |
| .dc | implemented | one or two nested sweeps of V, I, R or temp; exactly 4 or 8 fields; no model/instance-parameter sweep |
| .tran | implemented | tstep tstop tstart tmax uic; non-numeric fields ignored with a warning |
| .ac dec/oct/lin | implemented | fields after fstop silent [ran] |
| .noise | implemented | output v(a[,b]); extra field silent; no per-device contributions |
| .sp dec/oct/lin [donoise] | implemented | result only in `--sp-json`; rawfile stays empty [ran] |
| .hb fund nharm maxorder oversample | implemented (parser) | 1 or 2 tones |
| .pss fund tstab maxiter reltol method=shooting | implemented (parser) | |
| .loadpull / .sourcepull | implemented (parser) | port freq center radius/vswr_max rings ring_pts harmonic sweep_pin |
| .step | partial, defective | max 2 cards; `[param] name start stop step`, `dec`, `list`, `temp`, `pin_dbm`; see section 5 |
| .meas / .measure | partial | section 6 |
| .four | partial | 9 harmonics on tran/hb/pss, 4096 samples of the last period; `.fourier` name not accepted |
| .param, .params | implemented | forward references, cycles detected; no string or function-style params |
| .func | partial | top level only; inside .subckt the deck fails [ran]; not visible to B sources or .meas |
| .subckt/.ends/.global | implemented | nested definitions hoisted to global namespace (2331) |
| .model | implemented | |
| .if/.elseif/.elif/.else/.endif | implemented | 2671; usable per subcircuit instance; `.param` inside `.if` at top level is collected unconditionally (2364-2378): a `.param` in an untaken branch is applied, silent [ran] |
| .include/.inc/.lib/.endl | implemented | section 7 |
| .ic, .nodeset | implemented | `v(node)=num` only; no `.nodeset all=` |
| .temp | partial | one value; a list keeps 27 C with a warning [ran] |
| .options | partial | section 4b |
| .osdi, .pre_osdi | implemented (parser) | loads native shared libraries named by the deck during parsing (2509) |
| .control/.endc | stub | only `pre_osdi` acts; 16 output commands skipped with a warning; op, tran, let, alter ... refuse the deck (2228-2252) |
| .print .plot .probe .save .width .title | ignored, note only | `--strict` does not refuse them |
| .csparam, .hdl | ignored with warning | |
| .tf .sens .pz .disto | absent, refused | diag.rs:371 |
| .end | not a terminator | cards after `.end` are simulated, silent [ran]; ngspice stops there (ngspice/src/frontend/inpcom.c:1929-1935) |
| anything else | refused | |

## 4. Source waveforms

| Form | Status |
|---|---|
| DC, bare value, AC mag phase | implemented; `ac=foo` and `portnum=bad` silently dropped (4613-4675) [ran] |
| PULSE(v1 v2 td tr tf pw per) | implemented; the 8th (pulse count) argument is accepted and unused, silent (4802) [ran with --strict] |
| SIN(vo va f td theta phase), EXP, SFFM(vo va fc mdi fs phc phs) | implemented |
| PWL with r=, td= | implemented; no PWL FILE |
| AM, TRNOISE, TRRANDOM, EXTERNAL | recognised, refused (4876) |
| DISTOF1/2 | parsed and silently dropped (4676) |
| RF sine/twotone | implemented on P only |

### 4b. Options (netlist.rs:5285, 1839; diag.rs:434)
Honoured: `method=gear|trap`, `temp`, `tnom`, `gmin`, `scale`, `wnflag`. Everything else is ignored with a warning, including reltol, abstol, vntol, itl*, maxord, trtol, klu, savecurrents, seed. Tolerances are fixed (reltol 1e-6, vntol 1e-10, abstol 1e-12). A few print options give a note.

## 5. Expressions

Two separate engines with duplicated lexers and precedence parsers:

| Aspect | `.param`/`{}` (core/expr.rs) | B sources (core/devices_ext.rs:1007-1472) |
|---|---|---|
| Operators | ?: or and == != < <= > >= + - * / % unary ^ ** | same without % |
| Common functions | abs sqrt exp ln log log10 sin cos tan asin acos atan (arc* aliases) sinh cosh tanh floor ceil sgn/sign u/step uramp pow pwr pwrs atan2 hypot if/ternary_fcn limit, min, max | same; min/max take exactly two arguments |
| Only here | asinh acosh atanh int nint/round, n-ary min/max | v(n), v(a,b), i(vsource), time |
| User .func | yes | **no** [ran] |
| temper | constant 27 (expr.rs:44) | unknown identifier [ran] |
| hertz, ddt, idt, table, pwl, u2, ternary with units | absent | absent |
| Statistical gauss/agauss/unif/aunif | only when spread is zero, otherwise refused (408) | absent |
| Evaluation | text re-lexed on each call, `.func` bodies re-lexed per call (500) | AST with dual numbers, allocating a gradient Vec per node |

`log` means natural log in both. Not checked against each ngspice compatibility mode.

### Confirmed wrong or broken results (expected values are by hand analysis, not an ngspice run)
| # | Defect | Evidence |
|---|---|---|
| 1 | B source inside a subcircuit: `v(node)` is not mapped to ports or prefixed. If a top-level node has the same name the wrong node is read **silently**; deck gave 10 V where 2 V is right. Otherwise the deck fails | rewrite only maps tokens 1 and 2 (3562); `fe-decks/bsub_portname.sp`, `bsub_local.sp` |
| 2 | `V={v(in)*2}` refused: braces are evaluated as a constant first | 3094; `bbrace.sp` |
| 3 | `{temper}` is 27 even with `.temp 100`, silent | expr.rs:44; `temper.sp` gave 27 V |
| 4 | `.step` with `.ac` or `.dc`: only an operating point is run per point, no node values are output, requested analysis and `.meas` are dropped, `--raw` is 0 bytes, exit 0 even with `--strict` | cli/main.rs:1068-1076, cli/sweep.rs:366-391; `step_ac.sp`, `meas_in_step.sp` |
| 5 | `.step` with an ordinary `.tran` pulse fails "missing pull frequency" | sweep.rs:118-135; `step_tran.sp` |
| 6 | Cards after `.end` are simulated | `afterend.sp` |
| 7 | `.meas` naming op, noise, or an analysis not present is silently skipped | measure.rs:295; `meas_op_silent.sp`, `noise.sp` |
| 8 | `.sp` with `--raw` writes a 0-byte file, exit 0 | main.rs:1440-1485; `sp_raw.sp` |
| 9 | `.param` inside a false top-level `.if` still overrides the value; silent under `--strict`. R should be 1k (0.5 V) but 5k was used (0.167 V). ngspice's own rule for `.param` in `.if` was not checked | netlist.rs:2364-2378 runs before filtering at 2427; `c1.sp` |
| 10 | `--backend metal`, `--device cuda` on Linux without a GPU succeed with no message; the output names the GPU backend while no GPU exists | `bparam.sp`; `/dev/nvidia*` absent; cuda-simt delegates to the CPU (`crates/rustspice-backend-cuda-simt/src/lib.rs:169-171`) |

## 6. Measurements (cli/measure.rs)

| Form | Status |
|---|---|
| max min pp avg rms with from/to/td | implemented (111-141) |
| find X at=, find X when Y=val or Y=Z with cross/rise/fall=n or last | implemented (248-281) |
| param='expr' over earlier results | implemented (211) |
| probes v(a), v(a,b), i(x), vm vdb vp vr vi, mag db phase real imag, s(i,j), arithmetic of probes | implemented |
| trig/targ, when alone, integ, deriv, min_at/max_at, err/err1/err2 | absent, whole run aborts [ran for trig, when, integ] |
| analyses dc tran ac sp hb pss | implemented; op, noise silently skipped |

A failed measurement aborts the run with exit 1 (300) and so discards the rawfile, unlike ngspice, which reports a failed measurement and continues (ngspice behaviour from knowledge, not checked here).
Parsing happens at run time on lower-cased text saved as `Vec<String>` (core/rf.rs:28), so syntax errors appear only after the simulation and without a line number.

## 7. Includes and libraries (core/include.rs)
`.include`/`.inc file`, `.lib file section`, `.lib section`...`.endl`; quotes; path tried relative to the including file, then cwd; cycle guard on (file, section); depth 16; byte budget; UTF-16 refused, invalid UTF-8 only tolerated in comments and title.
Absent: `~` and environment expansion [ran], search path (sourcepath), compatibility modes (hs/ps/lt/ki/spe), `.lib file` without a section (refused [ran]), `.incl`, spinit.
Included lines are reported at the line of the top-level card (line 18), without file name: diagnostics for a PDK are nearly useless.
Lexical: line 1 always title; comments `*`, `;`, and `$` at token start; `+` continuation; `//` not a comment; `\\` continuation absent.
Suffixes: t g meg x k mil m u n p f a. `x`=1e6 gives a warning; ngspice `src/spicelib/parser/inpeval.c` has no `x` case.

## 8. CLI (cli/main.rs, rf.rs, bench/)

Global: `--device cpu|gpu|auto|metal|cuda` (also by env var), `--threads`, `--format text|json`, `-q/--quiet`, `-v/--verbose`.

| Subcommand | Flags |
|---|---|
| run NETLIST | --backend, --osdi*, --osdi-time-invariant, --raw, --stats, --sp-json, --sp-adjoint, --allow-dc-only-snp, --diff-pairs, --internal-points, --strict, --max-points, --max-result-mib, --max-subckt-depth, --max-expanded-cards, --max-expanded-mib; RF: --hb-json, --hb-adjoint, --hb-adjoint-json, --hb-adjoint-metrics, --hb-adjoint-peak, --adjoint-params, --adjoint-timing, --pss-json, --sweep-json, --hb-gmres-threshold, --soa, --soa-pdk, --strict-soa |
| adjoint NETLIST | --target-node, --osdi. DC gradients for R, diode is, MOS w/vto, OSDI w/l/m, I dc |
| codegen | --model diode, mosfet-l1, mosfet-ekv; --target msl, wgsl, cuda-tile, cuda-ptx, rust |
| bench-suite | --cases --group* --filter --family* --scale --reps --case-timeout --max-rss-mib --seed --fuzz-count --json --report --artifacts --ngspice --pin-cpu --no-timing --no-fuzz --teeth --list --allow-unverified --strict-unverified --families-only |
| bench-ngspice | --output --reps --json --ngspice --pin-cpu --no-timing --only --case-timeout, hidden --worker |
| bench-batch | --corners --mc-corners --diodes --mos-corners --mos-mc-corners --stages --reps --cpu-api-max and GPU caps |
| bench-ozaki | --reps |

No check/lint-only command, no interactive mode, no plotting, no CSV, no completions, no stdin deck, no batch of decks, no parameter override flag.

| Exit | Meaning |
|---|---|
| 0 | success (warnings included) |
| 1 | every parse, convergence, limit, --strict or SOA failure; no distinction; bench: a case failed |
| 2 | clap usage error; bench: usage or environment error, --strict-unverified |
| 74 | rawfile write failed (bench/rustsim.rs:57), JSON or stats write failures do not use it |
| 128+n | bench killed by signal |

| Output | Status |
|---|---|
| stdout text | summary lines; `.op` prints at most 15 nodes and no currents, without saying it truncated (main.rs:1119); .dc/.ac/.tran print no data |
| --format json | `rusteda.v1` run summary, no waveforms. Errors: JSON on stderr in JSON mode; Rust `Debug` text in text mode (`Error: ParseError { line: 3, ...}`, main.rs:267) |
| --raw | binary ngspice rawfile: op, dc, tran streamed, ac complex, noise (2 plots), single-tone hb and pss. Not .sp, not .step, not two-tone hb. ASCII writing not exposed |
| --stats, --sp-json, --hb-json, --hb-adjoint-json, --pss-json (`rustspice.*.v1`), --sweep-json (`rusteda.rf-sweep.v1`) | implemented |
| Touchstone export | absent; import v1/v2: S/Y/Z, RI/MA/DB, up to 32 ports. Noise data, [Matrix Format] Lower/Upper and mixed-mode order are not handled: unknown v2 keywords are skipped silently (touchstone.rs:180-217) |

## 9. Code quality

Good points worth keeping: refusal of unknown cards and parameters, coded diagnostics with a cap, explicit-stack subcircuit expansion with budgets, topological `.param` ordering, streaming rawfile with atomic publish, bounded recursion in expressions, the benchmark's independence from solver code.

| Problem | Evidence |
|---|---|
| Oversized files | netlist.rs 6732 lines (AST, numbers, preprocessor, expansion, cards, waveform evaluation, builder); bench/legacy.rs 7329; bench/mod.rs 4848; bench/oracle.rs 4306; bench/compare.rs 3629 |
| Oversized functions | parse_statement 1673 lines, parse_model_card 750, run_deck_inner 591, parse_hierarchy 502, compile_behavior_expr 466, parse_source_spec 379, expand_subcircuits 347, run_bench_ozaki 326; compile_netlist in soa.rs 1963 |
| Repeated `if let Some(&v) = kv.get("x") { m.x = v }` | 150 occurrences in netlist.rs; parameter names then listed a second time in diag.rs, and the lists have drifted (section 2) |
| Copy-paste | `.ac`/`.sp`/`.noise` sweep parsing three times (5056-5261); `r=`/`c=`/`l=` handling three times (5357, 5437, 5520); Q/J/Z bodies; `is_card` closure three times; error-issue loop three times; 105 inline `SimError::ParseError {` |
| Three number readers in core plus two in bench | netlist.rs:44, expr.rs:59, diag.rs:230; bench/meta.rs:288, bench/oracle.rs:510 |
| Two expression languages | section 5 |
| Stringly typed | netlist is re-tokenised from text at every stage; subcircuit expansion rewrites and re-joins strings, prints f64 back into text and parses again; probe and F/CCCS cards for m are synthesised as text (3273); .meas/.four stay raw strings; diagnostic codes are `&str` with a magic `"refuse"` code (4428); backend, codegen model/target and analysis kind are strings; element kind tags b'V'/b'L' |
| Name-based control flow | MOSFET polarity guessed from the first letter (6032); DC axis from first letter (main.rs:1187) |
| Duplicate-name check uses a 64-bit hash only (2025, 5339) | a collision would refuse a valid deck |
| Error handling | one `fatal` slot, so only the first error is reported (diag.rs:110); no spans, columns or file names; expression errors are `String`; CLI uses `Box<dyn Error>`; I/O errors become `ParseError` line 0 (2081) |
| Dead diagnostics | `step`, `meas`, `param` (partly) arms in audit_ignored_dot_card can no longer be reached (377-386) |
| Layering | production rawfile types and exit code live in `bench::` and are used by main.rs, raw_out.rs, rf.rs; the parser loads native libraries; `Netlist` is a flat 50-field struct with public fields |
| Long argument lists | run_deck takes 18 arguments, several `allow(clippy::too_many_arguments)` |
| Tests | few unit tests for the 6.7k-line reader (diag.rs 8, expr.rs 4, include.rs 3, sources_params.rs 15, resource_budget.rs 11; none in netlist.rs); reliance on the 878-deck corpus |

Silent acceptance list (no diagnostic even with --strict): text after `.end`; trailing junk on S, W, T, O; unknown keys on Y; `ac=` or `portnum=` with bad values; PULSE argument 8; DISTOF; extra `.ac/.sp/.noise` fields; `.meas` for unmatched analysis; `.step` replacing an analysis; LTRA control flags; unknown Touchstone v2 keywords; `.save/.print` are notes only.

## 10. Benchmark harness

33,046 of the CLI crate's 36,275 source lines (91 %), roughly 9,700 of them after the first `#[cfg(test)]`, are linked into the shipped binary.

| Module | Role |
|---|---|
| mod.rs | bench-suite engine: collects decks, runs both simulators as black-box subprocesses, interleaved timing, verdicts |
| meta.rs | parses `* bench.*` deck metadata |
| ngspice.rs, rustsim.rs | child runners: watchdog, RSS cap, signal cleanup, CPU pinning |
| rawfile.rs | rawfile reader/writer (shared with production output) |
| compare.rs | accuracy metrics and pass/fail classification |
| oracle.rs | independent dense LU, Newton, Radau IIA reference solver |
| families.rs, fuzz.rs | generated scale ladders, seeded random circuits, malformed-deck mutants |
| teeth.rs | perturbs element values to check that a pass is sensitive |
| stats.rs, report.rs, types.rs | statistics, JSON/Markdown |
| legacy.rs | separate six-benchmark ngspice comparison, 7.3k lines, with its own report writer |
| batch_gpu.rs, main.rs:485 | batched DC and Ozaki GEMM micro-benchmarks |

Corpus: 878 `.sp/.cir` decks in benchmarks/cases. Running the 378 capability decks here: 335 exit 0, 43 non-zero, nearly all deliberate refusals; numerical correctness was not judged. The README's pass figures (874 pass) are claims, not reproduced. The corpus did not catch defects 1 to 9 above (only one corpus deck uses `.step`).
The harness ideas and the corpus are valuable; they belong in a separate dev-only crate. Check deck licensing before reuse.
