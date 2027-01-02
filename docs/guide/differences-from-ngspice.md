# Differences from ngspice

Most netlists for the supported elements and analyses run unchanged. This page lists what does not. Another one shows what becomes of
each of the [example netlists of ngspice](../ngspice-examples.md), and a third one goes through [its manual](../ngspice-manual.md) item by item.

## Not supported

These are errors that name the statement, unless noted.

- In [scripts](scripts.md): drawing, text in backquotes, and less common commands, such as `iprint` and `aspice`.
- The XSPICE code models `d_process`, which starts another program, and `d_cosim`, which loads machine code. A
  [digital module in Verilog](verilog.md) needs neither. Ohmic has the [others](mixed-signal.md), without
  `model=1` of `mlin`, `model=2` and `3` of `cpmlin` and `msopen_model=2`, which have no published meaning there.
  `xfer` works in every analysis but `.tran` and periodic steady states.
- `.sens` by the matrices of a coupled line `P`, which gives a warning.
- Compiled models without their source. For `osdi` and `pre_osdi` Ohmic reads the [Verilog-A source](verilog-a.md#compiled-models) with the same name in a folder of the kit, and a note says which file that was.
  It never loads the compiled file. If there is no source, a warning says where it was looked for. A source of another version than the compiled file gives other results without a message.
- The MOSFET levels 60, SOI3, which is left out for its licence, and 73 with a `version` of 1.x. HiSIM_HV 1.2.4 has other terms than HiSIM2, among them duties
  on export and patents. Newer versions of BSIMSOI and
  [other open models](verilog-a.md#open-models-of-the-compact-model-coalition) run from their Verilog-A source. In the other direction, ngspice has neither the
  [IGBT](netlist.md#igbts) nor the [GaAs transistor `B`](netlist.md#gaas-transistors-of-pspice) of PSpice, which Ohmic has.
  Diodes have levels 1 and 3, the latter without metal and polysilicon over the junction: `lm lp wm wp xm xp xw` must
  be zero.
- The files of CIDER. [Diodes](netlist.md#diodes-from-their-doping), [bipolar transistors](netlist.md#transistors-from-their-doping) and
  [MOSFETs](netlist.md#devices-in-two-dimensions) from their doping work, but doping from SUPREM-3 is an error, and
  `save`, `print` and `ic.file` give a warning. `onecarrier` gives a warning, too: both carriers are always solved.
- [Transfer functions](netlist.md#transfer-functions) other than ratios of polynomials with a delay.
- Device quantities such as `@m1[gm]`, and expressions, in the results of `.tf`, `.sens`, `.pz`, `.sp`, `.stb`, `.pss`, `.hb`,
  `.pnoise`, `.pxf`, `.loadpull` and `.env`, and expressions of noise results, as in `onoise_spectrum*2`. These give a warning.

## Stricter

| Input | ngspice | Ohmic |
| --- | --- | --- |
| `1k5` | Reads 1k | Error |
| Parameter of an instance that its subcircuit does not have, `X1 a b res mult=1` | Ignored | No effect, with a warning. An error in the other [dialects](dialects.md) |
| Statement in a subcircuit, such as `.tran` or `.option` | Some have an effect | Error, but for `.save`, `.print`, `.plot`, `.model`, `.param` and the like |
| `isr nr alpha vk m` on the card of a JFET, `p2 q2 p3 q3 sw_et isnoisy` on that of a resistor | Ignored, with a message | The same, with a warning |
| Seventh value of `SIN` | Ignored | The same, with a warning |
| Unknown model or instance parameter | Often a warning | Error. Ratings such as `vds_max` without [`.option warn=1`](accuracy.md#ratings-of-devices), `rth0`, and data sheet entries such as `mfg` give a warning, since they cannot change the result |
| `auto_bridge_parm_d` | Does not find the parameter, and takes 3.3 V | The parameter gives the voltage of a 1 at [automatic bridges](mixed-signal.md#ports) |
| Digital node that gates and a source such as `E` read, with nothing analog there | A `bidi_bridge` with a singular matrix at the operating point, and 0 V | A `dac_bridge` |
| `family` in the `.model` of a gate, with `auto_bridge_...` | Crashed in both trials | Chooses the bridge |
| `adc_bridge` and so on at a node that is digital and analog, without a parameter `vcc` | 3.3 V, silently | 3.3 V, with a warning |
| The same in subcircuits with different values of `vcc` | All bridges of one kind have the voltage of the first | Each has that of the first element at its node |
| A node that only the ports of subcircuits name | Left out of the results | 0 V, with a warning |
| A node that only capacitors of 0 F reach | A warning about a singular matrix, then other ways to an operating point | 0 V, with a warning |
| Files in DSPF | Read by `.include` as a netlist: the lines with `*\|` are comments | The same, and `.parasitics` [lays them on a netlist](layout.md) |
| Files in SPEF | Not read | `.parasitics` |
| `.option rcfreq` | Not known | [Fewer resistors and capacitors](layout.md#fewer-resistors-and-capacitors) |
| Two `.option scale` with different values | The last one holds, without a message | The same, with a warning |
| A parenthesis in the middle of a statement that closes nothing | Ignored | Error. At the end of a statement it is a warning, like one that is never closed |
| `T` without `td` and `f` | A delay of 0.25 ns | Error |
| `T` with `z0` or `td` of zero or less | Negative values are accepted | Error |
| `level=4` or `5` without `tox` | Goes on without a gate capacitance | Error |
| `acm=10` of BSIM3 | Junctions of undefined size | Error |
| BSIM4 option that the version does not have, such as `mobmod=4` in 4.7 | The default value, with a message | Error |
| BSIM4 `nf` above 100000 | Accepted. With `sa` and `sb` the time grows with `nf` | Error |
| `alter` of `l` or `w` of a transistor with a [binned model](netlist.md#models-in-bins) | Changes to another bin, or goes on without a fitting one | Error when the size leaves the bin |
| `agauss` or `gauss` with a negative `sigma` | The nominal value | Error |
| `.option autostop` with a window such as `max v(a) from=1u to=3u`, or with `rise=last` | Goes on to the stop time for the window, and stops at the first event for `last` | Stops after the window, and goes on to the stop time for `last` |
| `.option autostop` without `.meas` | Stops after two points | Has no effect |
| `pd_max` of a power MOSFET with `.option warn=1` | Shows twice the power: 61.2 W at 25 V and 1.22 A, also without capacitances | 30.6 W, which is the voltage times the current |
| `id_max` and `idr_max` of a power MOSFET with `.option warn=1` | `id_max` is for the channel without the body diode, in both directions. `idr_max` is for the current in the forward direction, too | `id_max` is for the whole current of the drain. With `idr_max` each counts in its own direction |
| `.option warn=1` with parallel diodes, or `rth0` in a diode | Compares the current of all diodes with the rating of one; the power is shown as `inf` | Each diode has its share, and the power is a number |
| `.probe p(x1)` of a subcircuit some of whose current goes to ground inside | Measures the voltages from their mean, which is wrong when the currents do not add up to zero | Measures them from ground |
| `altermod dm file = name` | Leaves the first parameter of the card out | Takes all |
| `.meas sp` in a netlist | Prints no result | Measures the results of `.sp` |
| `unset notrnoise` | The sources stay without noise | They have noise again, as in the manual |
| `.option bypass` | Off unless it is set | On in transient analyses with 64 or more transistors of BSIM3, BSIM4, BSIMSOI or a large model in Verilog-A, with a [limit of its own](accuracy.md#transistors-at-rest) |
| `.option interp` with a start time | The first row is one step after the start | At the start |
| `snsave` with a circuit that has code models or lines | A file that `snload` cannot use, by its manual | Error |
| `.options seed=random` | A seed from the clock | Error |
| A parameter given twice in one statement, as in `D1 a 0 d area=1 area=2`, or a node given twice in `.ic` or `.nodeset` | The last value, silently | The last value, with a warning |
| Two models with one name | Takes the first without a message | The same with a warning. An error in the other dialects |
| A file whose name differs only in upper and lower case | Not found, unless the name is the text of a parameter, which it turns to lower case | Read, with a warning |
| Text in a parameter, `.param a="2k"`, within an expression such as `{2*a}` | Error | The number if the text is one, otherwise an error |
| Two subcircuits with one name | Takes the first, with a warning | Error. The same place in a file read twice is fine |
| `.temp` with several values | 27 °C with a warning, even beside `.options temp` | It has no effect, with a warning |
| `--param` or a sweep of a parameter that does not exist | | Error |
| Events in Verilog-A | OpenVAF refuses `cross`, `above`, `timer`, `transition`, `slew` and `last_crossing`. It compiles `absdelay`, but ngspice then has no delay, in `.tran` and `.ac` | [All of them work](verilog-a.md#events-and-waveforms) |
| Verilog logic | `d_cosim` with a library that Verilator or Icarus Verilog has compiled before | `.hdl "file.v"` and an `N` element read the [source](verilog.md); the page lists what of the language is missing |
| Modules with analog and digital parts | None. OpenVAF compiles only the analog subset | `.hdl "file.vams"` reads [Verilog-AMS](verilog-ams.md), with nets that carry real numbers (`wreal`) |
| Netlists for PSpice, LTspice and HSPICE | `set ngbehavior=...` rewrites their text, for one file with `ps`, for all with `psa` | One [dialect](dialects.md) for the netlist and all its files. `ngbehavior` in a script chooses that of netlists it loads |
| `.meas` `avg`, `integ` and `rms` | `avg` joins `from` to the second sample inside the window and leaves out the first; `rms` and `integ` use other sums where samples are equally spaced. With few points per window that is some per cent | Exact for straight lines between the samples |
| `.meas` with a complex signal | Takes the real part | The same with a warning; `mag(v(out))` or `vm(out)` is the magnitude |
| `.meas` for an analysis that is not requested | Silent or an error | Warning |
| A part of the circuit without a path to ground | An answer, at best with messages that a matrix is singular | An answer with a [warning](accuracy.md#parts-without-a-path-to-ground) that names a node, or an error |

## Different results

| Subject | ngspice | Ohmic |
| --- | --- | --- |
| `.stb` | No such statement; two runs of `.ac` and a formula do the same | [Loop gain](analyses.md#loop-gain) with its margins. Other simulators have an analysis of this name, or `.lstb`, with settings by name. Here negative feedback has a positive loop gain |
| `.pss` | Only in builds with `--enable-pss`, and only for oscillators. Goes on with a transient until the ends of the period nearly meet, and may then report a wrong frequency | Newton's method, also for driven circuits, with an error estimate and [stability](analyses.md#shooting). Amplitudes are complex, not magnitudes. An unknown node is an error |
| `.hb` | Not in release 47 | [Harmonic balance](analyses.md#periodic-steady-state) for one or two tones and for oscillators |
| `.pnoise` | Not in release 47 | [Noise around a periodic steady state](analyses.md#noise-around-a-steady-state), and phase noise of oscillators. The form of the statement is that of `.noise` with further settings by name, and not that of another simulator. With `f2` it covers [two tones](analyses.md#noise-with-two-tones), and it takes transmission lines |
| `.loadpull` | No such statement | [Load-pull and source-pull](analyses.md#load-pull) by harmonic balance, with one or two tones and tuners from files, in a form of its own. The browser draws its [contours](browser.md#contours-of-a-load-pull) |
| `.pac`, `.pxf` | No such statements | [Small signals around a steady state](analyses.md#small-signals-around-a-steady-state), from one product of the tones to another |
| `.env`, `vmrf` | No such statement and no such source | [Envelopes of modulated signals](analyses.md#modulated-signals) by harmonic balance, with the names of HSPICE where it has them |
| `.param` in a branch of `.if` that is not taken | Still applies | Has no effect |
| `.ends` with the name of another subcircuit | Accepted | Accepted, with a warning |
| `dtemp`, `tc1` and `tc2` on a resistor, capacitor or inductor whose value is an expression | Have no effect | Applied |
| `r = v(1) > 0.5 ? 1k : 2k`, an expression without braces or quotes | 1 Ω, without a message; in parentheses as a whole it works | The expression, as in `r = {...}` |
| `exp(x)` in an expression, with `ps` in `ngbehavior` | For `x` above 14, the straight line that goes on from there, so that `ln(exp(18))` is 15.6. A library for PSpice with charges such as `ln(1+exp(8*(v-0.9)))` loses most of its capacitance there: 14 % to 19 % in the gate currents of the demo `hv_converter` of KiCad | `exp(x)`. With a power of e in its place, the two agree within 0.013 % |
| `m` on a capacitor whose value is an expression | Makes the current far too small | That of `m` capacitors |
| An oscillator that nothing starts, such as a ring of equal inverters | Swings up from what its tolerances leave at the operating point | Can rest at the unstable operating point, and a [warning](analyses.md) says so. Start it with `.ic`; the periods then agree |
| `.ic` with `uic` at a capacitor given by an expression | The node starts at 0 V: the copy of its voltage that ngspice adds starts there | Starts from the given voltage |
| `ddt(x)` in an expression | A difference that lags by about a step: that of a 1 V sine at 1 kHz was 59 V/s at the crest | The derivative at the time shown |
| `ddt(x)` in `.ac` and the other small-signal analyses | 0 | `s x` |
| `hertz` in `.tran`, `.disto`, `.pz` and `.sens ... ac` | 0 or the last frequency used, without a message | [Error](netlist.md#sources-over-frequency) |
| `hertz` in an `.op` after an `.ac` | The last frequency of the `.ac` | 0 |
| `sqrt(x)` and `log10(x)` of a complex vector | The square root may be the other of the two, and the angle of the logarithm is not divided by `ln(10)` | The principal value of both in `.print ac` |
| `idt` and `sdt` in expressions, `flux=` of an inductor | Not known | [Work](netlist.md#elements) |
| `vc1 vc2` on the card of a capacitor, `il1 il2` on that of an inductor | Ignored, with a message | The coefficients of PSpice |
| Model beside an expression that varies, as in `R1 a b mod r={1k*(1+v(a))} w=1u` | Has no effect | The same, with a warning |
| `w` and `l` on a diode of level 1, or only one of them at level 3 | Have no effect | The same, with a warning |
| Breakdown of a diode | At level 1 `ibv` is the current at `bv` whatever the area is; at level 3 it counts per area. It is missed when `is` is not small: a tenth for `is=1e-4` and `ibv=1m`. In its example `pintest.cir` the diode has 0.24 V too much | `ibv` flows at `bv` per area, at both levels |
| `m` on a level 3 diode with `w` and `l` | Counts twice | Counts once |
| `.option scale` on `sa sb sd sc` of a BSIM4 transistor | Applies with version 4.5, but not with 4.6 to 4.8 | Applies with every version, as to the other lengths |
| `nf` of 3, 6 or 7 from an expression, as in `nf={n}`, beside `sa`, `sb` and `sd` | Rounding makes it a little more than the whole number, and the stress counts one finger too many: 1.2 % of the current for a transistor of SKY130 | The number given |
| `cta ctp tpb tphp` of a diode with `tlevc=1` | Count from 27 °C, whatever `tnom` or `tref` is | Count from `tnom` |
| `jsw` of a diode without `ns` | `n` in the exponential, but 1 in the temperature law. 3 % of that current for `tref=30` | `n` in both |
| Slope of `pow(x, 3)` and other odd powers of a negative number, for `.ac` | The wrong sign | The derivative |
| Slope of `x**2.6` for a negative `x` in the dialect `ngspice-hs`, where the power is that of `x**3` | 0 | The derivative of `x**3` |
| `.ac` of bipolar transistors, seen with `nkf` | Conductances not exactly the derivatives of its currents: up to 4 % off for those of GF180MCU | The derivatives |
| `pwr` of a port in a transient | The voltage can contain that of the source before it in the netlist | Only that of the port |
| `temp` and `dtemp` of a BSIM transistor | BSIM4 reads `dtemp` and does not use it; the others are errors | Applied |
| Element parameters on the card of a MOSFET | Defaults for the elements that do not give them. `m` has no effect | The same for `l`, `w`, `ad`, `as`, `pd`, `nrd` and `nrs`. Others have no effect, with a warning on a BSIM card and an error at levels 1 to 3, 6 and 9 |
| BSIM3 capacitances and conductances | Not exactly the derivatives of its charges and currents. Mostly the capacitances by the bulk voltage with `capmod` 0 and 3: up to 17 % off for small ones in the test suite of ngspice, and by a factor of 3 on one of 80 random cards | The derivatives |
| BSIM3 with `noimod` 2 or 3 where the flicker noise of the formula is negative | Too little noise, or not a number | No flicker noise |
| BSIM3 with `acm=2` and a given `pd` or `ps` below the width | The capacitance of the edge at the gate follows `pbsw` and `mjsw` | It follows `pbswg` and `mjswg`, as for longer edges |
| BSIM3 with `nqsmod=1` or `acnqsmod=1` | The channel fills by diffusion alone, because the drift term is divided by a wrong number | Both terms, as Berkeley wrote them |
| BSIM3 3.3 with `acm` | `cjswg` stays at its value for `tnom`, and `ijth` counts without the sizes that `acm` works out | As in 3.2.4: both follow |
| BSIM3 with `noimod` 5 or 6 and drain below source | Thermal noise rises with the reverse voltage | The same noise in both directions |
| BSIM4 conductances and capacitances in `.ac` and `.noise` | Not exactly the derivatives of its currents and charges: `gm` is up to 3 % off with `vtl`, and 14 % with `lambda` in 4.5; also those of the gate current into the bulk, and small capacitances in 4.5. On random cards, single conductances by the bulk voltage are 0.4 to 1.8 times the slope of its own current, and in one case 0.02 times | The derivatives |
| BSIM4 with `tnoimod=1` | Adds nodes for source and drain, with 1 mΩ if they have no resistance, only while `.noise` runs | Adds them for all analyses of a netlist that has one of noise. Without one, `alter` adds them when it gives such a resistance to a transistor that had none; a transient analysis that waits then has to start again |
| BSIM4 parameters outside their range, such as `a2=1.1` | Some are moved to the limit in the first analysis only, and never with `paramchk=0`. 4.5 and 4.6 keep a small `njs` and `njd` | Always moved to the limit, with a warning |
| BSIM4 with `diomod=0` and an exponent above 100 | The exponential grows without a limit | It goes on as a straight line |
| BSIM3 3.0 and 3.1 | `gmin` acts twice at each bulk junction. With `capmod=0` the capacitances in `.ac` are not those of its own transient. With 3.0, `noimod=2` adds 273.15 K twice, up to a factor of 2, and the current of a bulk junction stays constant above 0.5 V | `gmin` once, the same charges in both, the noise of the formula, and a junction current that goes on along its tangent |
| BSIM1 and BSIM2 in `.ac` | Capacitances that are not those of its own transient, wrong for a drain below the source and for a bulk in forward bias, and no negative conductances | The derivatives |
| BSIM1 and BSIM2 in `.noise` | Takes an unrelated number for `gm` and for the current | The noise of the formula |
| BSIM1 without a drain voltage | A current jumps at 0 V when the channel conducts well: 1 uA for a transistor of 20 um at 5 V. The transient of an inverter stopped there | Passes through zero. The current differs below about 0.1 V only |
| `gmin` of BSIM1 and BSIM2 | Acts twice at each bulk junction: 4 pA instead of 2 pA for a transistor with 1 V across both | Once |
| `xpart=0` on a card of BSIM1 | Any value, also 0, leaves the drain without a share of the channel charge | 0 gives it 40 %, like a card without `xpart` |
| BSIMSOI and BSIM3SOI in `.ac` | Capacitances by body and substrate are partly missing or lumped, and are not those of its own transient: 4.05 fF in place of 5.20 fF at the gate of a floating transistor with `soimod=1` | The derivatives, as its transient has them |
| A contact at the fifth node of level 57 | Has no effect: ngspice reads the nodes in the order drain, gate, source, substrate, body, temperature, contact | The contact, as in the manual and in the reference results of its own test suite |
| `m` of level 57 | The currents into the body are not multiplied like the others, so that a floating body gets another voltage: 0 A in place of 4 x 991 uA for a transistor with impact ionization | `m` transistors |
| Self-heating of levels 55 to 57 | The surface potential does not follow the heat in an operating point, but does in a transient: 72.0 uA and 65.0 uA for one transistor. Of eleven others, five were in a transient 11 to 30 % from the current that ngspice itself gives at the raised temperature. In reverse one slope has the wrong sign | Follows always: 65.1 uA. The eleven were within 1.4 % |
| Body of level 57 in strong forward bias | The charge jumps by 0.04 % where the effect of the body changes its formula, because a constant is rounded | No jump |
| Noise of levels 55 to 57 | The noise of the body current is at the wrong end when the drain is below the source. Flicker noise does not grow with `m`, and is not a number with `noimod` 2 or 3 below the threshold | At the end where the current flows, times `m`, and none where the formula gives none |
| `rdsw` with `prt` that make the resistance negative, levels 55 to 57 | A negative resistance | None |
| `debug=-1` on a transistor of level 55 or 56 | Changes the result of a transient | No effect |
| A body with 6 or 7 nodes and without `rbody` and `rbsh`, levels 10 and 58 | 1 Ω to the contact | 1 mΩ |
| `version` of HiSIM2 | 2.7 and any other become 2.8.0, with a message | An error; only 2.8.0 |
| HiSIM2 with `corsrd=2` and `rd` | Charges at the drain edge of the gate take a drain voltage that is lower by nearly `rd` times the current, which its own capacitances leave out. 0.4 % of the gate charge in one transistor at 0.9 V, and 8e-4 of the signal range in the transient of an inverter | The drain voltage of the other equations |
| HiSIM2 with `corsrd=-1`, `rsh` and `nrd=0`, its default | No current: 0 A in place of 869 uA in one transistor | Only `rsh` times `nrd` counts |
| HiSIM2 with `conqs=1` in `.ac` | Leaves out a part of the charges at the edges: 5.2 fF at a gate whose own charge has a slope of 20.5 fF | The derivatives |
| HiSIM2 with `corsrd=1`, `corecip=0`, `coqy=1` or `xqy1` in `.ac` | Capacitances that are not the slopes of its own charges, by 0.1 to 1.5 %, although the charges agree. The supply current of an inverter differs by 0.3 % | The derivatives |
| Conductances of HiSIM2 by gate and bulk with `cogidl` or `sc3` | Not always the slopes of its own currents: half of a small one by the bulk in its test suite | The derivatives |
| HiSIM2 with `coiigs=1` in `.ac` | Can count the slope of the gate current by the drain voltage twice: -36.1 pS in place of -18.1 pS in one transistor | The derivatives |
| HiSIM2 where strong inversion begins, and at tiny currents | The charge by the field along the channel, with `coqy=1`, and the delay of `conqs=1` jump | They move smoothly: a gate charge differs by 4e-4 there |
| HiSIM2 with `codep=1` and `coqy=1` | One end of the channel has a potential of zero, so that the charge has no meaning: 3.1 fC in place of 5.9 fC | The potential where the channel ends |
| HiSIM2 with `codep=1`, `coisub=1` and `ibpc1` | No operating point: the model divides by a potential of zero | `ibpc1` has no effect, with a warning |
| HiSIM2 with `codep=1`, `coiigs=1` and `coflick=1` | The gate current changes a number that flicker noise needs, up to a factor of 350 | Flicker noise does not depend on `coiigs` |
| HiSIM2 whose `muephl` or `muephw` makes the phonon mobility negative for a size, with a fractional `bb` | No result, with messages about floating-point exceptions | An error that names them |
| `version` of HiSIM_HV | 1.1 and 1.2 are release 1.2.4; 2.0 to 2.2 become 2.2.0 | An error; only 2.2.0 |
| HiSIM_HV with `cosubnode=1` and the drain below the source | Conductances and capacitances by drain and source are not the slopes of its own currents and charges: -2.70 uS in place of 1.44 uS at the source of one transistor. With tight tolerances the currents agree | The derivatives |
| HiSIM_HV with `subld1` in `.ac` | The currents of the four terminals do not add up to zero: 26 uS are missing from 3.9 mS at the source of one transistor, and noise differs with them | They do |
| HiSIM_HV with `codep=1`, `cordrift=0`, `rs` and `coisub=1` in `.ac` and `.noise` | Conductances that are not the slopes of its own currents: -739 uS in place of -1.75 mS from source to drain of one transistor, whose noise is 1.8 times too low with them | The derivatives |
| HiSIM_HV that heats itself, with a current through its junctions | Conductances and noise leave out that the heat changes the junction currents: 17.4 uS from gate to bulk, where its own currents have a slope of 6.17 uS | The derivatives: 6.17 uS |
| HiSIM_HV with `xqy`, where strong inversion begins | The charge by the field along the channel jumps: by 1.3 fC of 676 fC at the drain of one transistor | It moves smoothly |
| `lfalph`, `wfalph` and `pfalph` of HiSIM_HV | No effect | The exponent of flicker noise follows the size |
| HiSIM_HV with `corg=1` on the element alone | The card alone decides on the conductance, so that the gate is open: no operating point, or no current | The element counts, as with `corg=1` on the card |
| `coign=1` of HiSIM_HV | None of the noise that the channel induces reaches the gate | It is a current of the gate, as in HiSIM2 |
| Noise of `rsh` of HiSIM_HV with `cordrift=1` | None from the resistance of the source: 3.15 pA/√Hz at the source of a transistor with 250 Ω there | Of that resistance, too: 3.99 pA/√Hz |
| HiSIM_HV with `codep=1` that is off | A channel current below 1 pA is the rest of rounding errors, and scatters by 10 % from one voltage to the next | It is smooth |
| HICUM of type `pnp` | Only the current of `gmin`, or no operating point | The mirror of `npn` |
| `area` and `m` of HICUM | `area` scales a part of the model. `m` does not multiply the substrate, and is wrong with `ich` | Both are the number of transistors, with a warning for `area` |
| HICUM that heats itself without `cth` | Counts with 1 pJ/K, so that the heat lags by `rth` times that | The default of the authors, 0: the heat follows at once |
| HICUM with `favl` and without `qavl` | No operating point: it divides zero by zero | The avalanche current for a charge next to zero |
| `flcomp` of HICUM below 2.3 | The equations of 2.1 for any value, and a substrate transistor six times off at 27 °C | As the authors define it |
| HICUM in `.ac` | `gm` up to 2 % off, and the capacitances with `rbi0` or `flsh=1` are not those of its own transient | The derivatives |
| Shot noise of the base current of HICUM | The recombination part `irei` is left out inside and counts twice outside: up to 13 % | As the authors publish it |
| `pmf` at levels 2 to 4 | Behaves as `nmf` | A p-channel transistor |
| HFET, levels 5 and 6, whose drain is below its source | The ends do not exchange their roles | They do |
| `m` of a MESFET of levels 2 to 4 in a transient | Wrong currents, whose sum is not zero | That of `m` transistors |
| Several transistors of levels 2 to 4 | The iteration can stop too early | Goes on until all have converged |
| MESFET of level 4, and of 2 and 3 with the drain below the source, in `.ac` | No conductances of the channel, or wrong ones | The derivatives |
| `theta`, `alpha` and `zeta` of a MESFET | Level 3 ignores them, and its current below the threshold lacks the mobility: a factor of 5.6 with the defaults. Level 2 takes `theta` times the thermal voltage | As in the manual of the authors |
| Capacitances of MESFET levels 2 and 3 with an open channel | Run away to infinity | Stay finite |
| Gate charge of MESFETs of levels 2 to 4 and of HFETs in a transient | Each step counts with the capacitance at its end, so that gate currents come half a step late: 2.5 % of their peak with steps of 0.5 ps on edges of 40 ps | With the charge that belongs to the whole step |
| `gatemod=1` of an HFET | Leaves out `ggr`, and `a1` in reverse | Has both |
| `lambdahf` of a MESFET | Changes the output conductance twice as much, and the transconductance half as much, as the same `lambda` would | Like `lambda` |
| `trnoise`, `trrandom` | Other values in every run | The same values every time `ohmic` runs, other ones in every analysis of a script. At all `.step` points they are the same |
| `external` sources | ngspice asks the calling program for the value at each step, which it may repeat with a shorter one | The program sets [times and values ahead](../library/running.md#step-by-step-beside-another-program), and the time steps end at each of them. Without a program a source keeps its DC value, with a warning |
| A program in C | The shared library `libngspice` with its functions `ngSpice_...`, one circuit at a time, and callbacks for output | A [library](../library/c.md) with functions of its own, any number of circuits on any number of threads, and results as arrays, also for [Go](../library/go.md). Programs made for `libngspice` cannot use it |
| `agauss()` and other random functions | Other values in every run, unless `.options seed` is given | The same values every time, from seed 1. The numbers differ from those of ngspice for the same seed |
| `.func f(n) {v(n)}` called as `f(out)` | Reads the node `n` | Reads the node `out`. Reads `n` when the argument is a value, as in `f(3)`, and there is a node `n` |
| `limit(x, low, high)` | In a parameter another number: 4 for `limit(1,1,3)`. In a `B` source 0, without a message | `x` kept between `low` and `high` |
| `pi` in a parameter | Not defined, an error. `B` sources know it | 3.14159..., also when no `.param` defines it |
| `X1 a s r=5k` where `s` has the default `r=agauss(1k,10,3)` | Ignores the `5k` and draws from the default | `r` is 5k in this instance |
| Statements after `.end` | Read | Not read, with a warning |
| Bipolar excess phase `ptf` | Differs between AC and transient | One filter in every analysis |
| Gate charge of MOS levels 1 to 3, 6 and 9, and shares of drain and source in that of a MESFET | Capacitances added up over time | The same. `.options moscharge=conserving` stops the [drift of floating nodes](accuracy.md#charge-on-floating-mos-gates) |
| `rg`, `rb`, `rds`, `n`, `tt`, `jssw`, `pbsw` of MOS levels 1 to 3, 6 and 9, and `wd` of levels 1, 2 and 6 | No effect, with a warning | They act, as in PSpice and LTspice |
| `gm`, `gds` and `gmbs` of MOS levels 2 and 3, also in `.ac` and `.noise` | Not always the derivatives of the current: at 152 random points of level 3, 97 of `gm`, 32 of `gds` and 88 of `gmbs` were more than 1e-3 off | The derivatives |
| MOS level 2 with `vmax` below threshold | On some cards a current with a negative `vdsat`, far above the one of weak inversion. On about 1 card in 20 no operating point | The current of weak inversion |
| MOS level 2 with `vmax` and `gamma=0` | `vmax` has no effect | It limits the current |
| MOS level 2 with `vmax`, where the equation for `vdsat` has no solution by its closed form | Saturates at pinch-off: up to 0.03 % off in most cases, and 19 % close to the threshold with a bulk in forward bias | The solution. If there is none, which needs a bulk in forward bias, no current |
| MOS level 2 with a large `lambda`, where the channel gets shorter than the depletion layers | The current falls to a fraction: to a sixth with `lambda=0.2` and 2 um at 4.5 V | Goes on rising without a jump, by the published equation |
| MOS level 6 in `.ac`, `.noise` and `.pz` | No small-signal model and no noise | The derivatives of its currents and charges, and the noise of level 1 |
| `nrd` and `nrs` of MOS level 6 that are not given | 0, so that `rsh` has no effect | 1, as at the other levels |
| `kv=0` of MOS level 6 | A current without a drain voltage | An error |
| MOS level 9 with a channel shorter or narrower than 1 um after `ld`, `wd`, `xl` and `xw` | An error about a length or width below zero | Computed as level 3 |
| Flicker noise of MOS level 9 | Divided by the oxide capacitance twice, with the drawn width, whatever `nlev` says | As at level 3 |
| Flicker noise of MOS level 3 with `xl`, `xw` or `wd` | Without them in the size of the channel | With the size that carries the current |
| Noise of MOS levels 2 and 3 with `nlev=3` between `vdsat` and `vgs-von` | More, and a jump at `vgs-von`: up to 6 % at level 3, and 37 % in power at one point of level 2 with `gamma=1` | Continuous, and constant above `vdsat` |
| Flicker noise of MOS levels 2 and 3 in a transistor that is off | Follows the leakage of the drain junction, too | That of the channel |
| Fast feedback (`hfgam`, `hfeta`, ...) of a JFET of level 2 whose drain is below its source | Depends on which end is called the drain: the output conductance of one transistor was 32 times larger with the ends exchanged | Does not |
| Heat of a JFET of level 2 with `ibd` and `taud` in `.ac` | Follows the current of the gate breakdown, too, against its own `.dc` | That of the channel |
| Flicker noise of a MESFET, or a JFET of level 2, whose junction from gate to drain conducts | Counts the current of the junction, too | That of the channel, as for a JFET |
| Area of a MESFET as a bare number, `Z1 d g s model 2` | No effect; `area=2` works | The area |
| `inoise_total` | Too large where the gain changes: 12 % at 10 points per decade behind a single pole, 1.2 % at 100 | The integral of `inoise_spectrum`. `onoise_total` agrees |
| `uic` with voltages from `.ic` at a bipolar transistor with `cjs`, or at a `vdmos` | The substrate junction or the body diode starts without charge and pulls the given voltages away | Every charge belongs to the given voltages |
| `ic=` on a diode with `uic` | Read, but the diode starts from its node voltages | Starts from the given voltage |
| `adc_bridge` | Reacts at the end of the analog step in which its input passes a threshold, and can skip the unknown level | Finds the time inside the step, and always passes the unknown level |
| Pulse exactly as long as an inertial delay | Passes or disappears, depending on rounding | Passes |
| `dac_bridge` with `out_low` above `out_high` | Jumps | Moves at the slope that `t_rise` and `t_fall` give |
| `^` in PSpice netlists | A power | The exclusive or, as in the PSpice manual. `**` is the power |
| `table` in PSpice netlists | Rounds the corners, so that neighbouring segments both conduct at a corner | Straight lines |
| Ideal diodes of LTspice with `epsilon` | The current jumps at the end of the parabola | No jump: the parabola lies in the middle between both lines |
| `aswitch`, `pswitch` in `.ac` and `.noise` | The effect of the control has the wrong sign | Agrees with the slope of `.dc` |
| `lcouple` in `.ac` | Inductances act as capacitances | As in `.tran` |
| `inductoric` in `.ac` | Passes every frequency | An inductor |
| `capacitoric` in `.tran` | Can jump away from `ic` in the first step | Starts from `ic` |
| `multi_input_pwl` in `.ac` | No output | The slope of the table |
| `multi_input_pwl` with `"nand"` or `"nor"`, and `E` with `nand(n)` or `nor(n)` | Steps from point to point | Straight lines, as for `"and"` and `"or"` |
| `delay` in `.ac` and `.noise` | No output | The input with its phase shifted |
| `delay` shorter than the time step | Can stay at its starting value | Follows the input |
| `d_dt` with `out_offset` at an operating point | 0 | `out_offset` |
| `divide` with a small negative divisor | Another curve than for a positive one | The same curve, mirrored |
| `climit` whose limits have crossed | 0 | Halfway between the limits. If they are closer than twice the range, this becomes half their distance |
| `int` at its limit | A value that depends on the time step | The limit |
| `int`, `d_dt` without limits | Error | No limit |
| `cmeter`, `lmeter` of an element with `m` | Leave `m` out | Count every copy |
| `ilimit` near zero current | The current drawn from a supply jumps at twice `i_source_range`, which can prevent an operating point; the range of the source limit is `i_sink_range` | No jump; each limit has its own range |
| `oneshot` with `clear`, or triggered again while it falls | The output jumps | It moves within `fall_time` or `rise_time` |
| `oneshot`, `square`, `triangle` | Corners lie at the ends of time steps | Corners lie where they belong |
| `core` with `mode=2` | Needs the table, too | Does not |
| Code models with a memory | Go on from the state after the previous analysis in the netlist | Start anew in every analysis |
| `d_osc` and `d_pwm` | Ignore `rise_delay` and `fall_delay`. Start with an unknown level. With a moving control the edges drift: one that belongs at 2.40 us came at 2.08 us | Apply both delays, as the manual says. Start with the level that `init_phase` gives. Edges come where the phase puts them |
| `d_pwm` with a duty cycle near 0 or 1 | Stays between 0.01 and 0.99 | Goes from 0 to 1, where the output is constant |
| `d_ram` | Does not write at time zero, shows an unknown state until then, and drives its outputs while it is written even if not selected | Writes, and shows what it holds, from the start. Drives its outputs only when selected |
| `d_state` that leads to a state without a line | Goes on with zeros | Error |
| `d_lut` and `d_genlut` with too few entries or other letters | Accepted | Error |
| `d_fdiv` with a negative `i_count` | 0 | Error |
| `d_genlut` at `Z` when nothing else drives the node | Shows mostly 0 | Unknown |
| `adc_bridge` with one input and several outputs | Can skip numbers when the input is fast | Passes through all of them |
| `real_gain` | Leaves `ic` after twice its delay | After its delay |
| `real_to_v` | Comes close along a curve | Moves in a straight line within `transition_time` |
| `table2d`, `table3d` | Derivatives of a smoother curve than the output follows, so `.ac` differs from a small step. A table with 4 x 3 points crashed | Derivatives of the output itself. Tables from 2 x 2 points on |
| `filesource` | Before the first time the values of the second line, after the last time 0. `amplscale` and `amploffset` are needed | The first and the last values. They are 1 and 0 when not given |
| `sidiode` with a limit of the current | The slope drops where the bend towards the limit begins, though the manual asks for a smooth one | The slope has no jump |
| `sidiode` with `epsilon` and no `ilimit` | The current jumps at the end of the bend | No jump |
| `sidiode` without `roff` | 1 ohm | `ron`, as the manual says |
| `E` and `G` with `freq` | Straight lines of the real and the imaginary part between the rows, and the first and the last row outside | As in PSpice: straight lines of the decibels and the phase, and zero outside |
| `xfer` with a Touchstone file | Takes all frequencies for hertz | Uses the unit that the file names |
| Period of an oscillator with digital parts, `examples/mixed_oscillator.cir` with the output step of 1 ns | 147.92 ns, 1.3 % more than the exact 146.0846 ns; 146.30 ns with 0.1 ns | 146.069 ns; 146.084 ns with 0.1 ns. The edges of the two programs drift apart, so `tools/compare_ngspice.py` compares this deck with the exact solution |
| `xfer` in `.tran` | Goes on with the gain of the operating point, with a message | Error |
| `astate` in small-signal analyses | No output | The input |
| `astate` with 2 or 3 steps | Is 0 in the first steps | Has the value of time zero |
| Attenuation of `tline` and `cpline` | Half of the decibels given: 3 dB per metre take 1.5 dB | All of them |
| `tline` and `cpline` in `.op`, `.dc` and `.tran` | Without losses. `cpline` also ignores `ere` and `ero`, so that both waves travel as in the vacuum | With the losses and the speeds that `.ac` has |
| `cpmlin` in `.tran` with `tranmodel=1` | Both waves travel as in the vacuum | With their speeds at rest |
| Impedance of `mlin`, `cpmlin` and `msopen` | Takes 120 pi ohms for the vacuum, 0.07 % too much | 376.73 ohms |
| `mlin` with `disp=2` | Another factor in the formula of Yamashita: the effective permittivity is up to 3 % off | As published |
| `mlin` with `model=1`, `cpmlin` with `model=2` or `3` | Computes nothing from the sizes: 50 ohms and the permittivity of the substrate for `mlin` | Error |
| `cpmlin` with `model=0` | Impedances that do not fit the paper of Hammerstad and Jensen: for `w/h=1`, `s/h=0.3` and `er=9.8` 54.3 and 40.2 ohms, where its own `model=1` has 62.1 and 33.6. The permittivity of the odd wave is up to 4 % off for `s/h` above 0.5 | As published: 62.1 and 33.6 ohms. Both models agree within 0.4 % there |
| `cpmlin` with `disp=0` | The even impedance grows up to three times as fast as published: by 33 % instead of 15 % up to 20 GHz for these sizes with `h` of 1 mm. The cause is not known | As published by Kirschning and Jansen |
| Thickness `t` in the impedance of `cpmlin` | Left out with `model=0`, and counted in parts of the formula with `model=1`: 1 to 7 % too much | The wider strips of Jansen, throughout |
| `adc_bridge` and code models that switch at a threshold | Switch at the end of the time step that passes it: the output of one clocked modulator varies between 3.5 and 4.5 ns after the clock, and 12 % of its bits differ from an exact calculation | At the threshold, by a shorter step: always 3.5 ns, and 0.15 % of the bits |
| Short edges in front of an `adc_bridge` | A time step can pass over the edge, from 550.00 to 552.81 us in one example, so that the unknown level between the thresholds never shows | The bridge gives the level in between for the 40 ns that the edge takes |
| `bidi_bridge` with slow `t_rise` or `t_fall` | The current moves in a line and can overshoot: 8.2 V behind a bridge of 3.3 V with 20 ns, 10 kΩ and 1 pF. A released node falls at once | The current that the bridge can give moves in a line, so the node stays within the levels. A released node holds until that is less than its load. With the usual 1 ns both agree within 0.8 ns |
| `bidi_bridge` that leads to the analog side only, at a digital node that nothing drives | Pulls weakly to `out_low` | Lets go if `dir` says so. With `direction=0` it pulls weakly to both sides, and a warning names the node |
| `mlin`, `cpmlin` and `msopen` with `disp=0` and an effective permittivity below 1.021 | Values up to some frequency, then none | Error |
| `bidi_bridge` at an unknown level, with `drive_high` above `drive_low` | Pulls up like a strong 1 | Pulls to the middle, as with equal currents |
| `memristor` at `rmin` and `rmax` | Goes slightly beyond. In its example the voltage is 0.11 V of 4.2 V off | Stops there: 1.6 mV off |
| `ota` with `rin` or `rout` of zero | No operating point | Error |
| `d_dff` and `d_dlatch` when set or reset becomes unknown while the other is active | Repeats its output without `rise_delay`, which can bring a change forward | Nothing changes |
| `O` with `g` beside `c` | Error | Simulated |
| Noise of `O` | None | The thermal noise of `r` and `g` |
| `ic` of `O` with `uic` | The voltage at each end starts from its own `v` and the current of the other end | The wave that arrives is that of the other end, as in `T` |
| `Y` and `P` in `.ac` | `Y` acts like its resistance at rest, and `P` has no answer | The exact line |
| `P` in `.op` | ngspice 47 crashed on a simple deck | Works |
| Noise of `Y` and `P` | None | The thermal noise of `r` and `g` |
| Open wire of a `P` at the operating point | 0 V, which takes a charge | The voltage of a wire without charge between the others |
| Waveforms of `O` | Time steps can be too long for what comes back through the line. In [its examples](../ngspice-examples.md) it was up to 0.85 V of 5 V off against chains of 48 exact sections, also with `reltol=1e-4`, and missed edges | Within 25 mV there, apart from steep edges up to 0.2 ns early or late, or 35 ps with `reltol=1e-4` |
| Waveforms of `Y` and `P` | An approximation by a few exponentials; [off by up to 0.6 V in 1 V](accuracy.md#transmission-lines) with strong losses | The telegraph equations |
| `rs`, `gd` and `fgd` of `txl` and `cpl` | Unknown | [Losses that grow with the frequency](netlist.md#losses-that-grow-with-the-frequency) |
| Return nodes of `Y` and `P` | Ignored | Carry the current back, as in `T` and `O` |
| `r`, `l` or `g` missing in `txl` and `cpl` | Error | Zero |
| Currents of `Y` and `P` | `y1#branch1`, `i(p1)` | `i(y1#i1)`, `i(p1#i1_2)` |
| `.ic` with `uic` on the nodes of a `T` | The line starts at 0 V | The line starts from these voltages |
| Direct current in a loop of lines without `r` | Shared by `z0` | Shared by `z0 td`, the inductance of each line, as in a loop of inductors. The node voltages agree |
| Shorted `T` across a voltage source that is not 0 V at rest | A current of about 1e10 A | Error |
| `rel` and `abs` of lines, and `nocontrol`, `steplimit`, `compactrel` and others of `ltra` | Control the time steps | No effect, with a warning: `reltol` and `vntol` do |
| `urc` with `isperl=0` | Diodes without current | Capacitors |
| MOS bulk junctions in reverse | Constant current | Small slope, as in every other junction |
| Small signals of a `vdmos` | The slope of `rq` is missing, that of `theta` acts below threshold, that of `lambda` is wrong in reverse operation, the body diode conducts too much when it blocks, and with `thermal` the heat has the wrong sign | The slopes of the static current |
| Noise of a `vdmos` | Channel, `rd` and `rs` | Also `rg`, `rb`, `rds` and the shot noise of the body diode |
| Flicker noise of a `vdmos` with `m` and `af` other than 1 | `kf` times the current of all `m` transistors to the power `af` | `m` times the noise of one transistor, as for transistors drawn one by one: 4.3 % more voltage noise at one test point |
| Breakdown of the body diode of a `vdmos` | `ibv` is that of all `m` transistors, and is missed when the saturation current is not small | `ibv` flows at `bv` in each |
| Reverse operation of a `vdmos` with `lambda` | The channel generates power beyond `-1/lambda` volts | Its current stops at zero |
| `rshunt` | Also from the nodes inside devices, as behind the `rs` of a diode | From the nodes of the netlist, like `cshunt` in both programs |
| `m` in a `.model` of `R`, `C` or `L` | No effect, although its manual lets a model have the parameters of its elements | Holds for every element that gives no `m` |
| `dtemp` of a `vdmos` with `thermal` | Has no effect | Raises the ambient behind `rthca`, as `temp` does in both programs |
| Heat of a `vdmos` | Without that of `rds`; none at all if `rthjc` is not given | With it; `rthjc` is 1 by default |
| Recombination in a diode (`isr`) | `.ac` does not have the slope of `.dc`: 5 % too much at 0.6 V in one diode. In reverse the current does not grow with the depletion layer | The derivative, and a current that grows |
| A diode with `thermal` in `.ac` | Leaves out `cth0`: the temperature follows at once at any frequency | It follows as in `.tran` |
| `ibvl`, `nbvl`, `tikf` and `tbv2` of a diode | No effect, with a warning | They act, as in PSpice |
| Quasi-saturation (`rco`) of a bipolar transistor with `area` | The layer does not get the size of the transistor | It does |
| Quasi-saturation with a current out of the collector | `rco` is a plain resistor | The same equation in both directions |
| Quasi-saturation with `quasimod=1` | `gamma` lacks the factor of the third power of the temperature, and `vo` grows with the exponent `d` | As published: with this factor, and with the exponent `cn - d` |
| Quasi-saturation in `.ac` | Not always the derivative of its own `.dc`: 0.7 % off at one point in saturation | The derivative |
| `qco` in `.tran` | Changes the state of rest: 0.60 V instead of the 1.009 V of its own `.op` in one switch | Does not |
| Resistances of VBIC (`level=4`) that are not given or zero | `rci`, `rbi` and `rbp` are 0.1 ohm, and none is below 0.01 ohm | None |
| Currents of VBIC | Uses the constants printed in its description, whose `k/q` is 1.9e-6 larger | The constants of 2019, as everywhere: up to 5e-5 less current |
| `gmin` of VBIC, and of MOS levels 1, 3 and 9, with `m` | Once per element | Once per transistor |
| VBIC of type `pnp` with a temperature node, or with `td` | Not the mirror image of the `npn` one: 617 K instead of 2.2 K at one point, and ten times the current with `td` | The mirror image |
| Self-heating of VBIC in `.ac` and `.noise` | The heat has the wrong sign, against its own `.dc`: `gm` is 1e-15 S or negative in its example `vbic_ac_par.sp` | The slopes of the static current |
| Self-heating of VBIC with `rs`, `tnf`, `tnbbe`, `tvbbe1` or `tvbbe2` | Leaves out the heat of `rs`, and counts the other four twice | The power of all terminals, and each coefficient once |
| Noise of VBIC | The noise of `rs` and of the current into the substrate is listed but missing in the total, and that of `rbp` acts at the emitter | All parts count where they belong |
| `@q1[gm]` and `@q1[go]` of VBIC | Slopes by `vbe` with a constant `vbc`, and by `vbc`, so that `go` is negative | With a constant collector-emitter and base-emitter voltage, as for level 1 |
| Power such as `@q1[p]` of a bipolar transistor of level 1, a JFET, a MESFET, and MOS levels 1 to 3, 6 and 9 | With the series resistances | Without them, but with the layer of `rco`. That of VBIC has them |
| A node held only by a leakage or a small capacitance, behind 1 mΩ or less | The voltage loses digits: 2 % off at 1 mΩ and `gmin` in one test, more below, and then a singular matrix | Correct |
| `maxord` above 2 with `method=gear` | No effect, without a message: the results have the same digits with 2 to 6 | The same, with a warning. The formulas of a higher order give energy to an oscillation with little damping: with order 3 a resonator at 1 V grew to 5e15 V, and no step had a noticeable error |
| `.sens ... ac` | Keeps the operating point, so parameters that act through it are wrong or zero | Includes the shift of the operating point |
| `.sens` columns | Every parameter of every device; names of parameters to select some | Parameters that are given, sizes and temperatures; select with `.print sens` |
| A coupling beyond 1, or inductors with opposite signs | A message | A warning up to 1.1, an error beyond. In `.tran` such a circuit can grow without limit in both |
| `.sens` by `area`, `bf`, `rb` and `temp` of a bipolar transistor | Contradicts its own operating points: for a differential pair 0.135, 0, -1.49e-3 and 0, where small changes give 4.685, 0.01852, -1.35e-3 and 0.2497 | What small changes give |
| `.sens` by the coupling `K` | Wrong scale | Per unit of the coupling factor |
| Noise of `.sp` | Without flicker noise | With it, so that the noise figure agrees with `.noise` |
| Columns of `.sp` | Also node voltages of the last port | Port parameters only |
| `z0` of a port in `.pz` | Left out | In series with the source, as in every analysis |
| `.disto` of level 1 MOS transistors | Wrong when `gamma` is set and the source moves: 3.5 % at one test point against its own `.dc` | Agrees with `.dc` |
| `.disto` of MOS levels 2 and 3 | The second harmonic of one amplifier was 9 times too large at level 2, and less than half at level 3, against its own `.dc` | Agrees with `.dc` |
| `.disto` of a MESFET | Agrees at low frequencies. At 1 GHz the second harmonic of one amplifier was 2.3 times that of its own `.tran` | Agrees with `.tran` |
| `.pz` of a MESFET | Poles and zeros do not fit its own `.ac`: 5 % off in one amplifier at 4.6 GHz | They give the response of `.ac` |

Transient waveforms have points at slightly different times, so compare values by interpolation and
not row by row.

### Diodes and transistors from their doping

ngspice has `numd`, `nbjt` and `numos` only in builds with `--enable-cider`. All 21 examples in one dimension run. Voltages of its logic gates agree within
1e-3 for most of the time and 4e-2 where they switch, and `.ac` within 4e-4. Of 389 random transistors, half of the currents above 1 pA agree within
5e-4 and 99 of 100 within 1.2e-2, with the same constants, mesh and equations. The oscillators have the same amplitude and period; when
they start depends on the time steps, in ngspice as well. These differ:

| Subject | ngspice | Ohmic |
| --- | --- | --- |
| `auger` or `conctau` without `srh` | No recombination at all | Auger recombination alone; `conctau` alone gives a warning |
| `.dc temp` | The device does not follow: 0.87 nA instead of 0.96 µA at 100 °C in a test | It does, as with `.options temp` |
| Avalanche breakdown | No solution | The voltage stays at the breakdown voltage, with a resistor in series. An ideal source gets the current that the silicon carries |
| `concmob` where the doping varies | An error of the order of the step of the mesh: 2 % of the current with 10 nm in one test, half of it with 5 nm | Falls with the square of the step |
| Two semiconductors in a row | A current flows at 0 V, since its fluxes leave out that the bands differ: -15 kA/cm² in a test | No current at 0 V |
| A base that the collector has emptied | Two states at one voltage; `.op` and `.dc` may find different ones | The same two states. `.op` fills a base in forward direction first. In `.tran` a forward voltage fills it, at times some 0.1 ns to a few ns sooner than in ngspice |
| `gmin` | Between the terminals of the device | None |
| `.pz` | Knows no inner states: one pole at 7.1e11 rad/s for the amplifier `pz1.cir`, whose gain falls from 1.1e9 rad/s on in its own `.ac` | The poles of the silicon as well, the first at -1.07e9 rad/s. It takes a minute for 400 nodes |
| `infile` of a `doping` card | Reads the lines of the netlist instead | Reads the file |
| Inner states in `.tran` | By the `method` of the circuit | With `trap`, a formula between those of Gear of order 2 and 3, so that an empty base does not ring |
| `tnom` of the card `options` | Taken as kelvin, although its manual says °C | In °C, like `tnom` of `.options` |
| `boron`, `phosphorus`, `arsenic`, `antimony` in a profile that is not from a file | Always donors | Boron is an acceptor, the others are donors |
| `domains` of a `doping` card with a number that no `domain` has | Dopes nothing, silently | An error |
| States in the bands of GaAs, `nc` and `nv` | Constant | Grow with the temperature to the power of 1.5 |
| Mobility of `majority` holes and `minority` electrons | Not used in one dimension, silently | The same, with a warning if a card sets it |
| Files of `output` | Written | Not written, with a warning. `save` of an element is an error |
| `@d1[id]` during `.tran` | The present value | None, with a warning |

### Devices in two dimensions

All examples of CIDER with `numd` and `nbjt` of level 2 and with `numos` run, except `parallel/ringosc.1u.cir`, which came to no end in 14 minutes in
either program; the [design](../../crates/ohmic-tcad/DESIGN.md#the-examples-of-ngspice) lists the times and
differences. Of 150 random diodes and bipolar transistors, half of the currents agree within 1e-5 and 90 of 100 within 1.4e-3; of 50 random MOSFETs, within 3e-4 and 2.3e-3.
One structure that snaps back at 3 V has a state in ngspice and "no convergence" here. These differ:

| Subject | ngspice | Ohmic |
| --- | --- | --- |
| `onecarrier`, in most MOS examples | The majority carriers of the bulk have no equation, which saves time. Fast currents then differ from its own solution with both: the current of the bulk by a factor of 3 in the first picosecond of `passq.cir` | Always both carriers, with a warning. Agrees with ngspice without `onecarrier` within about 1e-3 |
| Conductance of the base of an `nbjt` in `.ac` | Disagrees with the difference of its own `.dc` | Agrees with its `.dc` |
| Recombination at a surface, `sn` and `sp` | Half of what theory gives, and only where `domain` and `neighbor` come in one order | That of theory, in either order |
| `layer.width` | In cm, although its manual says um. Multiply by 1e4 for Ohmic | In um |
| Surface mobility `mus` | Only in the first analysis. A second `op` uses the mobility of the bulk | In every analysis |
| Cells of a surface layer beside a contact | Belong to the layer | Keep the mobility of the bulk. Up to 2.3 % of the current in a test |
| `fieldmob` in a surface layer below its first cell | Up to 1 % more current for holes, and 0.1 % for electrons | By the field along each edge |
| A layer with the depth 0, where the doping varies along it | Up to 1 % less or more current | The Debye length of each column |
| A contact whose last node touches an oxide beside it | That node hardly conducts: 6 % less current than a network of resistors in one film | Within 0.1 % of the network |
| An edge of a profile or contact exactly on a line of the mesh | The last bit decides, and `0.600` is another number than `0.6` | The last bit decides, as for `0.6` |
| `avalanche` where the mesh is coarse | Fewer pairs: at the drain of a MOSFET with steps of 0.12 um a hundredth at 3 V and a sixth at 6 V, at a collector with steps of 0.05 um 19 % less. With steps of 0.01 um at the drain both programs agree within 3 % | More, but still an eighth of those on the finer mesh at 3 V |
| Avalanche breakdown behind a resistor, in one test | No convergence | The voltage stays at 29 V up to a source of 60 V |
| `qf` at an interface | No effect | A charge that moves the threshold |
| `lat.lin` | Constant beside the box | Falls off to zero |
| `lat.erfc` beside a Gaussian profile | Cut off at some distance | Goes on |
| `ascii` profiles | Cannot be read | Read |

## Scripts

| Subject | ngspice | Ohmic |
| --- | --- | --- |
| Exit code after a command failed | 0 | 1, unless `quit` gives another |
| `shell` | Starts the program | Error without `--allow-shell` |
| Files outside the folder of the netlist, by a script or a Verilog module | Writes them | Error without `--allow-write` |
| `write` over the netlist | Replaces it | Error |
| `print a b` when `a` has no value | Prints nothing | Prints `b` |
| `foreach x ( 1 2 )` | The parentheses are values too | They are left out |
| `log10` of a complex number | The imaginary part is that of `ln` | Both parts divided by ln 10 |
| `unwrap` with `units=degrees` | The first value stays in radians | Degrees |
| `specwindow=gaussian` | A wave of 1 V has 0.993 V with the order 2 and 1.04 V with 4 | 1 V |
| `wr_onespace` | Changes only the line with the names | One space between all columns, as in its manual |
| `ifft(fft(x))` | Mixes in an imaginary part | `x`, as real numbers |
| `spec` | Moves the first frequency to a multiple of the step, and is wrong when the time is no multiple of 1/step | The frequencies asked for |
| `linearize` beyond the last time | Values without meaning | The last value, with a warning |
| `shellstatus` | 256 for a program that ends with 1 | 1 |
| `mtimeavg(x)` | Not a mean: a constant 1 gave 1.4 with the usual window, and 2.2 with half of it | The mean over the window |
| `psd` | Its total counts the window: 1.5 times too much for white noise with the usual one. It also counts the zeros that fill the samples up to a power of two: 1.28 times too much for 401 samples | The density of the signal. Both agree without a window and with a power of two |
| `cutout` | Leaves out the last row | Keeps every row up to `cut-tstop` |
| `unset numdgt` | Keeps the number of digits | Goes back to 6 |
| `@nm[vto]` of a model that the netlist gives no `vto` | The default | Error |
| `$?batchmode` | 1 with the option `-b` | 0, so that a script which asks for it runs its analyses |
| `.save` in the netlist | Limits what scripts see | Scripts see everything |
| `meas` | Prints also `at=`, `from=` and the like | Prints the value |
| `goto` to a label further down | Often says that there is no such label | Goes there |
| `eprint` | Shows levels with their strength, such as `1s` | Shows the level: `0`, `1` or `U` |
| `esave` | Chooses the digital nodes to keep | Has no effect: all are kept |
| `eprvcd` | The state again when only its strength changes | Changes of the level only, and the same with `z` for a node that nothing drives |
| `circbyline` without `.end` | Nothing happens | Error |
| `wrs2p` | Seven digits | All digits |
| Titles | In lower case | As written |
| Dates | Local time | UTC, and they say so |

`==`, `!=`, `&&`, `||` and `**` also work in the expressions of scripts, where ngspice reports an error.

## Output

- `ohmic run` prints results in its own layout. Raw files have the format of ngspice, and either program
  reads those of the other.
- Touchstone files from ports with different impedances are converted to the one the file names. ngspice writes
  the values unchanged.
- A nested `.dc` has a column for the value of the outer source, which ngspice leaves out.
- `.print` and `.save` take expressions such as `v(a)-v(b)` as they stand. ngspice needs `par('v(a)-v(b)')`, which works
  too. An operator after a variable always goes on with the expression: `v(a) -v(b)` is one output.
- `.print` for an analysis chooses the columns of that analysis only.
- With a last number, `.noise` has the columns of ngspice for each element and mechanism, except those that are always zero
  because the element has no such noise. BSIM transistors have names like the others, `onoise_m1_id` instead of
  `onoise.m1.id`. An element in a subcircuit is `onoise_x1.r1` instead of `onoise_r.x1.r1`.
- `sqrt(v(a))` of a small signal is the principal root. ngspice often shows the other one, but the principal one for `v(a)^0.5`.
- In a sweep every point is its own plot in the raw file.
- `.option savecurrents`: `@q1[is]`, the current of the substrate, has the other sign, so that the four currents of a transistor add up to zero. Transistors of BSIM and other
  models from foundries have only `@m1[id]`, with one warning, where ngspice writes 0 for the other three. Capacitors also have `i(c1)`.
- Quantities of devices such as `@m1[ig]` in `.ac`: Ohmic has their value at the operating point. In ngspice many of those from `savecurrents` are 0 there, some have the value of
  another one, and `@m1[gm]` got an imaginary part of 2e-5 that is a current. `@r1[i]` and the like, for which ngspice writes 0 in `.ac`, get a warning.
- `save i(r1)` in a script measures the current through any element, as `.save i(r1)` does. ngspice leaves it out without a message. It also says nothing about a saved node that does not exist, and runs no analysis if there is nothing else to save. Ohmic warns at the end of the script, and keeps everything then.
- [`.losses`, `.ratings` and `.soa`](losses.md) have no counterpart in ngspice, which has only the messages of `.option warn=1`.
- `/gnd` is ground in a [netlist of KiCad](schematics.md#kicad), whose first line is `.title`. ngspice needs `set ngbehavior=ki` for it.
- [Schematics of KiCad](schematics.md#kicad) run without an export. ngspice reads only the netlist that KiCad writes, and KiCad has ngspice built in.
- [Pins of chips from IBIS files](ibis.md) and pairs of them, `B` with `file=`, have no counterpart in ngspice.
- `.step`, `sweep` after an analysis, `ohmic sweep`, [`ohmic verify`](specifications.md),
  [`ohmic optimize`](optimization.md), [`ohmic rank` and `ohmic faults`](what-if.md) and [`ohmic characterize`](characterization.md) have no counterpart in ngspice, where a script does this.
