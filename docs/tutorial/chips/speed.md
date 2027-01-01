# What is slow, and what helps

A gate takes milliseconds to simulate, and a block of a chip can take hours. After this lesson you know where the time goes, and which changes make a simulation faster without making it wrong.

## Where the time goes

`.tran` computes one point of time after the other. At each of them it asks every transistor for its currents, a few times, and solves the equations of all nodes. So the time is about

*points × transistors × the work for one transistor*, plus *points × the work for the wires*.

Each of the sections below makes one of these smaller.

## Fewer points

```spice file=process.lib
* A process made up for these lessons, in the range of 90 nm. Lengths are in metres.
.lib tt
.param vthn=0.30 vthp=-0.30 oxide=2.2n speed=1
.lib "process.lib" transistors
.endl
.lib ss
.param vthn=0.34 vthp=-0.34 oxide=2.3n speed=0.92
.lib "process.lib" transistors
.endl
.lib ff
.param vthn=0.26 vthp=-0.26 oxide=2.1n speed=1.08
.lib "process.lib" transistors
.endl

.lib transistors
.subckt nfet d g s b params: w=0.5u l=90n
M1 d g s b nch w={w} l={l} ad={w*0.25u} as={w*0.25u} pd={2*w+0.5u} ps={2*w+0.5u}
.ends
.subckt pfet d g s b params: w=1.25u l=90n
M1 d g s b pch w={w} l={l} ad={w*0.25u} as={w*0.25u} pd={2*w+0.5u} ps={2*w+0.5u}
.ends
.model nch nmos level=54 version=4.8 toxe={oxide} toxp={oxide-0.4n} dtox=0.4n ndep=1.8e18
+ vth0={vthn} u0={32m*speed} vsat=110k xj=60n lpe0=40n k1=0.42 k2=10m dvt0=1.2 dvt1=1.6 dsub=0.4
+ eta0=20m etab=-20m ua=0.6n ub=1.6e-18 uc=20p a0=1.2 ags=0.2 keta=-30m voff=-0.1 nfactor=1.4
+ pclm=0.8 rdsw=140 cgso=0.1n cgdo=0.1n cgsl=50p cgdl=50p cjs=1.1m cjsws=60p cjswgs=0.2n
.model pch pmos level=54 version=4.8 toxe={oxide+0.1n} toxp={oxide-0.4n} dtox=0.5n ndep=1.4e18
+ vth0={vthp} u0={9m*speed} vsat=90k xj=60n lpe0=40n k1=0.4 k2=-10m dvt0=1 dvt1=1.4 dsub=0.5
+ eta0=30m etab=-20m ua=1.2n ub=0.8e-18 uc=10p a0=1.1 ags=0.3 keta=-10m voff=-0.11 nfactor=1.5
+ pclm=0.9 rdsw=260 cgso=0.1n cgdo=0.1n cgsl=50p cgdl=50p cjs=1.2m cjsws=70p cjswgs=0.2n
.endl
```

Eleven inverters in a ring have no state in which they can rest, so they swing. Every factory puts such a ring on its wafers to see how fast it is. `two` measures two periods:

```spice deck
A ring of eleven inverters
.lib "process.lib" tt
.param step=2p
Vdd vdd 0 pwl(0 0 0.1n 1.2)
X1  a1 a2  vdd inverter
X2  a2 a3  vdd inverter
X3  a3 a4  vdd inverter
X4  a4 a5  vdd inverter
X5  a5 a6  vdd inverter
X6  a6 a7  vdd inverter
X7  a7 a8  vdd inverter
X8  a8 a9  vdd inverter
X9  a9 a10 vdd inverter
X10 a10 a11 vdd inverter
X11 a11 a1 vdd inverter
.ic v(a1)=0
.subckt inverter a y vdd
Xp y a vdd vdd pfet w=1.25u l=90n
Xn y a 0   0   nfet w=0.5u  l=90n
.ends
.tran {step} 2n uic
.meas tran two trig v(a1) val=0.6 td=0.6n rise=1 targ v(a1) val=0.6 td=0.6n rise=3
.print tran v(a1)
.end
```

The first number of `.tran` is also the largest step here. Change it and see what the result costs:

| `step` | Points | Two periods |
| --- | --- | --- |
| 0.5 ps | 4014 | 0.8723 ns<!-- = two with .param step=0.5p --> |
| 2 ps | 1014 | 0.8729 ns<!-- = two --> |
| 10 ps | 214 | 0.890 ns<!-- = two with .param step=10p --> |
| 20 ps | 116 | 0.94 ns<!-- = two with .param step=20p --> |

<!-- try: with .param step=20p -->

At 2 ps the error is 0.1 %, and five times as many points would be wasted. At 20 ps, as long as an edge of a gate, it is 7 %. A good first choice is a tenth of the shortest edge. Then halve it once: if the result stays, it was small enough.

There is a second way. With a smaller `reltol` the simulator takes short steps where the signals move and long ones where they rest. `step=10p` with `.options reltol=1e-5` gives
0.874 ns<!-- = two with .param step=10p and adding .options reltol=1e-5 -->. That is best for circuits that are at rest most of the time.

## Fewer pieces of wire

An extracted wire has dozens of resistors and capacitors. Most of them are too quick to matter:

```spice
.option rcfreq=20g
```

takes them out, as long as nothing changes up to 20 GHz by more than 5 %. An edge of 20 ps has little above that. It keeps the nodes that `.print`, `.save` and `.meas` name.

We measured a chain of 150 inverters of this process, with a wire of 20 pieces behind each. These are 300 transistors and 6000 resistors and capacitors, for 4 ns in steps of 2 ps:

| | Time | Delay of 100 gates |
| --- | --- | --- |
| As it is | 1.5 s | 3.5796 ns |
| `rcfreq=20g`, which leaves 448 of the 6000 | 0.5 s | 3.5799 ns |
| Steps of 10 ps | 0.5 s | 3.601 ns |
| No wires at all | 0.5 s | 1.980 ns |
| `bypass=0` | 3.3 s | 3.5796 ns |

They are medians of three runs on a desktop computer that also had other work, so yours will differ. `rcfreq` made the wires free and changed the delay by 0.01 %. To leave them out is as fast, and wrong by almost half.

## Transistors at rest

In a large digital circuit most gates do nothing at any moment. Ohmic notices that the voltages at a transistor have not changed, and keeps its last answer. This is on by itself from 64 transistors, and the last line of the table shows what it is
worth: `bypass=0` turns it off. Leave it on, and turn it off only to check a result that you doubt. [The guide](../../guide/accuracy.md#transistors-at-rest) says how exact it is.

## Less to keep

Ohmic keeps every voltage unless you choose. For long runs of large circuits:

- Name what you want to see: `.print tran v(out)`, or `.save`.
- Write to a file with `-o result.raw`. The rows then go there while the analysis runs. The chain above, with all of its voltages, took 25 MB of memory this way and 77 MB without.

## The start

Before the first step, `.tran` looks for the state in which the circuit rests. With thousands of gates this can take longer than everything after it. Let the supply rise from zero instead, and say `uic`, as the ring above does:

```spice
Vdd vdd 0 pwl(0 0 0.1n 1.2)
.tran 2p 2n uic
```

## The library

A PDK has to be read each time. The inverter of SKY130 from the [first lesson](open-pdk.md) takes 0.4 s, nearly all of it for the library. SKY130 has a second library in the folder `combined`, which needs half of that, but its models are other ones: the inverter falls
in 28.2 ps and not in 25.2 ps. Do not mix results of the two.

## Many runs side by side

One circuit of this size uses one core. But 27 corners are 27 circuits, and `ohmic verify`, `ohmic sweep` and `ohmic characterize` give each core its own. So a question with many runs is where a large computer helps most.

## When all this is not enough

Ask whether you need the transistors. A block of 5000 cells with its wires is [too large today](../../guide/layout.md#larger-designs-from-openroad). That is what the [tables of the last lesson](cells.md) are for: time the whole block with them, and simulate only the path that
worries you. An analog block can become a [model in Verilog-A](../verilog-ams/first-module.md) for everyone who only uses it.

[Performance](../../performance.md) has measurements against ngspice, also where Ohmic is slower.

## Question

A simulation of 100 ns with steps of 1 ps takes an hour. The signals have edges of 50 ps, and the circuit rests for most of the time. What do you change first?

<details>
<summary>Answer</summary>

The step: 5 ps are a tenth of an edge, and that alone makes it about five times as fast. Then take out the wires that do not matter with `rcfreq=7g`, since 0.35 / 50 ps = 7 GHz. Check both on a short piece of the simulation, with and without.

</details>
