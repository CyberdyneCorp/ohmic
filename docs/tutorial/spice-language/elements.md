# Elements and sources

The first letter of a name says what the part is. After this lesson you can read any line that begins with a letter,
and make sources with any waveform.

## The first letter

Behind the name stand the nodes, always in the same order, then a value or the name of a model, and then options as
`name=value`.

| Letter | Part | Nodes in order | Then |
| --- | --- | --- | --- |
| `R` `C` `L` | Resistor, capacitor, coil | both ends | value |
| `K` | Coupling of two coils | none; two names, `L1 L2` | factor up to 1 |
| `V` `I` | Voltage or current source | + − | value, waveform |
| `D` | Diode | anode cathode | model |
| `Q` | Bipolar transistor | collector base emitter | model |
| `J` | JFET | drain gate source | model |
| `M` | MOSFET | drain gate source bulk | model, `w=` `l=` |
| `S` | Switch with a voltage | both ends, then + − of the control | model |
| `T` | Transmission line | both nodes of one end, both of the other | `z0=` `td=` |
| `E` `G` `F` `H` `B` | Controlled sources | + − | see below |
| `X` | Subcircuit | as its author chose | its name |
| `A` `N` | Digital parts, modules in Verilog | as the model says | model |

The nodes of a resistor can be exchanged. Those of a transistor cannot, and there is no message if you do.

Options belong to one part: `C1 a 0 1u ic=2` is a capacitor that starts at 2 V, and `R1 a 0 1k tc1=2m` a resistor that
changes by 0.2 % per degree. `m=3` puts three parts in parallel.

## Three values in one source

A source can have a value for each kind of analysis:

```spice deck
One source for three analyses
V1 in  0   dc 2 ac 1 sin(0 3 1k)
R1 in  out 1k
C1 out 0   1u
.op
.ac dec 10 10 10k
.tran 10u 10m
.meas ac   small find vm(out) at=1k
.meas tran large max v(out) from=8m
.print tran v(in) v(out)
.end
```

<!-- slide: C1 out 0 [10n to 10u] -->

- `dc 2` holds for `.op` and `.dc`. `v(out)` is 2.0 V<!-- = op v(out) --> there. The word `dc` may be missing:
  `V1 in 0 2`.
- `ac 1` holds for `.ac` and `.noise` only. It is an amplitude, and 1 is handy, because each result is then the gain:
  0.157<!-- = small --> at 1 kHz.
- `sin(...)` holds for `.tran`: 3 V go in, and 0.47 V<!-- = large --> come out, again a factor of 0.157.

One without a waveform keeps its `dc` value in `.tran`. One without `ac` stands still in `.ac`. If `.ac` shows nothing
but zeros, no source has an `ac` value.

## Waveforms

| Waveform | Its numbers |
| --- | --- |
| `pulse(v1 v2 td tr tf pw per)` | Low, high, delay, rise, fall, width, period |
| `sin(vo va freq td theta)` | Offset, amplitude, frequency, delay, damping |
| `exp(v1 v2 td1 tau1 td2 tau2)` | From, to, start and time constant of the way up, and of the way down |
| `pwl(t1 v1 t2 v2 ...)` | Points, joined by straight lines |

```spice deck
Four waveforms
V1 p 0 pulse(0 1 1m 0.5m 0.5m 2m 5m)
V2 s 0 sin(0 1 500 1m 300)
V3 e 0 exp(0 1 1m 0.5m 5m 1m)
V4 l 0 pwl(0 0 2m 1 4m 0.5 8m 0.5)
R1 p 0 1k
R2 s 0 1k
R3 e 0 1k
R4 l 0 1k
.tran 10u 10m 0 10u
.meas tran width trig v(p) val=0.5 rise=1 targ v(p) val=0.5 fall=1
.meas tran curve find v(e) at=1.5m
.meas tran line  find v(l) at=3m
.print tran v(p) v(s) v(e) v(l)
.end
```

<!-- slide Time constant in s: V3 e 0 exp(0 1 1m [0.1m to 3m] 5m 1m) -->

Compare each curve with its numbers. The pulse is 2.5 ms<!-- = width --> wide at half its height: `pw` counts only the
flat part, and half of each edge comes on top. One time constant after its start, the exponential has
63.2 %<!-- = curve --> of its height. Halfway between two points, `pwl` has their mean, 0.75 V<!-- = line -->.

A source `I1 a b 1m` sends its current *through itself* from `a` to `b`. So it draws current out of `a`, and pushes it
into `b`. To feed a node, write ground first: `I1 0 out 1m`.

## Sources that listen

The output of a **controlled source** depends on something else in the circuit:

| Line | Gives |
| --- | --- |
| `E1 + - c+ c- 10` | A voltage: 10 times the voltage from `c+` to `c-` |
| `G1 + - c+ c- 1m` | A current: 1 mA for each volt from `c+` to `c-` |
| `H1 + - V1 500` | A voltage: 500 V for each ampere through `V1` |
| `F1 + - V1 3` | A current: 3 times the current through `V1` |
| `B1 + - v={...}` or `i={...}` | A voltage or a current from any expression |

```spice deck
Sources that listen to V1
V1 a 0 2
R1 a 0 1k
E1 b 0 a 0 10
G1 0 c a 0 1m
R3 c 0 3k
H1 d 0 V1 500
B1 e 0 v={v(a)^2 + v(b)/10}
R4 e 0 1k
.op
.end
```

<!-- slide V1 in V: V1 a 0 [-5 to 5 step 0.5] -->

- `v(b)` is 10 · 2 V = 20 V<!-- = op v(b) -->.
- `G1` sends 2 mA from ground into `c`, and 3 kΩ make 6.0 V<!-- = op v(c) --> of it.
- `v(d)` is −1.0 V<!-- = op v(d) -->, and not +1. SPICE counts a current as positive when it flows into the first node
  of the source and through it to the second. `V1` delivers current, so `i(v1)` is −2 mA. Every supply shows a
  negative current.
- `B1` calculates: 2² + 20 / 10 = 6.0 V<!-- = op v(e) -->.

A `B` source is the easiest way to describe something new, such as the limit of an amplifier:
`v={min(max(100*v(in), -5), 5)}`. Ohmic, PSpice and LTspice also know the shorter `limit(100*v(in), -5, 5)`. ngspice reads
that as something else, and the source gives 0 V without a message.

## Try it

- Turn `G1` around: `G1 c 0 a 0 1m`.
  <!-- try: circuit 3: with G1 c 0 a 0 1m -->
- Let the exponential fall at 2 ms already, with `exp(0 1 1m 0.5m 2m 1m)`. How high does it get?
  <!-- try: circuit 2: with V3 e 0 exp(0 1 1m 0.5m 2m 1m) -->
- Make a staircase with `pwl`. Give each step an edge of 1 us. Two
  points at the same time are a jump, and a warning advises against it.
  <!-- try: circuit 2: with V4 l 0 pwl(0 0 2m 0 2.001m 1 4m 1 4.001m 2 6m 2 6.001m 3) -->

## Question

How do you measure the current through a resistor `R7`, and how that into the base of a transistor?

<details>
<summary>Answer</summary>

`@r7[i]` in `.print` or `.meas` is the current of the resistor, and `@q1[ib]` that of the base. The way that works in
every simulator is a source of 0 V in series: `Vs a b 0`, and then `i(vs)`. `F` and `H` sources need it as well, since
they listen only to voltage sources.

</details>

All elements with their options are in the [netlist reference](../../guide/netlist.md#elements).
