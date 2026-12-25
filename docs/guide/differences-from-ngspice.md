# Differences from ngspice

Most netlists for the supported elements and analyses run unchanged. This page lists what does not.

## Not supported

These are errors that name the statement, unless noted.

- `.control` scripts. They are skipped, with a warning. Analyses must be written as dot statements.
- `.tf`, `.sens`, `.pz`, `.disto`, `.four`, `.sp`, `.pss`, `.csparam`.
- Elements `A` (XSPICE), `N` and `U`, `O`, `T`, `Y`, `P` (transmission lines) and `Z` (MESFET).
- MOSFET levels other than 1, and other levels of the diode, bipolar transistor and JFET.
- Frequency-dependent sources: `laplace`, `freq` and `hertz`.
- Device quantities such as `@m1[gm]`, and expressions, in `.save` and `.print`. These give a warning.
- Total noise over the sweep (`onoise_total`). `examples/noise.cir` shows how to measure it.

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
| MOS level 1 gate charge | Capacitances integrated separately | Conserves charge. In an inverter with `w=1u l=0.18u tox=4n` and a 20 fF load the delays are 1.5 % to 1.8 % longer |
| `ic=` on a diode with `uic` | Read, but the diode starts from its node voltages | Starts from the given voltage |
| MOS bulk junctions in reverse | Constant current | Small slope, as in every other junction |

Transient waveforms have points at slightly different times, so compare values by interpolation and
not row by row.

## Output

- `ohmic run` prints results in its own layout. Raw files have the format of ngspice, and either program
  reads those of the other.
- In a sweep every point is its own plot in the raw file.
- `.step` and `ohmic sweep` have no counterpart in ngspice, where a script does this.
