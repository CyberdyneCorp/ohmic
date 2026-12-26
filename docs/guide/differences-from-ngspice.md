# Differences from ngspice

Most netlists for the supported elements and analyses run unchanged. This page lists what does not.

## Not supported

These are errors that name the statement, unless noted.

- In [scripts](scripts.md): drawing, text in backquotes, and less common commands.
- `.pss`.
- XSPICE code models other than those in [digital parts](mixed-signal.md), the noise of `gain`, and an
  `adc_bridge` with one input and several outputs.
- Elements `U`, `O`, `T`, `Y`, `P` (transmission lines) and `Z` (MESFET).
- `N` elements, unless Ohmic is built to load [compiled Verilog-A models](compiled-models.md). That
  page also lists what differs from ngspice there.
- MOSFET levels other than 1 and those of [BSIM3 and BSIM4](netlist.md#bsim3-and-bsim4), apart from
  [power MOSFETs](netlist.md#power-mosfets), and other levels of the diode, bipolar transistor and JFET.
- Frequency-dependent sources: `laplace`, `freq` and `hertz`.
- Capacitors and inductors whose value depends on voltages, currents or time, and `ddt()` in expressions.
- Random functions such as `agauss()` in parameters; `ohmic sweep` varies elements at random.
- Functions whose argument is the name of a node, as in `.func f(n) {v(n)}`.
- Device quantities such as `@m1[gm]`, and expressions, in `.save` and `.print`. These give a warning.
- The contribution of each device to the noise (the last number of `.noise`). This gives a warning.

## Stricter

| Input | ngspice | Ohmic |
| --- | --- | --- |
| `1k5` | Reads 1k | Error |
| Unknown model or instance parameter | Often a warning | Error. Ratings such as `vds_max`, `rth0`, and data sheet entries such as `mfg` give a warning, since they cannot change the result |
| A parenthesis in the middle of a statement that closes nothing | Ignored | Error. At the end of a statement it is a warning, like one that is never closed |
| BSIM `version` 3.0 and 3.1 | Older equations | Error |
| `acm=10` of BSIM3 | Junctions of undefined size | Error |
| BSIM4 option that the version does not have, such as `mobmod=4` in 4.7 | The default value, with a message | Error |
| BSIM4 `nf` above 100000 | Accepted. With `sa` and `sb` the time grows with `nf` | Error |
| `alter` of `l` or `w` of a transistor with a [binned model](netlist.md#models-in-bins) | Changes to another bin, or goes on without a fitting one | Error when the size leaves the bin |
| `--param` or a sweep of a parameter that does not exist | | Error |
| `.meas` for an analysis that is not requested | Silent or an error | Warning |

## Different results

| Subject | ngspice | Ohmic |
| --- | --- | --- |
| `.param` in a branch of `.if` that is not taken | Still applies | Has no effect |
| `.ends` with the name of another subcircuit | Accepted | Accepted, with a warning |
| `dtemp` on a resistor whose value is an expression | Has no effect | Applied |
| `pwr` of a port in a transient | The voltage can contain that of the source before it in the netlist | Only that of the port |
| `temp` and `dtemp` of a BSIM transistor | BSIM4 reads `dtemp` and does not use it; the others are errors | Applied |
| Element parameters such as `l`, `w`, `ad` or `nrd` on the card of a MOSFET | Defaults for the elements that do not give them. `m` has no effect | No effect, with a warning on a BSIM card; an error at level 1 |
| BSIM3 capacitances and conductances | Not exactly the derivatives of its charges and currents. Mostly the capacitances by the bulk voltage with `capmod` 0 and 3: up to 17 % off for small ones in the test suite of ngspice, and by a factor of 3 on one of 80 random cards | The derivatives |
| BSIM3 with `noimod` 2 or 3 where the flicker noise of the formula is negative | Too little noise, or not a number | No flicker noise |
| BSIM3 with `acm=2` and a given `pd` or `ps` below the width | The capacitance of the edge at the gate follows `pbsw` and `mjsw` | It follows `pbswg` and `mjswg`, as for longer edges |
| BSIM3 with `nqsmod=1` or `acnqsmod=1` | The channel fills by diffusion alone, because the drift term is divided by a wrong number | Both terms, as Berkeley wrote them |
| BSIM3 3.3 with `acm` | `cjswg` stays at its value for `tnom`, and `ijth` counts without the sizes that `acm` works out | As in 3.2.4: both follow |
| BSIM3 with `noimod` 5 or 6 and drain below source | Thermal noise rises with the reverse voltage | The same noise in both directions |
| BSIM4 conductances and capacitances in `.ac` and `.noise` | Not exactly the derivatives of its currents and charges: `gm` is up to 3 % off with `vtl`, and 14 % with `lambda` in 4.5; also those of the gate current into the bulk, and small capacitances in 4.5. On random cards, single conductances by the bulk voltage are 0.4 to 1.8 times the slope of its own current, and in one case 0.02 times | The derivatives |
| BSIM4 with `tnoimod=1` | Adds nodes for source and drain, with 1 mΩ if they have no resistance, only for `.noise` | Always adds them |
| BSIM4 parameters outside their range, such as `a2=1.1` | Some are moved to the limit in the first analysis only, and never with `paramchk=0`. 4.5 and 4.6 keep a small `njs` and `njd` | Always moved to the limit, with a warning |
| BSIM4 with `diomod=0` and an exponent above 100 | The exponential grows without a limit | It goes on as a straight line |
| `trnoise`, `trrandom` | Other values in every run | The same values every time `ohmic` runs, other ones in every analysis of a script. At all `.step` points they are the same |
| Statements after `.end` | Read | Not read, with a warning |
| Bipolar excess phase `ptf` | Differs between AC and transient | One filter in every analysis |
| MOS level 1 gate charge | Meyer's capacitances | The same. `.options moscharge=conserving` stops the [drift of floating nodes](accuracy.md#charge-on-floating-mos-gates) |
| `inoise_total` | Too large where the gain changes: 12 % at 10 points per decade behind a single pole, 1.2 % at 100 | The integral of `inoise_spectrum`. `onoise_total` agrees |
| `.ic` with `uic` on a node with a diode, bipolar transistor, JFET or level 1 MOSFET that has series resistances | Holds inside the device as well | The nodes behind the resistances start at 0 V, so the charge inside the device pulls the given voltage away. BSIM3 and BSIM4 agree with ngspice |
| `ic=` on a diode with `uic` | Read, but the diode starts from its node voltages | Starts from the given voltage |
| `adc_bridge` | Reacts at the end of the analog step in which its input passes a threshold, and can skip the unknown level | Finds the time inside the step, and always passes the unknown level |
| Pulse exactly as long as an inertial delay | Passes or disappears, depending on rounding | Passes |
| `dac_bridge` with `out_low` above `out_high` | Jumps | Moves at the slope that `t_rise` and `t_fall` give |
| `d_dff` and `d_dlatch` when set or reset becomes unknown while the other is active | Repeats its output without `rise_delay`, which can bring a change forward | Nothing changes |
| MOS bulk junctions in reverse | Constant current | Small slope, as in every other junction |
| Small signals of a `vdmos` | The slope of `rq` is missing, that of `theta` acts below threshold, that of `lambda` is wrong in reverse operation, the body diode conducts too much when it blocks, and with `thermal` the heat has the wrong sign | The slopes of the static current |
| Noise of a `vdmos` | Channel, `rd` and `rs` | Also `rg`, `rb`, `rds` and the shot noise of the body diode |
| Flicker noise of a `vdmos` with `m` and `af` other than 1 | `kf` times the current of all `m` transistors to the power `af` | `m` times the noise of one transistor, as for transistors drawn one by one: 4.3 % more voltage noise at one test point |
| Breakdown of the body diode of a `vdmos` | `ibv` is that of all `m` transistors, and is missed when the saturation current is not small | `ibv` flows at `bv` in each |
| Reverse operation of a `vdmos` with `lambda` | The channel generates power beyond `-1/lambda` volts | Its current stops at zero |
| `dtemp` of a `vdmos` with `thermal` | Has no effect | Raises the ambient behind `rthca`, as `temp` does in both programs |
| Heat of a `vdmos` | Without that of `rds`; none at all if `rthjc` is not given | With it; `rthjc` is 1 by default |
| `.sens ... ac` | Keeps the operating point, so parameters that act through it are wrong or zero | Includes the shift of the operating point |
| `.sens` columns | Every parameter of every device; names of parameters to select some | Parameters that are given, sizes and temperatures; select with `.print sens` |
| `.sens` by the coupling `K` | Wrong scale | Per unit of the coupling factor |
| Noise of `.sp` | Without flicker noise | With it, so that the noise figure agrees with `.noise` |
| Columns of `.sp` | Also node voltages of the last port | Port parameters only |
| `z0` of a port in `.pz` | Left out | In series with the source, as in every analysis |
| `.disto` of level 1 MOS transistors | Wrong when `gamma` is set and the source moves: 3.5 % at one test point against its own `.dc` | Agrees with `.dc` |

Transient waveforms have points at slightly different times, so compare values by interpolation and
not row by row.

## Scripts

| Subject | ngspice | Ohmic |
| --- | --- | --- |
| Exit code after a command failed | 0 | 1, unless `quit` gives another |
| `shell` | Starts the program | Error without `--allow-shell` |
| `write` over the netlist | Replaces it | Error |
| `print a b` when `a` has no value | Prints nothing | Prints `b` |
| `foreach x ( 1 2 )` | The parentheses are values too | They are left out |
| `log10` of a complex number | The imaginary part is that of `ln` | Both parts divided by ln 10 |
| `unwrap` with `units=degrees` | The first value stays in radians | Degrees |
| `ifft(fft(x))` | Mixes in an imaginary part | `x`, as real numbers |
| `fft(x)` of complex values | Transforms them | Uses the real parts |
| `cutout` | Leaves out the last row | Keeps every row up to `cut-tstop` |
| `unset numdgt` | Keeps the number of digits | Goes back to 6 |
| `.save` in the netlist | Limits what scripts see | Scripts see everything |
| `meas` | Prints also `at=`, `from=` and the like | Prints the value |
| Titles | In lower case | As written |

`==`, `!=`, `&&`, `||` and `**` also work in the expressions of scripts, where ngspice reports an error.

## Output

- `ohmic run` prints results in its own layout. Raw files have the format of ngspice, and either program
  reads those of the other.
- Touchstone files from ports with different impedances are converted to the one the file names. ngspice writes
  the values unchanged.
- A nested `.dc` has a column for the value of the outer source, which ngspice leaves out.
- `.print` for an analysis chooses the columns of that analysis only.
- In a sweep every point is its own plot in the raw file.
- `.step` and `ohmic sweep` have no counterpart in ngspice, where a script does this.
