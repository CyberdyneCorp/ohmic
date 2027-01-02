# Netlists for HSPICE, PSpice and LTspice

Ohmic reads the language of ngspice. Netlists and model libraries written for other programs use words of their own,
and a few symbols with another meaning. A dialect tells Ohmic to read them as that program does.

## Choosing a dialect

| Where | How |
| --- | --- |
| Command line | `ohmic run -d pspice deck.cir`, or `--dialect pspice`; also for `check` and `sweep` |
| Netlist | `.options dialect=pspice`, in the main file and on one line |
| `.spiceinit` in the folder of the netlist, or `--spiceinit FILE` | `set ngbehavior=psa`, as for ngspice. A note says that it was found. What else such a file can have is in [Schematics](schematics.md#design-kits). Only `ohmic run`, `check` and `sweep` read it, not the terminal interface or the server |
| Script | `set ngbehavior=psa` before `source`: `ps`, `lt` and `hs`, with or without the `a`, and with or without the `ki` of KiCad before them |
| [Server](server.md) | The field `dialect` |
| Rust | `LoadContext::dialect`, or `Session::open_in` |

The names are `ngspice` (the default), `hspice`, `pspice`, `ltspice` and `ngspice-hs`. The last is what `set ngbehavior=hsa` makes of ngspice, and what the start
files of open design kits ask for. It differs from `ngspice` in two points: in parameters `x**y` with a negative `x` takes `y` as a whole number, so that `(-2)**3` is -8, and the
[bin](netlist.md#models-in-bins) of a transistor follows from the width of one finger, as with `.option wnflag=1`.

The command line, the server and Rust win over
the netlist, and the netlist wins over `.spiceinit`. The dialect holds for the netlist and every file it includes. A library in another dialect than the
netlist therefore needs the netlist in its dialect, too; for simple circuits the difference is small.

```spice deck
A comparator from a PSpice library
.options dialect=pspice
.SUBCKT COMP inp inn out PARAMS: VHIGH=5
EOUT 1 0 VALUE = {IF(V(inp,inn) > 0 & V(inp) < 10, VHIGH, 0)} ; no output beyond 10 V
R1 1 out 100
.ENDS
V1 in 0 3
V2 ref 0 2.5
X1 in ref out COMP PARAMS: VHIGH=3.3
.OP
.END
```

## What works

"Yes" means that a test covers the row. "Error" means that the message names the statement, and "warning" that the netlist
runs without that part. A dash marks what the program does not have, or shares with ngspice. What all of
them have, such as `.subckt` or `.step param`, is in the [netlist reference](netlist.md) and not repeated here.

### Text and numbers

| Construct | HSPICE | PSpice | LTspice |
| --- | --- | --- | --- |
| Comments at the end of a line | `$`, `;` | `;` only | `;` only |
| Continuation with `\` or `\\` at the end | Yes | – | – |
| Expressions in quotes | `'x*2'`, `"x*2"` | – | – |
| `X` for mega: `2x` | Yes | – | – |
| `A` as a unit and not atto: `5A` | – | Yes | Yes |
| `4k7`; elsewhere the message says how to write it | – | – | Yes |
| Files in UTF-16 or Latin-1, with `µ` | Yes | Yes | Yes |
| File names with `\`, or in another case | Yes | Yes | Yes |
| `.lib file` without a section reads the whole file | Error | Yes | Yes, models and subcircuits only |
| `.param name value` without `=` | – | Yes | – |

### Expressions

| Construct | HSPICE | PSpice | LTspice |
| --- | --- | --- | --- |
| `**` | Power | Power | Real part of the power |
| `^` | Power | Exclusive or | Exclusive or |
| `&`, `\|`, `~` as logical operators | – | Yes; `&` binds tighter than `\|` and `^` | Yes; `&`, `\|` and `^` bind alike |
| What counts as true | Not 0 | Not 0 | Above 0.5 |
| `log` | Natural, with the sign of `x` | Natural | Natural |
| `sqrt` of a negative number | `-sqrt(\|x\|)` | Not possible | 0 |
| `pow(x, y)` | `y` without its fraction | `x**y` | Real part of the power |
| `pwr` | `\|x\|^y` with the sign of `x` | `\|x\|^y` | `\|x\|^y` |
| `pwrs` | – | Yes | Yes |
| `limit(x, a, b)` | – | The middle value, limits in any order | The same |
| `if`, `table` | – | Yes | Yes |
| `agauss`, `gauss`, `aunif`, `unif`, `limit(nominal, variation)` | The nominal value | – | `gauss(x)` is random |
| Other functions | `sign(x,y)`, `db` | `stp`, `m`, `r`, `p`, `img` | `fabs`, `u`, `buf`, `inv`, `round`, `cbrt`, `hypot`, `gauss`, `flat`, `mc` |
| Names | – | `TEMP`, `VT`, `GMIN` | `temp` |
| `ddt(x)`; `sdt(x)`, `idt(x, start)` | `ddt` in ngspice; [all](netlist.md#elements) work in every dialect | `ddt`, `sdt` | Yes; a reset as the third argument is an error |
| Of a complex value in `.print ac` | `db(x)` is in decibels without a sign | `m(x)`, `p(x)` in radians, `r(x)`, `img(x)` | As ngspice |
| `idtmod`, `delay`, `absdelay` | Error | Error | Error |

### Elements

| Construct | HSPICE | PSpice | LTspice |
| --- | --- | --- | --- |
| `VCVS`, `VCCS`, `CCCS`, `CCVS`; `max=`, `min=` | Yes | – | – |
| `OPAMP`, `DELAY`, `VCR`, `VCCAP`, `PWL`, ... in `E` and `G` | Error | – | – |
| `VALUE={...}`, `TABLE {...} = (x,y) ...` | – | Yes | Yes |
| `table=(x,y, ...)` after the controls of `E` and `G` | – | – | Yes |
| `LAPLACE {expression} = {function of s}`, for [ratios of polynomials](netlist.md#transfer-functions) | – | Yes | Yes |
| `Laplace=function of s` after the controls of `E` and `G`, or in `B` | – | – | Yes; `window`, `nfft` and `mtol` give a warning |
| `LAPLACE in+ in- k0 k1 ... / d0 d1 ...` and `POLE in+ in- a az1 fz1 ... / b ap1 fp1 ...` | Yes, also `SCALE`; `MAXF` and `DELF` give a warning, `TC1`, `TC2`, `max` and `min` an error | – | – |
| `^` in a function of `s` | Power | Power | Power |
| `FREQ {expression} = [MAG\|DB] [RAD\|DEG] [R_I] (f,m,p) ... [DELAY=t]`, a [table over frequency](netlist.md#sources-over-frequency) | – | Yes; an error in `.tran` | The same |
| `FREQ in+ in- f1,a1,p1 ...` | Yes, with `SCALE`; an error in `.tran`. `DELF`, `MAXF`, `LEVEL` give a warning | – | – |
| `HERTZ` in expressions | Yes | Yes | Yes |
| `exp(-s*T)` as a factor in a function of `s` | – | Yes | Yes |
| `CHEBYSHEV` | Error | Error | Error |
| `Rser`, `Lser`, `RLshunt`, `Rpar`, `Cpar` of `C` | – | – | Yes |
| `Rser`, `Rpar`, `Cpar` of `L`; `Rser`, `Cpar` of `V`; `Rpar` of a `B` current | – | – | Yes |
| `V=`, `Irms=`, `mfg=`, `tol=` and other data of a part | – | – | Warning |
| `R=expression` that varies, without braces | Yes | Yes | Yes |
| `Q=` and `Flux=` with `x` as the voltage or current of the element | – | – | Yes |
| Magnetic cores, `Hc= Bs= Br= ...` | – | – | Error |
| `C1 a b POLY c0 c1 ...`, `L1 a b POLY l0 l1 ...`: the value is `c0 + c1 x + ...` of the voltage or current | Yes | – | – |
| Value of an `R`, `C` or `L` model as a factor | – | Yes | – |
| `VC1`, `VC2` of `C` models and `IL1`, `IL2` of `L` models | – | Yes; no coupling with `K` then | – |
| `[name]` as the substrate of `Q` | – | Yes | – |
| Fourth node of a power MOSFET, equal to its source | – | – | Yes |
| `PWL` with relative times, `+1u` | – | Yes | Yes |
| `AM(amplitude offset fm fc delay)` | Yes | – | – |
| `PULSE` with a number of periods | – | – | Yes, as in ngspice |
| `SINE` with a number of cycles | – | – | Error |
| `T` lines with `Z0` and `TD`, or `F` and `NL` | Yes | Yes | Yes |
| `T` lines with a length | Yes: `L` multiplies `TD` | Yes: `LEN` with `R`, `L`, `G`, `C`, also from a `TRN` model | – |
| `R` and `G` of `T` as [functions of `s`](#transmission-lines) | – | `sqrt(s)` in `R` and `abs(s)` in `G`, with constants; others are errors | – |
| [Coupled lines](#transmission-lines) | `W` and `U` | `K` between `T` lines, with `LM` and `CM` | – |
| `W` with `RLGCMODEL`, `RLGCFILE`, or `UMODEL` with `ELEV=2` | Yes, also `RS`, `GD`, `RSGND`, `FGD` and `SCALE_RS`; error for `WP` with `GD`; `DELAYOPT`, `INCLUDERSIMAG=NO` and `INCLUDEGDIMAG=NO` give a warning | – | – |
| `W` with `TABLEMODEL`, [tables over the frequency](#lines-from-tables) | Yes, with `VALTYPE=REAL`; a warning for `FITGC=1`, `INTERPOLATION=STEP` or `SPLINE`, and `EXTRAPOLATION=NONE` | – | – |
| `W` with `FSMODEL`, `SMODEL` | Error | – | – |
| `U` lines | With `ELEV=2` and `LLEV=0`; `LUMPS` gives a warning, geometry and measured data an error | – | – |
| `O` and `U` lines with `ltra` and `urc` models | – | – | Yes |
| `U` [digital devices](pspice-digital.md) of PSpice, `$D_HI` and the like | – | Gates, flip-flops, latches, pull-ups, delay lines, memories, logic arrays, converters, transfer gates, `STIM`, `FSTIM`, `LOGICEXP`, `PINDLY` and `CONSTRAINT` | – |
| `N` and `O` of PSpice, and interfaces between digital and analog nodes | – | [Yes](pspice-digital.md#digital-and-analog-nodes-together) | – |
| `OPTIONAL:` ports of a `.subckt` | – | Yes | – |
| `Z` with an `NMF` or `PMF` model, a MESFET | – | – | Yes. A warning without `beta`, which is 0.1m there and 2.5m here |
| `Z` with an `NIGBT` model, an [IGBT](netlist.md#igbts) | – | Yes | Yes; a warning for `subthres`. `PIGBT` is an error |
| `B` with a `GASFET` model, a [GaAs transistor](netlist.md#gaas-transistors-of-pspice) | – | Levels 1 to 5; 6 (TOM-3) is an error | – |
| `B` with `file=`, the pin of an [IBIS file](ibis.md) | Yes, in every dialect. `c_com_pu` and other parameters that the guide does not name are errors, and all waveforms of a file count by default. `pair=` for two differential pins is a word of Ohmic | – | – |
| `A` devices of LTspice | – | – | Error |

### Transmission lines

All of these become a [`T`, `Y` or `P`](netlist.md#transmission-lines), so they are true lines, not sections, and work in the same analyses.

```spice deck
Two coupled lines of PSpice
.options dialect=pspice
V1 in 0 PULSE(0 1 1n 0.2n 0.2n 10n 20n)
R1 in a 50
R2 c 0 50
R3 b 0 50
R4 d 0 50
T1 a 0 b 0 LEN=0.2 R=5 L=.38u G=0 C=100p
T2 c 0 d 0 LEN=0.2 R=5 L=.33u G=0 C=95p
K12 T1 T2 LM=.04u CM=6p
.TRAN 10p 8n
.END
```

- **PSpice.** `C` of a line is its capacitance to ground alone, and `CM` that between two lines, whose sign does not matter. Lines that `K`
  couples must have the same `LEN` and share the node of the return at each end. Together they have the name of the first `K`:
  `i(k12#i1_2)` is the current into `T2` at the first end. PSpice takes the modes of `L` and `C` also where the losses mix them,
  and calls that a good approximation for small losses; Ohmic solves the whole equations.
- **`W`.** The matrices are lower triangles, row by row: `Lo=300n 40n 280n`. Numbers between two conductors are negative in `Co` and `Go`.
  `ROGND` and `LGND` of the return go into every cell. The file of `RLGCFILE` has the number of conductors and then `Lo`, `Co`, `Ro`,
  `Go`, `Rs` and `Gd` in this order, where the last ones may be missing.
- **`U`.** The capacitances and conductances are those between two conductors (`C12`), or to the return (`CR1`), all positive. A `U` counts
  the skin resistance `R1S` as a constant beside `R1C`, as the manual says, but in a `W` it is `Rs`, which grows with the frequency.
- **Losses that grow with the frequency** follow [one causal law](netlist.md#losses-that-grow-with-the-frequency) in all analyses.
  - `Rs` of a `W` is the skin effect of the HSPICE manual, `Rs sqrt(f) (1 + j)`, which is `INCLUDERSIMAG=YES`, the default there.
    `RSGND` goes into every cell of `Rs`.
  - `Gd` gives the conductance `Gd f / sqrt(1 + (f / fgd)^2)` of the manual. The manual itself says that this law alone is not
    causal. Here `Co` therefore falls slowly with the frequency, and the given value holds at 1 GHz. HSPICE keeps `Co`
    constant, unless `INCLUDEGDIMAG=YES` lets it fit a causal law. That fit takes no `fgd`, but Ohmic takes it in both cases.
  - `WP` makes `Gd` a single relaxation, in other units, and is an error.
  - In PSpice, `R` can be `r0 + r1*sqrt(k*s)` and `G` can be `g0 + g1*abs(k*s)`. The guide of PSpice allows any function of `s`, but
    Ohmic takes only these. In `abs(s)` it sees `2 pi f`, and adds the capacitance that belongs to it as for `Gd`; `C` holds at 1 GHz.

```spice deck
A trace of HSPICE with skin effect and losses of the board
.options dialect=hspice
V1 in 0 PWL(0 0 1n 0 1.05n 1)
R1 in a 50
W1 a 0 b 0 RLGCMODEL=trace N=1 L=0.3
R2 b 0 50
.MODEL trace W MODELTYPE=RLGC N=1 Lo=333n Co=133p Ro=5 Rs=1m Gd=16.7p
.TRAN 10p 6n
.END
```

### Lines from tables

A field solver or a measurement gives the matrices of a line at some frequencies. `MODELTYPE=TABLE` takes them as they are:

```spice deck
A line of HSPICE from tables
.options dialect=hspice
V1 in 0 AC 1 PWL(0 0 1n 0 1.1n 1)
R1 in a 50
W1 a 0 b 0 TABLEMODEL=cable N=1 L=0.3
R2 b 0 50
.MODEL cable W MODELTYPE=TABLE N=1 RMODEL=r1 LMODEL=l1 CMODEL=c1
.MODEL c1 SP N=1 VALTYPE=REAL DATA=(1 100p)
.MODEL r1 SP N=1 VALTYPE=REAL SPACING=NONUNIFORM DATA=(12
+ (0 2.195) (1meg 2.21) (3meg 2.324) (6meg 2.648)
+ (10meg 3.183) (20meg 4.316) (40meg 5.843) (100meg 8.88)
+ (300meg 14.95) (1g 26.82) (3g 46.04) (10g 83.6))
.MODEL l1 SP N=1 VALTYPE=REAL SPACING=NONUNIFORM DATA=(12
+ (0 295n) (1meg 294.83n) (3meg 293.54n) (6meg 289.93n)
+ (10meg 284.22n) (20meg 274.01n) (40meg 265.68n) (100meg 258.17n)
+ (300meg 252.62n) (1g 249.18n) (3g 247.41n) (10g 246.32n))
.AC DEC 10 1meg 1g
.TRAN 20p 6n
.END
```

- `LMODEL` and `CMODEL` are needed, `RMODEL` and `GMODEL` are not. Values are per metre, like those of `RLGCMODEL`.
- `DATA` has the number of points and then one matrix for each: its lower triangle row by row, or all cells with `MATRIX=NONSYMMETRIC`. The inner
  parentheses can be left out. `DATAFILE=name` reads the same numbers from a file.
- `SPACING=NONUNIFORM` or `POI` puts the frequency in front of each matrix. `LIN`, the default, goes from `FSTART` in steps of `DF` or up to
  `FSTOP`, `LOG` from `FSTART` to `FSTOP`, and `DEC` and `OCT` with `NI` points in each decade or octave. `DC` is the matrix at zero.
  A warning names those of these parameters that do not count.
- **Small signals**, which are `.ac`, `.sp`, `.noise` and `.hb`, have exactly the values of the table at its points. Between two points lies a
  straight line over the frequency. HSPICE also has steps, and they are its default; its manual does not say where they lie, and IBIS-ISS
  advises against them. Below the first point its value counts, with a warning. Beyond the last point the value of `INFINITY` counts; without
  one it is the last value, or with `EXTRAPOLATION=LINEAR` the line through the last two points.
- `.op` and `.dc` take the values at zero frequency.
- **`.tran`** needs more than a table has. It takes the line that is closest to the tables among those that are causal and passive: the
  resistance at zero, an inductance, and relaxations whose rates lie on a fixed grid, and the same for the conductance and the capacitance.
  Such a line never gives more energy than it got. How close it comes stands under [accuracy](accuracy.md#transmission-lines).
- **Tables that no line has** give a warning with the frequency and the size of the difference. `R` that grows with the frequency needs an `L` that
  falls, and `G` that grows needs a `C` that falls: with a constant `C` beside a growing `G` there would be an answer before the
  wave arrives. A matrix with a negative eigenvalue makes energy, and gets a warning of its own. Small signals use such values all the same.
- A warning that asks for more frequencies means that the straight lines between the points are far from any causal line, mostly below
  the first point above zero. Four points for each decade, from where `R` begins to grow, are enough.
- A line can have 64 conductors. The [server](server.md#what-a-netlist-may-do) and the page limit the numbers in all tables together.

`FSMODEL`, which computes a line from its cross-section, is an error, because the manual does not define its field solver completely. So
is `SMODEL`, a line from S-parameters.

### Models

| Construct | HSPICE | PSpice | LTspice |
| --- | --- | --- | --- |
| `VSWITCH`, `ISWITCH` | – | Yes | Yes |
| `SW` with negative `Vh`: a smooth transition | – | – | Yes |
| `SW` with `Lser`, `Vser`, `Ilimit`, `level=2` | – | – | Error |
| Ideal diode: `Ron`, `Roff`, `Vfwd`, `Vrev`, `Rrev`, `Epsilon`, `Revepsilon` | – | – | Yes |
| Ideal diode with `Ilimit`, `Revilimit` | – | – | Error |
| `AKO:name` | – | Yes | Yes |
| `DEV` and `LOT` tolerances | – | Warning; the nominal values are used. For a [yield](specifications.md#yield), write random functions into the parameters | The same |
| `T_MEASURED`, `T_ABS`, `T_REL_GLOBAL`, `T_REL_LOCAL` | – | Yes | Yes |
| `L` and `W` on the card of a MOSFET | Yes | Yes | Yes |
| Bin of a BSIM4 transistor by the width of one finger, `wnflag=1` | The default | – | – |
| MOSFET levels 2 and 3 | Yes, [with other equations in places](#mosfet-levels-2-and-3) | Yes | Yes |
| `RG`, `RB`, `RDS`, `N`, `TT`, `JSSW`, `PBSW`, `WD` of MOSFET levels 1 to 3, 6 and 9 | – | Yes | Yes |
| `TBV1` of a diode: raises `BV` by a share per kelvin, where ngspice lowers it by volts | – | Yes | Yes |
| `NPN` and `PNP` of level 4 and 9: [VBIC](netlist.md#vbic) | Yes | Error | Yes |
| `NJF` and `PJF` of level 2: [Parker and Skellern](netlist.md#jfets-of-level-2) | Error | Yes | Yes |
| MOSFET level [6](netlist.md#mos-level-6), by Sakurai and Newton | Error | Error | Yes |
| MOSFET level 9, the same as 3 | Error | Error | Error |
| MOSFET level 7: BSIM3 version 3, level 8 here | – | Yes | – |
| Other MOSFET levels, except BSIM3 and BSIM4 | Error; also 8 and 14 | Error; also 8 | Error |

### MOSFET levels 2 and 3

What the manuals say about the same card in the other programs. None of them was run.

| Program | Same | Different |
| --- | --- | --- |
| PSpice | The manual names the report of Vladimirescu and Liu for both levels, and does not use `UTRA` either | The gate charge conserves; choose `.options moscharge=conserving`. `XQC` is an error here |
| LTspice | The help names the same report | The gate charge is that of Yang and Chatterjee. `UTRA` is listed for level 2 and has no effect here. `XD` is an error here |
| HSPICE | The names of the parameters, and the structure of the equations | Without `LD` it takes 0.75 `XJ`, without `NSUB` it finds that from `GAMMA`, which turns `KAPPA` on, and without both it takes `NSUB` = 1e15. Each gives a warning here. The factor for short channels is at most 1, the constant of `ETA` is 8.14 instead of 8.15, level 2 uses `UTRA`, and `CAPOP` selects the gate charge |

Without `NRD` and `NRS`, `RSH` counts for no squares in the PSpice and HSPICE dialects and for one in the others, and without
`NLEV` the flicker noise follows `NLEV=0` in the LTspice dialect and `NLEV=2` in the others, as the manuals say. This
holds for level 1, too.

### Statements

| Construct | HSPICE | PSpice | LTspice |
| --- | --- | --- | --- |
| `.temp` with several values: a sweep | Yes | Yes | Yes |
| `.tran stop` | – | – | Yes |
| `.tran` with a step of 0 | – | Yes | Yes |
| `.tran` with several pairs of step and stop | Error | – | – |
| `.tran ... SKIPBP`, `.TRAN/OP` | – | Yes, without the listing of `/OP` | – |
| `.tran` with `startup`, `steady` | – | – | Error |
| `LIN` in `.dc` | `source LIN points start stop` | Yes | Yes |
| `LIST`, `DEC`, `PARAM` in `.dc` | Error; use `.step` | Error; use `.step` | Error; use `.step` |
| `.data` with rows, `sweep` after `.dc`, `.tran` and `.ac`, `.dc data=name` | [Yes](analyses.md#tables-and-sweeps-of-hspice) | – | – |
| `.data` with `MER` or `LAM`, `sweep monte=`, `.tran data=`, `.ac data=` | Error | – | – |
| `.alter`, `.del lib` | [Yes](analyses.md#changes-to-the-netlist-with-alter) | – | – |
| `.alter` in an included file, `.print` in `.alter`, `.del lib` with a number | Error | – | – |
| `.step param` without a `.param` | – | – | Yes |
| `.step` over a parameter of a model | – | Error | Error |
| `.meas` with `from 1m to 2m` and `trig v(a)=1` | – | – | Yes |
| `.meas` without the analysis: the last one | Yes | – | Yes |
| `.ic` in `.op`, `.ac` and the like | Warning: only `.tran` holds it | Warning | – |
| `.param temp=50` | – | Error; use `.temp` | Error; use `.temp` |
| `.option parhier` | Yes; `global` is the default | – | – |
| `.option scale`, the [unit of sizes](netlist.md#settings) | Yes | Yes | Yes |
| `.option scalm` other than 1 | Error | – | – |
| `.protect`, `.unprotect` | Yes | – | – |
| `.probe`, `.backanno`, `.wave` | Warning, as all results are kept | Warning | Warning |
| `.four frequency harmonics v(out)` | – | Yes | Yes; the number of periods may follow, but not -1 |
| `.noise v(out) V1` with the frequencies of the first `.ac` | Yes | Yes | – |
| Last number of `.noise`: [the noise of each element](analyses.md#noise-of-each-element) | At every frequency | At every frequency | At every so many, as in ngspice |
| `.mc`, `.wcase`, `.savebias`, `.four` as `.fourier` | – | Error | – |

## Good to know

- **PSpice.** `B` is a transistor there. One with `v=` or `i=`, which PSpice does not have, stays an
  [expression source](netlist.md#elements), because ngspice reads it so among the statements of PSpice. `TEXT:` of a `.subckt` is an error. A `T_ABS` of -273 °C on a resistor, which libraries use
  to silence it, turns off its noise.
- **LTspice** adds 1 mΩ and a damping to every inductor. Ohmic adds only what the netlist gives. The parasitic parts
  are elements of their own, such as `c1#rser`, and `i(l1)` is the current of the inductance alone.
  An ideal diode is a source without noise. LTspice does not say where the parabola of `Epsilon` lies; Ohmic puts its
  middle at `Vfwd`, because only there can it touch both lines. Without a step, `.tran` takes a thousandth
  of the stop time, also in the PSpice dialect.
- **HSPICE.** A parameter replaces those of the same name in every subcircuit below it, even one that is given with the
  `X` element, unless the netlist says `.option parhier=local`, as design kits do. The circuit and the parameters of
  models are at 25 °C unless `.temp` and `.option tnom` say otherwise. Functions such as `agauss` only vary in a
  Monte Carlo analysis of HSPICE, which Ohmic does not have, so they give the nominal value; use
  `ohmic sweep --monte-carlo` to vary parameters.

- **`.alter`.** The manual does not say whether a second block starts from the netlist as written or as the first block
  left it, nor whether a second `.tran` replaces the first. Ohmic takes the changes as adding up, and lets an analysis
  replace those of its kind.

## How this was chosen

The rows come from the PSpice and LTspice style decks and libraries that ngspice is distributed with, and from the
manuals of the three programs, for HSPICE that of 1998. The programs themselves were not run. Of the 23 decks in the
folders `p-to-n-examples`, `optran` and `probe` of ngspice 47, 21 compile in the PSpice dialect and 12 in that of ngspice.
The other two need a file that is not distributed.

| Deck | Beside ngspice 47 with `ngbehavior=psa` |
| --- | --- |
| `TLV6001-test`, `TLV9002-test`, `HiPass3opamps_optran` | The gain at the outputs agrees within 7e-6, 4e-9 and 9e-8 at every frequency. ngspice finds no operating point of the first two and starts from an unsettled one |
| `op-test-adi`, `aswitch-pswitch`, `logic` | Every signal of `.dc` agrees within 5e-5, 3e-13 and 4e-17 |
| `switch-oscillators_inc` | The period is 4.782 ns in both, 1e-4 apart |
| `op-test` | Every signal within 5 %; the largest differences are internal nodes below a microvolt |
| `OP_MCP6041` | The supply current at the start is 13 % lower, because the output stage is at the corners of two tables, which ngspice rounds |
| `555-timer-2` | The timer `TLC555`, with MOSFETs of level 3, has a period of 3.867 ms in both, 1e-4 apart, with steps of at most 1 us |
| `Dual-NMOS-amp` | Runs to the end; ngspice stops at 26 ms |
