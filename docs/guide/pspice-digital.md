# Digital devices of PSpice

In the PSpice [dialect](dialects.md) `U` elements are digital devices, and `N` and `O` join digital nodes with analog
ones. They run on the same event engine as the [digital parts](mixed-signal.md) of XSPICE. In the other dialects `U` and
`O` are lines.

```spice deck
A ring of three gates that a stimulus starts, a counter behind it, and a load
.options dialect=pspice DIGINITSTATE=0
USTART STIM(1,1) $G_DPWR $G_DGND  go  IO_CMOS  0s 0  20ns 1
UNAND NAND(2)  $G_DPWR $G_DGND  go ring a            T_GATE IO_CMOS
UBUF  BUFA(2)  $G_DPWR $G_DGND  a b  b ring          T_GATE IO_CMOS
UCNT  JKFF(1)  $G_DPWR $G_DGND  $D_HI $D_HI ring $D_HI $D_HI  half $D_NC  T_FF IO_CMOS
RLOAD half 0 1k
CLOAD half 0 50p
.model T_GATE  UGATE(TPLHTY=10n TPHLTY=8n)
.model T_FF    UEFF(TPCLKQLHTY=12n TPCLKQHLTY=15n)
.model IO_CMOS UIO(DRVH=100 DRVL=80 INLD=5p)
.tran 1n 400n
.print tran v(ring) v(half)
.end
```

## How a device is written

`Uname type(parameters) power ground inputs... outputs... timing-model io-model [MNTYMXDLY=n] [IO_LEVEL=n]`

| Type | Nodes | Timing model |
| --- | --- | --- |
| `BUF`, `INV` | in, out | `UGATE` |
| `AND(n)`, `NAND(n)`, `OR(n)`, `NOR(n)` | n inputs, out | `UGATE` |
| `XOR`, `NXOR` | two inputs, out | `UGATE` |
| `BUFA(g)`, `INVA(g)`, `XORA(g)`, `NXORA(g)`, `ANDA(n,g)`, `NANDA(n,g)`, `ORA(n,g)`, `NORA(n,g)` | the inputs of all g gates, gate by gate, then all outputs | `UGATE` |
| `AO(n,g)`, `AOI(n,g)`, `OA(n,g)`, `OAI(n,g)` | the inputs of g gates with n inputs each, then the output of the gate behind them | `UGATE` |
| `BUF3`, `INV3`, `AND3(n)`, ..., and their arrays `BUF3A(g)`, `AND3A(n,g)`, ... | as above, with one enable between the inputs and the outputs | `UTGATE` |
| `DFF(n)`, `JKFF(n)` | preset, clear, clock, then n times d, or j and k, then q, then inverted q | `UEFF` |
| `DFFDE(n)`, `JKFFDE(n)` | the same with the enables of the rising and the falling edge after the clock | `UEFF` |
| `DLTCH(n)`, `SRFF(n)` | preset, clear, gate, then n times d, or s and r, then q, then inverted q | `UGFF` |
| `PULLUP(n)`, `PULLDN(n)` | n outputs | none |
| `DLYLINE` | in, out | `UDLY` |
| `STIM(width, format)` | outputs | none; see [stimuli](#stimuli) |
| `LOGICEXP(n,m)` | n inputs, m outputs | `UGATE`; see [parts of a library](#parts-of-a-library) |
| `PINDLY(p,e,r)` | p inputs, e enables, r reference nodes, p outputs | none; see [delays](#delays-from-pin-to-pin) |
| `CONSTRAINT(n)` | n inputs | none; see [limits](#limits) |
| `ROM(a,n)` | enable, a address lines, n outputs | `UROM`; see [memories](#memories-and-logic-arrays) |
| `RAM(a,n)` | read enable, write enable, a address lines, n data to write, n outputs | `URAM` or `URWM` |
| `PLAND(n,m)`, `PLNAND`, `PLOR`, `PLNOR`, `PLXOR`, `PLNXOR`, and the same with a `C` at the end | n inputs, m outputs | `UPLD` |
| `ADC(n)` | analog input, reference and ground, then convert, status, over-range, n outputs | `UADC`; see [converters](#converters) |
| `DAC(n)` | analog output, reference and ground, then n inputs | `UDAC` |
| `NBTG`, `PBTG` | gate, two ends of the channel | `UBTG`; see [transfer gates](#transfer-gates) |
| `FSTIM(n)` | n outputs | none; see [stimuli](#a-stimulus-from-a-file) |

Preset and clear are active when they are 0. A `DFF` takes its data when the clock rises, a `JKFF` when it falls.
When preset and clear are both active, or s and r of an open latch, both outputs are 1, and unknown once both let go.

`$D_HI`, `$D_LO` and `$D_X` are nodes with the level 1, 0 and unknown, and `$D_NC` is no connection. They mean the
same in every subcircuit, as does every name that begins with `$G_`. An `OPTIONAL:` port of a `.subckt` takes the node
after its `=` when an instance leaves it out.

In a group of address lines, data or bits the first node is the highest bit.

## Stimuli

`Uname STIM(width, format) power ground nodes... io-model [TIMESTEP=t] [IO_LEVEL=n] commands...`

```spice deck
A clock, a bus that counts, and a pulse
.options dialect=pspice
U1 STIM(1,1) $G_DPWR $G_DGND  clk  IO  0s 0  REPEAT FOREVER  +4ns 1  +6ns 0  ENDREPEAT
U2 STIM(8,44) $G_DPWR $G_DGND  d7 d6 d5 d4 d3 d2 d1 d0  IO  TIMESTEP=10ns
+ 0c 0F
+ LABEL=next
+ 1c INCR BY 01
+ 2c GOTO next UNTIL GE 1A
+ +5c XX
U3 STIM(2,11) $G_DPWR $G_DGND  bus reset  IO  0s Z0  15ns Z1  40ns 01  60ns Z1
.model IO UIO()
.tran 1n 300n
.end
```

The format has a digit for each column of a value: 1 for a binary, 3 for an octal and 4 for a hexadecimal digit. The
first node is the highest bit. In place of a digit `X` is unknown, `R` rising, `F` falling (not in a hexadecimal
column) and `Z` off, for all bits of the column.

| Command | Meaning |
| --- | --- |
| `time value` | Sets the nodes |
| `time INCR BY value`, `time DECR BY value` | Adds or subtracts, and starts again at the end of the range. An unknown bit makes all of them unknown |
| `LABEL=name` | Names the next command |
| `time GOTO name n TIMES` | Goes back n times, or forever with -1. The command after the label then runs at once |
| `time GOTO name UNTIL GT value` | Goes back until the nodes compare with the value: `GT`, `GE`, `LT` or `LE`. Unknown nodes do not end the loop |
| `REPEAT n TIMES` ... `ENDREPEAT` | Runs the commands n times, or forever with `FOREVER` or -1 |

A time is in seconds, or in cycles of `TIMESTEP` with a `C` at its end. With a `+` it counts from the command before,
and otherwise from the start. Within a `REPEAT` it counts from the start of that round, and in a loop with `GOTO` it
becomes the distance from the command before it. A time that has passed when its loop ends, and a loop that takes less
than 1 ps, are errors. Before the first command the nodes are unknown.

Commands from a `FILE=` and a `STIMULUS=` from `.STIMULUS` are errors.

### A stimulus from a file

`Uname FSTIM(n) power ground nodes... io-model FILE="name" [IO_LEVEL=n] [SIGNAMES= names...]`

The file has a list of signals, an empty line, and then a line for each time:

```text
* Comments begin with * or ;
TIMESCALE=10ns
Clock, Reset
HEX(A3 A2 A1 A0) OCT(B2 B1 B0)

0    00 F 7
1    10 4 X      ; at 10 ns
+ 3  1Z 4 0      ; at 40 ns
```

- Names stand apart by commas or spaces. `OCT` with three names and `HEX` with four make one digit of them, and every
  other signal has a digit of its own. Digits and letters are those of `STIM`. Blanks between them have no meaning.
- `TIMESCALE`, on a line of its own, multiplies all times. A time with a `+` counts from the line above. A time before
  that of the line above is an error.
- `SIGNAMES` comes last and gives the signals of the first nodes. Every node after them takes the signal with its own
  name. Upper and lower case are the same.
- Several devices can play one file. Every line counts as an element of the netlist, and more with over 64 nodes. It is found from the folder of the main netlist, as all files of digital devices
  are.

## Memories and logic arrays

```spice deck
A table of squares, a memory and a decoder
.options dialect=pspice
UROM ROM(3,6) $G_DPWR $G_DGND  $D_HI  a2 a1 a0  q5 q4 q3 q2 q1 q0  ROMT IO
+ DATA=O$ 00 01 04 11   ; the squares of 0 to 3
+         20 31 44 61 $ ; and of 4 to 7
URAM RAM(1,2) $G_DPWR $G_DGND  $D_HI write  a0  a2 a1  r1 r0  RAMT IO
UDEC PLANDC(2,3) $G_DPWR $G_DGND  a1 a0  y0 y1 y2  PLDT IO
+ DATA=B$
*    a1 a0
+    01 01               ; y0 when both are 0
+    01 10               ; y1 when a1 is 0 and a0 is 1
+    10 00 $             ; y2 when a1 is 1
USTIM STIM(4,1111) $G_DPWR $G_DGND  a2 a1 a0 write  IO
+ 0ns 0000  100ns 1100  120ns 1101  180ns 1100  300ns 1010
.model ROMT UROM(TPADHTY=40n TPADLTY=40n)
.model RAMT URAM(TPADHTY=30n TPADLTY=30n TSUDEWTY=10n TWEWHTY=50n)
.model PLDT UPLD(TPLHTY=10n TPHLTY=10n)
.model IO UIO()
.tran 1n 400n
.end
```

**A memory** drives its outputs while the enable is 1 and leaves them alone while it is 0. A `RAM` takes the data when
the write enable falls, and new data appear at the outputs then. What it holds at the start is unknown without `DATA` or
`FILE`.

- An unknown address line leaves the words that it could mean: a bit is known if it is the same in all of them. With
  more than 8 unknown lines every bit is unknown.
- A write that is not certain, since the write enable or an address line is unknown, leaves each bit known only if the
  old and the new one are the same in every word that may be meant. With more than 8 unknown address lines the whole
  memory is unknown.
- `TSUAEW` and `TSUDEW` are the setup times of address and data before the write enable rises, `THAEW` and `THDEW` the
  hold times after it falls, and `TWEWH` and `TWEWL` the shortest pulses. Violations are warnings, as for the
  [limits](#limits) of a `CONSTRAINT`; the write happens nevertheless. When the address or the data have such a time, a
  change of them while the write enable is high is a violation, too.

**A logic array** has a gate of the same kind for each output, and its contents say which inputs the gate has. With a
`C` at the end of the type there is the complement of each input after the input itself. An `AND` and an `OR` without
inputs are 1 and 0.

`DATA=` has `B$`, `O$` or `X$` for binary, octal or hexadecimal digits, then the digits with blanks and new lines as
they fit, and a `$` at the end. They are one row of bits: for a memory the word at address 0 from its first output on,
then the next word; for a logic array the connections of the first output, where 1 connects, then those of the next one.
An octal digit is always three bits, also where a word has another width. Bits of the last digit that are too many must
be 0. If digits are missing, a warning says so, and the rest is unknown in a memory and not connected in an array.

`FILE="name"` reads a file in place of `DATA`.

- For a memory it is an Intel hex file with a byte for each address, and the memory has 8 outputs. PSpice does not say
  how bytes become words of another width, so that is an error. Addresses without data are unknown, and data beyond the
  last address or a wrong check sum are errors.
- For a logic array it is a JEDEC file. The fuse of an input is at `OFFSET` (0), or `COMPOFFSET` (1) for its complement,
  plus `INSCALE` (1, or 2 with complements) for each input and `OUTSCALE` (the number of columns) for each output before
  it. These are parameters of the timing model. A fuse that is 0 connects, as the standard JESD3 has it, which is the
  opposite of `DATA`; PSpice does not say how it reads them. A wrong check sum of the fuses is a warning.

A memory or an array has up to 2^24 bits, and all of them together, with those of `d_ram`, up to 2^26.

## Converters

```spice deck
A sine to three bits and back
.options dialect=pspice
VIN  in  0 SIN(2.5 2.4 1meg)
VREF ref 0 5
UADC ADC(3) $G_DPWR $G_DGND  in ref 0  conv status over b2 b1 b0  TADC IO
UDAC DAC(3) $G_DPWR $G_DGND  out ref 0  b2 b1 b0  TDAC IO
UCLK STIM(1,1) $G_DPWR $G_DGND  conv  IO  0s 0  REPEAT FOREVER  +20ns 1  +30ns 0  ENDREPEAT
.model TADC UADC(TPSDTY=10n TPDSTY=5n)
.model TDAC UDAC(TSWTY=3n)
.model IO UIO()
.tran 1n 2u
.end
```

**`ADC`.** A conversion begins when convert rises. After `TPCS` the status rises, and the data and the over-range output
become unknown. They are valid `TPSD` later, and the status falls after `TPDS` more. If `TPSD` is zero, the data go from
the old to the new value at once.

- The result is the integer nearest to V(input)/V(reference) times 2^n. Below 0 all bits are 0 and above 2^n - 1 all are
  1, and the over-range output is 1 in both cases.
- The converter samples from the start of the edge, `R` included, until the status rises. If the input or the reference
  move so far in this time that there are several results, the highest bit that differs among them and all bits below it
  are unknown, with a warning. So are all of them if the reference may be zero.
- A rising edge during a conversion has no effect, with a warning. PSpice does not say what happens then.
- Before the first conversion, and so in `.op` and `.dc`, the data are unknown.

**`DAC`.** The output is a voltage source of V(reference) times the number over 2^n. After each change it moves in a
straight line and reaches the new value after `TSW`, 10 ns unless it is given. An unknown bit counts half.

Both have a resistor of 1/`GMIN` from the reference to the ground, and an `ADC` one from its input as well, unless `GMIN`
is 0. A converter has up to 32 bits.

## Transfer gates

`NBTG` joins the two ends of its channel while its gate is 1, and `PBTG` while it is 0. A level passes in both
directions and through any number of gates, with the strength of its output, but no more than `DRVH` or `DRVL` of the
I/O model of the gate allow. At every node the strongest level wins as [below](#levels-and-strengths), and only the
winner goes on. An unknown gate makes a node unknown unless its level is the same in both cases. The gates have no
delay. A node that nothing drives is unknown at once: the charge that PSpice keeps there is not simulated, and a warning
says so if the I/O models ask for it.

When one end of the channel is on an analog node, the gate becomes an analog switch, and so do all others that its
channel leads to. The subcircuit `DTOAn` of its I/O model takes its place, with the nodes gate, first end, second end,
power and ground and the parameters `DRVL`, `DRVH`, `INLD` and `OUTLD`. Without one Ohmic has the elements of the
example in the reference guide: a `vswitch` of (`DRVL` + `DRVH`)/2 when closed and 1 MΩ when open, which begins to close
at 0.9 V and is closed at 1.2 V between gate and ground, or power and gate for a `PBTG`, and capacitors of 0.1 pF beside
`OUTLD` and `INLD`.

## Parts of a library

Digital libraries describe most parts with three devices: `LOGICEXP` computes the levels, `PINDLY` delays them on their
way to the pins, and `CONSTRAINT` checks the inputs. Each has its text in sections after the I/O model. The text goes over
as many lines with `+` as it needs, with empty lines and comments between them.

```spice deck
A two-bit counter with a clear and an enable
.options dialect=pspice
.subckt COUNT2 clk_i clr_i en_i qa_o qb_o
+ optional: DPWR=$G_DPWR DGND=$G_DGND  params: MNTYMXDLY=0 IO_LEVEL=0
Ulogic LOGICEXP(5,5) DPWR DGND
+ clk_i clr_i en_i qa qb
+ clk clr en da db
+ NODELAY IO IO_LEVEL={IO_LEVEL}
+ LOGIC:
+   clk = { clk_i }  clr = { clr_i }  en = { en_i }   ; one load for each pin
+   da = { qa ^ en }
+   db = { qb ^ (qa & en) }
Uflops DFF(2) DPWR DGND  $D_HI clr clk  da db  qa qb  $D_NC $D_NC  NOTIME IO
Udelay PINDLY(2,0,2) DPWR DGND
+ qa qb  clk clr  qa_o qb_o
+ IO MNTYMXDLY={MNTYMXDLY} IO_LEVEL={IO_LEVEL}
+ BOOLEAN:
+   count = { CHANGED_LH(clk, 0) }
+ PINDLY:
+   qa_o qb_o = {
+     CASE(
+       count & TRN_LH, DELAY(-1, 13ns, 24ns),
+       count & TRN_HL, DELAY(-1, 18ns, 27ns),
+       DELAY(-1, 20ns, 28ns)
+     )
+   }
Ulimits CONSTRAINT(3) DPWR DGND  clk clr en  IO
+ WIDTH:
+   NODE = clr
+   MIN_LO = 20ns
+ SETUP_HOLD:
+   DATA(1) = en
+   CLOCK LH = clk
+   SETUPTIME = 20ns
+   WHEN = { clr != '0 }
.ends
Uclk STIM(1,1) $G_DPWR $G_DGND  clk  IO  0s 0  REPEAT FOREVER  +50ns 1  +50ns 0  ENDREPEAT
Uset STIM(2,11) $G_DPWR $G_DGND  clr en  IO  0s 01  30ns 11  340ns 10  500ns 11
X1 clk clr en a b COUNT2
.model NODELAY UGATE()
.model NOTIME UEFF()
.model IO UIO()
.tran 1n 900n
.print tran v(clk) v(a) v(b)
.end
```

The enable changes 10 ns before a rising edge, so the run warns:

```text output
warning: tran: `x1.ulimits` at 350 ns: `x1.en` was stable for 10 ns before `x1.clk` rose, but the setup time is 20 ns
```

### Logic expressions

`LOGIC:` is a list of `name = { expression }`. The operators are `~`, `&`, `^` and `|`, the strongest first, with
parentheses. The name is an output, or a variable for the expressions after it. In an expression a name is what was
assigned to it before, or else an input, or else one of the constants `0`, `1`, `X`, `R` and `F`, which can also be written
`'0`. Every output needs an expression, and only one, unless its node is `$D_NC`. All outputs have the delays of the timing model.

An output that is read before it is assigned is no variable. To feed it back, connect its node to an input as well.

### Delays from pin to pin

A `PINDLY` passes each input to the output at the same place. The sections come in any order, as often as needed:

| Section | Contents |
| --- | --- |
| `BOOLEAN:` | `name = { condition }`, variables for the conditions after it |
| `PINDLY:` | `outputs = { delay }` |
| `TRISTATE:` | `ENABLE HI = node` or `ENABLE LO = node`, then as in `PINDLY:`. Without the enable these outputs are off |
| `SETUP_HOLD:`, `WIDTH:`, `FREQ:`, `GENERAL:` | [Limits](#limits) |

A delay is `DELAY(minimum, typical, maximum)`, with -1 for one that is not known, or a list `CASE(condition, delay,
condition, delay, ..., delay)`. When a level changes, the first condition that holds decides, and the last delay is
for all other changes. Conditions have the operators above, `==` and `!=`, and these terms:

| Term | Holds when |
| --- | --- |
| `node == 'level` | The node has exactly this level: `'0`, `'1`, `'X`, `'R` or `'F`. Another node can stand there, too |
| `CHANGED(node, time)` | The node changed at most so long ago. With 0 it changes now |
| `CHANGED_LH(node, time)`, `CHANGED_HL(node, time)` | The same for a rising and a falling edge |
| `TRN_LH`, `TRN_HL`, `TRN_LZ`, `TRN_HZ`, `TRN_ZL`, `TRN_ZH` | The output changes like this. `$` stands for any level, as in `TRN_$H`; an unknown level fits only `$` |
| `TRUE`, `FALSE` | Always, never |

"Now" is the last 0.1 ns, the usual step of PSpice, since gates without a delay take 1 ps each here. The names in conditions
are inputs, enables and reference nodes of the device; a variable cannot have the name of a node. Pulses that are
shorter than their delay disappear, as with [gates](#delays).

`TRN_` compares the new state with the one that the output had or was already on its way to. When data change while a
tristate output is still switching on, that is `TRN_LH` or `TRN_HL`, where a tristate gate takes its delay from off.

### Limits

A `CONSTRAINT` has these sections, and `BOOLEAN:` for variables. Each violation is a warning with its time, and changes no
level.

| Section | Values |
| --- | --- |
| `SETUP_HOLD:` | `CLOCK LH = node` or `CLOCK HL = node`, `DATA(n) = nodes`, and at least one of `SETUPTIME`, `HOLDTIME` and `RELEASETIME`. With `_LO` or `_HI` at its end a time is for data of that level, and with `_LH` or `_HL` a release time is for that edge |
| `WIDTH:` | `NODE = node`, `MIN_LO` and `MIN_HI` |
| `FREQ:` | `NODE = node`, `MINFREQ` and `MAXFREQ`, checked at each period |
| `GENERAL:` | `WHEN = { condition }` and `MESSAGE = "text"`. The condition itself is the violation, tested whenever the level of an input changes |

- All of them can have `WHEN = { condition }`, so that the limit counts only if the condition holds, `MESSAGE = "text"`
  for the end of the message, and `ERRORLIMIT = n`, a whole number. After n violations a limit is silent. Without it
  `.options DIGERRDEFAULT` counts, 20 if it is not set. 0 means no such limit. An analysis reports 1000 violations at most.
- The hold time of data is about their level before the change, and only the first change after the edge counts. It ends
  with the other edge of the clock.
- Data that change together with the clock violate a hold time if there is a setup time as well. Without a setup time
  they count as new data.
- Times that are short by less than 0.05 ns are no violation.

Errors that name what is wrong: text expressions as a `MESSAGE`, a node as a condition without a comparison, `TRN_LH` and
the like in a limit, and `AFFECTS` in a `CONSTRAINT`.

## Digital and analog nodes together

A node is analog when anything but a `U` is connected to it, ground and the controlling nodes of `E`, `G` and `S`
included. A voltage in an expression is no connection, so `V(q)` of a digital node is an error there. Each pin of a `U`
on such a node moves to a digital node of its own, as in PSpice, and an interface joins the two. The analog node keeps
its name. The digital ones are called `out$dtoa` for an output on `out`, `in$atod` for an input on `in`, then `in$atod2`
and so on, and `v(out$dtoa)` is the signal before the interface.

The I/O model names the subcircuit of the interface: `ATOD1` to `ATOD4` and `DTOA1` to `DTOA4`. `IO_LEVEL` selects the
number; with 0 or without it, `.options DIGIOLVL` does, and otherwise it is 1. The subcircuits have the nodes and take
the parameters of PSpice:

| Interface | Nodes in order | Parameters, if the subcircuit has them |
| --- | --- | --- |
| `ATODn` | analog, digital, power, ground | `CAPACITANCE` (`INLD`) |
| `DTOAn` | digital, analog, power, ground | `DRVL`, `DRVH`, `CAPACITANCE` (`OUTLD`) |
| `DIGPOWER` | ground | none. It drives the supply nodes, and exists once |

The delays of an output with such a subcircuit are shorter by `TSWLHn` and `TSWHLn`, but not below zero.

The parts of a library name models that come with PSpice in another file. When the netlist lacks one whose name begins with
`IO_` or `D0_`, a warning says so. The first is then like an empty `UIO` model, and the second has no delays, as in PSpice.

**Without these subcircuits** in the netlist Ohmic has simple ones of its own. If the I/O model names one that does not
exist, a warning says so.

- An input is 1 above half of the supply of its device and 0 below, with the capacitance `INLD`. If the outputs on its
  node have no known level together, the input is unknown until the voltage leaves the middle third of the supply.
- An output is a resistor to each supply node: `DRVL` to ground for 0, `DRVH` to power for 1, twice the smaller of the two
  to both for an unknown level, and `DRVZ` to the middle when it is off, with the capacitance `OUTLD`. It switches in
  0.1 ns.
- These resistors have no noise. In a subcircuit with a multiplier `m`, that many interfaces are in parallel.
- `$G_DPWR` and `$G_DGND` are at 5 V and 0 V, through the sources `v$g_dpwr` and `v$g_dgnd`, unless voltage sources
  of the netlist tie them to ground. A pull-up resistor to `$G_DPWR` is a load. Any other supply node needs a voltage from the netlist.

The elements inside interfaces are `N` and `O`. An `N` without `DGTLNET=` can also be a device of a
[model in Verilog-A](verilog-a.md).

- `Nname node low high model DGTLNET=digital-node io-model [IS=state]` drives an analog node through two resistors. Its
  model, of type `DINPUT`, has for each state `SnNAME` (`0`, `1`, `X`, `R`, `F` or `Z`, with n from 0 to 19), the
  resistances `SnRLO` and `SnRHI` to the low and the high node, and the time `SnTSW` in which they are reached, on a
  logarithmic scale. `CLO` and `CHI` are capacitors beside them. `IS` is the state until the digital node first changes.
- `Oname node reference model DGTLNET=digital-node io-model` reads a voltage. Its model, of type `DOUTPUT`, has the
  range `SnVLO` to `SnVHI` of each state. A state stays while the voltage is in its range; then the next one in the
  list whose range fits follows, so that overlapping ranges give hysteresis. `SXNAME` is the state outside of all
  ranges; without it the nearest one counts. `RLOAD` and `CLOAD` load the node.

## Levels and strengths

A level is 0, 1 or unknown. An unknown input makes an output unknown only if the output depends on it. Two kinds of
unknown levels, `R` and `F`, change once from 0 to 1 or back at some time while they last, as the interfaces of PSpice
say it of slow voltages. Gates pass them on, and for a flip-flop such a clock is one edge. In results a
node is `v(name)` with the value 0, 1, or 0.5 when it is unknown or off. Flip-flops and latches start unknown, so
that a counter needs a clear pulse or `.options DIGINITSTATE=0`, or 1.

The strength of an output is one of 64, on a logarithmic scale from `DIGDRVZ` (20 kΩ), which counts as off, to
`DIGDRVF` (2 Ω). `DRVH` and `DRVL` of the I/O model give its resistance. On a shared node the strongest output wins if
those that disagree are weaker by at least `DIGOVRDRV` (3); otherwise the node is unknown.

## Delays

| Model | Delays, each with `MN`, `TY` or `MX` at its end |
| --- | --- |
| `UGATE` | `TPLH`, `TPHL` |
| `UTGATE` | these, `TPHZ`, `TPLZ`, `TPZH`, `TPZL` |
| `UEFF` | `TPCLKQLH`, `TPCLKQHL`, `TPPCQLH`, `TPPCQHL` |
| `UGFF` | `TPGQLH`, `TPGQHL`, `TPDQLH`, `TPDQHL`, `TPPCQLH`, `TPPCQHL` |
| `UDLY` | `DLY` |
| `UROM`, `URAM` | `TPADH`, `TPADL` after the address, `TPEDH`, `TPEDL`, `TPEDHZ`, `TPEDLZ` after the enable of a `ROM`, `TPERDH`, `TPERDL`, `TPERDHZ`, `TPERDLZ` after the read enable of a `RAM` |
| `UPLD` | `TPLH`, `TPHL` |
| `UADC`, `UDAC` | `TPCS`, `TPSD`, `TPDS`; `TSW` |

- `MNTYMXDLY`, or `.options DIGMNTYMX` for devices with 0 or without it, selects 1 the minimum, 2 the typical (the
  default) or 3 the maximum. The worst case of all delays, 4, is an error.
- A missing minimum is `DIGMNTYSCALE` (0.4) times the typical delay, and a missing maximum `DIGTYMXSCALE` (1.6) times. A
  missing typical delay is the mean of the two, or follows from the one that is given. Without any the delay is zero.
- The setup times, hold times and widths of a `RAM` are filled in otherwise: a missing minimum is zero, a missing
  maximum is the typical value or else the minimum, and a missing typical value is the mean of the two.
- The output of a `RAM` that changes because of a write has the delays after the address.
- The capacitances `INLD` of all inputs and `OUTLD` of all outputs on a node, times the resistance of the output and
  ln 2, are added to every delay that is not zero.
- A pulse shorter than the delay disappears. If it is at least `TPWRT` of the I/O model long, the output becomes unknown
  instead, also when the end of the pulse arrives before its start. `DLYLINE` passes every pulse.
- A level that is not known on the way from one level to another, such as `R` between 0 and 1, is no pulse. It passes
  through however short it is.
- Towards an unknown level the shortest possible delay counts, and away from one the longest.

## Results

A digital node is a column like a voltage, `v(q)`, with 0, 1 and 0.5 for an unknown level or a node that nothing drives.
The table has a row before and after each change. `D(q)` in `.PRINT`, `.PLOT` and `.SAVE` is the same column, and
`.PRINT/DGTLCHG` the same as `.PRINT`. In measurements write `v(q)`. The page shows digital signals below each other.

A supply such as `$G_DPWR` that only digital parts name is not a node of the circuit. In a timing model -1 means that a
delay is not known, as if it were left out.

## Differences from PSpice

| Subject | PSpice | Ohmic |
| --- | --- | --- |
| Smallest step of time | 1/`DIGFREQ`, usually 0.1 ns | None. `DIGFREQ` has no effect |
| Zero delay | No time passes | 1 ps, as for the XSPICE models |
| Setup, hold and pulse widths of the timing models | Reported when they are violated | Only those of a `RAM`. A model of a flip-flop or latch that gives any leaves a warning |
| Ambiguity between the minimum and maximum delays | With `MNTYMXDLY=4` | An error |
| Report of a violated limit | At the end of the clock cycle | At once |
| `AFFECTS` of a limit | A hazard follows the outputs and is reported where it is stored | Not followed, whether or not `AFFECTS` is given. `AFFECTS` and `AFFECTS_ALL` leave a warning |
| `DIGERRLIMIT` | Ends the run after so many violations | No effect, with a warning |
| `TEXT:` of a `.subckt`, and names of files between vertical bars | Names of files | An error |
| Files for memories without 8 outputs | Read | An error, see [memories](#memories-and-logic-arrays) |
| Nodes that keep their charge when all outputs are off (`TSTOREMN`) | The level fades | Unknown at once, with a warning |
| Interfaces when the netlist lacks the libraries | An error | Simple ones, see above |
| A state that the model of an `N` lacks | The simulation stops | `X` stands for `R`, `F` and `Z`, with a warning. 0, 1 and `X` must exist |
| `N` and `O` that read or write files | Yes | An error |
| Crossing found by an `O` | To `TIMESTEP` (1 ns) | To a thousandth of that |

## Differences from ngspice

With `set ngbehavior=psa`, ngspice 47 turns `U` devices inside a subcircuit into its own gates. A clocked circuit of
gates, tristate gates, a `DFF`, a `JKFF` and a `DLTCH` with 600 random changes of its inputs gave the same levels in both
programs, and the same times when both delays of a device are equal and the 1 ns of the first row is allowed for.
So did an adder, a tristate buffer, a decoder and a counter made of `LOGICEXP`, `PINDLY` and a `DFF`, within the 0.1 ns that
were compared, as long as all rules of an output have the same delay.

| Subject | ngspice 47 | Ohmic |
| --- | --- | --- |
| Delays of flip-flops and latches | One, the mean of those to 1 and to 0, and 1 ns more | Each its own |
| Delays of tristate gates | One for all changes | Six |
| Start of flip-flops | 0 | Unknown, unless `DIGINITSTATE` says 0 or 1 |
| `SRFF` with both inputs high | Both outputs unknown | Both high, and unknown once the gate closes, as in the reference guide |
| A clock that goes from 0 through unknown to 1 | An edge | The flip-flop becomes unknown if the edge would change it. `R` instead of unknown is an edge |
| `STIM` | Not known | Yes |
| Memories, logic arrays, converters, transfer gates, `FSTIM` | An error, which also ends the translation of all other `U` in the subcircuit | Yes |
| Delays of `PINDLY` | One for each output, made from all rules and used for every change | The rule that fits each change |
| `$G_DPWR` as the supply of a `LOGICEXP` or `PINDLY` | An error. A port with another name works | Yes |
| `'1` in a logic expression | An error, and `1` is a node | Constants |
| `CONSTRAINT` and the limits in a `PINDLY` | Ignored | Checked |
| Pins on analog nodes | Its own automatic bridges, 3.3 V without a resistance unless told otherwise | The interfaces of the I/O model, 5 V with its resistances |

The rules come from the PSpice Reference Guide, second online edition, and the PSpice User's Guide, second edition, both
of 31 May 2000. PSpice itself was not run, so only comparisons with ngspice check them against another program: the one
above, and for logic arrays, `ADC` and `DAC` circuits of gates, bridges and sources that do the same. `ROM`, `RAM`, `FSTIM` and
the transfer gates were not compared with any other program.
