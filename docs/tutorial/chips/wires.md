# The wires of a layout

In a netlist a wire costs nothing. On a chip it is a strip of metal, narrower than a thousandth of a millimetre, with resistance, and with neighbours. After this lesson you can put the wires of a layout into
your circuit, and you know when they count more than the gates.

## What a tool finds in the layout

A program for **extraction** looks at the drawing of the chip and calculates the resistance of each piece of metal and the capacitance to everything around it. Magic and KLayout do it for
drawings by hand, and OpenRCX for the layouts of OpenROAD. It writes a file in the format **SPEF**. This one was written by hand, for two wires of half a millimetre side by side:

```text file=wires.spef
*SPEF "IEEE 1481-1998"
*DESIGN "wires"
*DATE "Fri Jan 1 2027"
*VENDOR "Ohmic"
*PROGRAM "written by hand"
*VERSION "1.0"
*DESIGN_FLOW "EXTRACTED"
*DIVIDER /
*DELIMITER :
*BUS_DELIMITER [ ]
*T_UNIT 1 PS
*C_UNIT 1 FF
*R_UNIT 1 OHM
*L_UNIT 1 HENRY

// Least, usual and largest value of each part
*D_NET one 100
*CONN
*I X1:y O
*I X2:a I
*CAP
1 one:1 12:15:18
2 one:2 12:15:18
3 X2:a 12:15:18
4 one:1 side:1 14:17:20
5 one:2 side:2 14:17:20
6 X2:a X4:a 14:17:20
*RES
1 X1:y one:1 130:160:200
2 one:1 one:2 130:160:200
3 one:2 X2:a 130:160:200
*END

*D_NET side 100
*CONN
*I X3:y O
*I X4:a I
*CAP
1 side:1 12:15:18
2 side:2 12:15:18
3 X4:a 12:15:18
4 side:1 one:1 14:17:20
5 side:2 one:2 14:17:20
6 X4:a X2:a 14:17:20
*RES
1 X3:y side:1 130:160:200
2 side:1 side:2 130:160:200
3 side:2 X4:a 130:160:200
*END
```

Read one net. `*CONN` names the pins: the wire `one` goes from `y` of `X1` to `a` of `X2`. `*CAP` has the capacitors: line 1 is one to ground, and line 4 one to the other wire. `*RES` has the resistors between the pieces.
Three numbers with colons are the smallest, the usual and the largest value.

## Put it on the circuit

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

```spice deck
Two wires side by side, from gate to gate
.lib "process.lib" tt
.parasitics "wires.spef"
* What the neighbour does: 0 it rests, 1 it goes the same way, -1 it goes the other way
.param side=0
Vdd vdd 0 1.2
Vin in  0 pulse(0 1.2 0.2n 20p 20p 1n 3n)
Vsd sd  0 pulse({side<0 ? 1.2 : 0} {side==0 ? 0 : side<0 ? 0 : 1.2} 0.2n 20p 20p 1n 3n)
X1  in  one  vdd inverter
X2  one out  vdd inverter
X3  sd  side vdd inverter
X4  side end vdd inverter
.subckt inverter a y vdd
Xp y a vdd vdd pfet w=5u l=90n
Xn y a 0   0   nfet w=2u l=90n
.ends
.tran 1p 1n
.meas tran gate trig v(in)  val=0.6 rise=1 targ v(one) val=0.6 fall=1
.meas tran wire trig v(one) val=0.6 fall=1 targ v(x2:a) val=0.6 fall=1
.meas tran dip  min v(x4:a)
.print tran v(in) v(one) v(x2:a) v(x4:a)
.end
```

`.parasitics` takes the nets `one` and `side` apart and puts the wires of the file there. The rest of the netlist stays as it was. The name `v(one)` is the end at the driver, and `v(x2:a)` the other one, at the input of `X2`.

| | |
| --- | --- |
| From the input to the near end | 38 ps<!-- = gate --> |
| From there to the far end | 35 ps<!-- = wire --> |

Without the wires the gate alone takes
15.1 ps<!-- = gate without .parasitics ; .meas tran wire ; .meas tran dip ; .print -->. The metal makes the signal nearly five times as slow.

By hand, **Elmore**'s rule: each resistor times all the capacitance behind it. There are 32 fF at each of the three points, and the input of `X2` adds about 12 fF. 160 Ω · (108 + 76 + 44) fF = 36 ps.

The factory does not make all wires alike either. With `corner=max` the file gives its largest values, and the far end comes
50 ps<!-- = wire with .parasitics "wires.spef" corner=max --> later.
<!-- try: with .parasitics "wires.spef" corner=max -->

## The neighbour

More than half of the capacitance goes to the other wire, and this one is not at rest. Set what it does with `side`:

| The other wire | The far end comes later by |
| --- | --- |
| rests | 35 ps<!-- = wire --> |
| goes the same way | 21 ps<!-- = wire with .param side=1 --> |
| goes the other way | 55 ps<!-- = wire with .param side=-1 --> |

<!-- try: with .param side=-1 -->

If both go the same way, the capacitor between them has nothing to do. If they go against each other, its voltage changes by twice the supply. So the delay of a wire depends on what its neighbour carries, by a factor of 2.6 here.

A wire that rests gets a kick: `v(x4:a)` falls to 0.99 V<!-- = dip --> without any reason of its own. If that reached the threshold of the next gate, it would be a wrong bit.

## Long wires

Resistance and capacitance both grow with the length, so the delay grows with its **square**. Here is a wire of 4 mm, once in one piece, and once with an inverter in the middle:

```spice deck
A long wire, in one piece and with an inverter in the middle
.lib "process.lib" tt
Vdd vdd 0 1.2
Vin in  0 pulse(0 1.2 0.1n 20p 20p 10n 20n)
X1  in  a  vdd inverter
Xw1 a   b  wire length=4m
X2  b   o1 vdd inverter
X3  in  c  vdd inverter
Xw2 c   d  wire length=2m
X4  d   e  vdd inverter
Xw3 e   f  wire length=2m
X5  f   o2 vdd inverter
* 1 ohm and 0.2 fF for each micrometre, in four pieces
.subckt wire p q params: length=1m
.param r={length/1u/4} c={length/1u*0.2f/4}
C0 p  0  {c/2}
R1 p  n1 {r}
C1 n1 0  {c}
R2 n1 n2 {r}
C2 n2 0  {c}
R3 n2 n3 {r}
C3 n3 0  {c}
R4 n3 q  {r}
C4 q  0  {c/2}
.ends
.subckt inverter a y vdd
Xp y a vdd vdd pfet w=20u l=90n
Xn y a 0   0   nfet w=8u l=90n
.ends
.tran 5p 5n
.meas tran whole  trig v(in) val=0.6 rise=1 targ v(b) val=0.6 fall=1
.meas tran halves trig v(in) val=0.6 rise=1 targ v(f) val=0.6 rise=1
.print tran v(in) v(b) v(f)
.end
```

In one piece it takes 1.42 ns<!-- = whole -->, and in two 0.95 ns<!-- = halves -->. Each half has a quarter of the delay of the whole wire, and there are two of them, so the metal costs half. The inverter in the
middle, a **repeater**, adds its own delay, which is why only a third is won. A program that places a chip puts such repeaters into all its long wires.

## With a real layout

The transistors come from the layout or the schematic, the wires from the file, and a test bench goes around both:

```spice
.include "6_final.cdl"
.parasitics "6_final.spef" instance=xdut
Xdut clk count[0] ... counter
```

These are the files that OpenROAD writes. The guide shows [a counter of 72 cells in SKY130](../../guide/layout.md#a-file-from-openrcx): its longest path takes 1037 ps with its wires, and 927 ps without. In a small block the gates count most, and long wires
are for the large ones.

## Question

A wire is twice as long as another one. Its driver is very strong. How many times as long does the signal take?

<!-- ask Times as long within 5 %: 4 -->

<details>
<summary>Answer</summary>

Four times: twice the resistance, and twice the capacitance behind it. That is why designers put long connections on the thick metal at the top, and repeaters into them.

</details>
