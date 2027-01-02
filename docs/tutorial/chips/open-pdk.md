# A transistor of an open process

A factory for chips does not sell transistors. It sells a **process**: you draw transistors of any size, and it makes them. What they do is in the **PDK**, the process design kit, and for a few
processes this is open to everyone. After this lesson you can get one, and measure a transistor and a gate of it.

This course follows a circuit from there to a cell that a program for digital chips can use. You need the lessons of [Learn SPICE](../README.md#learn-spice) about [MOSFETs](../mosfets.md) and
[sweeps](../sweeps.md).

## Get a PDK

[ciel](https://github.com/fossi-foundation/ciel) is a program in Python that downloads them. SKY130 is a process with transistors of 150 nm:

```text
python3 -m pip install --user ciel
ciel ls-remote --pdk-family sky130
ciel enable --pdk-family sky130 VERSION
```

The second command lists the versions. Take one of them for `VERSION` in the third, which needs some gigabytes and puts the files below `~/.ciel`. `gf180mcu` and `ihp-sg13` are two other
families. Each comes with its own licence, so read it.

Ohmic contains no PDK, and this page cannot load one: the files are too large. So the circuits here use a small process that was made up for these lessons. It is built in the same way, and
every command works with the real one as well.

## What is in the library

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

Three things are the same in every PDK:

- **Sections**, from `.lib tt` to `.endl`. A netlist names one of them, and gets the transistors of a typical, a slow or a fast wafer. The [next lesson](corners.md) is about them.
- **Transistors are subcircuits**, here `nfet` and `pfet`. They add the areas of source and drain, which have a capacitance. So their names in a netlist start with `X` and not with `M`.
- **The models** are of a kind that has hundreds of parameters, here BSIM4 (`level=54`). You never have to read them.

## One transistor

Drain and gate get up to 1.2 V, the supply of this process:

```spice deck
One transistor of the process
.lib "process.lib" tt
Vd d 0 1.2
Vg g 0 1.2
X1 d g 0 0 nfet w=0.5u l=90n
.dc Vg 0 1.2 10m
.meas dc on  find par('-i(Vd)') at=1.2
.meas dc off find par('-i(Vd)') at=0
.meas dc threshold when par('-i(Vd)')=1u
.meas dc decade when par('-i(Vd)')=100n
.print dc i(Vd)
.end
```

| | |
| --- | --- |
| Current when on | 282 uA<!-- = on --> |
| Current when off | 73 pA<!-- = off --> |
| Gate voltage at 1 uA | 0.357 V<!-- = threshold --> |
| Gate voltage at 0.1 uA | 0.262 V<!-- = decade --> |

Below the threshold the current does not stop. Here it falls by a factor of ten for 95 mV, which is 0.357 V − 0.262 V. So it is small at 0 V and not zero, and a chip with a thousand million such transistors takes 73 mA while it
does nothing. Show the axis of the current in decades to see the straight line.
<!-- try: with X1 d g 0 0 nfet w=0.5u l=180n -->

The button makes the transistor twice as long. It carries 173 uA<!-- = on with X1 d g 0 0 nfet w=0.5u l=180n --> when on, and when off it leaks nearly as much as before. So a logic gate has the shortest transistors
that the process allows.

## One gate

Two transistors make an inverter. The upper one is 2.5 times as wide, because holes are slower than electrons:

```spice deck
An inverter of the process
.lib "process.lib" tt
.param supply=1.2
Vdd vdd 0 {supply}
Vin in 0 pulse(0 {supply} 0.1n 20p 20p 0.5n 1n)
Xp out in vdd vdd pfet w=1.25u l=90n
Xn out in 0   0   nfet w=0.5u l=90n
Cl out 0 5f
.tran 1p 1.1n
.meas tran fall trig v(in) val={supply/2} rise=1 targ v(out) val={supply/2} fall=1
.meas tran rise trig v(in) val={supply/2} fall=1 targ v(out) val={supply/2} rise=1
.print tran v(in) v(out)
.end
```

<!-- slide: Cl out 0 [1f to 50f] -->

The output falls 22.6 ps<!-- = fall --> after the input rises, and rises 23.3 ps<!-- = rise --> after it falls.

By hand: the load of 5 fF has to move by 0.6 V, and the transistor gives about 0.28 mA. 5 fF · 0.6 V / 0.28 mA = 11 ps. The rest comes from the transistors' own capacitances, which are
as large as the load, and from the input, which needs 20 ps for its own edge.

## The same in SKY130

With the PDK on your computer, only the names, the sizes and the supply change:

```spice
An inverter of SKY130
.lib "/home/me/.ciel/sky130A/libs.tech/ngspice/sky130.lib.spice" tt
.param supply=1.8
Vdd vdd 0 {supply}
Vin in 0 pulse(0 {supply} 0.1n 20p 20p 0.9n 2n)
Xp out in vdd vdd sky130_fd_pr__pfet_01v8 w=1    l=0.15 ad=0.29 as=0.29 pd=2.58 ps=2.58
Xn out in 0   0   sky130_fd_pr__nfet_01v8 w=0.65 l=0.15 ad=0.19 as=0.19 pd=1.88 ps=1.88
Cl out 0 5f
.tran 1p 2n
.meas tran fall trig v(in) val={supply/2} rise=1 targ v(out) val={supply/2} fall=1
.meas tran rise trig v(in) val={supply/2} fall=1 targ v(out) val={supply/2} rise=1
.end
```

We ran it with a copy of SKY130: 25.2 ps and 39.8 ps, in half a second with the loading of the library. Two things surprise people:

- **Sizes are in micrometres, without `u`.** The library sets `.option scale=1u`. With `w=0.65u` the transistor would be a million times too narrow.
- **The PMOS is weak.** It rises much slower than it falls, although it is wider.

## The same in IHP SG13G2

The models of this process are written in Verilog-A. ngspice cannot read that, so netlists for it load a compiled file first, with `pre_osdi`:

```spice
A transistor of SG13G2
.lib "/home/me/.ciel/ihp-sg13g2/libs.tech/ngspice/models/cornerMOSlv.lib" mos_tt
X1 d g 0 0 sg13_lv_nmos w=1u l=0.13u
Vd d 0 1.2
Vg g 0 1.2
.control
pre_osdi /home/me/.ciel/ihp-sg13g2/libs.tech/ngspice/osdi/psp103.osdi
op
print i(vd)
.endc
.end
```

Ohmic runs this netlist as it is, and prints −400.5 µA, as ngspice does. It does not load the compiled file, which is a program of somebody else. It reads the source `psp103.va`, which the kit has in its folder `verilog-a`, and a note says
so. If you ever replace one of the two files, replace both: with different versions the two simulators compute different transistors, and neither of them can tell you. The guide
has [the details](../../guide/verilog-a.md#compiled-models).

The guide also has [the other processes](../../guide/pdk.md), and how closely their transistors agree with ngspice. [Xschem](../../guide/schematics.md#design-kits) draws circuits with them, and Ohmic
reads its drawings.

## Question

Make both transistors of the inverter twice as wide, with the same load. They carry twice the current. Is the inverter twice as fast?

<!-- ask Delay of the falling edge in s within 3 %: circuit 2: fall with Xp out in vdd vdd pfet w=2.5u l=90n ; Xn out in 0   0   nfet w=1u l=90n -->

<details>
<summary>Answer</summary>

No: 16.2 ps<!-- = circuit 2: fall with Xp out in vdd vdd pfet w=2.5u l=90n ; Xn out in 0   0   nfet w=1u l=90n --> in place of 22.6 ps. Twice the width also has twice the capacitance of its own, and only the part for the load of 5 fF gets faster.
The input is twice the load for the gate before it, too. So wide gates are for large loads, and a chip has each gate in several sizes.

</details>
