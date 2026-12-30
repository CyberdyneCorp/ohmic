# Dialects

Every simulator speaks SPICE, and each has an accent. After this lesson you can run a netlist that was written for
another program, and take apart one that you have never seen.

## An export from LTspice

Somebody sends you this:

![A 5 V, 1 kHz source, a 4.7 kΩ resistor from in to out, and a 10 nF capacitor and a Zener diode of 4.7 V from out to ground.](../zener.svg)

```spice deck
A limiter drawn in LTspice
V1 in  0   SINE(0 5 1k)
R1 in  out 4k7
C1 out 0   10n Rser=2
D1 0   out DZ
.model DZ D(Ron=1 Roff=1Meg Vfwd=0.6 Vrev=4.7)
.tran 2m
.end
```

```text output
error[E0202]: `4k7` is neither a number nor a parameter
  = help: write `4.7k`; a letter cannot stand for the decimal point
error[E0603]: an element of type `c` has no parameter `rser`
error[E0703]: expected `.tran step stop [start [max_step]] [uic]`
```

Nothing is wrong with it. Ohmic reads the language of ngspice unless you say otherwise, and in LTspice `4k7` is a
number, a capacitor can have a resistance of its own, and one time is enough for `.tran`. Tell Ohmic which **dialect**
it is:

```spice deck
A limiter drawn in LTspice, with its dialect
.options dialect=ltspice
V1 in  0   SINE(0 5 1k)
R1 in  out 4k7
C1 out 0   10n Rser=2
D1 0   out DZ
.model DZ D(Ron=1 Roff=1Meg Vfwd=0.6 Vrev=4.7)
.tran 2m
.meas tran top    max v(out)
.meas tran bottom min v(out)
.end
```

<!-- slide: C1 out 0 [1n to 100n] Rser=2 -->

Now it runs. The diode keeps the output between −0.60 V<!-- = bottom --> and 4.70 V<!-- = top -->, as its model says.

LTspice and others store drawings in files of their own, such as `.asc`. Ohmic does not read those. Export the netlist
from the program first.

## Where they differ

The dialects are `ngspice`, `hspice`, `pspice` and `ltspice`. These are the differences that you meet first:

| | ngspice | HSPICE | PSpice | LTspice |
| --- | --- | --- | --- | --- |
| Comment behind a line | `;` or `$` | `$` or `;` | `;` | `;` |
| Long line | `+` in the next | `+`, or `\` at the end | `+` | `+` |
| Expression | `{2*r}` or `'2*r'` | `'2*r'` | `{2*r}` | `{2*r}` |
| Source that calculates | `B1 a 0 v={...}` | `E1 a 0 vol='...'` | `E1 a 0 VALUE={...}` | `B1 a 0 V=...` |
| `^` | power | power | exclusive "or" | exclusive "or" |
| `4k7` | 4k, without a message | – | – | 4.7k |
| Parameters of a block | `x1 a b block r=1k` | the same | `X1 a b block PARAMS: r=1k` | the same as ngspice |
| Several values | `.control` with a loop | `.tran ... sweep r 1k 5k 1k` | `.step param r 1k 5k 1k` | `.step param r 1k 5k 1k` |

Ohmic reads most of these words in every dialect. It refuses `4k7` in all
but the last one, so that nobody gets 4k by accident. The dialect decides where one sign has *two meanings*. So choose the
right one even when there is no error. The [guide](../../guide/dialects.md) has tables of what works, and what does
not.

Netlists of ngspice often contain a program between `.control` and `.endc`, which runs the analyses in place of the
lines with a dot. If you find no `.tran` in a netlist, look there. The lesson about [scripts](../scripts.md) explains
it.

## How to read an unknown netlist

A long netlist is not read from top to bottom. Ask in this order:

1. **Which program is it for?** The words in the table above tell, and often the first lines.
2. **What is computed?** Read `.tran`, `.ac` and `.meas` first. They tell the purpose.
3. **Where does it get its power, and what goes in?** Look for lines with `V` and `I`.
4. **Which blocks are there?** Read only the `.subckt` lines and their comments, not what is inside.
5. **How are they connected?** Follow the signal from the source through the lines with `X`, `Q` and `M`. Draw it.
6. **What feeds back?** Look for an output that is also an input. This is where circuits become interesting.

## One taken apart

This is a file and a netlist as you may find them in a project:

```spice file=parts.lib
* Parts for small power supplies
.model pass  npn(is=50f bf=100 vaf=60 rc=50m re=20m cje=300p cjc=150p tf=10n)
.model ref51 d(is=1n n=1.5 rs=5 bv=5.1 ibv=5m)

* An error amplifier. Its output stays between ground and the supply.
.subckt erroramp plus minus out supply gain=1k pole=10
.param r1=100k
G1 0 x plus minus {gain/r1}
R1 x 0 {r1}
C1 x 0 {1/(6.2832*pole*r1)}
B1 y 0 v={min(max(v(x), 0), v(supply))}
R2 y out 100
.ends
```

```spice deck
Supply 8.2 V for the sensor board      rev 3
* the load jumps from 80 mA to 0.4 A and back
.include "parts.lib"
.param vout=8.2 vref=5.1 rlow=5.1k
+      rhigh={rlow*(vout/vref - 1)}
.param heavy=1
.global vcc

.subckt sense in out ref top=1k low=1k
RT in  fb {top}
RL fb  0  {low}
XA ref fb out vcc erroramp gain=5k
.ends

VIN vcc 0 12
RZ  vcc z 1.2k
DZ  0   z ref51
XS  out b z sense top={rhigh} low={rlow}
Q1  vcc b out pass 2
CO  out 0 1u
RO  out 0 100
.if (heavy == 1)
IL  out 0 pulse(0 0.32 1m 1u 1u 1m 4m)
.endif

.options reltol=1e-4
.op
.tran 2u 4m 0 2u
.meas tran before find v(out) at=0.9m
.meas tran dip    min  v(out) from=0.9m to=2m
.meas tran after  find v(out) at=1.9m
.print tran v(out) v(b)
.end
```

<!-- slide: CO out 0 [1u to 100u] -->

**1. The program.** Expressions in braces, `.global`, and a `B` source with `v=`: nothing here belongs to one of the
others alone. The language of ngspice fits, and ngspice itself finds the same voltages.

**2. The purpose.** `.tran` ends at 4 ms. The three `.meas` lines look at `out` *before* an event at 1 ms, at the
lowest point, and *after* it.

**3. Power and signals.** `VIN` gives 12 V. `IL` draws a current out of `out`, 0.32 A more for 1 ms. So this is a
**voltage regulator**, and the question is how well it holds its voltage. `RO` is the other part of the load: 8.2 V /
100 Ω is 80 mA, just as the comment says.

**4. The blocks.** `erroramp` amplifies a difference. `sense` has two resistors in series from `in` to ground, a
divider, and an amplifier which compares its middle, `fb`, with `ref`. In `erroramp`, `B1` keeps the output between 0 and
the supply: `max` sets the lower limit, and `min` the upper one.

**5. The way.**

- `RZ` and `DZ` make a reference. The diode stands with its cathode at `z`, so it works backwards, as a Zener diode:
  `bv=5.1` in its model.
- `XS out b z sense`: compared with `.subckt sense in out ref`, the output of the supply goes *in*, and the base `b`
  of the transistor is what comes *out*.
- `Q1 vcc b out pass 2`: collector at the input, emitter at the output, with twice the area. The whole current of the
  load flows through it.

**6. The loop.** `out` → divider → amplifier → `b` → `Q1` → `out`. If `out` falls, `fb` falls. It is the *minus*
input, so `b` rises, and with it `out`. The feedback is negative, as it must be.

What remains are the names. `rhigh` = 5.1k · (8.2 / 5.1 − 1) = 3.1 kΩ. The amplifier gets `gain=5k` from `sense` and
`pole=10` from its own defaults. `vcc` appears within `sense` without being a port, because of `.global`.

### Does it do what the title says?

The output is 8.25 V<!-- = op v(out) -->, and not 8.2 V. Follow the difference backwards: `v(z)` is
5.13 V<!-- = op v(z) -->. The model says 5.1 V at 5 mA, and here (12 − 5.13) V / 1.2 kΩ = 5.7 mA flow through a diode
with 5 Ω in series. 5.13 V · 8.2 / 5.1 is 8.25 V. The amplifier does its work: the middle of the
divider, `v(xs.fb)`, is at 5.13 V<!-- = op v(xs.fb) --> too. The reference is the cause.

At the jump of the load, `out` dips to 7.87 V<!-- = dip --> until the amplifier has caught up, and with the heavy load
it is 8.25 V<!-- = after --> again. A regulator that holds.

You have now read each line. A netlist of a thousand lines has more blocks, and no other kinds of lines.

## Try it

- Set `heavy=0`, and the jump disappears.
  <!-- try: circuit 3: with .param heavy=0 -->
- Make `CO` 100 uF. The dip is much smaller, but the output now swings a few times before it rests. A slow output and
  a slow amplifier in one loop do that.
  <!-- try: circuit 3: with CO out 0 100u -->
- Change `pole` in `parts.lib` to 30. The amplifier is faster, and the dip smaller. Zoom in on the
  first 50 us after the jump to see what that costs.
  <!-- try: circuit 3: in parts.lib: pole=10 -> pole=30 -->

## Question

Here is a value from somebody else's library:

```spice deck
One line with two meanings
.options dialect=hspice
.param x='6^3'
V1 a 0 {x}
R1 a 0 1k
.op
.end
```

`v(a)` is 216 V<!-- = op v(a) -->. What is it with `dialect=pspice`, and which one is right?

<details>
<summary>Answer</summary>

It is 0 V<!-- = op v(a) with .options dialect=pspice -->. For HSPICE Ohmic reads `^` as a power, 6 · 6 · 6. For PSpice
it is the exclusive "or", which asks whether exactly one side is true. Every number but 0 counts as true, so both
sides are, and the answer is no, or 0. Nothing in the netlist tells which was meant. Only you can know which program
it was written for.

</details>

You can now read and write any netlist. If you want parts that SPICE does not have, go on with
[Verilog-A](../verilog-ams/first-module.md).
