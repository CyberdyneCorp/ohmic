# ngspice frontend and analyses: inventory

A record from December 2026, before the first code of Ohmic, and not updated since. The [plan](../plan.md) has the present state.

Source: `<ref>/ngspice`, github.com/imr/ngspice mirror, commit 69fd6d4 (2026-12-20), version "47+" (configure.ac:19). Everything below was read from source. ngspice was not built or run, so runtime behaviour and numerical quality are **unverified**. Paths without a directory are in `src/frontend`, `src/spicelib/parser` or `src/spicelib/analysis`.

Frequency: core = most real decks; common = regular use; rare = specialist; legacy = drop candidate. The rating combines a corpus count with judgement. The corpus is the 619 `.cir/.sp/.net/.ckt` files in `examples/` and `tests/`. It is biased toward control scripts and demos, and `examples/measure` alone inflates `.meas`; it is not a sample of user netlists.
Effort, in a clean Rust design that already has a sparse MNA core: S = days, M = 1 to 3 weeks, L = 1 to 2 months, XL = more than 2 months (person time, judgement only).

## 1. Dot commands

Card spellings: **66**. By status: implemented 59, partial 2, absent 5. By frequency: common 14, core 29, rare 21, legacy 2.
An unknown dot card is an error (inp2dot.c, end of INP2dot).

| Card | Status | Frequency | Effort | Evidence | Notes |
|---|---|---|---|---|---|
| `.title` | implemented | common | S | inpcom.c:1463 | overrides first line; last wins |
| `.end` | implemented | core | S | inp2dot.c:1297 |  |
| `.model` | implemented | core | M | inppas1.c / inp2dot.c:1194 | binning, AKO (ps), scoping in subcircuits |
| `.subckt` / `.macro` | implemented | core | L | subckt.c:210, inpcom.c:2935 | nested, params, `params:` keyword, m multiplier |
| `.ends` / `.eom` | implemented | core | S | inpcom.c:2935 |  |
| `.param` | implemented | core | L | numparam/, inpcom.c:5753 | reordered by dependency, multi-assignment split |
| `.csparam` | implemented | common | S | inp.c:1128 | param value exported as a vector to control scripts |
| `.func` | implemented | core | M | inpcom.c:4587 | textual macro expansion before numparam |
| `.global` | implemented | core | S | subckt.c:142-156 | INP2dot prints a stale "not yet implemented" (inp2dot.c:1320) |
| `.include` / `.inc` | implemented | core | M | inpcom.c:1520 | relative path + `sourcepath` search (inpcom.c:2072) |
| `.incpslt` | implemented | rare | S | inpcom.c:1533 | include under ps+lt mode, then restore mode |
| `.lib` / `.endl` | implemented | core | M | inpcom.c:4090, :553 | sectioned; plain include under lt/ps (inpcom.c:1481) |
| `.libsave` | implemented | rare | S | inpcom.c:4094 | writes expanded lib to a file |
| `.if` / `.elseif` / `.else` / `.endif` | implemented | common | M | inp.c:2240-2320 | evaluated after param substitution via atoi, so .lib and .include lines in every branch have already been read |
| `.options` / `.option` / `.opt` | implemented | core | M | inpdoopt.c:23, inp.c:1494 | see section 4 |
| `.temp` | implemented | common | S | inp.c:1268 | a single value; a list is not swept |
| `.ic` | implemented | core | S | inppas3.c:113 |  |
| `.nodeset` | implemented | core | S | inppas3.c:52 |  |
| `.control` / `.endc` | implemented | core | XL | inp.c:804-850 | hosts the whole nutmeg language; 443 of 619 corpus decks |
| `.save` | implemented | core | M | inp.c:2538, outitf.c:320-370 | all, allv, alli, none, nosub, nointernals, @dev[par] |
| `.probe` | implemented | common | M | inpc_probe.c:45 | rewrites netlist with 0 V sources; alli, I(R1), I(M4,3), Vd(...), P(...) |
| `.print` | implemented | core | S | dotcards.c:302 | batch only, ignored if -r rawfile given |
| `.plot` | implemented | common | S | dotcards.c:330 | ASCII plot in batch |
| `.four` / `.fourier` | implemented | common | S | dotcards.c:395 |  |
| `.meas` / `.measure` | implemented | core | L | measure.c:215, com_measure2.c | see section 5; refused in batch with -r (measure.c:242) |
| `.width` | implemented | legacy | S | dotcards.c:287 |  |
| `.sndprint` | implemented | rare | S | dotcards.c:366 | needs libsndfile + libsamplerate |
| `.sndparam` | implemented | rare | S | dotcards.c:359 | as above |
| `.op` | implemented | core | S | inp2dot.c:120 |  |
| `.dc` | implemented | core | M | inp2dot.c:280 | see section 2 |
| `.tran` | implemented | core | XL | inp2dot.c:405 |  |
| `.ac` | implemented | core | M | inp2dot.c:178 |  |
| `.noise` | implemented | core | M | inp2dot.c:19 |  |
| `.tf` | implemented | common | S | inp2dot.c:344 |  |
| `.sens` | implemented | common | M | inp2dot.c:455 | dc and ac |
| `.pz` | implemented | rare | L | inp2dot.c:243 |  |
| `.disto` | implemented | rare | L | inp2dot.c:142 | only 10 device families supply DEVdisto |
| `.sp` | implemented | common | M | inp2dot.c:1068 | trailing donoise flag |
| `.pss` | implemented | rare | XL | inp2dot.c:663, inp.c:829 | rewritten into the `pss` command |
| `.pac` | implemented | rare | L | inp2dot.c:732 |  |
| `.pnoise` | implemented | rare | L | inp2dot.c:897 | optional `cyclo` |
| `.pxf` | implemented | rare | M | inp2dot.c:989 |  |
| `.psp` | implemented | rare | M | inp2dot.c:815 |  |
| `.hb` | implemented | rare | XL | inp.c:818 | works through the `hb` command; the separate dot_hb() (inp2dot.c:1104) is dead, WITH_HB is defined nowhere |
| `.qpss` | implemented | rare | XL | inp.c:844 | command alias |
| `.hbosc` | implemented | rare | L | inp.c:846 | command alias |
| `.phasenoise` | implemented | rare | L | inp.c:848 | command alias |
| `.prot` / `.unprot` | partial | rare | S | inp.c:1640 | only suppresses listing output |
| `.sens2` | absent | legacy | - | inp2dot.c:583 | parser under WANT_SENSE2, but no SEN2info exists in src |
| `.hdl` | absent | rare | S | inpcom.c:1499 | warned and dropped |
| `.biaschk` | absent | rare | M | inpcom.c:1510 | warned and dropped |
| `.distribution` | absent | rare | S | inpcompat.c:259 | PSpice Monte Carlo, commented out |
| `.backanno` | absent | rare | S | inpcompat.c:1767 | LTspice, commented out on purpose |

Not present at all (no handler found): `.step`, `.alter`, `.data`, `.mc`, `.wcase`, `.stb`, `.envelope`, `.sweep`. `typesdef.c:74,158-166` registers plot types envelope, sweep, sweepwave and eye, and comments mention `com_sweep` and `com_stb`, but no such commands exist in this tree.

Corpus deck counts (files containing the card): end 563, control 443, model 341, tran 193, subckt 167, include 151, print 134, options 129 + option 85, param 77, dc 55, ic 34, save 30, csparam 28, plot 21, lib 18, ac 16, temp 14, op 13, global 10, probe 9, pz 9, meas 6 + measure 5, sp 5, if 5, func 5, tf 3, sens 3, noise 2.

### Element letters handled by the parser (inppas2.c)
R C L G E F H D J Z M N(OSDI) O V I Q T S W U P Y K B, plus A (XSPICE code models) and X (expanded before parsing). 26 letters in all. U is both URC line and, under ps, PSpice digital device (udevices.c, 4631 lines).

## 2. Analyses

Registered in analysis.c:34-60. 11 analysis engines are registered by default (AC, DC, OP, TRAN, PZ, TF, DISTO, NOISE, SENS, PSS, SP), plus the options pseudo-analysis. PSS and SP are on unless disabled (configure.ac:156-160). The harmonic-balance, quasi-periodic and oscillator engines are command driven and also live in dcpss.c.

| Analysis | Status | Frequency | Effort | Evidence | What it does / limits |
|---|---|---|---|---|---|
| OP | implemented | core | M | dcop.c, cktop.c:60-110 | Newton, then dynamic gmin, then "new" gmin, then Gillespie source stepping, then transient OP. spice3 gmin and source stepping if the steps option > 1 |
| Transient OP (`optran`) | implemented | common | M | optran.c (872 lines) | 6 flags; last-resort fallback in cktop.c |
| DC sweep | implemented | core | M | dctrcurv.c (625) | 1 or 2 nested variables: V source, I source, resistor, `temp` (dctrcurv.c:159-218). Linear steps only. No model or .param sweep |
| TRAN | implemented | core | XL | dctran.c (1086) | trap orders 1-2 with `xmu`, Gear 1-6 (nicomcof.c:34-64), LTE step control, breakpoints, uic, XSPICE event co-simulation, resume |
| AC | implemented | core | S | acan.c (455) | dec/oct/lin; `noopac` skips OP for linear circuits |
| NOISE | implemented | core | M | noisean.c, cktnoise.c:59-82 | adjoint solve; onoise/inoise spectrum and total; per-device breakdown via ptspersum. 32 device init files supply noise |
| TF | implemented | common | S | tfanal.c (175) | DC gain, input and output impedance |
| SENS | implemented | common | M | cktsens.c (1050) | DC and AC, by perturbation matrix over every device/model parameter; name filters |
| PZ | implemented | rare | L | pzan.c, cktpzstr.c (1242) | poles, zeros, both; transmission lines rejected (pzan.c:121) |
| DISTO | implemented | rare | L | distoan.c, cktdisto.c | harmonic or 2-tone Volterra; only MOS1/2/3/9, diode, BJT, VDMOS, JFET, MES, BSIM1 supply DEVdisto |
| SP | implemented | common | M | span.c (996), span.c:517-567 | S, Y, Z matrices from V sources with portnum/z0; noise gives Cy, NF, NFmin, SOpt, Rn |
| PSS (shooting) | implemented | rare | XL | dcpss.c:3555 | autonomous oscillator form: fguess, stabtime, oscnode, points, harmonics, sc_iter, steady_coeff |
| PAC, PXF, PNOISE, PSP | implemented | rare | L each after PSS | dcpss.c:600, 1227, 767, 1332 | conversion matrix around PSS |
| HB single tone | implemented | rare | XL | dcpss.c:1709, com_hb.c | `hb f0 K [points] [maxiter]`; dense complex solver, so size limited |
| QPSS two tone | implemented | rare | XL | com_qpss.c, dcpss.c:2211 | transient DFT for commensurate tones, or 2-D HB |
| QPAC, QPXF, QPNOISE | implemented | rare | L | dcpss.c:2574, 3056, 2682 | around the QPSS point |
| HBOSC, phase noise | implemented | rare | L | dcpss.c:3256, 3416 | autonomous HB; PPV based L(df) |
| Load/source pull | implemented | rare | M | com_loadpull.c | repeated transients |
| Two-port stability | implemented | rare | S | com_rfstab.c | K, mu, MSG, MAG from S vectors |
| Optimizer | implemented | rare | M | com_optimize.c | Nelder-Mead, max 16 parameters |
| Transient noise | implemented | common | M | trannoise/, trnoise source | white, 1/f, RTS as source waveforms |
| Monte Carlo / corner | script only | common | M | examples/Monte_Carlo | loops over `alter`, `altermod`, `mc_source`, statistical functions |
| SENS2 (transient sensitivity) | absent | legacy | - | no SEN2info in src | dead ifdefs remain throughout devices |
| Envelope, loop stability (stb), eye | absent | rare | - | only plot type names | |

The PSS/HB family is recent ("Enhancement-NNN" comments, 76 distinct numbers in src). dcpss.c is one 5255-line file. Corpus coverage is thin (pss 7 decks, hb 3, loadpull 3, hbosc 1, and none for qpac, qpxf, qpnoise, phasenoise, rfstab or optimize), and `tests/` holds no regression deck for them.

### Numerics under the analyses
| Item | Status | Freq. | Effort | Evidence |
|---|---|---|---|---|
| Sparse 1.3 direct solver (default at run time) | implemented | core | L | maths/sparse (9248 lines); cktntask.c `TSKkluMODE = CKTkluOFF` |
| KLU (built by default, opt-in with `.option klu`) | implemented | common | L | cktsopt.c, maths/KLU |
| Trap / Gear integration, predictor | implemented (predictor needs --enable-predictor) | core | M | maths/ni |
| Expression autodiff (symbolic) for B sources | implemented | core | M | inpptree.c PTdifferentiate |
| Vector math, FFT, polynomial fit | implemented | core | M | maths/cmaths, fft, poly |
| Line-search Newton, node damping | implemented, off by default | rare | S | cktntask.c:141 |
| OpenMP model evaluation | implemented | common | M | configure.ac:1379 (devices, not covered here) |

## 3. Analysis syntax
| Card | Syntax accepted (from inp2dot.c comments and code) |
|---|---|
| .op | none |
| .dc | src start stop step [src2 start2 stop2 step2] |
| .tran | tstep tstop [tstart [tmax]] [uic] |
| .ac, .sp | dec/oct/lin N fstart fstop (.sp: [donoise]) |
| .noise | v(out[,ref]) src dec/oct/lin N fstart fstop [ptspersum] |
| .tf | v(a[,b]) or i(vsrc), insrc |
| .sens | v(..)/i(..) [filters] [ac dec/oct/lin N f1 f2 or dc] |
| .pz | n1 n2 n3 n4 cur/vol pol/zer/pz |
| .disto | dec/oct/lin N f1 f2 [f2overf1] |
| .pss | fguess stabtime oscnode points harmonics sc_iter steady_coeff [uic] |
| .pac, .psp | the 7 PSS arguments, then dec/oct/lin N f1 f2 [maxsideband] |
| .pxf | the 7 PSS arguments, outnode, sweep, [maxsideband] |
| .pnoise | the 7 PSS arguments, outnode, insrc, sweep, [cyclo] |

## 4. Options

`OPTtbl` (cktsopt.c) has **100 entries: 59 settable, 27 read-only statistics, 14 accepted but not settable there**. The front end reads **175 further variables** through `cp_getvar`. Every `.options` key also becomes a shell variable (inp.c:1494), so `.options` and `set` overlap.

| Group | Count | Freq. | Effort | Keys |
|---|---|---|---|---|
| Tolerances | 13 | core | S | abstol reltol vntol chgtol trtol pivtol pivrel gmin gshunt epsmin ltereltol lteabstol ltetrtol |
| Iteration and homotopy | 8 | core | S | itl1 itl2 itl4 itl6 srcsteps gminsteps gminfactor noopiter |
| Integration and step control | 6 | core | S | method maxord xmu delmin minbreak newtrunc (newtrunc needs PREDICTOR) |
| Temperature | 2 | core | S | temp tnom |
| Convergence aids | 7 | common | M | nodedamping absdv reldv linesearch cshunt rshunt copynodesets |
| MOS defaults, legacy | 7 | legacy | S | defm defl defw defad defas oldlimit badmos3 |
| Solver | 3 | common | S | sparse klu klu_memgrow_factor |
| Performance, info | 5 | common | M | bypass trytocompact noopac keepopinfo indverbosity |
| XSPICE | 8 | rare | M | maxopalter maxevtiter noopalter ramptime convlimit convstep convabsstep autopartial |
| Statistics (read only) | 27 | common | S | totiter traniter equations originalnz fillinnz totalnz tranpoints accept rejected time loadtime ... acsolvetime |
| Accepted, no engine effect | 14 | legacy | S | itl3 itl5 cptime limtim limpts lvlcod lvltim (ignored); acct list nomod nopage node opts numdgt act through front-end variables (options.c:350-430) |

Defaults (cktntask.c): reltol 1e-3, abstol 1e-12, vntol 1e-6, trtol 7, chgtol 1e-14, gmin 1e-12, pivtol 1e-13, pivrel 1e-3, itl1/itl2/itl4 = 100, trap order 2, xmu 0.5, temp = tnom = 27 C, minbreak 1e-15, defl = defw = 1e-4.

**Bug to avoid copying:** `defas` writes `TSKdefaultMosAD`, not AS (cktsopt.c:119-120).

Front-end variables worth supporting (of the 175):
| Group | Freq. | Effort | Examples |
|---|---|---|---|
| Behaviour | core | S | ngbehavior scale scalm(unsupported, warns) seed/rndseed wnflag savecurrents interp autostop warn maxwarns num_threads sourcepath sim_status controlswait |
| Output format | core | S | filetype rawfile rawfileprec measureprec numdgt appendwrite wr_singlescale wr_vecnames wr_onespace measoutfile csnumprec units |
| Spectrum | common | S | specwindow specwindoworder nfreqs polydegree fourgridsize nperiods fournosave mtimeavgwindow |
| Netlist rewriting | common | S | no_auto_gnd no_auto_braces auto_bridge addcontrol xtrtol diode_rser diode_cj0 rshunt_value cshunt_value soacheck |
| Plot appearance | rare (X11/Windows) | drop or map to TUI theme | color* gridstyle plotstyle pointstyle xbrushwidth hcopy* svg_* gnuplot_terminal pyplot_* x11lineararcs wfont* |
| PSpice digital | rare | S | ps_* (10 keys) |
| Remote, help | legacy | drop | rhost rprogram remote_shell help* |

## 5. Measurements (com_measure2.c:214-268, measure.c)

Analyses accepted: `.meas` tran, ac, dc, sp (measure.c:149); the `meas` command also accepts fft (com_measure2.c:2035).

| Form | Status | Freq. | Effort | Notes |
|---|---|---|---|---|
| TRIG / TARG (delay) | implemented | core | M | VAL, TD, RISE, FALL, CROSS (n or LAST), AT |
| WHEN v=val, WHEN v1=v2 | implemented | core | M | |
| FIND x WHEN ..., FIND x AT= | implemented | core | S | |
| DERIV / DERIVATIVE | implemented | common | S | WHEN or AT |
| AVG, RMS, INTEG / INTEGRAL | implemented | core | S | FROM, TO |
| MIN, MAX, PP | implemented | core | S | |
| MIN_AT, MAX_AT | implemented | common | S | |
| PHASE_MARGIN / PHASEMARGIN, GAIN_MARGIN / GAINMARGIN | implemented | common | S | ac, sp or fft only (com_measure2.c:1231, 2423) |
| PARAM='expr', expr | implemented | core | S | second pass over results (measure.c:342, 452) |
| ERR, ERR1, ERR2, ERR3 | stub | legacy | S | "currently not supported" (com_measure2.c:2647) |

19 forms counted as distinct function types plus PARAM: 15 work, 4 are stubs. Corpus: trig 18, when 16, find 11, max_at 11, avg 10, max 10, rms 7, integ 7, param 7, pp 3.

## 6. Independent source waveforms (vsrcload.c, vsrc.c:13-51)

| Waveform | V | I | Freq. | Effort | Notes |
|---|---|---|---|---|---|
| DC, AC mag phase | yes | yes | core | S | |
| PULSE | yes | yes | core | S | 7th parameter is pulse count, but is PHASE under `xs` (vsrcload.c:140) |
| SIN / SINE | yes | yes | core | S | 6th parameter phase; FREQ defaults to 1/tstop |
| EXP | yes | yes | common | S | |
| PWL | yes | yes | core | M | `r=` repeat, `td=` delay |
| SFFM, AM | yes | yes | rare | S | SFFM order changed in 46: `FM` and `FC` exchanged (NEWS) |
| TRNOISE | yes | yes | common | M | white, 1/f, random telegraph |
| TRRANDOM | yes | yes | rare | S | uniform, gauss, exponential, poisson |
| EXTERNAL | yes | yes | common for library users | S | value from shared-library callback |
| SOUND (snd/file) | yes | no | rare | S | libsndfile |
| PORT (portnum z0 pwr freq phase) | yes | no | common for RF | S | |
| distof1, distof2 | yes | yes | rare | S | for .disto |

By `case` labels in the load functions, V has 11 waveform types and I has 9 (no sound, no port).
File-driven waveforms otherwise come from the XSPICE `filesource` model. Corpus: pulse 168, sin 54, pwl 46, port 11, trnoise 6, exp 5, trrandom 2, others 1.

## 7. Parameters, expressions, subcircuits

ngspice has **four separate expression engines** with different grammars and semantics. This is the main thing to design out, and also the main compatibility hazard.

| Engine | Where | Functions | Notes |
|---|---|---|---|
| numparam (`{}`, `''`, .param) | numparam/xpressn.c:91-95 | 37: sqr sqrt sin cos exp ln arctan abs pow pwr max min int log log10 sinh cosh tanh ternary_fcn agauss sgn gauss unif aunif limit ceil floor asin acos atan asinh acosh atanh tan nint vec var | `pwr(z,x)` = \|z\|^x here (xpressn.c, XFU_PWR), sign-preserving in B sources. `log` is natural log |
| B source / E,G,R,C,L expressions | inpptree.c:139-177 | 39 table entries incl. unary minus and 6 internal comparisons; `ternary_fcn` handled in the parser | adds u u2 uramp pwl ddt; variables time temper hertz; constants e pi; needs derivatives |
| nutmeg vectors | parse.c:325-384 | 60 table entries incl. `v` | complex, vector valued; see section 8 |
| script conditions, `$` substitution | control.c, variable.c, parser/ | | shell style: `$var`, `$&vec`, `$?var`, `$#var`, backquotes, globbing, history |

| Feature | Status | Freq. | Effort | Evidence |
|---|---|---|---|---|
| Params in any order, local/global scope, instance override | implemented | core | M | inpcom.c:5753, xpressn.c:293 |
| String params | implemented | rare | S | NUPA_STRING, xpressn.c:1755 |
| Statistical functions agauss gauss aunif unif limit | implemented | common | M | inp.c:2614-2653; a param holding one is turned into a .func so each instance draws again (inpcom.c:8461) |
| `vec()`, `var()` in .param | implemented | rare | S | NEWS 46 |
| Nested subcircuits, local models | implemented | core | M | subckt.c |
| Multiplier `m` through hierarchy | implemented | core | M | inpcom.c:4255 |
| Globals, automatic `gnd` = 0 | implemented | core | S | inpcom.c:1970, 2411 |
| Model binning, W/L seen through X calls | implemented (hs, spe) | common (PDKs) | M | inpcom.c:954, inpgmod.c |
| Expressions with `temper` re-evaluated on temperature change | implemented | common | M | inpcom.c:7527 |
| Behavioural R, C, L; E/G VALUE, VOL/CUR, TABLE, POLY, LAPLACE | implemented by text rewriting to B/E/F/A devices | core | L | comment block above inpcom.c:6234; :6298, :6580, :10088 |
| Current of any device `i(R1)` in .meas or B source | implemented by inserting 0 V source | common | M | inpcom.c:9085 |
| Unused model and subckt pruning | implemented | common (PDK speed) | S | inpcom.c:3320, 9836 |
| Comments: `*`, `;`, `//`, `$` (not in ps) | implemented | core | S | inpcom.c:3598-3664 |
| Suffixes t g meg k m mil u n p f a; RKM style 2k7, 4R7 under lt | implemented | core | S | inpeval.c; inp2r.c:82 |

Preprocessing is about 30 ordered text passes over a linked list of lines in `inp_readall` (inpcom.c:1064-1230). Order matters. inpcom.c is 10,521 lines. Fixed limits exist: 1000 libraries, 10000 parameters (inpcom.c:66-73).

## 8. Vector functions, operators and scripts

60 entries in `ft_funcs` (parse.c:325-384), 51 distinct operations after removing 9 aliases, plus 14 predefined user functions (cpitf.c:56-71: max min vdb(2) vi(2) vm(2) vg gd vp(2) vr(2)), 12 constants (cpitf.c:41-53: yes TRUE no FALSE pi e c i kelvin echarge boltz planck).

| Group | Count | Freq. | Effort | Names |
|---|---|---|---|---|
| Complex parts | 15 | core | S | mag magnitude abs ph phase cph cphase unwrap real re imag im conj j db |
| Elementary | 13 | core | S | log ln log10 exp sqrt sin cos tan sinh cosh tanh atan atanh |
| Rounding and shaping | 5 | common | S | pos nint floor ceil norm |
| Statistics and reduction | 9 | core | S | mean avg stddev vecmin minimum vecmax maximum length vecd |
| Random | 5 | common | S | rnd sunif poisson exponential sgauss |
| Construction, order | 4 | common | S | vector cvector unitvec sortorder |
| Calculus and signal | 8 | core | M | deriv integ interpolate fft ifft group_delay m3avg mtimeavg |
| Node accessor | 1 | core | S | v |

Names not present: asin, acos, ddt as vector functions (asin/acos exist only in numparam and B sources).
Special vector names: `all allv alli ally alle` (vectors.c:90), `plot.vec`, `@device[param]`, ranges `[lo,hi]` and `[[lo,hi]]`, `vs`.
FFT/PSD/spec windows: none rectangular bartlet(t) triangle hann hanning cosine hamming blackman flattop gaussian blackmanharris.

Commands: **150 distinct names** in `spcp_coms` (commands.c:117-755), some behind build flags (tcl, sndfile, pss, sp, osdi, xspice, devlib, tsearch). ngnutmeg has a 106-name subset. `pre_<cmd>` runs a command before the netlist is parsed (inp.c:870-890).

| Group | Count | Frequency | Effort | Commands (number = line in src/frontend/commands.c) |
|---|---|---|---|---|
| Analysis (stock) | 12 | core | S (wrappers; engines rated in section 2) | `op` 329, `dc` 360, `tran` 337, `ac` 356, `run` 532, `noise` 376, `tf` 333, `sens` 368, `pz` 364, `disto` 372, `sp` 351, `pss` 343 |
| Harmonic balance / quasi-periodic / RF design | 10 | rare | XL | `hb` 476, `hbosc` 468, `phasenoise` 472, `qpss` 452, `qpac` 456, `qpxf` 460, `qpnoise` 464, `loadpull` 448, `rfstab` 444, `optimize` 440 |
| Run control and debugging | 12 | common | M | `resume` 488, `reset` 528, `stop` 496, `step` 520, `status` 512, `delete` 516, `trace` 500, `iplot` 508, `save` 504, `where` 552, `state` 492, `optran` 737 |
| Checkpointing and state | 5 | rare | M | `snsave` 149, `snload` 153, `savestate` 480, `loadstate` 484, `wrnodev` 741 |
| Circuit management | 9 | common | M | `source` 581, `setcirc` 196, `remcirc` 524, `removecirc` 573, `circbyline` 157, `listing` 380, `edit` 384, `mc_source` 388, `inventory` 733 |
| Parameter alteration | 5 | core | M | `alter` 428, `altermod` 432, `alterparam` 436, `option` 141, `options` 145 |
| Vectors and plots | 19 | core | M | `let` 118, `unlet` 253, `reshape` 122, `display` 184, `destroy` 188, `setplot` 192, `setscale` 200, `settype` 689, `deftype` 165, `compose` 249, `cross` 321, `transpose` 209, `linearize` 721, `cutout` 725, `remzerovec` 257, `define` 126, `undefine` 325, `diff` 625, `setseed` 205 |
| Post-processing | 5 | core | M | `meas` 412, `fourier` 404, `fft` 396, `psd` 400, `spec` 408 |
| Text and data output | 8 | core | M | `print` 261, `write` 245, `load` 317, `wrdata` 221, `wrs2p` 225, `wrsnp` 229, `rdsnp` 233, `echo` 601 |
| Graphics | 6 | common | L (TUI replaces plot; keep files/gnuplot) | `plot` 174, `asciiplot` 241, `hardcopy` 237, `gnuplot` 213, `pyplot` 217, `bltplot` 170 |
| Audio | 2 | rare | S | `sndprint` 266, `sndparam` 270 |
| XSPICE events and plug-ins | 9 | common | M | `esave` 276, `eprint` 280, `eprvcd` 284, `edisplay` 288, `codemodel` 292, `osdi` 298, `osdi_bind` 302, `snp` 307, `use` 312 |
| Device/model inspection | 10 | common | M | `show` 416, `showmod` 420, `devhelp` 729, `check_ifparm` 746, `sysinfo` 424, `rusage` 609, `version` 621, `dump` 392, `mdump` 681, `mrdump` 685 |
| Control flow | 12 | core | M | `while` 633, `repeat` 637, `dowhile` 641, `foreach` 645, `if` 649, `else` 653, `end` 657, `break` 661, `continue` 665, `label` 669, `goto` 673, `cdump` 677 |
| Shell and variables | 18 | core | M | `set` 130, `setcs` 134, `unset` 589, `shift` 585, `alias` 161, `unalias` 593, `shell` 605, `cd` 613, `getcwd` 617, `history` 597, `rehash` 629, `strcmp` 693, `strstr` 697, `strslice` 701, `fopen` 706, `fread` 711, `fclose` 717, `quit` 577 |
| Remote / async / help | 8 | legacy | S (drop or replace) | `aspice` 536, `jobs` 540, `rspice` 544, `bug` 548, `newhelp` 556, `tutorial` 560, `help` 564, `oldhelp` 568 |

Notes: `state` says itself it is nearly unimplemented (com_state.c). `optimize`, `loadpull`, `rfstab` and the QP family have no users in the corpus. Most used commands in the corpus (decks): plot 308, set 205, let 130, tran 120, run 115, if 107, echo 101, rusage 87, dc 80, quit 75, op 71, print 53, save 37, setplot 31, shell 31, unset 30, meas 29, alter 28, ac 26, define 24, foreach 24, linearize 23, fft 22.

## 9. Compatibility modes (`set ngbehavior=...`, inpcompat.c:59-107)

11 flags plus "none". Matching is by substring, so any value containing the letter "a" turns on `a`.

| Flag | Status | Freq. | Effort | Effect |
|---|---|---|---|---|
| ps (PSpice) | implemented | core for vendor models | XL | whole transform in pspice_compat (inpcompat.c:664 on): TABLE to pwl, AKO models, MOS level 5/6/7/8 remap (6,7 to BSIM3 3.2.4; 8 to BSIM4 4.5.0), TEMP/VT/GMIN params, limit pwr pwrs stp if int functions, U digital devices, exp clamp, no auto-gnd |
| lt (LTspice) | implemented | core for vendor models | L | uplim/dnlim functions, ideal diode to sidiode, noiseless, .backanno, RKM values, power operator |
| hs (HSPICE) | implemented | core for PDKs | L | binning, wnflag, scale, m handling, power rounding, OP redone for each DC sweep step |
| spe (Spectre) | implemented | common for PDKs | M | like hs for binning and wnflag; forces ps, lt, ki, eg off |
| a | implemented | common | S | apply ps/lt transform to the whole deck, not only to included files |
| ki (KiCad) | implemented | common | S | /gnd and /0 become 0; plot naming |
| s3 (spice3) | implemented | legacy | S | skips E/G/R/C/L rewriting; MOS noise variant |
| xs (XSPICE) | implemented | rare | S | pulse and other source phase parameter |
| eg (EAGLE) | implemented | rare | S | raw file vector naming |
| mc (make check) | implemented | internal | S | all others off |
| ll | stub | legacy | - | "currently not used" |

hs and ps are exclusive (ps wins). Without lt, ps or s3 the sectioned `.lib` form is used (inpcom.c:1978).

## 10. Output formats and command line

| Output | Status | Freq. | Effort | Evidence |
|---|---|---|---|---|
| Raw file, binary and ASCII, real/complex, padded/unpadded, read and write, multi-plot append | implemented | core | M | rawfile.c:113-261, outitf.c:1009 |
| Streaming raw write during run (-r) | implemented | core | S | outitf.c:561 |
| `wrdata` column text | implemented | core | S | com_write_simple |
| Touchstone 1/2 read, N-port write; S/Y/Z, RI/MA/DB | implemented | common | M | postcoms.c:815, 1308 |
| Print tables, ASCII plot | implemented | core | S | postcoms.c:125, agraf.c |
| VCD of event nodes | implemented | common | S | `eprvcd` |
| gnuplot script + data; matplotlib script | implemented | common | S | gnuplot.c, pyplot.c |
| PostScript, SVG, HPGL, plot5 | implemented | common (SVG), legacy (HPGL, plot5) | M | display.c:97-124 |
| X11, Windows, Tk windows | implemented | replaced by TUI | L | display.c:55-87 |
| WAV audio in/out | implemented | rare | S | sndprint.c |
| .measure text file | implemented | common | S | measoutfile |
| Touchstone to Verilog-A model | implemented | rare | L | snp2va.c (vector fitting, needs openvaf) |
| CSV, HDF5, Parquet, PSF, FSDB | absent | - | S for CSV | no writer found |

25 vector types with units (typesdef.c:39-63).
Command line (main.c:706-722): -a -b -c -D -i -n -o -p -r --soa-log -s -t -h -v -f --version-small, and an undocumented `--completion -q`: 17 long options.
Start-up files: spinit, .spiceinit, SPICE_USERINIT_DIR.

## 11. Shared library API (include/ngspice/sharedspice.h, sharedspice.c)

**20 exported functions and 12 callback types.** Rating: common (KiCad, PySpice, Qucs-S and similar depend on it), effort M for a compatible C ABI over a clean Rust core. The client list is general knowledge, not taken from this tree.

| Group | Functions |
|---|---|
| Init (5) | ngSpice_Init 856, ngSpice_Init_Sync 826, ngSpice_Init_Evt 1393, ngSpice_nospinit 806, ngSpice_nospiceinit 816 |
| Control (5) | ngSpice_Command 1139, ngSpice_Circ 1249, ngSpice_running 797, ngSpice_Reset 1473, ngCM_Input_Path 1183 |
| Data (6) | ngGet_Vec_Info 1196, ngSpice_CurPlot 1286, ngSpice_AllPlots 1295, ngSpice_AllVecs 1319, ngSpice_LockRealloc 1458, ngSpice_UnlockRealloc 1465 |
| Events (4) | ngGet_Evt_NodeInfo 1443, ngSpice_AllEvtNodes 1450, ngSpice_Raw_Evt 1410, ngSpice_Decode_Evt 1422 |
| Callbacks (12) | SendChar, SendStat, ControlledExit, SendData, SendInitData, BGThreadRunning, GetVSRCData, GetISRCData, GetSyncData, SendEvtData, SendInitEvtData, SendRawEvtData |

Background control: any command prefixed `bg_` runs in a thread; `bg_halt`, `bg_pstop`, `bg_ctrl` are special (sharedspice.c:648-719). State is process global, so one circuit engine per loaded library.

Tcl module: tclspice.c, separate build, experimental by its own help text (configure.ac:177). Legacy, drop.

## 12. Tests usable as an oracle

| Set | Size | Use |
|---|---|---|
| tests/regression | 47 decks | parser, params, subckt, temper, sens, pz; many are self-checking scripts |
| tests/ others | 93 decks, 134 `.out` files in all | device I-V, filters, transmission |
| examples/ | about 480 decks (479 `.cir/.sp/.net`) | no golden files |
| paranoia_parallel | 215 decks | run under valgrind; checks logs, not numbers |

The check script removes every line matching a wide filter (including "time", "Index", "Error", "Warning", "trans", "Data") and then compares text (tests/bin/check.sh:22-45). Do not reuse it. Compare raw files with numeric tolerance instead.

## 13. Group ratings

| Group | Items | Core | Common | Rare/legacy | Effort for full parity |
|---|---|---|---|---|---|
| Dot commands | 66 | 29 | 14 | 23 | L, without the engines |
| Analyses, classic | 11 | op dc tran ac noise | tf sens sp | pz disto | XL |
| Analyses, periodic and RF | 15 | - | - | all | XL (one or more specialist milestones) |
| Options | 100 + 175 | 29 of OPTtbl | 42 of OPTtbl | 29 of OPTtbl | M |
| Measure | 19 | 11 | 4 | 4 stubs | M |
| Waveforms | 11 | 3 | 4 | 4 | S to M |
| Params and expressions | 4 engines | yes | | | L |
| Compatibility | 11 | ps lt hs | spe ki a | 5 | XL, open ended |
| Commands | 150 | 79 | 46 | 25 | L to XL |
| Vector functions | 60 | about 40 | about 20 | - | M |
| Output formats | 13 | 4 | 6 | 3 | M |
| Shared API | 20 + 12 | - | all | - | M |

## 14. Size of what is being replaced

src/frontend/*.c 68,455 lines; numparam 2,734; shell parser 2,621; plotting 9,174; spicelib/parser 12,201; spicelib/analysis 22,265; maths 22,653 without KLU plus 17,896 for KLU. About 158,000 lines in total, without devices, XSPICE, CIDER or OSDI. `ANALYSES`, `DEVICES` and the header comments in the tree were not used as evidence.

## 15. Not verified
- No build or run. Accuracy and convergence of the PSS/HB/QP family are unknown.
- Counts for core/common are judgement except where a corpus count is given.
- XSPICE code models, OSDI, CIDER and device parameters are outside this topic.
- GUI plotting code was listed, not read in detail.
