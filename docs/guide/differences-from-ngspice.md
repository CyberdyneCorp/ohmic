# Differences from ngspice

Most netlists for the supported elements and analyses run unchanged. This page lists what does not.

## Not supported

These are errors that name the statement, unless noted.

- In [scripts](scripts.md): the analyses `tf`, `sens` and `pz`, drawing, text in backquotes, and less common commands.
- `.tf`, `.sens`, `.pz`, `.disto`, `.four`, `.sp`, `.pss`.
- Elements `A` (XSPICE), `N` and `U`, `O`, `T`, `Y`, `P` (transmission lines) and `Z` (MESFET).
- MOSFET levels other than 1, and other levels of the diode, bipolar transistor and JFET.
- Frequency-dependent sources: `laplace`, `freq` and `hertz`.
- Device quantities such as `@m1[gm]`, and expressions, in `.save` and `.print`. These give a warning.
- Total noise over the sweep (`onoise_total`), except in scripts. `examples/noise.cir` shows how to measure it.

## Stricter

| Input | ngspice | Ohmic |
| --- | --- | --- |
| `1k5` | Reads 1k | Error |
| Unknown model or instance parameter | Often a warning | Error |
| `--param` or a sweep of a parameter that does not exist | | Error |
| `.meas` for an analysis that is not requested | Silent or an error | Warning |

## Different results

| Subject | ngspice | Ohmic |
| --- | --- | --- |
| `.param` in a branch of `.if` that is not taken | Still applies | Has no effect |
| Statements after `.end` | Read | Not read, with a warning |
| Bipolar excess phase `ptf` | Differs between AC and transient | One filter in every analysis |
| MOS level 1 gate charge | Capacitances integrated separately | Conserves charge. Delays are longer: 1.5 % to 1.8 % for an inverter with a 20 fF load, and 4 % to 6 % for a ring oscillator that is loaded mostly by its own gates. Without `tox` the two agree within 0.03 % |
| `ic=` on a diode with `uic` | Read, but the diode starts from its node voltages | Starts from the given voltage |
| MOS bulk junctions in reverse | Constant current | Small slope, as in every other junction |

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
| `inoise_total` | Too large with few points per decade: 89 %, 7.6 % and 0.7 % with 3, 30 and 300 | Within 0.03 % with 3 |
| `log10` of a complex number | The imaginary part is that of `ln` | Both parts divided by ln 10 |
| `unwrap` with `units=degrees` | The first value stays in radians | Degrees |
| `ifft(fft(x))` | Mixes in an imaginary part | `x`, as real numbers |
| `fft(x)` of complex values | Transforms them | Uses the real parts |
| `unset numdgt` | Keeps the number of digits | Goes back to 6 |
| `.save` in the netlist | Limits what scripts see | Scripts see everything |
| `meas` | Prints also `at=`, `from=` and the like | Prints the value |
| Titles | In lower case | As written |

`==`, `!=`, `&&`, `||` and `**` also work in the expressions of scripts, where ngspice reports an error.

## Output

- `ohmic run` prints results in its own layout. Raw files have the format of ngspice, and either program
  reads those of the other.
- In a sweep every point is its own plot in the raw file.
- `.step` and `ohmic sweep` have no counterpart in ngspice, where a script does this.
