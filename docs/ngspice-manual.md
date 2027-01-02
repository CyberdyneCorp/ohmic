# The manual of ngspice, item by item

<!-- Written by tools/ngspice_manual.py; the entries are in tools/ngspice_manual/. -->

Every element, statement, analysis, option, function, variable, command, measurement and code model in the manual of ngspice 47
(version 47+ of 15 November 2026), and what Ohmic does with it. The first column is the chapter of the manual, whose text is on the
[pages of ngspice](https://ngspice.sourceforge.io/docs.html). Small netlists that run in both programs decide on each line, apart from
what only a terminal or a window can show. What differs in general is in the [differences from ngspice](guide/differences-from-ngspice.md),
and what becomes of its example netlists in [another list](ngspice-examples.md).

`just ngspice-manual check --ngspice ngspice` runs the netlists again, and `just ngspice-manual write` writes this page.

| Verdict | Meaning | Items |
| --- | --- | --- |
| same | Both programs give the same results | 541 |
| better | The results differ, or only Ohmic has some, for a reason that speaks for Ohmic | 41 |
| different | They differ for another reason, or Ohmic wants it written in another way | 49 |
| missing | Ohmic does not have it, and says so with an error or a warning | 16 |
| left out | The same, on purpose | 56 |
| all | | 703 |

## The netlist

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 2.1 | Leading spaces and empty lines | They have no meaning | same |  |
| 2.1 | A wrong character at the start of a line | `=[]?()&%$"!:` there make the line a comment, with a warning | different | An error, because the line may be a mistake |
| 2.1 | Separators | Commas, equal signs and parentheses separate fields as spaces do | same |  |
| 2.1 | `+` | Goes on with the line before | same |  |
| 2.1 | Two backslashes at the end | Go on with the next line | same |  |
| 2.1 | `*` | A line of comment | same |  |
| 2.1 | `$ `, `;` and `//` | A comment up to the end of the line | same |  |
| 2.1 | Scale factors | `t g meg k mil m u n p f a` after a number | same |  |
| 2.1 | Letters after a number | Have no meaning: `10Volts`, `1kHz`, `1uF` | same |  |
| 2.1 | Names of nodes | Any text, without regard to upper and lower case | same |  |
| 2.1 | `00` and `0` | Two different nodes | same |  |
| 2.1 | `gnd` | Another name for node 0 | same |  |
| 2.1 | A file that is not UTF-8 | ngspice stops at characters that are none | better | Ohmic reads the file. Old netlists often have a `µ` in another coding |

## Titles, models and subcircuits

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 2.4 | Title | The first line, which is never an element | same |  |
| 2.4 | `.title` | Gives the title anywhere | same |  |
| 2.4 | `.end` | The end of the netlist | same |  |
| 2.4 | `.model` | Parameters that several elements share | same |  |
| 2.4 | `.model` with `ako:` | A model like another one, apart from what it gives itself | same |  |
| 2.4 | `.subckt`, `.ends`, `X` | A circuit of its own and its use | same |  |
| 2.4 | Subcircuits in subcircuits | Definitions inside others hold only there | same |  |
| 2.4 | Models in subcircuits | Hold only there | same |  |
| 2.4 | `.global` | Nodes that subcircuits share with the outside | same |  |
| 2.4 | `m=` of `X` | Several of a subcircuit in parallel | better | ngspice loses the `m` of the element inside |

## Files

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 2.8 | `.include` | Puts another file in place of the line | same |  |
| 2.8 | `.inc` with quotes | The same for a name with spaces | same |  |
| 2.8 | `.incpslt` | The same for a file in the dialects of PSpice and LTspice, whatever the netlist has | left out | An error. Subcircuits, expressions and models follow the one dialect of the netlist; convert the file, or choose the dialect for all |
| 2.8 | `.lib file name` | One section of a library | same |  |
| 2.8 | `.lib file` | The whole file, in the dialect of PSpice | same |  |

## Parameters

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 2.11 | `.param` | Names for values, also from expressions | same |  |
| 2.11 | `.param` without braces | Expressions without spaces need none | same |  |
| 2.11 | `.param` later than its use | The order of the lines does not matter | same |  |
| 2.11 | Text in parameters | Such as names of files | same |  |
| 2.11 | Parameters of subcircuits | With defaults that each use can change | same |  |
| 2.11 | `params:` | A word before the parameters of a subcircuit | same |  |
| 2.11 | `.param` in a subcircuit | Holds only there and hides that of the outside | same |  |
| 2.11 | `.func` | Functions of one's own | same |  |
| 2.11 | `.param f(x)=...` | The same with `.param` | same |  |
| 2.11 | `.csparam` | Gives the value of a parameter to scripts | same |  |
| 2.11 | `.temp` | The temperature of the circuit | same |  |
| 2.11 | `.if`, `.elseif`, `.else`, `.endif` | Parts of the netlist by the values of parameters | same |  |
| 2.11 | `.if` in `.if` | Also in several levels | same |  |

## Expressions of parameters

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 2.11.5 | `+ - * /` | The usual operations | same |  |
| 2.11.5 | `**` and `^` | Powers | same |  |
| 2.11.5 | `**` of a negative number | The power of its size; only `pow` keeps the sign | same |  |
| 2.11.5 | `**` in a row | Which of two powers comes first | same |  |
| 2.11.5 | `-x**2` | Whether the sign or the power comes first | same |  |
| 2.11.5 | `%` | What remains of a division | same |  |
| 2.11.5 | Several kinds of comparison in a row | Which one comes first | better | `<` before `==`, as in C and in the `B` sources of ngspice itself |
| 2.11.5 | `\` | A division without the rest | same |  |
| 2.11.5 | `==` and `!=` | Whether two values are equal | same |  |
| 2.11.5 | `<>` | Another way to write `!=` | same |  |
| 2.11.5 | `< <= > >=` | Comparisons | same |  |
| 2.11.5 | `&&`, `\|\|`, `!` | Logic | same |  |
| 2.11.5 | `? :` | One of two values | same |  |
| 2.11.5 | `sqrt` | Square root | same |  |
| 2.11.5 | `sin cos tan` | Of an angle in radians | same |  |
| 2.11.5 | `sinh cosh tanh` | Hyperbolic functions | same |  |
| 2.11.5 | `asin acos atan` | The angles of these values | same |  |
| 2.11.5 | `asinh acosh atanh` | The inverse of the hyperbolic functions | same |  |
| 2.11.5 | `arctan` | Another name for `atan` | same |  |
| 2.11.5 | `exp` | The power of e | same |  |
| 2.11.5 | `ln` and `log` | The natural logarithm | same |  |
| 2.11.5 | `log10` | The logarithm to the base 10 | same |  |
| 2.11.5 | `abs` | Without the sign | same |  |
| 2.11.5 | `nint` | The next whole number, and the even one of two | same |  |
| 2.11.5 | `int` | The whole number towards zero | same |  |
| 2.11.5 | `floor` and `ceil` | The whole number below and above | same |  |
| 2.11.5 | `pow` | Power | same |  |
| 2.11.5 | `pwr` | Power of the size of a number | same |  |
| 2.11.5 | `min` and `max` | The smaller and the larger of two | same |  |
| 2.11.5 | `sgn` | The sign | same |  |
| 2.11.5 | `sqr` | The square | same |  |
| 2.11.5 | `ternary_fcn` | One of two values | same |  |
| 2.11.5 | `var` | The value of a variable of scripts | left out | The netlist is read before any script runs, so that no variable has a value yet. Give the value with `.param`; scripts read parameters by `.csparam` |
| 2.11.5 | `vec` | The value of a vector of scripts | left out | The netlist is read before any script runs, so that there is no vector yet. Give the value with `.param`; scripts read parameters by `.csparam` |
| 2.11.5 | `defined` | A reserved word without a function | same |  |
| 2.11.5 | `gauss` | A normal distribution with a relative width | same |  |
| 2.11.5 | `agauss` | A normal distribution | same |  |
| 2.11.5 | `unif` | An even distribution with a relative width | same |  |
| 2.11.5 | `aunif` | An even distribution | same |  |
| 2.11.5 | `limit` with two values | One of two values by chance | same |  |
| 2.11.5 | `not and or div mod` | Reserved words, which are no operators in either program | same |  |
| 2.11.5 | Scale factors in expressions | As in other numbers | same |  |

## What all elements have

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 3.2 | `m=` | The number of equal elements in parallel | same |  |
| 3.2 | Parameters of an element on its model | Hold for each element that does not give them itself | same |  |
| 3.2 | `m=` on a model of `R`, `C` or `L` | The same for the number of equal elements | better | No effect in ngspice, although its manual lets a model have the parameters of its elements |
| 3.2 | Bins | Models with `lmin lmax wmin wmax`, of which the size chooses one | same |  |
| 3.2 | `binoutermax` | Accepts a size on the outer edge of the last bin | same |  |
| 3.2 | `off` | Starts the search for the operating point without current in the element | same |  |
| 3.2 | `ic=` | Where `.tran ... uic` starts | same |  |

## Resistors

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 3.3.1 | `R` | A resistor with its value | same |  |
| 3.3.1 | Value of zero | Becomes a very small one | better | ngspice takes 1e-12 ohm, and its current is 2.4 % off |
| 3.3.1 | Negative value | A source of power | same |  |
| 3.3.1 | `ac=` | Another value for `.ac` | same |  |
| 3.3.1 | `scale=` | A factor of the value | same |  |
| 3.3.1 | `tc1= tc2=` | How the value changes with the temperature | same |  |
| 3.3.1 | `tc=a,b` | The same in one | better | ngspice 47 refuses the second number |
| 3.3.1 | `tce=` | An exponential change with the temperature | same |  |
| 3.3.1 | `tce=` beside `tc1=` | The exponential one counts | same |  |
| 3.3.1 | `temp=` and `dtemp=` | The temperature of this element, or its distance from that of the circuit | same |  |
| 3.3.1 | `noisy=0` | A resistor without noise | same |  |
| 3.3.1 | `r` model with `l=` and `w=` | The value from a sheet resistance and the size | same |  |
| 3.3.1 | `r` model with `res=` | The value of resistors that give none | same |  |
| 3.3.1 | `kf= af= ef= wf= lf=` of the model | Flicker noise | same |  |
| 3.3.1 | `r='expression'` | A value that follows voltages, currents, `time` and `temper` | same |  |
| 3.3.1 | An expression without `r=` | The same | same |  |
| 3.3.1 | `noisy=1` with an expression | Gives such a resistor its noise | same |  |
| 3.3.1 | `hertz` in the expression | A value that follows the frequency | same |  |

## Capacitors

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 3.3.6 | `C` | A capacitor with its value | same |  |
| 3.3.6 | `m= scale= tc1= tc2= temp= dtemp=` | As for a resistor | same |  |
| 3.3.6 | `c` model | The value from areas and edges | same |  |
| 3.3.6 | `cap=` of the model | The value of capacitors that give none | same |  |
| 3.3.6 | `c='expression'` | A capacitance that follows a voltage | better | ngspice does not apply `tc1` to it |
| 3.3.6 | `q='expression'` | A charge that follows a voltage | same |  |

## Inductors

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 3.3.10 | `L` | An inductor with its value | same |  |
| 3.3.10 | `m= scale= tc1= tc2= temp= dtemp=` | As for a resistor | same |  |
| 3.3.10 | `ind=` of the model | The value of inductors that give none | same |  |
| 3.3.10 | `nt=` with `csect=` and `length=` | The value from the turns and the size of the coil | same |  |
| 3.3.10 | `dia=` of the model | The same with the diameter | same |  |
| 3.3.10 | `K` | Couples two inductors | same |  |
| 3.3.10 | `K` with more inductors | Couples each with each | same |  |
| 3.3.10 | Couplings that are not possible together | Give a warning | better | ngspice says nothing |
| 3.3.10 | `l='expression'` | An inductance that follows a current | same |  |

## Switches

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 3.3.15 | `S` with a model `sw` | A switch that a voltage moves, with hysteresis | same |  |
| 3.3.15 | `W` with a model `csw` | The same with a current | same |  |
| 3.3.15 | `on` and `off` | The state between the two thresholds at the start | same |  |
| 3.3.15 | `roff` that is not given | `1/gmin` | same |  |

## Independent sources

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 4.1 | `dc` | A constant value | same |  |
| 4.1 | `ac` with size and phase | The signal of `.ac` | same |  |
| 4.1 | `ac` alone | Has the size 1 | same |  |
| 4.1 | `distof1`, `distof2` | The signals of `.disto` | same |  |
| 4.1 | `pulse` | Pulses again and again | same |  |
| 4.1 | `pulse` with fewer numbers | The rest follows from the step and the end of `.tran` | same |  |
| 4.1 | `pulse` with the number of pulses | Ends after so many | same |  |
| 4.1 | `sin` | With delay, damping and phase | same |  |
| 4.1 | `sin` with fewer numbers | One period up to the end | same |  |
| 4.1 | `exp` | Rises and falls with time constants | same |  |
| 4.1 | `exp` with fewer numbers | The rest follows from the step | same |  |
| 4.1 | `pwl` | Straight lines between points | same |  |
| 4.1 | `pwl` with `r=` and `td=` | Repeats from a point on, and starts later | same |  |
| 4.1 | `r=` and `td=` of a current source | The manual has them for voltage sources only | same |  |
| 4.1 | `sffm` | A sine whose frequency is modulated | same |  |
| 4.1 | `am` | A sine whose size is modulated | same |  |
| 4.1 | `trnoise` | Noise over time: white, `1/f` and random telegraph signals. The numbers are random | same |  |
| 4.1 | `trrandom` | Steps to random values of a given distribution | same |  |
| 4.1 | `external` | Takes the value from the calling program | different | A program that has Ohmic as a library sets times and values ahead, for a slice of the analysis. Without one, the source keeps its DC value, with a warning |
| 4.1 | Phase of `pulse` | The eighth number is an angle in the dialect of XSPICE | different | The eighth number is always the number of pulses, as in ngspice without this mode |
| 4.1 | `portnum`, `z0` | A port for S-parameters, with its impedance in series | same |  |
| 4.1 | `file= snd` | The waveform of a sound file | left out | Sound files need a reader of their formats, and few circuits use them; convert the file to numbers for `filesource` |

## Controlled sources

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 4.2 | `G` | A current from a voltage | same |  |
| 4.2 | `E` | A voltage from a voltage | same |  |
| 4.2 | `F` | A current from a current | same |  |
| 4.2 | `H` | A voltage from a current | same |  |
| 4.2 | `poly` of `E` and `G` | Polynomials of one or more voltages | same |  |
| 4.2 | `poly` of `F` and `H` | The same for currents | same |  |

## Behavioural sources

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 5.1 | `B` with `v=` | A voltage from an expression | same |  |
| 5.1 | `B` with `i=` | A current from an expression | same |  |
| 5.1 | `tc1= tc2= temp= dtemp=` | How it changes with the temperature | same |  |
| 5.1 | `m=` | Several of it | same |  |
| 5.1 | `time` | The time of `.tran` | same |  |
| 5.1 | `temper` | The temperature | same |  |
| 5.1 | `hertz` | The frequency of `.ac` | same |  |
| 5.1 | `i(device)` | The current of any element, not only of voltage sources | same |  |
| 5.1 | `pwl(...)` | Straight lines between points, which go on at both ends | same |  |
| 5.1 | `pwl(time, ...)` | The same over time, also in a resistor | same |  |
| 5.1 | `ddt(x)` | The derivative by time | better | In ngspice a difference that lags by a step |

## Functions in behavioural sources

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 5.1.1 | `+ - * /` | The usual operations | same |  |
| 5.1.1 | `sin cos tan` | Of an angle in radians | same |  |
| 5.1.1 | `asin acos atan` | The angles of these values | same |  |
| 5.1.1 | `sinh cosh tanh` | Hyperbolic functions | same |  |
| 5.1.1 | `asinh acosh atanh` | Their inverse | same |  |
| 5.1.1 | `exp` | The power of e | same |  |
| 5.1.1 | `exp` above 14 | Goes on in a straight line, so that no number gets too large | same |  |
| 5.1.1 | `ln`, `log`, `log10` | Logarithms | same |  |
| 5.1.1 | `ln` of a negative number | Neither program finds a solution | same |  |
| 5.1.1 | `sqrt` of a negative number | Neither program finds a solution | same |  |
| 5.1.1 | `abs` | Without the sign | same |  |
| 5.1.1 | `u` | 0 below zero, 0.5 at zero and 1 above | same |  |
| 5.1.1 | `u2` | The number itself between 0 and 1 | same |  |
| 5.1.1 | `uramp` | 0 below zero, and the number itself above | same |  |
| 5.1.1 | `floor`, `ceil` | The whole number below and above | same |  |
| 5.1.1 | `int` | The whole number towards zero | better | ngspice 47 does not know it |
| 5.1.1 | `nint` | The next whole number | same |  |
| 5.1.1 | `min`, `max` | The smaller and the larger of two | same |  |
| 5.1.1 | `sgn` | The sign | same |  |
| 5.1.1 | `pow` | The power of the size of a number | same |  |
| 5.1.1 | `**` and `^` | The same | same |  |
| 5.1.1 | `pwr` | The power with the sign of the number | same |  |
| 5.1.1 | `limit` | Keeps a number between two others | better | ngspice gives 0 |
| 5.1.1 | `= <> != < <= > >=` | Comparisons | same |  |
| 5.1.1 | `&& \|\| !` | Logic | same |  |
| 5.1.1 | `? :` | One of several values | same |  |
| 5.1.1 | `-` before a power | Whether the sign or the power comes first | same |  |
| 5.1.1 | `pi`, `e`, `boltz` and others | Constants | same |  |

## E and G with expressions

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 5.2 | `vol='expression'` of `E` | As `B` with `v=` | same |  |
| 5.2 | `value={expression}` | The same, also without `=` | same |  |
| 5.2 | `cur='expression'` of `G` | As `B` with `i=` | same |  |
| 5.2 | `table {x} = (x,y) ...` | Straight lines between points, and constant outside | same |  |
| 5.2 | `table=` after two nodes | The same with the voltage between these | same |  |
| 5.2 | `laplace {x} {ratio}` | A transfer function, which ngspice has only as `s_xfer` | better | ngspice wants the code model `s_xfer` in its place |
| 5.2 | `freq {x} = ...` | A transfer function from a table over frequency | better | ngspice 47 stops with an error at this form |
| 5.2 | `and(n) or(n) nand(n) nor(n)` | Tables whose input is the smallest or largest of some voltages | same |  |

## Transmission lines

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 6 | `T` with `td=` | A line without losses | same |  |
| 6 | `T` with `f=` and `nl=` | The same by its length in waves | same |  |
| 6 | `O` with a model `ltra` | A line with losses | same |  |
| 6 | `U` with a model `urc` | A line of resistance and capacitance | same |  |
| 6 | `Y` with a model `txl` | One line with losses, by convolution | same |  |
| 6 | `P` with a model `cpl` | Coupled lines | same |  |

## Diodes

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 7.2 | `D` of level 1 | The usual diode | same |  |
| 7.2 | `pj=`, `jsw cjsw mjsw` | The edge of the junction | same |  |
| 7.2 | `ikf ikr` | Large currents | same |  |
| 7.2 | `isr nr` | Recombination | better | In `.ac` ngspice does not have the slope of its own `.dc`, and in reverse its current does not grow with the depletion layer |
| 7.2 | `eg xti` with a temperature | How the current follows the temperature | same |  |
| 7.2 | `jtun jtunsw ntun` | Tunnelling | same |  |
| 7.2 | `tlev tlevc trs1 tm1` | Other laws for the temperature | same |  |
| 7.2 | Level 3 with `w= l=` | A junction with its size | same |  |
| 7.2 | `thermal`, `rth0 cth0` | A diode that heats itself, with a node for its temperature | same |  |
| 7.2 | `cth0` | How slowly such a diode becomes warm | same |  |
| 7.2 | `thermal` in `.ac` | The response of a diode whose temperature follows | better | ngspice leaves out `cth0`, so the temperature follows at once at any frequency |
| 7.2 | Soft recovery, `vp` | How gently the current of a switched diode ends | missing | An error; the charge of such a diode is that of its current |

## Bipolar transistors

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 7.3 | `Q` of level 1 | The model of Gummel and Poon | same |  |
| 7.3 | `area areab areac m` | Sizes | better | With `area` alone ngspice multiplies the current of the junction to the collector twice, so that a transistor without a collector voltage gives current |
| 7.3 | A substrate, `iss cjs` | The fourth node | same |  |
| 7.3 | `rco vo gamma qco` | Quasi-saturation | better | With a current out of the collector `rco` is a plain resistor in ngspice |
| 7.3 | `tlev`, `tbf1` and others | Laws for the temperature | same |  |
| 7.3 | VBIC, level 4 | A newer model | same |  |
| 7.3 | HICUM Level 2, level 8 | A model for fast transistors | same |  |
| 7.3 | Shot and flicker noise | Of the currents and resistances | same |  |

## JFETs and MESFETs

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 7.4 | `J` of level 1 | The model of Shichman and Hodges, with a doping tail | same |  |
| 7.4 | `J` of level 2 | The model of Parker and Skellern | same |  |
| 7.4 | `pjf` | The other polarity | same |  |
| 7.4 | `Z` of level 1 | The model of Statz | same |  |
| 7.4 | `Z` of levels 2 to 4 | The models of Ytterdal, Lee, Shur and Fjeldly | same |  |
| 7.4 | `Z` of levels 5 and 6 | Transistors of layered semiconductors | same |  |

## MOSFETs

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 7.6 | Level 1 | Shichman and Hodges | same |  |
| 7.6 | Level 2 | From the geometry | same |  |
| 7.6 | Level 3 | Semi-empirical | better | The small signals of ngspice are up to 8 % away from the slopes of its own currents |
| 7.6 | Level 4 | BSIM1 | same |  |
| 7.6 | Level 5 | BSIM2 | same |  |
| 7.6 | Level 6 | Powers of the voltage | same |  |
| 7.6 | Level 9 | A smoother level 3 | same |  |
| 7.6 | Levels 8 and 49 | BSIM3, version 3.3 | same |  |
| 7.6 | BSIM3 of earlier versions | 3.0, 3.1 and 3.2 | same |  |
| 7.6 | Levels 14 and 54 | BSIM4, version 4.8 | same |  |
| 7.6 | BSIM4 of earlier versions | 4.5, 4.6 and 4.7 | same |  |
| 7.6 | Levels 10 and 58 | BSIMSOI 4 | same |  |
| 7.6 | Levels 55, 56 and 57 | Transistors on an insulator, earlier models | same |  |
| 7.6 | Level 60 | SOI3 | left out | The licence of SOI3; use BSIMSOI |
| 7.6 | Levels 61 and 68 | HiSIM2. ngspice has it as 68 only, and Ohmic says so for 61 | same |  |
| 7.6 | Levels 62 and 73 | HiSIM_HV. ngspice has it as 73 only, and Ohmic says so for 62 | same |  |
| 7.6 | Level 73, version 1 | HiSIM_HV 1.2.4 | left out | The further terms of its authors; use version 2 |
| 7.6 | `nrd nrs rsh`, `ad as pd ps` | Sizes of drain and source | same |  |
| 7.6 | `ic=vds,vgs,vbs` | Voltages at the start with `uic` | same |  |

## Power MOSFETs

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 7.7 | `M` with a model `vdmos` | A transistor with its body diode, and capacitances that follow the voltage | same |  |
| 7.7 | `pchan` | The other polarity | same |  |
| 7.7 | `ksubthres` | The current below the threshold | same |  |
| 7.7 | `thermal`, `rthjc cthj rthca` | Two more nodes for the heat of the junction and the case | same |  |

## Elements with code models

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 8.1 | `A` with `%v %vd %i %id %vnam %g %gd %h %hd` | Kinds of ports | same |  |
| 8.1 | `null` | A port that nothing connects to | same |  |
| 8.1 | `~` before a digital node | Its opposite | same |  |
| 8.1 | Automatic bridges | Connect digital and analog elements at one node | same |  |
| 8.1 | Digital node that only a source reads | Gets a bridge, too | same |  |
| 8.1 | `auto_bridge_parm_d` | The parameter with the voltage of a 1 | better | ngspice does not find the parameter and takes 3.3 V |
| 8.1 | `auto_bridge_...` | Variables that choose other automatic bridges, also for a `family` of parts | same |  |

## Analog code models

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 8.2 | `gain` | Multiplies | same |  |
| 8.2 | `summer` | Adds | same |  |
| 8.2 | `mult` | Multiplies several inputs | same |  |
| 8.2 | `divide` | Divides | same |  |
| 8.2 | `limit` | Keeps the output between two values | same |  |
| 8.2 | `climit` | The same with limits from other nodes | same |  |
| 8.2 | `pwl` | Straight lines between points, with round corners | same |  |
| 8.2 | `pwlts` | A table over time | same |  |
| 8.2 | `filesource` | Values from a file over time | same |  |
| 8.2 | `multi_input_pwl` | A table of the smallest or largest input | better | In `.ac` ngspice gives no output |
| 8.2 | `aswitch` | A resistor that a control changes | better | In `.ac` the effect of the control has the wrong sign in ngspice |
| 8.2 | `pswitch` | The same without a jump of the slope | better | As with `aswitch` |
| 8.2 | `zener` | A diode with breakdown | same |  |
| 8.2 | `ilimit` | An amplifier with a limited current | same |  |
| 8.2 | `hyst` | Hysteresis | same |  |
| 8.2 | `d_dt` | The derivative by time | same |  |
| 8.2 | `int` | The integral over time | same |  |
| 8.2 | `s_xfer` | A ratio of polynomials of `s` | same |  |
| 8.2 | `xfer` | A table over frequency | same |  |
| 8.2 | `slew` | Limits how fast the output changes | same |  |
| 8.2 | `lcouple` and `core` | A coil on a magnetic core | same |  |
| 8.2 | `sine` | A sine whose frequency follows a voltage | same |  |
| 8.2 | `triangle` | A triangle | same |  |
| 8.2 | `square` | A rectangle | same |  |
| 8.2 | `oneshot` | One pulse | same |  |
| 8.2 | `cmeter` | The capacitance at a node | same |  |
| 8.2 | `lmeter` | The inductance at a node | same |  |
| 8.2 | `memristor` | A resistor that remembers | same |  |
| 8.2 | `table2D` | A table over two voltages | same |  |
| 8.2 | `table3D` | A table over three voltages | same |  |
| 8.2 | `sidiode` | An ideal diode | same |  |
| 8.2 | `delay` | The input some time later | same |  |
| 8.2 | `potentiometer` | Two resistors with a tap | same |  |
| 8.2 | `astate` | The value of an earlier time step | same |  |
| 8.2 | `ota` | A transconductance with noise | same |  |

## Code models between analog and digital nodes

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 8.3 | `dac_bridge` | From a digital to an analog node | same |  |
| 8.3 | `adc_bridge` | From an analog to a digital node | same |  |
| 8.3 | `bidi_bridge` | In both directions | same |  |
| 8.3 | `d_osc` | A digital oscillator | same |  |
| 8.3 | `d_pwm` | Pulses whose width follows a voltage | better | As with `d_osc` |
| 8.3 | `d_to_real`, `real_gain`, `real_to_v` | Nodes with real numbers | same |  |
| 8.3 | `real_delay` | Keeps a number until the next clock | same |  |

## Digital code models

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 8.4 | `d_buffer` | A buffer | same |  |
| 8.4 | `d_inverter` | An inverter | same |  |
| 8.4 | `d_and` | And | same |  |
| 8.4 | `d_nand` | Not and | same |  |
| 8.4 | `d_or` | Or | same |  |
| 8.4 | `d_nor` | Not or | same |  |
| 8.4 | `d_xor` | Exclusive or | same |  |
| 8.4 | `d_xnor` | Its opposite | same |  |
| 8.4 | `d_tristate`, `d_pullup`, `d_pulldown` | Outputs that let go, and weak levels | same |  |
| 8.4 | `inertial_delay` | Swallows short pulses | same |  |
| 8.4 | `d_dff` | A flip-flop D | same |  |
| 8.4 | `d_jkff` | A flip-flop JK | same |  |
| 8.4 | `d_tff` | A flip-flop T | same |  |
| 8.4 | `d_srff` | A flip-flop SR | same |  |
| 8.4 | `d_dlatch` | A latch D | same |  |
| 8.4 | `d_srlatch` | A latch SR | same |  |
| 8.4 | `d_state` | A machine with states from a file | same |  |
| 8.4 | `d_fdiv` | Divides a frequency | same |  |
| 8.4 | `d_ram` | A memory | better | ngspice does not write at time zero, and drives its outputs when it is not selected |
| 8.4 | `d_source` | Levels from a file | same |  |
| 8.4 | `d_lut` | Any function of its inputs, as a table | same |  |
| 8.4 | `d_genlut` | The same with several outputs | same |  |
| 8.4 | `d_process` | Another program gives the levels | left out | It starts another program. A module in Verilog can do the same |
| 8.4 | `d_cosim` | A module that another simulator has compiled | left out | It loads machine code; Ohmic reads the Verilog source with `.hdl` |

## Lines as code models

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 8.5 | `tline` | A line | same |  |
| 8.5 | `cpline` | Two coupled lines | same |  |
| 8.5 | `mlin` | A strip on a board | same |  |
| 8.5 | `cpmlin` | Two strips | same |  |
| 8.5 | `msopen` | The open end of a strip | same |  |

## Kinds of digital nodes

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 8.6 | Digital nodes | 12 states: 0, 1 and unknown, each strong, weak, open or undetermined | different | Scripts show the level without its strength |
| 8.6 | Nodes with real numbers | For models of signals | same |  |
| 8.6 | Nodes with whole numbers | For models that somebody writes in C | missing | No model of ngspice itself uses them. SystemVerilog modules have such ports |

## Verilog-A

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 9 | `.osdi`, `pre_osdi` | Loads a model that OpenVAF has compiled | different | It is machine code. Ohmic reads the Verilog-A source with the same name beside it or in a folder `verilog-a` of the kit, and warns if there is none |
| 9 | `N` | An element with such a model | better | Ohmic compiles the source itself |

## Digital devices of PSpice

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 10 | `U` with gates | `buf inv and nand or nor xor nxor` and their arrays | better | Ohmic has the levels, thresholds and strengths of the I/O model at analog nodes |
| 10 | `U` with flip-flops and latches | `dff jkff dltch srff` | better | As with the gates |
| 10 | `U` with `pindly` and `logicexp` | Expressions and delays, as in libraries of the series 74 | better | ngspice wants a `d0_gate` for the timing of `logicexp` |
| 10 | `U` with `constraint`, memories, converters and `stim` | Other devices of PSpice, which ngspice does not have | better | Only Ohmic has them |

## Options that change results

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 11.1 | `reltol` | Relative error | same |  |
| 11.1 | `abstol` | Error of currents | same |  |
| 11.1 | `vntol` | Error of voltages | same |  |
| 11.1 | `chgtol` | Error of charges | same |  |
| 11.1 | `trtol` | How far the error of a step is overestimated | same |  |
| 11.1 | `gmin` | Least conductance of junctions | same |  |
| 11.1 | `method=gear` | Another way to integrate | same |  |
| 11.1 | `maxord` | Order of the integration | same |  |
| 11.1 | `itl1 itl2 itl4` | Limits of the iterations | same |  |
| 11.1 | `rshunt` | A resistor from every node to ground | same |  |
| 11.1 | `cshunt` | A capacitor from every node to ground | same |  |
| 11.1 | `rseries` | A resistance in every coil | same |  |
| 11.1 | `xmu` | Damping of the trapezoidal rule | same |  |
| 11.1 | `interp` | Results at equal steps | same |  |
| 11.1 | `noopac` | No operating point before `.ac` | different | A warning. A linear circuit needs few operations for its operating point |
| 11.1 | `ramptime` | Start values of code models that rise slowly | same |  |

## Options for devices

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 11.1 | `defw defl` | Width and length of transistors without their own | same |  |
| 11.1 | `defad` | Area of the drain without its own | same |  |
| 11.1 | `defas` | Area of the source without its own | better | ngspice sets the area of the drain |
| 11.1 | `scale` | Unit of lengths | same |  |
| 11.1 | `scale=1u` | Lengths in micrometres | same |  |
| 11.1 | `temp tnom` | Temperatures of the circuit and of the models | same |  |
| 11.1 | `badmos3` | An older transistor of level 3 | missing | A warning. The older level 3 has a jump in its current |
| 11.1 | `diode_cj0 diode_rser` | Values for diodes without their own | missing | A warning. They have no effect in ngspice 47 either |
| 11.1 | `warn maxwarns` | Messages when a device leaves its ratings (11.5) | different | The same ratings are found, in other words and with voltages between the terminals of the device. Parallel devices share current and power, which ngspice compares as one |

## Options about printing and solving

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 11.1 | `sparse` | One of two solvers | different | A warning; Ohmic chooses its solver itself |
| 11.1 | `klu` | The other solver | different | A warning; Ohmic chooses its solver itself |
| 11.1 | `acct noacct` | Statistics | different | `ohmic run` shows the time of the analyses and the number of equations |
| 11.1 | `list node opts nomod nopage noinit` | What to print beside the results | missing | Warnings. `listing` shows the netlist |
| 11.1 | `norefvalue` | No progress | different | A warning; no such values are printed |
| 11.1 | `seed` | Where random numbers start | same |  |
| 11.1 | `seedinfo` | Prints the seed | better | `ohmic run` shows it, as in the manual; ngspice 47 shows nothing |
| 11.1 | `savecurrents` | Currents of devices | same | Transistors of BSIM have only the drain current, and one warning says so; ngspice writes 0 for the others |
| 11.1 | `keepopinfo noopiter` | Keeps the operating point | different | A warning; `op` gives an operating point |
| 11.1 | `gminsteps srcsteps itl6` | Steps of the search for an operating point | different | A warning; Ohmic chooses the steps itself |
| 11.1 | `pivrel pivtol` | Choice of pivots | different | A warning; the solver of Ohmic has other limits |
| 11.1 | `autostop` | Ends `.tran` when all `.meas` are done | same |  |
| 11.1 | `trytocompact` | A shorter past of lines with losses | different | A warning; lines keep their whole past |
| 11.1 | `convstep convabsstep maxevtiter maxopalter noopalter` | Limits for code models | different | A warning; the limits belong to the solver of ngspice |

## Initial conditions and analyses

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 11.2, 11.3 | `.ac dec` | Frequencies by decades | same |  |
| 11.2, 11.3 | `.ac oct` | By octaves | same |  |
| 11.2, 11.3 | `.ac lin` | In equal steps | same |  |
| 11.2, 11.3 | `.dc` | A sweep of a source | same |  |
| 11.2, 11.3 | `.dc` of two sources | A sweep in a sweep | same |  |
| 11.2, 11.3 | `.dc temp` | A sweep of the temperature | same |  |
| 11.2, 11.3 | `.dc` of a resistor | A sweep of a resistance | same |  |
| 11.2, 11.3 | `.disto` | Harmonics of small signals | same |  |
| 11.2, 11.3 | `.disto` with two tones | Mixing of small signals | same |  |
| 11.2, 11.3 | `.noise` | Noise at the output and at the input | better | The curves agree. ngspice gives 1.7 times the sum over constant noise at the input |
| 11.2, 11.3 | `.op` | Operating point | same |  |
| 11.2, 11.3 | `.pz` | Poles and zeros | different | The same poles in another order and layout |
| 11.2, 11.3 | `.sens` | Influence of every parameter | different | Ohmic leaves out parameters without effect |
| 11.2, 11.3 | `.sp` | Scattering parameters | same |  |
| 11.2, 11.3 | `.tf` | Gain and resistances at DC | same |  |
| 11.2, 11.3 | `.tran` | A run over time | same |  |
| 11.2, 11.3 | `.tran` with `tstart` | Results from a later moment | same |  |
| 11.2, 11.3 | `.tran ... uic` with `ic=` | A start without operating point | same |  |
| 11.2, 11.3 | `.ic` | Voltages at the start | same |  |
| 11.2, 11.3 | `.nodeset` | Where the search starts | same |  |
| 11.2, 11.3 | `.pss` | Periodic steady state | different | Ohmic shoots for the period with the statement of its guide; that of ngspice is an experiment there |

## Measurements

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 11.4 | `trig ... targ` | Time between two crossings | same |  |
| 11.4 | `trig at=` | From a moment | same |  |
| 11.4 | `cross= rise= fall=` with `last` | Which crossing | same |  |
| 11.4 | `td=` | Not before a moment | same |  |
| 11.4 | `when v = number` | The time of a value | same |  |
| 11.4 | `when v = v` | The time when two are equal | different | ngspice counts the start, where both are 0, as a crossing |
| 11.4 | `find ... when` | One value at the time of another | same |  |
| 11.4 | `find ... at=` | A value at a moment | same |  |
| 11.4 | `avg` | Mean | same |  |
| 11.4 | `max min pp` | Largest, smallest and their distance | same |  |
| 11.4 | `max_at min_at` | Where they are | same |  |
| 11.4 | `rms` | Root of the mean square | same |  |
| 11.4 | `integ` | Area | same |  |
| 11.4 | `param=` | From other measurements | same |  |
| 11.4 | `par('...')` | An expression | same |  |
| 11.4 | `par('...')` with a function | An expression with functions of the netlist | same |  |
| 11.4 | `deriv` | Slope | better | ngspice prints nothing |
| 11.4 | `ac` with `vm vdb` | Over the frequency | same |  |
| 11.4 | `dc` | Over a sweep | same |  |
| 11.4 | `sp` | Over scattering parameters | better | ngspice does no `.meas sp` of a netlist; a spectrum is measured by `meas sp` of a script in both |

## Output of a batch run

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 11.6 | `.print tran` | A table | same |  |
| 11.6 | `.print` without an analysis | Left out, with a warning | same |  |
| 11.6 | `.print v(a,b)` | A difference | same |  |
| 11.6 | `.print par('...')` | An expression | same |  |
| 11.6 | `.plot` | A drawing of letters | different | Ohmic prints the numbers as `.print` does; `ohmic tui` draws them |
| 11.6 | `.save` | What to keep | same |  |
| 11.6 | `.four` | Harmonics | same |  |
| 11.6 | `.probe alli` | The current into every terminal of the devices of the main circuit | same |  |
| 11.6 | `.probe i(r1)` | The current into one device, one of its terminals or a subcircuit | same |  |
| 11.6 | `.probe vd(r1)` | Voltages across devices, or between terminals | same |  |
| 11.6 | `.probe p(r1)` | The power of a device or a subcircuit | same |  |
| 11.6 | `.probe i(x1.r1)` | The current of a device in a subcircuit | better | ngspice ignores devices within subcircuits, with a warning |
| 11.6 | `.width` | Width of tables | different | A warning; tables have the width that they need |
| 11.6 | `.sndparam .sndprint` | Sound files | left out | An error. Sound files need a reader and a writer of their formats, and few circuits use them; `wrdata` writes the samples as text |

## Functions of vectors

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 13.2 | `mag` | Size | same |  |
| 13.2 | `abs` | The same | same |  |
| 13.2 | `log` | Natural logarithm | same |  |
| 13.2 | `ln` | The same | same |  |
| 13.2 | `log10` | Decimal logarithm | same |  |
| 13.2 | `exp` | Exponential | same |  |
| 13.2 | `sqrt` | Root | same |  |
| 13.2 | `sin` | Sine | same |  |
| 13.2 | `cos` | Cosine | same |  |
| 13.2 | `tan` | Tangent | same |  |
| 13.2 | `atan` | Inverse tangent | same |  |
| 13.2 | `sinh` | Hyperbolic sine | same |  |
| 13.2 | `cosh` | Hyperbolic cosine | same |  |
| 13.2 | `tanh` | Hyperbolic tangent | same |  |
| 13.2 | `atanh` | Its inverse | same |  |
| 13.2 | `floor` | Next whole number below | same |  |
| 13.2 | `ceil` | Next whole number above | same |  |
| 13.2 | `norm` | Largest value becomes 1 | same |  |
| 13.2 | `mean` | Mean | same |  |
| 13.2 | `avg` | Mean of all values so far | same |  |
| 13.2 | `stddev` | Spread | same |  |
| 13.2 | `integ` | Integral over the scale | same |  |
| 13.2 | `deriv` | Slope over the scale | same |  |
| 13.2 | `vecd` | Differences | same |  |
| 13.2 | `vecmin` | Smallest value | same |  |
| 13.2 | `minimum` | The same | same |  |
| 13.2 | `vecmax` | Largest value | same |  |
| 13.2 | `maximum` | The same | same |  |
| 13.2 | `sortorder` | Order of the values | same |  |
| 13.2 | `m3avg` | Mean of three neighbours | same |  |
| 13.2 | `unitvec` | Ones | same |  |
| 13.2 | `vector` | 0, 1, 2 and so on | same |  |
| 13.2 | `length` | Number of values | same |  |
| 13.2 | `interpolate` | Values on the scale of the current plot | same |  |
| 13.2 | `pos` | 1 where it is positive | same |  |
| 13.2 | `mtimeavg` | Mean over a moving window | better | The mean of ngspice is larger than every value |
| 13.2 | `fft ifft` | Fourier transform and back | better | ngspice gives the real signal an imaginary part when it comes back |

## Functions of complex and random vectors

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 13.2 | `ph phase` | Phase | same |  |
| 13.2 | `cph cphase` | Phase without jumps | same |  |
| 13.2 | `unwrap` | Phase without jumps, from a phase | same |  |
| 13.2 | `real re` | Real part | same |  |
| 13.2 | `imag im` | Imaginary part | same |  |
| 13.2 | `conj` | Conjugate | same |  |
| 13.2 | `j` | Times the imaginary unit | same |  |
| 13.2 | `db` | Decibels | same |  |
| 13.2 | `group_delay` | Delay of a group of waves | same |  |
| 13.2 | `rnd sgauss sunif poisson exponential` | Random numbers, which are others than those of ngspice | same |  |

## Operators and constants

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 13.2 | `+ - * / ^ %` | Arithmetic | same |  |
| 13.2 | `> < >= <= = <>` | Comparisons, also as words | same |  |
| 13.2 | `& \|`, `not` | Logic | same |  |
| 13.2 | `? :` | Choice | same |  |
| 13.2 | `,` | A complex number | same |  |
| 13.2 | `[ ]` | A value of a vector | same |  |
| 13.2 | `pi e c echarge boltz planck kelvin` | Constants | same |  |
| 13.2 | `yes no true false` | Truth | same |  |

## Commands

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 13.5.1 | `ac` | `.ac` | same |  |
| 13.5.2 | `alias` | Another name for a command | same |  |
| 13.5.3 | `alter dev = value` | Changes an element | same |  |
| 13.5.3 | `alter dev param = value` | Changes a parameter | same |  |
| 13.5.3 | `alter @dev[param] = value` | The same | same |  |
| 13.5.3 | `alter dev value` | The old style | same |  |
| 13.5.3 | `alter dev param value param value` | The old style; Ohmic takes several pairs, too | same |  |
| 13.5.3 | `alter dev param = [ ... ]` | Changes the numbers of a waveform | same |  |
| 13.5.5 | `alterparam` | Changes a parameter of the netlist | same |  |
| 13.5.4 | `altermod` | Changes a model | same |  |
| 13.5.4 | `altermod mod file=` | Takes the parameters of models from a file | better | ngspice loses the first parameter of the card, here `n` |
| 13.5.6 | `asciiplot` | A drawing of letters | different | A warning; `ohmic tui` draws in the terminal |
| 13.5.7 | `aspice` | Another process of ngspice | left out | An error; a script starts no programs without `--allow-shell` |
| 13.5.8 | `bg_ctrl bg_halt bg_run` | Runs beside a program that has ngspice as a library | different | `ohmic-session` runs in any thread and can be cancelled |
| 13.5.11 | `bug` | The address for reports | left out | An error; it belongs to ngspice |
| 13.5.12 | `cd` | Another folder | same |  |
| 13.5.13 | `cdump` | Shows the blocks of the script | missing | An error |
| 13.5.14 | `circbyline` | A circuit from a script | same |  |
| 13.5.15 | `codemodel` | Loads compiled code models | left out | An error; the code models are built in, and compiled code of others is not run |
| 13.5.16 | `compose name values` | A vector from numbers | same |  |
| 13.5.16 | `compose name start= stop= step=` | A vector of equal steps | same |  |
| 13.5.16 | `compose name lin= start= stop=` | The same by the number | same |  |
| 13.5.17 | `cutout` | A part of the results over time | same |  |
| 13.5.18 | `dc` | `.dc` | same |  |
| 13.5.19 | `define` | A function | same |  |
| 13.5.20 | `deftype` | A new type of vector. `deftype p`, for plots, is an error | same |  |
| 13.5.21 | `delete` | Removes what `status` lists | same |  |
| 13.5.22 | `destroy` | Forgets a plot | same |  |
| 13.5.23 | `devhelp` | Quantities of devices | different | Ohmic lists what `show` knows, with descriptions of its own; the guide has the parameters of models |
| 13.5.24 | `diff` | Compares two plots | same |  |
| 13.5.25 | `display` | Lists vectors | same |  |
| 13.5.26 | `echo` | Prints text | same |  |
| 13.5.27 | `edit` | Opens an editor | left out | It starts a program |
| 13.5.32 | `fopen fread fclose` | Reads a file line by line | left out | An error; a script of someone else could read any file with it |
| 13.5.33 | `fft` | Spectrum | same |  |
| 13.5.35 | `fourier` | Harmonics | same |  |
| 13.5.37 | `getcwd` | The folder | same |  |
| 13.5.38 | `gnuplot hardcopy iplot plot pyplot xgraph` | Drawings | different | A warning; `ohmic tui` and the web page draw |
| 13.5.40 | `help` | Help | left out | An error; the guide is on the web |
| 13.5.41 | `history` | Earlier commands | left out | An error; the shell and the terminal interface keep their own |
| 13.5.42 | `inventory` | Counts the devices | different | The kinds of devices have other names |
| 13.5.44 | `let` | A vector | same |  |
| 13.5.45 | `linearize` | Equal steps | same |  |
| 13.5.45 | `linearize np=` | A number of steps | same |  |
| 13.5.45 | `linearize np=auto2n` | A number of steps that is a power of 2 | same |  |
| 13.5.46 | `listing` | The netlist | same |  |
| 13.5.46 | `listing expand` and other arguments | The netlist without subcircuits | different | The netlist is as written |
| 13.5.47 | `load` | Reads a raw file | same |  |
| 13.5.48 | `mc_source` | Builds the circuit again | same |  |
| 13.5.49 | `meas` | Measurements | same |  |
| 13.5.50 | `mdump mrdump` | The matrix of the solver | left out | An error; the matrix of Ohmic is another one, with other rows and scales |
| 13.5.52 | `noise` | `.noise` | different | Both have the curves in the plot before the totals |
| 13.5.53 | `op` | Operating point | same |  |
| 13.5.54 | `option` | Options | same |  |
| 13.5.56 | `pre_` before a command | Before the netlist is read | same |  |
| 13.5.57 | `pre_osdi osdi` | Compiled Verilog-A | different | Ohmic reads the Verilog-A source with the same name and runs no compiled code of others. Without a source there is a warning |
| 13.5.58 | `print` | Prints | same |  |
| 13.5.58 | `print line`, `print col` | Side by side or below each other | same |  |
| 13.5.59 | `psd` | Power density | different | The density of Ohmic is that of a unit of frequency and adds up to the mean square |
| 13.5.61 | `quit` | Ends the script | same |  |
| 13.5.62 | `rehash` | Forgets where programs are | left out | An error; it belongs to the terminal or the drawing windows of ngspice |
| 13.5.63 | `remcirc` | Forgets the circuit | same |  |
| 13.5.64 | `remzerovec` | Removes empty vectors | same |  |
| 13.5.65 | `reset` | The netlist again | same |  |
| 13.5.66 | `reshape` | Rows and columns | same |  |
| 13.5.67 | `resume` | Goes on after `stop` | same |  |
| 13.5.68 | `run` | The analyses of the netlist | same |  |
| 13.5.69 | `rusage` | Time, memory and work of the analyses | different | Counts of its own; those that Ohmic does not measure give a warning |
| 13.5.70 | `save` | What to keep | same | Also `i(r1)`, which ngspice leaves out |
| 13.5.70 | `save @dev[param]` | Quantities of devices | same |  |
| 13.5.71 | `sens` | `.sens` | same |  |
| 13.5.72 | `set` | A variable | same |  |
| 13.5.72 | `set x = ( ... )` | A list | same |  |
| 13.5.73 | `setcs` | A variable with capitals | same |  |
| 13.5.74 | `setcirc` | Another circuit | same |  |
| 13.5.75 | `setplot` | Another plot | same |  |
| 13.5.76 | `setscale` | Another scale | same |  |
| 13.5.77 | `setseed` | Start of the random numbers | same |  |
| 13.5.78 | `settype` | Type of a vector | same |  |
| 13.5.79 | `shell` | Starts a program | different | An error without `--allow-shell`, since a netlist may come from someone else |
| 13.5.80 | `shift` | Drops the first words of a list | same |  |
| 13.5.81 | `show` | Quantities of devices as a table | same |  |
| 13.5.82 | `showmod` | Parameters of models | different | Without names Ohmic lists only the parameters that the netlist gives |
| 13.5.83 | `sndparam sndprint` | Sound files | left out | An error. Sound files need a reader and a writer of their formats, and few circuits use them; `wrdata` writes the samples as text |
| 13.5.85 | `snload snsave` | A run that goes on another day | different | The file has another format, and digital parts, lines and Verilog are errors. ngspice loads one only before any other circuit |
| 13.5.87 | `source` | Another file | same |  |
| 13.5.88 | `sp` | Scattering parameters | same |  |
| 13.5.89 | `spec` | Spectrum at chosen frequencies | same |  |
| 13.5.89 | `spec` from a frequency that is no multiple of the step | The same | better | ngspice moves the first frequency and spreads the rest over another time |
| 13.5.90 | `status` | Lists what `save` and `stop` ask for | same |  |
| 13.5.91 | `step` | Goes on for some points | same |  |
| 13.5.92 | `stop when` | Pauses at a moment | same |  |
| 13.5.92 | `stop when v > x` | Pauses at a condition | same |  |
| 13.5.92 | `stop after` | Pauses after some points | same |  |
| 13.5.93 | `strcmp` | Compares texts | same |  |
| 13.5.94 | `strslice` | A part of a text | same |  |
| 13.5.95 | `strstr` | Finds a text | same |  |
| 13.5.96 | `sysinfo` | The computer | left out | An error; a script of someone else need not know it |
| 13.5.97 | `tf` | `.tf` | same |  |
| 13.5.98 | `trace` | Prints every point during the run | different | It prints after the analysis, with one line for each point |
| 13.5.99 | `tran` | `.tran` | same |  |
| 13.5.100 | `transpose` | Rows become columns | same |  |
| 13.5.101 | `unalias` | Forgets such a name | same |  |
| 13.5.102 | `undefine` | Forgets a function | same |  |
| 13.5.103 | `unlet` | Forgets a vector | same |  |
| 13.5.104 | `unset` | Forgets a variable | same |  |
| 13.5.104 | `unset *` | Forgets all variables | same |  |
| 13.5.105 | `version` | The version | same |  |
| 13.5.106 | `where` | The node with trouble | missing | An error; a failed analysis names the node itself |
| 13.5.107 | `wrdata` | Numbers as text | same |  |
| 13.5.108 | `write` | A raw file | same |  |
| 13.5.109 | `wrnodev` | Voltages as `.ic` statements | different | The same statements below another comment |
| 13.5.110 | `wrs2p` | A Touchstone file | same |  |

## Blocks and text

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 13.6, 13.8 | `while` | As long as a condition holds | same |  |
| 13.6, 13.8 | `repeat` | A number of times | same |  |
| 13.6, 13.8 | `dowhile` | At least once | same |  |
| 13.6, 13.8 | `foreach` | For every word | same |  |
| 13.6, 13.8 | `if else` | A choice | different | ngspice forgets the `if` after `else` and shows the last text |
| 13.6, 13.8 | `if else end` | A choice between two | same |  |
| 13.6, 13.8 | `begin` | A block that always runs | same |  |
| 13.6, 13.8 | `endif endwhile endrepeat enddowhile endforeach` | Other names of `end` | same |  |
| 13.6, 13.8 | `label goto` | A jump | same |  |
| 13.6, 13.8 | `continue` | The next round | same |  |
| 13.6, 13.8 | `break` | Leaves a loop | same |  |
| 13.6, 13.8 | `$x $&v $?x` | Values in the text of a command | same |  |
| 13.6, 13.8 | `> file`, `>> file` | Output into a file | same |  |
| 13.6, 13.8 | Text in backquotes | Output of a program | left out | An error; it starts a program |

## Variables that change something

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 13.7 | `appendwrite` | `write` adds to a file | same |  |
| 13.7 | `csnumprec` | Digits of `$&` | same |  |
| 13.7 | `curplot curplotname curplottitle` | The current plot | same |  |
| 13.7 | `curplotdate` | Its date | same |  |
| 13.7 | `diff_abstol diff_reltol diff_vntol` | Limits of `diff` | same |  |
| 13.7 | `filetype` | Kind of raw file | same |  |
| 13.7 | `nfreqs fourgridsize polydegree nperiods` | How `fourier` works | same |  |
| 13.7 | `inputdir` | The folder of the netlist | same |  |
| 13.7 | `measureprec` | Digits of `meas` | same |  |
| 13.7 | `mtimeavgwindow` | The window of `mtimeavg` | same |  |
| 13.7 | `noclobber` | `>` and `>>` leave existing files alone | same |  |
| 13.7 | `noprintscale nobreak height width numdgt` | Shape of tables | same |  |
| 13.7 | `nosort` | Order of `display` | same |  |
| 13.7 | `oscompiled` | The system | same |  |
| 13.7 | `rawfile` | The usual name of a raw file | same |  |
| 13.7 | `rndseed` | Start of random numbers | same |  |
| 13.7 | `shellstatus` | How a program ended | different | It needs `--allow-shell`; Ohmic then gives the exit code itself, ngspice 256 times it |
| 13.7 | `sim_status` | Whether the last analysis failed | same |  |
| 13.7 | `sourcepath` | Folders for `source` | same |  |
| 13.7 | `specwindow` | Window of a spectrum | same |  |
| 13.7 | `specwindow=gaussian`, `specwindoworder` | A window with the shape of a normal distribution | better | A wave keeps its amplitude; ngspice is wrong by 0.7 % for the order 2 and by 4 % for 4, and by other factors in `spec` |
| 13.7 | `sqrnoise` | Squares of noise | same |  |
| 13.7 | `units` | Angles in degrees | same |  |
| 13.7 | `wr_singlescale wr_vecnames` | Shape of `wrdata` | same |  |
| 13.7 | `auto_bridge` | 0 takes the bridges between analog and digital parts away, so that such a node is an error | same |  |
| 13.7 | `digital_delay_type` | Whether gates swallow short pulses | same |  |
| 13.7 | `enable_noisy_r` | Noise of resistances that are expressions | same |  |
| 13.7 | `measoutfile` | A file for the results of `.meas` in the netlist | different | The file has only a line for each result |
| 13.7 | `modelcard` | Another name for `.model` | left out | A warning. A netlist with statements of other names would be readable for no other program |
| 13.7 | `no_auto_gnd` | `gnd` is no longer ground | left out | A warning. ngspice obeys it only in its file `.spiceinit`, before a netlist is read, and Ohmic takes other settings from there. Give the node another name |
| 13.7 | `nopadding` | Raw files without filling | missing | A warning |
| 13.7 | `noparse` | A netlist that is only read | missing | A warning |
| 13.7 | `nosavecurrents` | No currents of devices | missing | A warning |
| 13.7 | `nostepsizelimit` | Longer steps | missing | A warning |
| 13.7 | `nosubckt` | Subcircuits stay as they are | missing | A warning |
| 13.7 | `notrnoise` | No noise over time | same |  |
| 13.7 | `plainlet` | `let` without expressions | missing | A warning |
| 13.7 | `plainwrite` | `write` without expressions | missing | A warning |
| 13.7 | `rsdiode` | A resistance for all diodes | missing | A warning |
| 13.7 | `strict_errorhandling` | Ends at the first error | different | Always so: Ohmic runs no netlist with an error, and ends with the exit code 2 |
| 13.7 | `subend` | Another name for `.ends` | left out | A warning. A netlist with statements of other names would be readable for no other program |
| 13.7 | `subinvoke` | Another letter for `x` | left out | A warning. A netlist with statements of other names would be readable for no other program |
| 13.7 | `substart` | Another name for `.subckt` | left out | A warning. A netlist with statements of other names would be readable for no other program |
| 13.7 | `wr_onespace` | One space between numbers | better | As in the manual, between all columns; ngspice changes only the line with the names |
| 13.7 | `xtrtol` | `trtol` with code models | missing | A warning |

## Variables of the terminal and of drawings

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 13.7 | `altshow` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `askquit` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `brief` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `cpdebug` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `debug` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `device` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `echo` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `editor` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `gridsize gridstyle` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `hcopydev hcopydevtype hcopyfont hcopyfontsize hcopyscale hcopywidth hcopyheight hcopypscolor hcopypstxcolor` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `history histsubst` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `interactive batchmode sharedmode program` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `lprplot5 lprps` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `moremode` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `ngdebug nginfo noisyxspice` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `noasciiplotvalue nolegend nounits` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `noglob nonomatch` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `num_threads` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `osdi_enabled xspice_enabled` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `plainplot plotstyle pointchars polysteps` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `prompt` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `remote_shell rhost rprogram spicepath` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `renumber` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `silent_fileio` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `term` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `ticchar ticmarks ticlist` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `unixcom` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |
| 13.7 | `wfont wfont_size win_console x11lineararcs xbrushwidth xgridwidth xfont xfont_size` | How ngspice looks or talks | left out | It belongs to the terminal or the drawing windows of ngspice |

## Starting the program

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 12 | `-b`, `-o`, `-r` | A run without a terminal | different | `ohmic run` is that, and `--output` writes a file |
| 12 | `-a -c -D -h -i -n -p -q -s -t -v` | Other options | different | `ohmic --help` lists those of Ohmic; there is no pipe mode, but a server |
| 12 | `spinit .spiceinit` | Files read at the start | different | The `.spiceinit` beside the netlist, or that of `--spiceinit`: `ngbehavior`, `sourcepath`, and Verilog-A sources in place of `osdi`; a note names the rest. The one in the home folder is not read, so that a netlist means the same on every computer |
| 12 | `SPICE_LIB_DIR` and other variables of the environment | Where files are | left out | The same reason |
| 12 | `ngbehavior`: `ps lt hs ki a spe` | Compatibility modes | different | `.options dialect=pspice`, `ltspice`, `hspice` and `ngspice-hs`; netlists of KiCad are known by their first line. That of Spectre is missing |
| 12 | OpenMP, `num_threads` | Several cores | different | `--jobs` is the number of threads, for the points of a sweep and for the transistors of a large circuit |

## Windows, files and libraries

| Chapter | Item | What it does | Ohmic | Remark |
| --- | --- | --- | --- | --- |
| 14, 15, 16 | Windows of 14.1 to 14.4, SVG, PostScript and PNG | Drawings | different | The web page and `ohmic tui` draw |
| 14, 15, 16 | `ngSpice_...` functions of the shared library | ngspice in another program | different | The crates of Ohmic, the interface for C and C++, the Python package and the server have other functions |
| 14, 15, 16 | TCLspice | Commands for Tcl | left out | The Python package is in its place |
| 14, 15, 16 | Integration in KiCad, Xschem, Qucs-S and others | Drawings of circuits | different | Xschem can call Ohmic in its place, and schematics of KiCad and its exported netlists run, see the [guide](guide/schematics.md). KiCad itself calls the library of ngspice |
