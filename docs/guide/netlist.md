# Netlist reference

A netlist is a text file. Case does not matter. Anything Ohmic does not support is reported, never
skipped in silence: what would change the result is an error, and what has no effect is a warning.

This page describes the language of ngspice, which is the default. Netlists for HSPICE, PSpice and LTspice
have [dialects](dialects.md) of their own.

## Lines

| Form | Meaning |
| --- | --- |
| First line | The title, always |
| `* text` | Comment line |
| `R1 a 0 1k ; text` | Comment at the end of a line; `//`, and `$` after a space, work too |
| `+ ...` | Continues the statement above |
| `.control` ... `.endc` | A [script](scripts.md), which `ohmic run` runs |
| `.title text` | Replaces the title of the first line |
| `.end` | End of the netlist. Later statements are not read, and a warning says so |

Some statements have a second name with the same meaning:

| Name | Also |
| --- | --- |
| `.param` | `.params`, `.parameters` |
| `.subckt` ... `.ends` | `.macro` ... `.eom` |
| `.include` | `.inc`, `.incl` |
| `.options` | `.option`, `.opt` |
| `.meas` | `.measure` |

`.width`, `.backanno` and `.wave` have no effect and give a warning. `.fft`, `.fourier`, `.mc`, `.wcase`, `.data`, `.alter`, `.del`,
`.lin`, `.ako` and `.savebias` ask for something that Ohmic cannot do, so they are errors; `.data`, `.alter` and `.del` work in [netlists for HSPICE](analyses.md#tables-and-sweeps-of-hspice). For a Fourier analysis use `.four`, and for
random variations [`ohmic sweep`](command-line.md#sweeps) or a [script](scripts.md#random-circuits).

A `.print` or `.plot` without the name of an analysis is left out with a warning, as in ngspice. `.print tran twice=par('2*v(out)')` gives an
expression a name.

If an element, an instance, a model or `.options` gives a parameter twice, or `.ic` or `.nodeset` a node, the last value counts, and a warning
says so.

## Numbers and expressions

Suffixes scale a number: `t` 1e12, `g` 1e9, `meg` 1e6, `k` 1e3, `m` 1e-3, `mil` 25.4e-6, `u` 1e-6, `n` 1e-9,
`p` 1e-12, `f` 1e-15, `a` 1e-18. **`m` and `M` are milli; mega is `meg`.** Letters after the suffix are units and
have no effect: `10uF`, `5V`. A digit after the suffix, as in `4k7`, is an error.

In the dialect of ngspice a parameter can also be text for a code model: `.param and="0001"`. Then
`table_values=and` or `table_values={and}` has that text, a subcircuit can have it as a parameter
(`X1 a b o gate table=and`), `both=and{or}` joins the texts of two parameters, and `delays="[1n 2n]"` stands
for a list of numbers. Where a number is needed, `size="2k"` counts as that number.

An expression stands in braces or single quotes and works wherever a number does: `{2*r}`, `'2*r'`. After an `=` it
needs neither when it has no spaces: `r=rs*(l+dl)/w`, `r=max(a,b)*2`.

- Operators, tightest first: `^` and `**` (grouping from the left); unary `-` `+` `!`; `*` `/` `%`; `+` `-`; `<` `<=` `>` `>=`;
  `==` `!=`; `&&`; `||`; `a ? b : c`.
- Functions: `abs sqrt sqr exp ln log log10 sin cos tan asin acos atan atan2 sinh cosh tanh asinh acosh atanh min max pow
  pwr sgn u u2 uramp floor ceil nint int limit if table pwl`. `log` is the natural logarithm. In a parameter `x**y`,
  `x^y` and `pwr(x,y)` are powers of the size of `x`, as in ngspice, and `pow(x,y)` is one of `x`. In a source, `x**y` and `x^y` of a
  negative `x` are powers of `x`, so that `(-2)**3` is -8, and 0 if `y` is no whole number. `pwr` has the sign of `x` there, so that
  `pwr(-2,2)` is -4. `eq0 ne0 gt0 lt0 ge0 le0`
  compare with zero and give 1 or 0.
- Constants: `pi` and `e`. `temper` is the circuit temperature in degrees Celsius.

### Random values

| Function | Value |
| --- | --- |
| `agauss(nominal, variation, sigma)` | Gaussian with a deviation of `variation/sigma`. With a `sigma` of zero always the nominal value |
| `gauss(nominal, variation, sigma)` | The same, with the variation relative to the nominal value |
| `aunif(nominal, variation)` | Even between `nominal-variation` and `nominal+variation` |
| `unif(nominal, variation)` | The same, with the variation relative to the nominal value |
| `limit(nominal, variation)` | One of the two ends. With three arguments, `limit(x, low, high)` keeps `x` in a range |

They work in every expression: `.model n nmos vto=agauss(0.7, 0.1, 3)`.

- Every subcircuit instance has its own values. As in ngspice, so has every use of a parameter whose definition
  calls one of these functions: after `.param r=agauss(1k,10,3)`, two resistors of `{r}` differ. After
  `.param r2={r}` two resistors of `{r2}` are equal, and so are those that use a value given to their subcircuit
  instance, as in `X1 a s rr={r}`.
- The values depend on the seed, which is 1 unless `.options seed=N` or a script changes it, and on the place of
  the expression in the netlist. The same netlist gives the same values every time, at all `.step` points and in
  every analysis. A [script](scripts.md#random-circuits) can ask for new ones.

## Definitions

| Statement | Meaning |
| --- | --- |
| `.param r=1k c={2*r}` | Parameters, in any order |
| `.csparam x={r*2}` | A parameter that [scripts](scripts.md) see as the vector `x` |
| `.func f(x)={x*x}` | A function. An argument can also name a node or element, as in `.func gain(a,b)={v(b)/v(a)}` |
| `.model name type (p=v ...)` | A device model. Of two with one name the first counts, with a warning. The card of a MOSFET can also give `l`, `w`, `ad`, `as`, `pd`, `nrd` and `nrs` for the transistors that do not |
| `.subckt name ports [p=default]` ... `.ends` | A subcircuit, used as `X1 nodes name p=value`. The word `params:` may stand before the values. `m=3` on the element puts three in parallel |
| `.if (cond)` ... `.elseif (cond)` ... `.else` ... `.endif` | Conditional lines. A branch not taken has no effect at all. In a condition `=` means `==` |
| `.include file` | Inserts a file. Relative paths start at the file that contains the line |
| `.lib file section` | Inserts the part of a file from `.lib section` to `.endl` |
| `.hdl file [define=NAME=value ...]` | Reads [models in Verilog-A](verilog-a.md), [digital modules](verilog.md) from a file that ends in `.v`, or `.sv` for [SystemVerilog](systemverilog.md), or [modules with both parts](verilog-ams.md) from one that ends in `.vams` |
| `.osdi file.osdi ...`, `.pre_osdi` | Reads the [Verilog-A source](verilog-a.md#compiled-models) `file.va` of a compiled model, if the netlist uses it. The compiled file is never loaded |
| `.parasitics file [instance=name] [corner=min\|typ\|max]` | Lays the [resistors and capacitors of a layout](layout.md) from a DSPF or SPEF file on the nets of the netlist |
| `.global node ...` | Nodes that are the same inside every subcircuit |

A node or element inside a subcircuit is named by its path: node `out` of `X1` is `x1.out`.

```spice deck
Two dividers in a row
.param top=1k
.subckt half in out r=1k
R1 in  out {r}
R2 out 0   {r}
.ends

V1 a 0 8
X1 a b half r={top}
X2 b c half r={100*top}
.op
.end
```

## Elements

The first letter of the name gives the type. Square brackets mark optional parts. The [reference](https://cyberdynecorp.github.io/ohmic/docs/reference/elements/)
lists the parameters of each.

| Element | Syntax |
| --- | --- |
| Resistor | `R1 a b value [tc1= tc2= temp= m=]`. The value may be an expression of voltages, currents and `time`; then the resistor has no noise |
| Capacitor | `C1 a b value [ic=]`. The value may be an expression of voltages, currents and `time`; then the current is that value times the slope of the voltage. `C1 a b q={expression}` gives the charge instead |
| Inductor | `L1 a b value [ic=]`. The value may be an expression, too; then the voltage is that value times the slope of the current. `L1 a b flux={expression}` gives the flux instead. `L1 a b coil nt=20` takes the value from the turns and from `length` and `dia` or `csect` of a `.model coil l(...)`. With `m=`, `i(L1)` in the expression of `L1` is the current of one of the copies. An inductor with an expression cannot be coupled |
| Coupling | `K1 L1 L2 k`, with `k` from -1 to 1. Up to 1.1 there is only a warning, for measured values. Another warning tells when the coefficients of three or more inductors are not possible together, as when two of them are close to a third one but a `K` between them is missing, or when several `K` of one pair, which add, are beyond 1 |
| Voltage source | `V1 + - [dc] value [ac magnitude [phase]] [waveform] [portnum n [z0 ohms] [pwr watts] [freq hertz]]`. With `portnum` it is a [port](analyses.md#s-parameters). `distof1` and `distof2`, each with a magnitude and a phase, are the tones of [`.disto`](analyses.md#distortion) |
| Current source | `I1 from to ...`, with the current flowing through the source from the first node to the second |
| Voltage-controlled voltage, current | `E1 + - c+ c- gain`, `G1 from to c+ c- gain` |
| Current-controlled current, voltage | `F1 from to Vname gain`, `H1 + - Vname gain` |
| Expression source | `B1 + - v={expression}` or `i={expression}` |
| GaAs transistor of PSpice | `B1 d g s model [area] [m= temp= dtemp=]`, in [netlists for PSpice](dialects.md) only; see [GASFET](#gaas-transistors-of-pspice) |
| Switch | `S1 a b c+ c- model [on\|off]`, `W1 a b Vname model [on\|off]`. The last word is the state it starts from, which counts between the two thresholds |
| Diode | `D1 anode cathode model [area] [pj=]`; `D1 anode cathode tj model thermal` with `rth0` and `cth0` on the card heats itself, and `tj` is its rise in kelvin. Its junction capacitance stays as it is where heat has brought the built-in potential to zero, near 1100 K, and all its laws end at 5000 K. At level 3 also `w= l=`, which together give area and perimeter |
| Bipolar transistor | `Q1 c b e [substrate [temperature]] model [area]` |
| JFET | `J1 d g s model [area]` |
| MESFET | `Z1 d g s model [area] [m= off ic=vds,vgs]`; at levels 2 to 4 `Z1 d g s model w= l= [m= ts= td= dtemp=]` |
| HFET | `Z1 d g s model w= l= [m= temp= dtemp= off ic=vds,vgs]`; see [HFETs](#mesfets-and-hfets-of-shur) |
| IGBT | `Z1 c g e model [area= wb= agd= kp= tau= m= off temp= dtemp=]`, in [netlists for PSpice and LTspice](dialects.md) only; see [IGBTs](#igbts) |
| MOSFET | `M1 d g s b model w= l= [ad= as= pd= ps= m=]`; with [levels 1 to 3 and 9](#mos-levels-1-to-3-and-9), [level 6](#mos-level-6), and more for [BSIM3 and BSIM4](#bsim3-and-bsim4), and [BSIM1 and BSIM2](#bsim1-and-bsim2) |
| MOSFET on an insulator | `M1 d g s e [p [b [t]]] model w= l= [...]`, where `e` lies below the oxide, `p` is the contact of the body, `b` the body and `t` the temperature; see [BSIMSOI](#transistors-on-an-insulator) |
| Power MOSFET | `M1 d g s model [m= temp= dtemp= off ic=vds,vgs]`, or `M1 d g s tj tc model thermal`; see [VDMOS](#power-mosfets) |
| Lossless transmission line | `T1 a b c d z0= td=`, or `z0= f= [nl=]`, `[ic=v1,i1,v2,i2]`; see [lines](#transmission-lines) |
| Lossy transmission line | `O1 a b c d model [ic=v1,i1,v2,i2]` |
| Coupled transmission lines | `P1 a1 a2 ... ra b1 b2 ... rb model [len=]` |
| Lossy transmission line, simple form | `Y1 a b c d model [len=]` |
| RC line in sections | `U1 a b common model l= [n=]` |
| Digital device, bridge or code model | `A1 ports model`; see [digital parts](mixed-signal.md) |
| Model in Verilog-A, digital module in [Verilog](verilog.md) or [SystemVerilog](systemverilog.md), or module with [both parts](verilog-ams.md) | `N1 nodes model [name=value ...]` |
| Subcircuit | `X1 nodes name [parameter=value]` |

Expressions of sources can read `v(a)`, `v(a,b)`, `i(Vname)`, `time`, `temper` and [`hertz`](#sources-over-frequency).

They can also remember the past:

| Function | Value | At an operating point |
| --- | --- | --- |
| `ddt(x)` | The derivative of `x` by time | 0 |
| `idt(x[, start])`, `sdt(x[, start])` | The integral of `x` over time | `start`, a constant, or 0 |

- Each becomes an unknown of the circuit with a name such as `v(b1#ddt1)`, which the time step control watches and every
  analysis sees: in `.ac`, `ddt(x)` is `s x` and `idt(x)` is `x/s`.
- They work wherever an expression belongs to an element: sources, and the values of `R`, `C` and `L`. In `.param`
  and `.meas` they are an error, except for `ddt` of a constant, which is 0, and `.print` leaves them out with a warning. A third argument, the reset of LTspice,
  and `idtmod` are errors everywhere.
- `ddt` of a step is as high as the step is steep, and its first value after a corner of the waveform is a mean over one
  step. In `.tran`, `ddt` always uses Gear's method, also under `method=trap`: the trapezoidal rule would oscillate around
  the derivative after every corner. So a resonator made of `ddt` slowly loses amplitude, as with
  [`method=gear`](accuracy.md). A `C` or `L` with an expression for its value, `q=` or `flux=` does not.
- Under `uic`, `idt` starts from `start`, while a source that shows it reads 0 at time zero, as every node without `.ic`.

Branch currents are `i(name)` for voltage sources and inductors. They count current that enters the first
node, so a supply that delivers current shows a negative one.

### Controlled sources with a curve

`E` and `G` also take other forms in place of the control nodes and the gain:

| Form | Output |
| --- | --- |
| `E1 + - value={expression}` | The expression. `vol=` for `E` and `cur=` for `G` mean the same |
| `E1 + - table {expression} (x1,y1) (x2,y2) ...` | Straight lines between the points, and the last value beyond them |
| `E1 + - laplace {expression} = {function}` | A [transfer function](#transfer-functions) times the expression |
| `E1 + - freq {expression} = (f,dB,degrees) ...` | A [table over frequency](#sources-over-frequency) times the expression |
| `E1 + - poly(n) a1 b1 ... p0 p1 p2 ...` | A polynomial of `n` voltages, each between two nodes |
| `E1 + - and(n) a1 b1 ... (x1,y1) (x2,y2) ...` | A gate: a table of the smallest of `n` voltages, or with `or` of the largest. `nand` and `nor` read the `y` from the last to the first |

`F` and `H` take `poly(n) V1 V2 ... p0 p1 ...` with currents of voltage sources. The coefficients of a polynomial of `x` and `y` belong to
`1`, `x`, `y`, `x²`, `xy`, `y²`, `x³` and so on. A single coefficient of one voltage or current is the gain. The gain can also be written `gain=`.

```spice deck
A product, and a curve from a table
Va a 0 2
Vb b 0 3
* The coefficients of 1, a, b, a*a and a*b
E1 product 0 poly(2) a 0 b 0 0 0 0 0 1
R1 product 0 1k
E2 curve   0 table {v(a)} (0,0) (1,4) (3,5)
R2 curve   0 1k
.op
.print op v(product) v(curve)
.end
```

The product is 6 V<!-- = op v(product) -->, and the curve gives 4.5 V<!-- = op v(curve) -->.

### Parameters of elements

Besides what the table of elements shows, these can follow as `name=value`:

| Element | Parameters |
| --- | --- |
| Resistor | `tc1 tc2 tce temp dtemp m scale l w ac noisy` |
| Capacitor | `tc1 tc2 temp dtemp m scale l w ic` |
| Inductor | `tc1 tc2 temp dtemp m scale ic` |
| Expression source `v=` | `tc1 tc2 temp dtemp` |
| Expression source `i=` | `tc1 tc2 temp dtemp m` |
| `I`, `F`, `G` | `m` |
| Diode | `area pj m temp dtemp ic` |
| Bipolar transistor | `area areab areac m temp dtemp icvbe icvce` |
| Bipolar transistor, VBIC | `area m temp dtemp icvbe icvce` |
| Bipolar transistor, HICUM | `m temp dtemp` |
| JFET, levels 1 and 2 | `area m temp dtemp` |
| MESFET | `area m icvds icvgs` |
| MESFET, levels 2 to 4 | `w l m ts td dtemp icvds icvgs` |
| HFET | `w l m temp dtemp icvds icvgs` |
| GaAs transistor of PSpice | `area m temp dtemp` |
| IGBT | `area wb agd kp tau m temp dtemp` |
| MOSFET, levels 1 to 3, 6 and 9 | `w l ad as pd ps nrd nrs m temp dtemp icvds icvgs icvbs` |
| BSIM1 and BSIM2 | `w l ad as pd ps nrd nrs m icvds icvgs icvbs` |
| HiSIM2 | `w l ad as pd ps nrd nrs m temp dtemp nf ngcon xgw xgl sa sb sd sca scb scc nsubcdfm mphdfm corg corbnet rbpb rbpd rbps rbdb rbsb icvds icvgs icvbs` |
| HiSIM_HV | `w l ad as pd ps nrd nrs m temp dtemp nf ngcon xgw xgl sa sb sd nsubcdfm corg corbnet coselfheat cosubnode rbpb rbpd rbps lover lovers loverld ldrift1 ldrift2 ldrift1s ldrift2s icvds icvgs icvbs` |
| BSIMSOI, levels 10 and 58 | `w l ad as pd ps nrd nrs m temp dtemp nf sa sb sd nbc nseg pdbcp psbcp agbcp agbcp2 agbcpd aebcp nrb frbody rbsb rbdb rth0 cth0 delvto bjtoff soimod rgatemod rbodymod icvds icvgs icvbs icves` |

- **`m`** is the number of equal elements in parallel. **`scale`** multiplies the value of a passive element.
- **`temp`** is the temperature of this element in degrees Celsius, and **`dtemp`** its distance from that of the circuit.
- **`tc1`** and **`tc2`** multiply the value by `1 + tc1 d + tc2 d²`, where `d` is the distance from `tnom`. A resistor with
  **`tce`** has the factor `1.01^(tce d)` instead.
- **`ac`** is another resistance for small-signal analyses. **`noisy=0`** makes a resistor without noise.
  A resistor whose value is an expression has noise only with **`noisy=1`**, or after `set enable_noisy_r` in a script: white
  noise of the resistance at the operating point.
- **`l`** and **`w`** of resistors and capacitors need a [model](#passive-elements-by-size).
- **`area`** scales a junction, and **`pj`** is its perimeter. `areab` and `areac` are the areas of base and collector.
- **`ad as pd ps`** are the areas and perimeters of drain and source, and **`nrd nrs`** their lengths in squares, for `rsh` of the model.
  Levels 1 to 3, 6 and 9 have `w` and `l` of 100 um when the element does not give them, as in ngspice.
- **`ic`** is the state at time zero of a `.tran` with `uic`. Transistors take a list: `ic=vbe,vce`, `ic=vds,vgs` or `ic=vds,vgs,vbs`. The word
  **`off`** on a diode or transistor starts the search for the operating point with it switched off.

```spice deck
Two warm resistors
V1 a 0 1
R1 a 0 1k tc1=4m dtemp=50
R2 a 0 1k tc1=4m m=2
.op
.print op @r1[i] @r2[i]
.end
```

`R1` is 50 degrees warmer than `tnom`, so it has 1.2 kΩ and takes 833 uA<!-- = op @r1[i] -->. `R2` stands for two resistors, which take 2 mA<!-- = op @r2[i] -->.

### Currents, voltages and powers

`i(r1)` is the current through any element with two terminals, from its first to its second one: in `.print`, `.save`, `.four`, `.meas`, `.tf`, and in
the expression of a source, as in `B1 a 0 v=100*i(r1)`. `.probe` adds more to the results, for elements and instances of subcircuits, also within others:

| Statement | Results |
| --- | --- |
| `.probe alli` | The current into every terminal of all elements and instances of the main circuit |
| `.probe i(r1) i(x1.r2)` | `i(r1)`, in scripts also `r1#branch` |
| `.probe i(m1)` | `i(m1:d)`, `i(m1:g)`, `i(m1:s)`, `i(m1:b_tj)`: the current into each terminal |
| `.probe i(m1,g) i(x1,out)` | One of them, by its name or number; for an instance by the name in `.subckt` |
| `.probe vd(r1) vd(m1:d:s) vd(m1:1:0) vd(m1:d, m2:s)` | The voltage across an element, between two of its terminals, to ground, or between two elements: `vd_r1`, `vd_m1:d:s`, `vd_m1:d:0`, `vd_m1:d_m2:s` |
| `.probe p(m1) p(x1)` | `m1:power`, the power that goes into the element or instance |
| `.probe v(out)` | Keeps a voltage beside those that `.save` names |

The terminals are `d g s b_tj` of a MOSFET, `c b e s` of a bipolar transistor, `d g s` of a JFET or MESFET, `a c` of a diode, and `n1`, `n2` and so on of all others. If there is a
`.save`, the results of `.probe` join it; without one all results are kept anyway. As in ngspice a source of 0 V measures each current, so there is one more
equation for each. The currents of an instance within another one, and of one with digital parts or code models at its nodes, are not measured, and a warning says so. In `.ac` a power
is how it changes at the operating point, `V*i + I*v`, as in ngspice; `.disto` and the periodic analyses have none. `F`, `H`, `W` and `%vnam` still need a voltage source or an inductor.

### Quantities of devices

`.option savecurrents` adds the currents of all devices to the results, also in subcircuits, with the [names](schematics.md#results-in-the-drawing) that ngspice gives them. `.save`,
`.print` and `.plot` inside a subcircuit count for each instance, with the path of the instance before the names.

`@name[quantity]` is a value inside a device. It can stand in `.save` and `.print` for `.op`, `.dc` and `.tran`, and in [scripts](scripts.md):

| Element | Quantities |
| --- | --- |
| Resistor | `i v p r g ac m temp` |
| Capacitor | `v q c m ic temp` |
| Inductor | `i v flux l m ic temp` |
| `V`, `I` | `v i p dc acmag acphase` |
| `E`, `F`, `G`, `H` | `v i p gain` |
| Expression source | `v i p` |
| Switch | `v i p g ron roff` |
| Diode | `vd id gd cd q p area pj m temp` |
| Bipolar transistor | `ic ib ie isub vbe vbc vce gm go gpi gmu gx cpi cmu cbx csub p area m temp` |
| Bipolar transistor, VBIC | `ic ib ie is vbe vbc vce gm go gpi gmu gx cbe cbex cbc cbcx cbep cbcp p area m temp` |
| JFET, levels 1 and 2 | `vgs vgd vds id ig is igs igd gm gds ggs ggd cgs cgd p area m temp` |
| MESFET | `vgs vgd vds id ig is igs igd gm gds ggs ggd cgs cgd p area m` |
| MESFET, levels 2 to 4, and HFET | `vgs vgd vds id ig is igs igd gm gds ggs ggd cgs cgd p l w m ts td` |
| GaAs transistor of PSpice | `vgs vgd vds id ig is igs igd gm gds cgs cgd p area m temp` |
| IGBT | `vce vge vds veb ic ig ie imos icss ibss imult gm rb qeb cge cgc cds ccer p area wb agd kp tau m temp` |
| MOSFET, levels 1 to 3, 6 and 9 | `id ig ib is ibs ibd vgs vds vbs vbd vth vdsat gm gds gmbs gbs gbd cgs cgd cgb cbs cbd rd rs p w l ad as pd ps nrd nrs m temp` |
| BSIM1 and BSIM2 | `id ibs ibd vgs vds vbs vbd vth vdsat gm gds gmbs gbs gbd qg qd qb` |
| HiSIM2 | `id isub igidl igisl igs igd igb ibs ibd vgs vds vbs vbd vth vdsat gm gds gmbs gbs gbd qg qd qs qb cgg cgd cgs cgb capbs capbd` |
| HiSIM_HV | `id isub isubld idsibpc igidl igisl igs igd igb ibs ibd vgs vds vbs vbd deltemp vth vdsat rs rd gm gds gmbs gbs gbd qg qd qs qb cgg cgd cgs cgb capbs capbd` |
| BSIMSOI | `id ic isub igidl igisl igs igd igb ibs ibd vgs vds vbs vbd ves deltemp vth vdsat gm gds gmbs gme gbs gbd` |
| Power MOSFET | `id ig is idio vgs vds vth gm gds cgs cgd cds qgs qgd qdio rd rs p m temp` |

`p` is the power that the device takes up, in watts. `r` of a resistor, `c` of a capacitor and `l` of an inductor are the values
before `temp`, `dtemp` and their coefficients change them. Names that begin with `g` are conductances, and those that begin with `c` capacitances. A device in a
subcircuit is `@x1.r1[i]`. A quantity without a value, such as `ac` of a resistor that has none, is left out with a warning.

```spice deck
A transistor from inside
Vcc vcc 0 12
Rb vcc b 1meg
Rc vcc c 4.7k
Q1 c b 0 qn
.model qn npn(is=1e-14 bf=100)
.op
.print op @q1[ic] @q1[gm] @q1[p]
.end
```

## Transfer functions

`laplace {expression} = {function}` gives `E` or `G` an output that is a function of the Laplace variable `s` times
the expression. The words of [other programs](dialects.md#elements) for it work in their dialects.

```spice deck
A filter and its response to a step
.param f0=10k q=2 w0={2*pi*f0}
.func biquad(s) {1/(1 + s/(q*w0) + (s/w0)^2)}
V1 in 0 ac 1 pulse(0 1 10u 1u 1u 1 1)
E1 out 0 laplace {v(in)} = {biquad(s)*(1 + s/(3*w0))}
R1 out 0 1k
.tran 1u 500u
.ac dec 20 100 1meg
.end
```

- The function is a ratio of polynomials: `+`, `-`, `*`, `/` and whole powers of `s`, up to degree 100, with parameters
  and functions of `.func`. `^` is a power here in every dialect. A factor `exp(-s*T)` is a delay by `T`, see below. Anything else is an error, and so
  is a numerator of higher degree than the denominator.
- It becomes differential equations that the simulator solves with the circuit, in every analysis. Nothing is sampled
  and there is no window to choose. Its states are listed as voltages such as `v(e1#s0_0)`.
- Keep a function of high order in factors. Multiplied out, its poles depend on the last digits of the coefficients.
  A sum of many fractions is multiplied out too. When its coefficients leave the range of numbers, which is an error,
  spread the sum over several `G` sources in parallel.
- At the operating point the source has the value of the function at `s=0`. With a pole there, as in `1/s`, the output
  is only determined inside a feedback loop. Otherwise the circuit has no unique solution, which is an error. Use
  `.tran ... uic`, or a pole near zero such as `1/(s+1m)`.

A delay `exp(-s*T)` is that of a [line without losses](#transmission-lines) behind the ratio, so it works in `.tran` as well as in
the analyses over frequency, but not in `.pz`, `.pnoise`, `.pss` and `.hb`. It has to be a factor of the whole function: a sum of
terms with different delays, such as `(1-exp(-s*T))/(s*T)`, is an error. One source for each term does the same where the terms
have no pole at `s = 0`.

## Sources over frequency

`E1 + - freq {expression} = (f1,dB,degrees) (f2,dB,degrees) ...` multiplies small signals by a table. `G` does the same with a
current.

- Between two rows the decibels follow a straight line over the logarithm of the frequency, and the phase one over the frequency.
  From a row at 0 Hz, or next to a magnitude of zero, the magnitude itself follows a straight line over the frequency.
- Outside the table the output is zero, as in PSpice. An operating point takes the gain at 0 Hz, so give a row there.
- The words `mag`, `rad` and `r_i` before the rows stand for plain magnitudes, radians, and real and imaginary parts.
  `delay=t` adds a delay.

In expressions of elements, also of `R`, `C` and `L`, `hertz` is the frequency of the small signals: `R1 a b {1k*sqrt(1+hertz/1meg)}`
is a wire with a skin effect. It is 0 at an operating point.

Both work in `.ac`, `.noise`, `.sp` and at operating points. In `.tran`, `.pss`, `.hb`, `.disto`, `.pz` and `.sens ... ac` they are an
error. A table says nothing about the frequencies between and beyond its rows, and most tables and most uses of `hertz` have no
response in time that begins after its cause. Use `laplace` with a function of `s` there.

## Waveforms

| Waveform | Arguments |
| --- | --- |
| `pulse(v1 v2 td tr tf pw per np)` | Pulses. After `np` periods the source stays at `v1`; without `np`, or with 0, they never end |
| `sin(vo va freq td theta phase)` | Damped sine; phase in degrees |
| `exp(v1 v2 td1 tau1 td2 tau2)` | Exponential edges |
| `pwl(t1 v1 t2 v2 ...) [r=] [td=]` | Straight lines between points |
| `sffm(vo va fc mdi fs td phasem phasec)` | Frequency modulation: carrier `fc`, signal `fs`. Zero until `td` |
| `am(vo vmo vma fm fc td phasem phasec)` | Amplitude modulation: `vo + (vmo + vma sin(fm)) sin(fc)`. Zero until `td` |
| `vmrf(amp=... freq=... rate=... ...)` | A carrier with [digital modulation](#digital-modulation) |
| `trnoise(na ts nalpha namp rtsam rtscapt rtsemt)` | Noise with a new value every `ts`: white with deviation `na`, `1/f^nalpha` of size `namp`, and jumps of height `rtsam` with mean times `rtscapt` off and `rtsemt` on |
| `trrandom(type ts td p1 p2)` | A value held for `ts`. Type 1 is even between `p2-p1` and `p2+p1`, 2 Gaussian with deviation `p1` and mean `p2`, 3 exponential with mean `p1`, 4 Poisson with mean `p1`; 3 and 4 add `p2` |
| `external` | A program that has Ohmic as a library sets the value while the analysis waits, see [Step by step beside another program](../library/running.md#step-by-step-beside-another-program). Until then, and in `ohmic run`, the source has its DC value. A voltage source takes a resistance in series, without noise: `rser=30` |

A source without a DC value uses its waveform at time zero. `trnoise` and `trrandom` add to the DC value
instead, and have an effect only in `.tran`. Their values belong to the name of the source, so results repeat.

### Digital modulation

```spice
V1 in 0 vmrf(amp=1 freq=1g phase=0 mod=qpsk filter=rcos filcoef=0.25 rate=10meg bitstream=prbs9 td=0)
```

The form is that of HSPICE. The voltage is `amp (I(t) cos(w t + phase) - Q(t) sin(w t + phase))`, in every analysis over time. [`.env`](analyses.md#modulated-signals) follows it
without a step for each period of the carrier.

| Setting | Meaning |
| --- | --- |
| `amp` | The peak voltage at a symbol, 1 unless given |
| `freq`, `rate` | The carrier, and the number of bits in each second. Both are needed |
| `phase` | The phase of the carrier in degrees |
| `mod` | `bpsk` has one bit in each symbol, `qpsk`, the default, two: the first in phase, the second in quadrature. A 1 is positive |
| `filter` | The shape of the pulses: `none` holds each symbol, `cos` is a raised cosine, `rcos` its root, and `gauss` a filter of Gauss |
| `filcoef` | The roll-off of `cos` and `rcos`, above 0 and at most 1 (0.35), or the bandwidth of `gauss` times the length of a symbol, from 0.1 to 10 (0.3) |
| `bitstream` | The bits, which repeat: `1011b`, `2fh`, or `prbs7`, `prbs9`, `prbs11` or `prbs15` (`prbs9`), a sequence that repeats after `2^n - 1` bits |
| `td` | A delay |

- The symbols go on before time zero, so there is no start in the signal.
- `cos` and `rcos` end smoothly 32 symbols from their middle.

## Models

| Type | Model |
| --- | --- |
| `d` | Junction diode, level 1 or 3. Level 3 has no metal and polysilicon capacitances |
| `numd` | [Diode from its doping](#diodes-from-their-doping), level 1 for one dimension and 2 for [two](#devices-in-two-dimensions) |
| `nbjt` | [Bipolar transistor from its doping](#transistors-from-their-doping), level 1 for one dimension and 2 for [two](#devices-in-two-dimensions) |
| `numos` | [MOSFET from its geometry and doping](#devices-in-two-dimensions) |
| `npn`, `pnp` | Gummel-Poon, level 1, with [quasi-saturation](#quasi-saturation), [VBIC](#vbic), level 4 or 9, and [HICUM](#hicum-level-2), level 8 |
| `njf`, `pjf` | Shichman-Hodges, level 1, and [Parker-Skellern](#jfets-of-level-2), level 2 |
| `nmf`, `pmf` | [MESFET](#mesfets) of Statz, level 1, and [of Shur](#mesfets-and-hfets-of-shur), levels 2 to 4 |
| `nhfet`, `phfet` | [HFET](#mesfets-and-hfets-of-shur) of Shur, levels 5, which is the default, and 6. `nmf` and `pmf` with these levels mean the same |
| `gasfet` | [GaAs transistor](#gaas-transistors-of-pspice) of PSpice, levels 1 to 5 |
| `nigbt` | [IGBT](#igbts) of PSpice and LTspice, after Hefner |
| `nmos`, `pmos` | [Levels 1 to 3 and 9](#mos-levels-1-to-3-and-9), of which 1 is the default, [level 6](#mos-level-6), [BSIM1 and BSIM2](#bsim1-and-bsim2), levels 4 and 5, [BSIM3 and BSIM4](#bsim3-and-bsim4), [HiSIM2](#hisim2), level 68, [HiSIM_HV](#hisim_hv), level 73, and [BSIMSOI](#transistors-on-an-insulator), levels 10 and 55 to 58 |
| `vdmos`, `vdmosn`, `vdmosp` | [Vertical power MOSFET](#power-mosfets) with its body diode |
| `sw`, `csw` | Switches: `vt`, `vh` or `it`, `ih`, and `ron`, `roff` |
| `vswitch`, `iswitch` | Switches of PSpice for `S` and `W`, whose resistance moves smoothly from `roff` (1e6) at `voff` (0) to `ron` (1) at `von` (1). `ioff` (0) and `ion` (1m) for `W` |
| `r`, `c`, `l` | Passive elements with geometry and temperature coefficients |
| `ltra`, `txl`, `cpl`, `urc` | [Lines](#transmission-lines): lossy, coupled, and RC in sections |
| `d_inverter`, `adc_bridge`, `gain`, ... | Code models for `A` elements; see [digital parts](mixed-signal.md) |

`.model q2 ako:q1 npn (bf=50)` makes a copy of the model `q1` with some values changed, and at most 100 models can follow from each other in this way. A card can also set the
temperature of its elements, unless they set their own: `t_abs` in degrees, `t_rel_global` as the distance from the
circuit, or `t_rel_local` as that from the `ako` model. `t_measured` is another name for `tnom`.

The [reference](https://cyberdynecorp.github.io/ohmic/docs/reference/models/) lists the parameters of each type with their defaults, except those of the BSIM models. Another level, or a parameter that the model does not have, is an error that names it. Ratings (`..._max`),
`rth0` and `cth0` of a model that does not heat itself, and data sheet entries such as `mfg` or `vceo`, have no effect and give a warning.

Of the diode parameters, `ibvl` and `nbvl` (1) add a second exponential to the breakdown, `ibvl` at `bv`, by which the
current rises early. `tikf` changes `ikf` with the temperature, and `tbv2` changes `bv` with its square. All follow the PSpice
Reference Guide. `tbv1` is `tcv` of ngspice, unless the netlist is written for [PSpice or LTspice](dialects.md#models).

### Diodes from their doping

A model of the type `numd` describes a diode by its geometry and its doping instead of by fitted parameters, in the format of
CIDER, which ngspice can contain. Poisson's equation and the drift and diffusion of electrons and holes are solved on a row of nodes
together with the circuit, in every analysis but `.noise`. The example `examples/doped_diode.cir` shows how such a diode turns off.

```spice
D1 a k rectifier area=1000
.model rectifier numd level=1
+ options defa=1p
+ x.mesh loc=0 n=1
+ x.mesh loc=2 n=101
+ domain num=1 material=1
+ material num=1 silicon
+ doping gauss p.type conc=1e19 x.l=0 x.h=0 char.l=0.2
+ doping unif n.type conc=1e16
+ models srh auger bgn concmob fieldmob
```

Each line after the first is a card with parameters of its own. A second `+` continues the card above. Names can be shortened as long
as they stay clear, and `^` before a flag turns it off. Lengths are in micrometres, concentrations in 1/cm³, and other values in centimetres,
volts and seconds. The first terminal is at the lowest `x`.

| Card | Parameters |
| --- | --- |
| `options` | `defa`, the cross section in m² that `area` of the element multiplies; `tnom` |
| `x.mesh` | A line of the mesh: `location` or `width`, and its `number`, or `node`, which means the same. The lines between two are evenly spaced. After a `width` the number counts the steps to there. [Uneven steps](#uneven-meshes-and-several-materials) |
| `domain`, `region` | `number`, `material`, `x.low`, `x.high`: which part is made of which material |
| `material` | `number`, then `silicon`, `polysilicon`, `gaas`, `oxide`, `nitride` or `insulator`, and constants such as `eg`, `permittivity` (in F/cm, or relative if above 0.1), `tn`, `tp`, `nc`, `nv`, `cn`, `cp` |
| `doping` | `uniform`, `linear`, `gaussian`, `erfc` or `exponential`; `n.type` or `p.type`; `concentration`; `x.low`, `x.high`, `char.length`. All that covers a place adds up. The profile falls off outside of `x.low` to `x.high`; with one of them it has its peak there, and with none in the centre. `ascii infile=name` reads the profile from a file: the number of points, then for each a depth in um and a concentration, whose sign does not count. `domains` limits a profile to some domains |
| `models` | `bgn` narrows the gap with the doping; `srh` recombines by traps, with `conctau` by doping; `auger`; `avalanche`; `concmob` and `fieldmob` lower the mobility with doping and field, `tempmob` changes it with the temperature. Without this card none of them acts |
| `mobility` | `material`; `concmodel` (`ct`, `ar`, `uf`, `sg`, `ga`), `fieldmodel` (`ct`, `ar`, `sg`, `ga`), `init`, which takes all constants of these models as well, and constants such as `mumax`, `mumin`, `vsat` for `electron` or `hole` and `majority` or `minority` carriers. Without these words a card is for majority electrons, and `vsat` holds for majority and minority carriers |
| `method` | `itlim`, the iterations within the device, at least 20 |

Cards for [two dimensions](#devices-in-two-dimensions) need `level=2`. `output` files and whatever else is missing are errors that name the card, or warnings if they cannot change the
result. The element accepts `area`, `m`, `temp`, `dtemp` and `off`; the last has no effect and gives a warning.

At rest `@d1[id]`, `@d1[gd]` and `@d1[cd]` are the current, the conductance and the capacitance, also as `g11` to `g22` and `c11` to `c22`.
During `.tran` they have no value, since they depend on the past: use the current of a source in series. `.noise`, `.pnoise` and the noise of `.sp` leave the diode out,
with a warning.

Beyond the voltage of an avalanche breakdown a small change of the voltage changes the current a thousandfold, so give the circuit a
resistance there. With an ideal source the current is only limited by the silicon, and may be thousands of amperes.
`.hb` may not converge where the current changes by many decades within a period; `.pss` does.
A few hundred nodes are plenty: they cost as much time as three times as many nodes of a circuit.

#### Uneven meshes and several materials

Close steps cost time where nothing happens. Instead of its `number`, a line can give the steps before it: `h.start` in um at the
line before, `h.end` at this one, or both. Each step is about `ratio` (1) times the one next to it. With one dense end `h.max` limits them.

```spice
+ x.mesh loc=0   n=1
+ x.mesh loc=0.6 n=61
+ x.mesh loc=3   h.start=0.01 ratio=1.1 h.max=0.05
```

Domains can have different materials. Between two semiconductors `affinity` and `eg` decide where their bands meet. An insulator
carries no current, and a contact on it is a metal whose electrons lie 4.1 V below the vacuum. So oxide on silicon is a MIS capacitor.
Where the voltage depletes lightly doped silicon below it and the mesh there is fine, a static solution may take a minute or end
with the error that there is no unique solution, above all with several such devices in a circuit. A coarser mesh can help.
A semiconductor between two insulators has no contact and is an error.

### Transistors from their doping

A model of the type `nbjt` is a bipolar transistor of the same cards. The emitter is at the lowest `x` and the collector at the
highest, and the doping decides whether it is an npn or a pnp. The example `examples/doped_transistor.cir` shows how the gain
follows from the doping, and how it falls where the current is large.

```spice
Q1 c b e planar area=100
.model planar nbjt level=1
+ options defa=1p base.depth=0.45 base.length=0.5
+ x.mesh loc=0 n=1
+ x.mesh loc=3 n=301
+ domain num=1 material=1
+ material num=1 silicon
+ doping gauss n.type conc=1e20 x.l=0 x.h=0 char.l=0.115
+ doping gauss p.type conc=1e18 x.l=0 x.h=0 char.l=0.28
+ doping unif n.type conc=1e16
+ models srh auger bgn conctau concmob fieldmob
```

The base contact supplies majority carriers at one node. These parameters of the card `options` belong to it:

| Parameter | Meaning |
| --- | --- |
| `base.depth` | Place of the contact in um. Without it, about the middle of the base |
| `base.length` | Distance of the contact from its node in um, which gives the base a resistance. Without it, one step of the mesh |
| `base.area` | Area of the contact, relative to that of the emitter (1) |

At rest `@q1[ic]`, `@q1[ib]`, `@q1[g11]` to `@q1[g22]` and `@q1[c11]` to `@q1[c22]` are the currents, conductances and capacitances, with
1 for the collector and 2 for the base. Give the base enough thickness: at some volts the collector empties a base that is thin
and thinly doped, and then current flows whatever the base does (punch-through). Such a transistor can have two states at the same voltages.
Keep `base.depth` away from the junctions, too: where the collector has emptied the place of the contact, a current of some 1e-5 A/cm² is not exact.

`.pz` finds the poles and zeros with every inner node as an unknown. That is exact, but takes a minute for a transistor of 400 nodes, is an
error for more than about 500 nodes in all, and most of the poles belong to the silicon. `.ac` is quick.

### Devices in two dimensions

With `level=2`, `numd` and `nbjt` have a cross section with `x` along the surface and `y` downwards, and every contact has its place on it. A model of
the type `numos` is a MOSFET, always of this kind. The example `examples/doped_mosfet.cir` shows how the current of one follows from its oxide
and its doping.

```spice
M1 d g s b surface w=2
.model surface numos
+ options defw=10u
+ x.mesh loc=0   n=1
+ x.mesh loc=0.8 n=5
+ x.mesh loc=2.2 n=17
+ x.mesh loc=3   n=21
+ y.mesh loc=-0.02 n=1
+ y.mesh loc=0     n=3
+ y.mesh loc=0.01  n=7
+ y.mesh loc=0.25  n=15
+ y.mesh loc=1.5   n=22
+ domain num=1 material=1 y.h=0
+ domain num=2 material=2 y.l=0
+ material num=1 oxide
+ material num=2 silicon
+ electrode num=1 x.l=2.4 y.l=0 y.h=0
+ electrode num=2 x.l=0.8 x.h=2.2 y.h=-0.02
+ electrode num=3 x.h=0.6 y.l=0 y.h=0
+ electrode num=4 y.l=1.5
+ contact num=2 workf=4.1
+ doping unif p.type conc=3e16
+ doping gauss n.type conc=1e20 x.l=0   x.h=0.9 y.l=0 y.h=0 char.l=0.08 ratio=0.8
+ doping gauss n.type conc=1e20 x.l=2.1 x.h=3   y.l=0 y.h=0 char.l=0.08 ratio=0.8
+ interface domain=2 neighbor=1 x.l=0.8 x.h=2.2 layer.width=0
+ models srh auger conctau concmob fieldmob surfmob transmob
```

The cards of one dimension mean the same here, and `x.low` and `x.high` have the partners `y.low` and `y.high`. These are new:

| Card | Parameters |
| --- | --- |
| `options` | `defw`, the width of the device in m; without it `defa` / `defl`, and without these 1 m. `base.depth`, `base.area` and `base.length` have no effect, because the base has a contact like the others |
| `y.mesh` | The lines across the others, as for `x.mesh` |
| `electrode` | `number`, and the box of its nodes in um with `x.low`, `x.high`, `y.low` and `y.high`, or in lines with `ix.low` to `iy.high`. Ends move to the closest line of the mesh. The numbers follow the nodes of the element: `d g s b`, `c b e` or anode and cathode. Several cards of one number make one contact |
| `contact` | `number` and `workfunction` (4.1 V), for a contact on an insulator |
| `interface` | `domain` and `neighbor`; a box; `qf`, a charge between them in C/cm²; `sn` and `sp`, the speeds at which electrons and holes recombine there, in cm/s, which need `srh`; `layer.width` |
| `boundary` | The same between `domain` and whatever is beside it |
| `doping` | Beside its box a profile falls off by `ratio` times `char.length`, with the same shape or with `lat.unif`, `lat.lin`, `lat.gauss`, `lat.erfc` or `lat.exp` |
| `models` | `surfmob` gives the carriers of a surface layer a lower mobility, `transmob` lets it fall with the field across the layer, and `matchmob` starts from the mobility of the bulk |
| `mobility` | `mus`, `ec.a` and `ec.b` of a surface layer, by `electron` or `hole` |

An interface, a domain or a work function that has no place on the mesh gives a warning.

A surface layer exists only below an `interface` or `boundary` with `layer.width`, its depth in um. At 0 the depth is the Debye length of the doping. The whole
cell of the mesh counts in which it begins, except beside a contact. Put a few lines into the first 10 nm below an oxide, where the
carriers of the channel are, and some more into the layer below that the gate empties.

The element accepts `area`, `w` and `m`, which all multiply the width, then `temp`, `dtemp`, and the initial voltages `ic` or `icvds`, `icvgs`, `icvbs` and `icvbe`, `icvce`
for `uic`. So `w` is a number without a unit here, unlike that of `nmos`, and `.option scale` does not change it. `off`, `l` and the `level` of `numos` have no effect;
`l` and `off` give a warning.

At rest a `numos` has `@m1[id]`, `ig`, `is`, `ib`, `gm`, `gds`, and all derivatives between its contacts as `g11` to `g44` and `c11` to `c44`, with 1 to 4 for `d g s b`.
Each value solves the device once more, so save only what you need.

The time grows faster than the mesh. On one core it takes about:

| Nodes | One iteration | From zero to 0.7 V | Memory for the matrix |
| --- | --- | --- | --- |
| 500 | 2 ms | 0.05 s | 1.4 MB |
| 1000 | 10 ms | 0.16 s | 3.6 MB |
| 3000 | 43 ms | 0.7 s | 17 MB |
| 6000 | 120 ms | 1.9 s | 40 MB |

With `avalanche` an iteration takes about twice as long and the matrix twice the memory. An operating point beyond the breakdown needs many iterations:
in a test 1.5 minutes with 870 nodes, and 1.8 minutes with 3400.

A mesh of more than 10 000 nodes is an error. The simulator in the browser is about as fast, but its page allows 10 000 unknowns for the whole
circuit, and each node of a semiconductor has three: about 3300 nodes. A transient analysis with several devices takes minutes there as well. `.pz` makes a dense matrix of all inner unknowns and is an error for more than about 500 nodes in all.

A device that snaps back, as in latch-up, can have no static state that a voltage reaches step by step. `.op` then ends with "no convergence", after up to half a minute.

### Quasi-saturation

With `rco`, an `npn` or `pnp` transistor of level 1 has an epitaxial layer between its collector and its base, after Kull and others
(IEEE Transactions on Electron Devices 32, 1985), with the equations of the PSpice Reference Guide.

| Parameter (default) | Meaning |
| --- | --- |
| `rco` | Resistance of the layer; zero means no layer. The other parameters then have no effect and give a warning |
| `vo` (10) | Voltage at which the carriers reach their highest speed |
| `gamma` (1e-11) | Doping of the layer. Charge from the junction lowers the resistance |
| `qco` | Charge of the layer |
| `quasimod` (0) | 1 lets `rco`, `vo` and `gamma` change with the temperature, by `vg` (1.206), `cn` and `d` |

The example `examples/quasi_saturation.cir` compares a transistor with and without it.

### Passive elements by size

A resistor or capacitor can follow from its length `l` and width `w` on a chip. The model holds the properties of the layer:

- `r`: the value is `rsh (l - 2 short) / (w - 2 narrow)`, with the resistance `rsh` of a square. Both sizes are 10 um unless the element or the model gives them.
- `c`: the value is `cj l w + 2 cjsw (l + w)`, with a capacitance per area and one per length of the edge. `narrow` and `short` are taken
  off `w` and `l` once. In place of `cj`, `thick` and `di` give the thickness of an insulator and its relative permittivity.

A value on the element goes first. A model can also give the value, as `r` or `cap`, and `tc1`, `tc2`, `tnom` for all its elements.

```spice deck
Resistor and capacitor on a chip
V1 in  0   1
R1 in  out poly l=100u w=2u
R2 out 0   1k
C1 out 0   plate l=100u w=50u
.model poly  r(rsh=20)
.model plate c(cj=1m cjsw=0.1n)
.op
.print op @r1[r] @c1[c]
.end
```

The resistor has 1000 Ω<!-- = op @r1[r] --> and the capacitor 5.03 pF<!-- = op @c1[c] -->.

### Transmission lines

```spice
T1 a 0 b 0 z0=50 td=1n
O1 a 0 b 0 cable
U1 a b 0 wire l=1m
.model cable ltra(r=0.2 l=9.13n c=3.65p len=24)
.model wire urc(rperl=200k cperl=200p)
P1 a1 a2 0 b1 b2 0 pair len=0.15
.model pair cpl r=5 0 5 l=300n 45n 300n g=0 0 0 c=120p -6p 120p length=1
```

`T`, `O` and `Y` join the pair of nodes `a b` with the pair `c d`. Only the voltage inside each pair counts, so each end
needs its own path to ground. Their currents are `i(t1#i1)` and `i(t1#i2)`, into the first node of each pair.
At an operating point a line without `r` is a wire. Lines in a ring or side by side then share the current like
inductors of `z0 td`, which is what remains of `.ac` at ever lower frequencies. `.tf`, `.sens` and `.hb` do the same. If an inductor
or a voltage source is in the ring too, or a line that returns through a second node beside one that returns through the ground, these analyses can find
no unique solution. The message then names a line of the ring: put 1 mΩ into it.

- **`T`** has no losses. Its delay is `td`, or that of `nl` wavelengths at the frequency `f`; `nl` is 0.25 by default.
- **`O`** takes `r`, `l`, `g` and `c` per length and the length `len` from a model `ltra`, in any unit of length. It
  needs `c` with `l`, `r` or both, or `r` and `g` alone; `g` can join any of these. It is the exact solution for
  constant losses, without sections. For losses that grow with the frequency take `Y`. Its losses have thermal noise.
- **`Y`** is the same line as `O` with other names: a model `txl` with `r`, `l`, `g`, `c` and `length`, which `len` on the
  element replaces. It can also have [losses that grow](#losses-that-grow-with-the-frequency).
- **`P`** has any number of conductors, first those at one end and the node through which their currents return,
  then the same at the other end. The model `cpl` holds symmetric matrices, each from its diagonal to the right, row by row:
  `r11 r12 ... r22 ...`, so three numbers for two conductors and six for three. In `c` and `g` the numbers between two conductors are
  negative, and those of the diagonal are sums: `c11` is the capacitance of the first conductor to everything
  else. `r12` is the resistance of a common return. Without `r`, `l` or `g` these are zero; `c` is needed, with `l`, `r` or
  both. The currents are `i(p1#i1_2)`, into the second conductor at the first end, and `i(p1#i2_2)` at the other one.
- **`U`** becomes resistors from `a` to `b` with capacitors to the third node. `rperl` (1000) and `cperl` (1p) are per
  metre, and `l` is the length. The sections grow by the factor `k` (1.5) towards the middle. `n` is their number on each
  side; without it, `fmax` (1g) sets it. With `isperl`, a saturation current per metre, there are diodes instead of
  capacitors, with the resistance `rsperl`. Its parts have names such as `u1#rlo1`.

In `.tran`, `ic` counts with `uic` and gives voltage and current at both ends, as if they had always been so. A line
without `ic` starts from its node voltages. A step ends where an edge arrives, and may be longer than the delay. How
accurate lines are is a matter of `reltol`; see [accuracy](accuracy.md#transmission-lines). `.pz` cannot handle
`T`, `Y` and `P`, and `O` only with `r` and `g` alone; use `U` there.

The conductors of a `P` are taken apart into modes that do not feel each other. This is exact for conductors that are alike in
pairs, without losses, for equal wires in one material, and for `r` and `c` alone. In all other lines the losses mix the modes, and `.tran`
and `.op` use up to 64 equal sections, as many as `reltol` asks for. Results do not show the voltages between them.
A warning tells when 64 are too few, and how large the error can be; badly matched ends make it a few times larger. `.ac`, `.noise`, `.sp` and `.hb` are exact for every line.
A `P` has at most 64 conductors. The time to load it grows with their cube: about 6 s for 32.

#### Losses that grow with the frequency

```spice deck
Skin effect and losses of the dielectric
V1 in 0 pwl(0 0 1n 0 1.05n 1) ac 1
R1 in a 50
Y1 a 0 b 0 trace len=0.3
R2 b 0 50
.model trace txl r=5 l=333n c=133p rs=1m gd=16.7p length=1
.tran 10p 6n
.end
```

The models `txl` and `cpl` have three parameters that ngspice does not know. With `f` in hertz, a line has per length

- `r + rs sqrt(f)` as its resistance, for the skin effect. `rs` is in ohms per root of hertz.
- `g + gd f / sqrt(1 + (f / fgd)^2)` as its conductance, for the losses of a dielectric. `gd` is in siemens per hertz. A loss
  tangent of 0.02 is `gd = 0.02 * 2 pi * c`. `fgd` is 1e13 Hz by default, so that `gd f` is right to 1e-4 up to 100 GHz.
  Other values are from 1e-30 to 1e30.

In `cpl` both `rs` and `gd` are matrices like `r` and `g`, and `fgd` is one number. Lines with `rs` or `gd` need `l` and `c`.

A line cannot answer before it is asked, so a loss that changes with the frequency brings a reactance with it:

- **`rs`** adds the impedance `rs sqrt(f) (1 + j)`, which is `rs sqrt(s / pi)`. The internal inductance `rs / (2 pi sqrt(f))` comes on
  top of `l`, which is the inductance at high frequencies.
- **`gd`** makes the capacitance fall by `gd * 0.233` for every decade of the frequency below `fgd`: by 2.9 % of `c` for a loss tangent
  of 0.02. `c` is the value at **1 GHz**. The manuals leave open where it holds. If yours was measured at another
  frequency `f0`, add `gd * 0.233 * log10(f0 / 1e9)`.
  The law is a sum of relaxations with rates up to `2 pi fgd`, close to that of Djordjevic, Biljic, Likar-Smiljanic and Sarkar
  (IEEE Trans. EMC 43, 2001), and its real part is exactly that above.

All analyses use this one law. A constant capacitance beside `gd f`, as in the formula of the HSPICE manual, would let a pulse arrive before its time, and
`.ac` and `.tran` would not agree. The difference is small: over 1 to 10 GHz the delay shrinks by 1.5 % for a loss tangent of 0.02. If `gd` is so large that
no capacitance remains at `fgd`, that is an error; with the usual `fgd` this happens at a loss tangent of about 0.16. A smaller `fgd` allows more.

The skin effect forgets slowly: what is left of a change falls like `1 / sqrt(t)`. A `.tran` therefore comes close to a periodic state only after
many periods, where `.hb` finds it at once.

Both losses have thermal noise. See [accuracy](accuracy.md#transmission-lines) for what was measured.

### VBIC

```spice
Q1 c b e s dt npnx area=2
.model npnx npn(level=4 is=1e-16 ibei=8e-19 iben=1e-15 ibci=2e-17 vef=60 ver=5 ikf=8m
+ rcx=10 rci=80 vo=2 gamm=2p rbx=20 rbi=60 re=3 cje=30f cjc=18f tf=4p rth=500 cth=1n)
```

The vertical bipolar inter-company model of McAndrew and others, version 1.2, which is public domain. Levels 4 and 9 mean
the same. The nodes are collector, base, emitter, and if wanted the substrate (ground) and the temperature.

| Parameters (default) | Meaning |
| --- | --- |
| `is` (1e-16), `nf`, `nr`, `isrr` (1) | Transport current. `isrr` is the ratio of the reverse to the forward one |
| `ibei` (1e-18), `nei`, `iben`, `nen` (2), `wbe` (1) | Base-emitter current, ideal and not; `wbe` is its share at the inner base |
| `ibci` (1e-16), `nci`, `ibcn`, `ncn` (2) | Base-collector current |
| `vef`, `ver`, `ikf`, `ikr`, `nkf` (0.5), `qbm` | Early effect and high injection. `qbm=1` takes the base charge of Gummel and Poon |
| `rcx`, `rci`, `vo`, `gamm`, `hrcf` (1), `qco` | Collector: outer and epitaxial resistance, drift voltage, doping, high voltages, charge. These give quasi-saturation |
| `rbx`, `rbi`, `re`, `rs`, `rbp` | Resistances of base, emitter, substrate and parasitic base. Zero leaves them out |
| `isp`, `wsp` (1), `nfp`, `ibeip`, `ibenp`, `ibcip`, `ncip`, `ibcnp`, `ncnp` (2), `ikp` | Parasitic transistor to the substrate |
| `avc1`, `avc2`; `vbbe`, `nbbe`, `ibbe` (1u) | Weak avalanche at the collector; breakdown of the base-emitter junction |
| `cje pe me aje`, `cjc pc mc ajc`, `cjep`, `cjcp ps ms ajs`, `fc` (0.9), `cbeo`, `cbco`, `ccso` | Capacitances. With `aj.` above zero the capacitance bends smoothly at `fc`; by default (-0.5) it goes on as a line |
| `tf`, `qtf`, `xtf`, `vtf`, `itf`, `tr`, `td` | Transit times and excess phase |
| `rth`, `cth`, `selft` (1) | Self-heating, in K/W and J/K; `selft=0` turns it off |
| `tnom`, `dtemp`, `ea...`, `xis`, `xii`, `xin`, `xr...`, `xvo`, `xikf`, `tnf`, `tavc`, ... | Temperature |
| `kfn`, `afn`, `bfn` | Flicker noise |

The voltage of the fifth node is the **rise** of the temperature in kelvin above that of the element, and a current into it is
a power in watts. Without this node there is no self-heating, which gives a warning when the card has `rth`. The
[thermal runaway](accuracy.md#thermal-runaway) of a power MOSFET can happen here, too. The example `examples/hot_bipolar.cir`
compares a transistor with and without self-heating.

Give `avc2` together with `avc1`. Without it the avalanche has a gain of about `avc1` times the reverse voltage of the junction;
above a gain of one a circuit can have several solutions, of which one is reported.

`vrt`, the depletion of the whole collector, is an error unless it is zero. `ebbe`, which follows from `vbbe` and `nbbe`, `vers`,
`vref`, and [ratings](accuracy.md#ratings-of-devices) such as `bvce` without `.option warn=1`, have no effect and give a warning; `vers=1.2` does not.

### MOS levels 1 to 3 and 9

```spice
M1 d g s b nch w=3u l=1u ad=9p as=9p pd=12u ps=12u
.model nch nmos(level=3 vto=0.8 tox=20n nsub=3e16 uo=550 theta=0.06 vmax=1.6e5
+ eta=0.02 kappa=0.4 xj=0.2u ld=0.05u nfs=2e11 cgso=0.2n cgdo=0.2n cj=0.3m)
```

| `level` | Channel |
| --- | --- |
| 1 | Square law of Shichman and Hodges |
| 2 | Bulk charge along the channel, after Vladimirescu and Liu |
| 3 | Semi-empirical, for short channels, after the same authors. The level of most vendor libraries |
| 9 | The same as level 3 |

| Parameters (default) | Level | Meaning |
| --- | --- | --- |
| `vto`, `kp`, `gamma`, `phi` | all | Threshold, transconductance, body effect and surface potential. Without them, `tox`, `uo` (600), `nsub`, `nss` and `tpg` decide |
| `lambda` | 1, 2 | Channel-length modulation. Without it, level 2 works it out from `nsub` |
| `tox` | all | Oxide thickness; 0.1 um at levels 2 and 3. At level 1, no `tox` means no gate capacitance |
| `delta`, `xj` | 2, 3 | Threshold of narrow and of short channels |
| `nfs` | 2, 3 | Fast surface states. They turn on the current below threshold |
| `vmax` | 2, 3 | Highest drift velocity, in m/s |
| `ucrit` (1e4), `uexp`, `neff` (1) | 2 | Mobility loss with gate voltage, and charge of the channel end |
| `theta`, `eta`, `kappa` (0.2) | 3 | Mobility loss with gate voltage, threshold loss with drain voltage, shortening in saturation |
| `ld`, `wd` | all | Lateral diffusion, at both ends of the length and both sides of the width |
| `xl`, `xw`, `delvto` | 3 | Corrections of length, width and threshold |
| `rd`, `rs`, `rsh`, `rg`, `rb`, `rds` | all | Resistances in series, and `rds` beside the channel. Zero leaves them out |
| `is`, `js`, `jssw`, `n`, `tt`, `cbd`, `cbs`, `cj`, `cjsw`, `mj`, `mjsw`, `pb`, `pbsw`, `fc` | all | Junctions to the bulk |
| `cgso`, `cgdo`, `cgbo` | all | Overlaps of the gate |
| `kf`, `af`, `nlev` (2), `gdsnoi` | all | Noise |

`eta`, `theta` and `kappa` at level 2, `lambda`, `ucrit`, `uexp` and `neff` at level 3, and `utra` at both have no effect and give a warning.
Any other parameter that the table does not give for the level is an error, also on a card without `level`, which is level 1. The gate charge depends on the
analysis; see [accuracy](accuracy.md#gate-charge). The example `examples/level3_inverter.cir` uses level 3. Level 9 of ngspice is
called a modified level 3, but its currents and capacitances are those of level 3, so there is one model for both. The
column for level 3 holds for level 9, too.

### MOS level 6

```spice
.model nch nmos(level=6 vto=0.8 kc=50u nc=1.2 kv=0.9 nv=0.6 gamma=0.4 phi=0.7 lambda=0.03 tox=20n)
```

The power law of T. Sakurai and A. R. Newton (IEEE Transactions on Electron Devices 38, 1991) for short channels, with few
parameters that can be read from measured curves. With `vov` = `vgs - von`:

- `von = vto + gamma (sqrt(phi - vbs) - sqrt(phi)) - gamma1 vbs - sigma vds`
- `vdsat = kv vov^nv`
- `id = kc (w/l) vov^nc (1 + (lambda - lambda1 vbs) vds)`, below `vdsat` times `(2 - vds/vdsat) vds/vdsat`

| Parameter (default) | Meaning |
| --- | --- |
| `kc` (50u), `nc` (1) | Factor and exponent of the current. With `tox`, `kc` is half of `uo` times the oxide capacitance |
| `kv` (2), `nv` (0.5) | Factor and exponent of the saturation voltage |
| `lambda` or `lambda0`, `lambda1` | Channel-length modulation, and what a bulk voltage adds to it. `lambda0` counts before `lambda` |
| `gamma1`, `sigma` | Threshold by the bulk and by the drain voltage, linear |
| `vto`, `gamma`, `phi`, `tox`, `uo`, `nsub`, `nss`, `tpg`, `ld`, `wd` | As at level 1 |
| `kf`, `af`, `nlev` (2) | Noise as at level 1, without `nlev=3` |

Resistances, junctions and overlaps are those of the other levels. There is no current below the threshold. `nvth` and `ps`
have no effect in ngspice, nor here, and give a warning. The example `examples/power_law_inverter.cir` uses this level.

### JFETs of level 2

```spice
J1 d g s fet
.model fet njf(level=2 vto=-1.8 beta=8m vst=0.06 xi=2.5 z=0.6 vbi=0.8 lfgam=0.06 hfgam=0.01 taug=20u)
```

The model of Parker and Skellern (1997), made for MESFETs and also good for JFETs. Its current is smooth from below threshold to
saturation, and it knows two slow effects: traps, through which the drain and the gate act differently on fast and on slow
signals, and heat, which lowers the current.

| Parameters (default) | Meaning |
| --- | --- |
| `vto` (-2), `beta` (1e-4), `lambda` | Threshold, transconductance, channel-length modulation |
| `q` (2), `p` (2) | Power laws of the saturated current, at least 1, and of the resistive region |
| `vst`, `mvst` | Width of the exponential region below threshold, and its growth with `vds`. Without `vst` the current ends at `vto` |
| `xi` (1000), `mxi`, `z` (1) | Where the current saturates, and how gradually |
| `lfgam`, `lfg1`, `lfg2` | Feedback of the drain when it changes slowly, and how the voltages change it |
| `hfgam` (`lfgam`), `hfg1`, `hfg2`, `hfeta`, `hfe1`, `hfe2` | Feedback of drain and gate for changes faster than `taug` |
| `taug` | Relaxation time of the feedback. At zero only the slow one acts |
| `delta`, `taud` | Loss of current by the power, in 1/W, and its relaxation time |
| `cgs`, `cgd`, `cds`, `acgam`, `xc`, `fc` (0.5), `vbi` (1) | Capacitances, how `vds` moves them, the share left after pinch-off, junction potential |
| `is` (1e-14), `n` (1), `ibd`, `vbd` (1) | Gate junctions and their breakdown |
| `rd`, `rs`, `kf`, `af` (1), `tnom` | Series resistances, noise, temperature |

Only the gate junctions depend on the temperature. `ver` has no effect and gives a warning. The example `examples/drain_lag.cir`
shows the slow feedback. The averages are unknowns such as `j1#drain_average`, and `@j1[gm]` and `@j1[gds]` are the slopes for
slow changes.

### MESFETs

```spice
Z1 d g s fet 2
.model fet nmf(vto=-1.5 beta=20m b=0.4 alpha=2.5 lambda=0.06 rd=1 rs=1 cgs=0.6p cgd=0.05p pb=0.8)
```

The model of Statz and others (1987) for GaAs transistors. `pmf` is the p-channel type; `vto` has the same sign in both,
and is negative when the transistor conducts without a gate voltage.

| Parameters (default) | Meaning |
| --- | --- |
| `vto` (-2), `beta` (2.5m), `b` (0.3), `alpha` (2), `lambda` | Threshold, transconductance, its loss at a high gate voltage, start of saturation, channel-length modulation |
| `rd`, `rs` | Series resistances |
| `cgs`, `cgd`, `pb` (1) | Gate capacitances and junction potential. `pb` must exceed 0.5 V, where the capacitance stops growing |
| `is` (1e-14) | Gate junctions |
| `kf`, `af` | Flicker noise |

As in ngspice, the model has no temperature behaviour except for the noise, and `temp` on the element is an error. `fc` has no effect
and gives a warning.

### MESFETs and HFETs of Shur

```spice
Z1 d g s fet w=20u l=1u
Z2 d g s het w=20u l=0.5u
.model fet nmf level=2 vto=-1.3 mu=0.25 nd=2e23 d=0.12u rd=20 rs=20
.model het nhfet level=5 vto=0.2 mu=0.4 nmax=2e16 lambda=0.1 rd=20 rs=20
```

The models of Shur, Fjeldly, Ytterdal and Lee describe transistors of gallium arsenide by the electrons below the gate, with one
equation from below the threshold to above it. `w` (20u) and `l` (1u) are on the element; there is no `area`. Lengths and densities are in
metres and per square or cubic metre.

| `level` | Types | Model | Parameters that only it has |
| --- | --- | --- | --- |
| 2 | `nmf`, `pmf` | MESFET with uniform doping | `nd`, and with level 4 `d` and `vs` |
| 3 | `nmf`, `pmf` | MESFET with a thin, dense layer | `du ndu th ndelta beta` |
| 4 | `nmf`, `pmf` | MESFET as a sheet of charge | `nmax gamma epsi cas cbs` |
| 5 | `nhfet`, `phfet` | HFET | `gatemod` and the gate currents that it selects, `rg ri rf cds kappa fgds delf tf` |
| 6 | `nhfet`, `phfet` | HFET with a simple gate | `js n cf knmax` |

- **Threshold.** As with the [MESFET](#mesfets) of level 1, `vto` of a `pmf` is negative when the transistor conducts without a gate voltage.
  `vt0` of a `phfet` is positive in that case.
- **`gatemod`** of level 5: 0, the default, is two diodes in series at each end, 1 counts the electrons that the drain voltage heats.
  A parameter of the other choice has no effect and gives a warning, and so does one of another level.
- **Traps.** The output conductance changes with the frequency from `lambda` to `lambdahf` (levels 2 to 4), or by `kappa` (level 5), around `flo` or
  `fgds` and over a width of `delfo` or `delf`. Both frequencies are multiplied by exp(*T*/`tf`), and `tf` is the temperature of the transistor if
  it is not given, so that the factor is 2.72 then. A width of zero leaves the change out. It acts in small-signal analyses only: `.tran` has `lambda`.
- **Side gate.** `ks` (0) of levels 2 to 4 is the share by which the voltage of a gate beside the transistor acts on the channel. `vsg` (0 V) is its
  voltage from ground, so that the current also depends on the voltage from the source to ground.
- **Temperature.** Levels 2 to 4 take one at each end, `ts` and `td`, or `dtemp` for both. The parameters hold at `tnom` of `.options`.
- **Noise.** The authors describe none for these models, so only the resistances have noise. ngspice has none either.
- **Charge.** The capacitances are those that the authors give, added up over time, so that a charge can drift as in
  [MOS levels 1 to 3](accuracy.md#charge-on-floating-mos-gates).

The equations are those of the book *Semiconductor Device Modeling for VLSI* (Prentice Hall 1993), as the AIM-Spice Reference Manual of
its authors prints them. The manual does not say how the MESFETs store charge and has no level 4: both follow the other models of the
manual and measurements of ngspice. The example `examples/hfet_logic.cir` has two logic stages with level 6.

### Pins of chips

`B1 vdd 0 out clock file="chip.ibs" pin=2` is an output or input of a digital chip, described by an [IBIS file](ibis.md), and `B1 vdd 0 p n clock file="chip.ibs" pair=7` two pins with opposite signals.

### GaAs transistors of PSpice

```spice
.options dialect=pspice
B1 d g s fet 2
.model fet GASFET(LEVEL=3 VTO=-1.4 BETA=22m ALPHA=2.8 GAMMA=0.03 DELTA=0.1 Q=1.9 VBI=0.8 CGS=0.6p CGD=0.05p RG=2)
```

The equations are those of the PSpice Reference Guide of 31 May 2000. All levels are n-channel. The number after the model is `area`.

| Level | Model | Parameters of its own (default) |
| --- | --- | --- |
| 1, the default | Curtice | `alpha` (2), `lambda`, `m` (0.5), `fc` (0.5), `tau` |
| 2 | Statz, as the [MESFET](#mesfets) | `alpha`, `b` (0.3), `lambda`, `m`, `tau`, `vdelta` (0.2), `vmax` (0.5) |
| 3 | TriQuint, TOM | `alpha`, `gamma`, `delta`, `q` (2), `m`, `tau`, `vdelta`, `vmax`, and `btrk`, `dvt`, `dvtt` |
| 4 | Parker and Skellern, as the [JFET of level 2](#jfets-of-level-2) | Those of the JFET, with `z` (0.5) and `hfgam` (0) |
| 5 | TriQuint, TOM-2 | As level 3 without `m`, and `ng`, `nd`, `alphatce`, `gammatc`, `vbitc`, `cgstce`, `cgdtce` |

All have `vto` (-2.5), `beta` (0.1), `vbi` (1), `is` (1e-14), `n` (1), `cgs`, `cgd`, `cds`, `rd`, `rs`, `rg`, `eg` (1.11), `xti` (0), `vtotc`,
`betatce`, `trd1`, `trs1`, `trg1`, `kf`, `af` (1) and `tnom`. A parameter of another level has no effect and gives a warning.

- **Gate charge.** The guide gives capacitances. The charges here have them as the slopes of the whole gate charge and depend on the
  voltages alone, so no charge gets lost; the drain and the source share the charge under the gate.
- **`vmax`** must be below `vbi`, which at levels 2 and 3 falls as the device gets hot: 0.65 V at 27 °C are 0.44 V at 125 °C, so there the
  default of 0.5 V is an error. **`rg`** is not divided by `area`, only by `m`.
- **`tau`** delays the channel current by the filter that `ptf` uses in a bipolar transistor. The guide has no equation for it.
- **Level 4** has the signs that the guide prints for `lfg2`, `hfg2` and `hfe1`. They are the opposite of those of the JFET, which
  follows ngspice.
- **Level 5.** In one of three places the guide prints another sign for `gamma`. Here the drain voltage lowers the threshold, as in level 3.
- **TOM-3** is not in this guide, so level 6 is an error.

### IGBTs

```spice
.options dialect=pspice
Z1 c g e sw AREA=20u AGD=10u
.model sw NIGBT(VT=4.5 KP=1.2 TAU=0.8u)
```

The model of Hefner, in netlists for PSpice and LTspice: a MOSFET feeds the wide base of a pnp transistor, whose stored charge
lowers the resistance of the base and, after the gate has turned the MOSFET off, leaves as a tail of current. There are only n-channel types.

| Parameters (default) | Meaning |
| --- | --- |
| `area` (1e-5), `agd` (5e-6) | Area of the device, and of its part below the gate, in m² |
| `wb` (9e-5), `nb` (2e14) | Width of the base in m, and its doping per cm³. They set the blocking voltage |
| `tau` (7.1u) | Lifetime of the carriers in the base: the time constant of the tail |
| `vt` (4.7), `kp` (0.38), `kf` (1), `theta` (0.02) | MOSFET: threshold, transconductance, factor on the drain voltage below saturation, loss with gate drive |
| `cgs` (1.24e-8), `coxd` (3.5e-8), `vtd` (1m) | Gate capacitances to emitter and collector in F/cm², and the voltage at which the silicon below the gate depletes |
| `jsne` (6.5e-13), `mun` (1500), `mup` (450) | Injection into the emitter in A/cm², mobilities in cm²/Vs |
| `bvf` (1), `bvn` (4) | Factor on the breakdown voltage, exponent of the multiplication |
| `kfn`, `afn` (1), `tnom` | Flicker noise as in LTspice, temperature |

`area`, `agd`, `wb`, `kp` and `tau` on the element replace those of the model. The area of LTspice, a bare number after the model, counts as `area=`.

- **Sources.** The PSpice Reference Guide of 31 May 2000 leaves out the resistance of the base, the voltage of the emitter junction,
  the multiplication and the temperature. These come from Hefner and Diebolt, IEEE Transactions on Power Electronics 9 (1994),
  and Hefner, IEEE Transactions on Industry Applications 30 (1994). [Agreement](accuracy.md#devices-of-pspice) tells how well it fits.
- **Breakdown** comes well below the voltage of the junction, 5.34e13 `bvf` / `nb`^0.75 V, because the base is open, and lower still
  when the depletion layer reaches through a base that is thin (`wb`) or lightly doped (`nb`). Beyond it, an
  operating point needs a resistance in series; one straight from a voltage source may not be found.
- **`cgs`** counts for `area` less `agd`, which fits the example of the paper.
- **Charge.** Where the guide gives a capacitance that depends on the stored charge, the charge here is a function of both, so that no
  charge gets lost. This lowers the start of the tail against the papers: by 2 % at 300 V with the default `tau`, by about 40 % with 0.3 us.
- **Not here,** as the guide has no parameters for them: the lower mobility at high carrier densities, and a body diode. For a device with a diode
  add one, as vendors do. There is no current below `vt`: `subthres` of LTspice gives a warning.
- **A ripple** of the current from step to step can come with a hard clamp between voltage sources, as the trapezoidal rule has it.
  `.options method=gear` avoids it. The example `examples/dialects/pspice_igbt_clamp.cir` does so.

### Power MOSFETs

```spice
M1 d g s IRF
.model IRF vdmos nchan vto=3.7 kp=60 rd=20m rs=8m rg=3 lambda=2m
+ cgs=1.2n cgdmax=3n cgdmin=30p a=0.3 cjo=1.5n is=60p tt=150n bv=100
```

`vdmos` is an n-channel type; `vdmos pchan` or `vdmosp` is a p-channel one. The transistor has no bulk node and no
width or length: `m` puts several in parallel.

| Parameters (default) | Meaning |
| --- | --- |
| `vto` (3, p-channel -3), `kp` (20, p-channel 10), `lambda`, `theta` | Threshold, transconductance, channel-length modulation, mobility loss with gate drive |
| `mtriode` (1) | Factor on the drain voltage below saturation |
| `ksubthres` (0.1), `subshift` | Weak inversion: volts at the gate per factor e, and a shift of its threshold |
| `rd`, `rs`, `rg`, `rb`, `rds` | Resistance of drain, source, gate and body diode, and between drain and source. Zero leaves them out |
| `rq`, `vq` | Quasi-saturation: adds `rq vds/(vds+vq)` to `rd`. It needs both, and `rd` |
| `cgs` (1.4n), `cgdmax` (2n), `cgdmin` (20p), `a` (1) | Gate charge: the capacitance to the drain goes from `cgdmin` with the transistor off to `cgdmax`; `a` is the steepness |
| `is` (1e-14), `n`, `eg`, `xti`, `bv`, `ibv` (1e-10), `nbv`, `cjo` (0.5n), `vj` (0.8), `m` (0.5), `fc`, `tt` | Body diode, as in the model `d` |
| `vp` | Soft recovery of the body diode: the share of `tt` by which the stored charge lags |
| `tcvth`, `mu` (-1.5), `texp0`, `texp1` (0.3), `trd1`, `trd2`, `trs1` ... `trb2`, `tksubthres1`, `tksubthres2`, `tnom` | Temperature: threshold, `kp`, power laws of `rd` and `rq`, polynomials |
| `rthjc` (1), `rthca` (23), `cthj` (10u) | Thermal resistance from junction to case and case to ambient, thermal capacitance; only with `thermal` |
| `kf`, `af` | Flicker noise |

With the word `thermal` the transistor heats itself. The nodes `tj` and `tc` are the temperatures of junction and case in
degrees Celsius, as voltages, and their currents are watts. A heat sink of 2 K/W at 40 degrees is a resistor of
2 ohms from `tc` to a source of 40 V. A circuit can have a second operating point, after thermal runaway. Ohmic
solves the circuit with every junction held at the temperature of the circuit, and then lets it warm up, so it finds
the cool one. If there is none on that way, it ends in the hot one and
[gives a warning](accuracy.md#thermal-runaway). `.nodeset v(tj)=500` holds
the junction there instead, which can select the hot state. The example `examples/power_switch.cir` shows a transistor
that heats itself.

`ron`, `qpscale`, `phi`, `derating` and `rth_ext` have no effect and give a warning, as do `rq`, `vq` and
`texp1` unless both `rq` and `vq` are given, `vp` without `tt`, and `trd1` and `trd2` beside `texp0`.

### HICUM Level 2

```spice
Q1 c b e s fast
.model fast npn level=8 version=2.40 c10=1e-29 qp0=1e-13 ibeis=1.5e-19 t0=0.2p rci0=10 ...
```

HICUM Level 2, version 2.4.0, of Schroter and his team describes fast bipolar transistors of silicon and silicon-germanium, also at high
currents. The nodes are collector, base, emitter, substrate and temperature. The last two may be left out: the substrate is then ground.

- **Parameters** are those of the [manual](https://www.iee.et.tu-dresden.de/iee/eb/hic_new/hic_intro.html). The
  [reference](https://cyberdynecorp.github.io/ohmic/docs/reference/models/) lists them. One that the model does not have gives a warning.
- **`flsh`** 1 or 2, with `rth` and `cth`, lets the transistor heat itself. The temperature node is the rise in kelvin.
- **`version`** other than 2.4.0 gives a warning, and the equations stay those of 2.4.0. `flcomp=2.3` or `2.1` on the card selects older
  ones, as the authors define it.
- **`area`** counts as `m`, with a warning: a card is for one size. `off` and `ic` have no effect and give a warning.
- **Quantities:** `@q1[ic]`, `@q1[ib]`, `@q1[ie]` and `@q1[is]` are the currents, and `@q1[p]` the power. There are no slopes, such as `gm`.

The example `examples/hicum_speed.cir` shows how the speed of such a transistor depends on its current.

### BSIM1 and BSIM2

```spice
M1 d g s b nch w=8u l=2u
.model nch nmos level=4 tox=0.025 vfb=-0.9 phi=0.75 k1=0.8 muz=550 u0=0.05 u1=0.05 n0=1.4
```

`level=4` is BSIM1 and `level=5` BSIM2, for channels of about 1 um and more. Cards of these models have units of their own: `tox`,
`dl`, `dw` and the size dependences are in micrometres, mobilities in cm²/Vs. Each electrical parameter `p` depends on the size by `lp` and
`wp`. `tox` is needed.

- **Voltages.** The mobility is given at `vdd` (5 V), and BSIM2 also bounds the voltages by `vgg` and `vbb`. In BSIM2 `vbb` must be negative:
  with its default of 5 V, which is that of ngspice, the bulk voltage has no effect. That gives a warning.
- **Temperature.** The equations hold for the temperature at which the card was made. `temp` and `dtemp` only change the thermal noise, and give a
  warning.
- **`xpart`** of BSIM1 selects how the channel charge is shared: 0, the default, gives 40 % to the drain and 60 % to the source, and any other value
  nothing to the drain. BSIM2 does not use it, which gives a warning.
- **`temp`** on a card of BSIM1, `wdf` and `dell` have no effect and give a warning.

The example `examples/bsim2_inverter.cir` is an inverter with level 5.

### BSIM3 and BSIM4

| `level` | Model | `version` |
| --- | --- | --- |
| 8, 49 | BSIM3 | 3.0, 3.1, 3.2, 3.2.2, 3.2.3, 3.2.4 or 3.3, which is the default |
| 14, 54 | BSIM4 | 4.0 to 4.8, which is the default. 4.0 to 4.5 all mean 4.5 |

Besides the parameters of level 1, the elements take:

| Model | Parameters |
| --- | --- |
| Both | `delvto mulu0 dtemp acnqsmod` |
| BSIM3 | `nqsmod geo` |
| BSIM4 | `nf min sa sb sd sca scb scc sc rbdb rbsb rbpb rbps rbpd xgw ngcon trnqsmod rbodymod rgatemod geomod rgeomod delvt0`, from 4.7 `wnflag`, and from 4.8 `mult_i mult_q mult_fn` |

A BSIM3 card selects its equations with these parameters. Any other value is an error:

| Parameter | Values |
| --- | --- |
| `mobmod` | 1, 2, 3 |
| `capmod` | 0, 1, 2, 3 (default). 3.0 has 1 (default) and 2, and 3.1 has 0, 1 and 2 (default) |
| `noimod` | 1 to 4, from 3.3 also 5 and 6, and with 3.0 only 1 and 2 |
| `nqsmod`, `acnqsmod` | 0, 1. `acnqsmod` needs 3.3 and only affects small-signal analyses |
| `acm` | 0, 1, 2, 3, 11, 12, 13; with 12, `calcacm=1` works out the sizes that the element does not give |

Parameters that BSIM3 or the given version does not have give a warning: 3.0 and 3.1 lack those that 3.2 added, such as `acm`,
`tcj` or `lintnoi`. With `paramchk=1`, a few doubtful values are replaced
as in ngspice, with a warning. `pb`, `pbsw` and `pbswg` below 0.1 V and negative `js` and `jsw` always are.

A BSIM4 card selects its equations with these parameters. Any other value is an error:

| Parameter | Values |
| --- | --- |
| `mobmod` | 0 (default), 1, 2; from 4.6 also 3, and from 4.8 also 4, 5, 6 |
| `capmod` | 0, 1, 2 (default). `cvchargemod=1` from 4.6 |
| `rdsmod`, `rgatemod`, `rbodymod` | 0 and 1; `rgatemod` also 2 and 3, `rbodymod` also 2 |
| `igcmod`, `igbmod`, `gidlmod` | 0 (default), 1; `igcmod` also 2, and `gidlmod` from 4.7 |
| `diomod` | 0, 1 (default), 2 |
| `geomod` | 0 (default) to 10 |
| `rgeomod` | 0 (default), 1; from 4.8 up to 8 and only on the element |
| `tempmod` | 0 (default), 1, 2; from 4.6 also 3 |
| `fnoimod`, `tnoimod` | 0, 1; `tnoimod=2` from 4.7 |
| `trnqsmod`, `acnqsmod` | 0 (default), 1. The first acts in `.tran` only, the second in small-signal analyses only |
| `mtrlmod`, `mtrlcompatmod`, `wpemod`, `permod` | 0, 1 |

Parameters that BSIM4 or the given version does not have give a warning. So does a value that is out of range and
therefore replaced, such as `njs=0.01`. Each parameter is reported once for a card, when the netlist is read: later
changes by `alter` or a temperature sweep are not reported. `nf` can be 1 to 100000.

### HiSIM2

```spice
M1 d g s b nch w=0.5u l=90n
.model nch nmos level=68 version=2.8.0 tox=2.2n nsubc=4e17 nsubp=1.2e18 lp=20n vfbc=-0.95 ...
```

`level=68` is HiSIM2 2.8.0, a MOSFET model for circuits, developed by Hiroshima University and STARC. It finds the potential at the surface of
the silicon at both ends of the channel, and takes currents and charges from it. There is no parameter for the threshold voltage: it follows from
`vfbc`, `tox` and the doping `nsubc` and `nsubp`. Without `version` the card is 2.8.0, and any other `version` is an error.

A card selects its equations with these parameters. Any other value is an error:

| Parameter | Values |
| --- | --- |
| `corsrd` | Resistances `rs` and `rd`: 0 (default) none, 1 solved within the model, 2 `rd` by a formula, -1 nodes of their own |
| `coovlp`, `coqovsm`, `coadov` | Charges where the gate lies over source and drain: 1 (default), 0; `coqovsm` also 2 |
| `coisub`, `coiigs`, `cogidl` | Currents by impact ionization, through the gate, and at the surface of the drain: 0 (default), 1 |
| `coflick`, `cothrml`, `coign` | Flicker noise, noise of the channel, and the noise that it induces in the gate: 0 (default), 1. `coign` needs `cothrml` |
| `conqs` | 1 lets the charges of the channel lag. 0 is the default |
| `corg`, `corbnet` | Resistance of the gate, and a network of five in the substrate: 0 (default), 1; also on the element |
| `coisti`, `codfm` | The edge at the isolation, and `nsubcdfm` of the element: 0 (default), 1 |
| `corecip`, `coqy`, `coddlt` | 1 (default), 0; 0 (default), 1; 1 (default), 0. `coqy` and `sc2`, `sc4`, `scp2`, `bs1` and `bs2` need `corecip=0` |
| `codep` | 1 for a transistor whose channel is doped, with the `depmu...` parameters. Not with `corsrd=1` |

A parameter that has no effect with the switches of the card gives a warning, as does one that the model does not have. `nsubpfac`, `nsubpdlt`, `ndepm` and
`tndep` are moved into the range of the model, with a warning. No kind of noise is on by default. The examples `examples/hisim2_inverter.cir` and `examples/oscillators/hisim2_ring.cir` have cards to begin with.

### HiSIM_HV

```spice
M1 d g s b ld w=800u l=1u nf=20
M2 d g s b sub temp ldsub w=800u l=1u nf=20
.model ld nmos level=73 version=2.20 tox=12n nsubc=1.2e17 xldld=0.3u nover=1.5e17 ...
```

`level=73` is HiSIM_HV 2.2.0, for transistors that hold tens or hundreds of volts, such as LDMOS. Hiroshima University and STARC developed it on
the ground of HiSIM2. A region of low doping between channel and drain takes most of the voltage; its resistance depends on all the voltages.
Without `version` the card is 2.2.0, and any other `version` is an error. `xldld` of the card must be above zero. An element without `l` has 2 um, not 5 um.

- **Nodes.** Drain, gate, source and bulk. With `cosubnode=1` the fifth is the substrate, which narrows the drift region. With `coselfheat=1` and `rth0`
  above zero the last one can be the temperature: its voltage is the rise in kelvin. Without that node the transistor heats itself all the same.
- **Self-heating.** `rth0` is in K·cm/W and `cth0` in W·s/(K·cm), both for the width of the transistor.
- **`lover`, `lovers`, `loverld`, `ldrift1`, `ldrift2`, `ldrift1s` and `ldrift2s`** on the element replace those of the card. `subld1`, `subld2`, `rbdb` and `rbsb`
  have no effect there, as in the original, and give a warning.

A card selects its equations with these parameters. Any other value is an error. What has no effect with them gives a warning, and so does a value of `rdrcx`,
`xpdv`, `ndepm`, `tndep` or `depmue0` that is moved into the range of the model:

| Parameter | Values |
| --- | --- |
| `cordrift` | 1 (default): the resistance of the drift region follows from its doping `nover` and its size. With `nover=0` there is none. 0: `corsrd` chooses the resistances |
| `corsrd` | With `cordrift=0`: 0 or -1 none, 1 `rs` and `rd` with nodes of their own, 2 `rd` by a formula, 3 (default) both. All of them, that of `rsh` included, need `rs` or `rd` above zero |
| `cosym` | 1 gives the source what the card says of the drain, where it says nothing of the source. 0 is the default |
| `coselfheat`, `cosubnode` | Self-heating, and the node of the substrate: 0 (default), 1; also on the element |
| `cotemp` | Which parts follow the heat: 0 (default), 1, 2, 3 |
| `coovlp`, `coovlps`, `coqovsm`, `coadov` | Charges where the gate lies over drain and source: 1 (default), 0; `coovlps` is 0 without `cosym`; `coqovsm` also 2 |
| `coisub`, `coiigs`, `cogidl`, `coflick`, `cothrml`, `coign`, `conqs`, `corg`, `corbnet`, `coisti`, `codfm`, `codep` | As in [HiSIM2](#hisim2) |
| `coddlt` | 1 (default), 0 |

The example `examples/hisimhv_switch.cir` has a card to begin with. The older HiSIM_HV 1.2.4 is
[left out for its terms](differences-from-ngspice.md#not-supported).

### Transistors on an insulator

```spice
M1 d g s e nch w=10u l=0.25u
M2 d g s e p nch w=10u l=0.25u
.model nch nmos level=58 tox=5n tsi=80n tbox=300n vth0=0.45 ...
```

A transistor in a film of silicon on an oxide. Its body floats unless a fifth node is a contact. The body then charges, which lowers the threshold.

| `level` | Model | For |
| --- | --- | --- |
| 10, 58 | BSIMSOI 4.4 | All films. `soimod` tells how far they get depleted: 0 (default) partly, 1 in between, 2 fully, and 3 lets the card decide |
| 57 | BSIM3SOI PD 2.2.3 | Partly depleted films |
| 56 | BSIM3SOI DD 2.1 | Films that get depleted by the bias |
| 55 | BSIM3SOI FD 2.1 | Fully depleted films |

- **Nodes.** Drain, gate, source and the substrate below the oxide. The fifth node is the contact of the body, the sixth the body itself, the
  seventh the temperature. With `tnodeout` on the element the last one of five or six nodes is the temperature.
- **Steady states.** A floating body hardly loses its charge, so `.pss` can refuse it with an error, as any charge that stays. `.hb` starts from the
  operating point and has no such limit.
- **Body contact.** `nbc`, `nseg`, `pdbcp`, `psbcp`, `agbcp`, `agbcp2`, `agbcpd`, `aebcp`, `nrb` and `frbody` describe its geometry. `bjtoff=1` leaves out the
  bipolar transistor that lies in parallel.
- **Self-heating** needs `shmod=1`, `rth0` and `cth0` on the card; the last two may also stand on the element. The temperature node is the rise in kelvin.

BSIMSOI 4.4 selects its equations with these parameters. Any other value is an error:

| Parameter | Values |
| --- | --- |
| `mobmod` | 1 (default) to 4 |
| `capmod`, `vgstcvmod` | 2 (default), 3; 0, 1 (default), 2 |
| `iiimod`, `gidlmod`, `igcmod`, `igbmod`, `fdmod`, `mtrlmod`, `rdsmod`, `rbodymod` | 0 (default), 1 |
| `rgatemod`, `soimod` | 0 (default) to 3; also on the element, as is `rbodymod` |
| `fnoimod`, `tnoimod` | 0, 1 (default); 0 (default), 1, 2 |

Levels 55 to 57 have `mobmod` 0 to 3, `capmod` 2 and 3, and `noimod` 1 to 4. A parameter that the model does not have gives a warning, and so
does a `version` other than that of the table: the equations stay the same.
Level 57 has a steep place in its equations where the body gets into strong forward bias: 0.55 V with the default `keta` of -0.6, 0.8 V with
one near zero. A transient of a fast circuit with floating bodies can stop there with a time step that is too small, in ngspice as well. Level
58 takes most of the same parameters and does not have it.

The example `examples/soi_kink.cir` compares a floating body with one that has a contact.

### Models in bins

An `M` element can name a BSIM model of level 8, 14, 49, 54 or on an insulator, or a HiSIM model, that is only defined in parts, each for a range of sizes:

```spice
M1 d g 0 0 nch w=2u l=0.5u
.model nch.1 nmos level=54 lmin=0.1u lmax=1u wmin=1u wmax=10u ...
.model nch.2 nmos level=54 lmin=1u lmax=10u wmin=1u wmax=10u ...
```

The rules are those of ngspice. The part after the last point is a number. A card needs all four limits,
which belong to the bin and reach 1 nm further. Of several bins that fit, the last one in the netlist is
taken. A model named `nch` itself goes first, and the innermost subcircuit that has either decides. The
width is the whole `w`; with `.options wnflag=1` or `wnflag=1` on the element, a BSIM4 transistor uses `w/nf`.
That is the default of the hspice [dialect](dialects.md).
No bin for the size is an error. [Foundry models](pdk.md) shows how to use the libraries of open PDKs.

## Settings

| Statement | Meaning |
| --- | --- |
| `.options name=value ...` | See [accuracy](accuracy.md) and the [list](https://cyberdynecorp.github.io/ohmic/docs/reference/options/) |
| `.options scale=1u` | Factor on `l w pd ps sa sb sd sc` and, squared, `ad as` of MOSFETs, and on `l w` of resistors, capacitors and diodes. The last one in the netlist holds for all of it. Model cards, default sizes and `area` stay as they are; `alter` scales like the netlist |
| `.temp 85` | Circuit temperature in degrees Celsius. In the dialect of ngspice a list of several has no effect, with a warning |
| `.nodeset v(a)=1` | First guess for the operating point |
| `.ic v(a)=1` | Voltage held while a transient finds its starting point, or with `uic` the voltage at time zero |
