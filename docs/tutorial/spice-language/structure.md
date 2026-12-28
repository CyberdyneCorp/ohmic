# Structure

A netlist of twenty lines can be a list. One of two hundred needs order: names for values, and blocks that are written
once and used often. After this lesson you can write both.

## Values with names

```spice deck
A filter designed by its netlist
.param fc=10k r=1k
.param c={1/(2*pi*fc*r)}
.func db(x) {20*log10(x)}
.param half={db(0.5)}
V1 in  0   dc 0 ac 1
R1 in  out {r}
C1 out 0   {c}
.ac dec 50 100 1meg
.meas ac corner when vdb(out)=-3.0103
.meas ac octave when vdb(out)={half}
.print ac vdb(out)
.end
```

<!-- slide Corner in Hz: .param fc=[1k to 100k] r=1k -->

- `.param` gives values a name. A definition may use others, in any order, even from lines further down.
- An **expression** stands in braces wherever a number may stand. `'2*r'` with quotes means the same.
- `.func` defines a function, here one that turns a ratio into decibels.

The capacitor is calculated by the netlist: `c` is 1 / (2π · 10 kHz · 1 kΩ) = 15.9 nF, and the corner is at
10.0 kHz<!-- = corner -->. For another filter you change one number. Half of the voltage is left at √3 times the
corner, 17.3 kHz<!-- = octave -->.

What you can calculate with:

| Kind | You can write |
| --- | --- |
| Operators | `+ - * /`, and `**` or `^` for a power |
| Comparisons | `< <= > >= == !=`, `&&` for "and", `\|\|` for "or" |
| A choice | `cond ? a : b`, as in `{r > 1k ? 1 : 2}` |
| Functions | `sqrt exp ln log10 sin cos tan abs min max int` and [more](../../guide/netlist.md#numbers-and-expressions) |
| Constants | `pi` and `e` |

Two traps: `log` is the *natural* logarithm, as `ln`. For decibels take `log10`. And ngspice does not know `pi` in a
parameter. A netlist that has to run there too needs a line `.param pi=3.14159265`.

A parameter is calculated **once**, before the simulation. It cannot contain `v(out)` or `time`. Expressions that
follow the circuit belong into [`B` sources](elements.md#sources-that-listen).

## Blocks

A **subcircuit** is a circuit with a name, which you can place like a part:

```spice deck
Two stages of a filter
.subckt stage in out r=1k c=1n
R1 in  out {r}
C1 out 0   {c}
.ends

V1 a 0 dc 0 ac 1
X1 a b stage
X2 b d stage r=100k c=10p
.ac dec 50 1k 10meg
.meas ac first  find vm(b) at=159.155k
.meas ac second find vm(d) at=159.155k
.print ac vdb(b) vdb(d)
.end
```

- `.subckt stage in out r=1k c=1n` begins the block. `in` and `out` are its **ports**, `r` and `c` its parameters with
  their defaults. `.ends` ends it.
- `X1 a b stage` places one. The nodes come in the order of the ports, and the name of the subcircuit comes last.
- `X2` has values of its own.

Nodes and parts inside are **private**. The `out` of `X1` is not the `out` of `X2`. A port is only another name for
the node outside: the `out` of `X1` is `b`, so look at `v(b)`. For what lies deeper, write the path: `@x2.r1[i]` is the
current of a resistor, and `v(x2.mid)` would be a node `mid` between two parts. Only node `0` is the same everywhere.

**By hand:** both stages have their corner at 159 kHz, where one filter leaves 0.707. The second stage has a hundred
times the impedance, so it hardly loads the first: 0.704<!-- = first --> and 0.498<!-- = second -->, nearly 0.707² =
0.5.

## What a block can see

| Thing | Inside a subcircuit |
| --- | --- |
| Nodes of the circuit around it | Not visible, apart from `0` and nodes named in `.global` |
| Parameters of the circuit around it | Visible, unless the block has its own of the same name |
| Models of the circuit around it | Visible |
| Models and parameters defined inside | Only there |

`.global vdd` makes a node the same in all blocks, which is common for supplies:

```spice deck
Loads that share a supply
.global vdd
.param size=1k
.subckt load out r=2k
R1 vdd out {r}
R2 out 0   {size}
.ends
Vdd vdd 0 3
X1 a load
X2 b load r=5k
X3 c load m=2
.op
.end
```

`v(a)` is 1.0 V<!-- = op v(a) -->, `v(b)` 0.5 V<!-- = op v(b) -->. `m=2` at `X3` stands for two blocks in parallel:
`v(c)` is 1.0 V<!-- = op v(c) --> again, but it draws twice the current. By hand the supply delivers 1 mA + 0.5 mA +
2 mA, and `i(vdd)` is −3.5 mA<!-- = op i(vdd) -->.

Globals save typing and cost overview. A block with its supply as a port can be used with two different supplies.

## Lines on a condition

```spice deck
One netlist, two versions
.param filtered=1
V1 in 0 pulse(0 1 1u 1n 1n 1u 1)
R1 in out 100
.if (filtered == 1)
C1 out 0 1n
.else
C1 out 0 1p
.endif
R2 out 0 100k
.tran 1n 3u
.meas tran rise trig v(out) val=0.1 rise=1 targ v(out) val=0.9 rise=1
.end
```

Lines in a branch that is not taken do not exist. So both may define `C1`. The rise takes 220 ns<!-- = rise -->, and
with `filtered=0` it is 0.8 ns<!-- = rise with .param filtered=0 -->. Libraries use `.if` to offer a simple and an
exact version of a model. The condition is decided once, before the simulation, like every parameter.

## Try it

- Give the first filter `fc=1k`.
  <!-- try: circuit 1: with .param fc=1k r=1k -->
- Put a third `stage` behind `X2`, with 10 MΩ and 0.1 pF.
  <!-- try: circuit 2: adding X3 d e stage r=10meg c=0.1p ; .print ac vdb(e) -->
- Leave a node out: `X1 a stage`. The message counts the ports for you.
  <!-- try to fail: circuit 2: with X1 a stage -->

## Question

A block has a line `.param r=7k` and also `r=1k` in its `.subckt` line. Somebody places it with `r=3k`. Why is this
bad style, whatever the answer is?

<details>
<summary>Answer</summary>

There are three values for one name. Ohmic takes 3k and warns that the `.param` has no effect, but another simulator
may decide otherwise. The usual meaning of `r=1k` in the `.subckt` line is: this may be changed from outside. The
usual meaning of `.param` inside is: this is calculated in here. Use a name for only one of the two.

</details>

Lesson 11 of Learn SPICE, [Parameters and sweeps](../sweeps.md), puts parameters to work.
