# From the drawing to a result

You have drawn a board in KiCad and want to know whether it works before you order it. After this lesson you can simulate
the drawing as it is, and you know what has to be in it for that.

This course takes one circuit from its drawing to a design that you can trust: a **regulator** that makes 3.3 V from 12 V.
Each lesson asks one more question about it. You need the lessons of [Learn SPICE](../README.md#learn-spice) up to
[parameters and sweeps](../sweeps.md).

## The regulator

![V1 gives 12 V to the drain of the MOSFET M1 and, through R3, to its gate. The regulator VR25 pulls the gate down when its pin ref, between R1 and R2, is above 2.5 V. The output has the capacitor C1 with the resistance R4 in series, the load RL, and the current source I1.](../regulator.svg)

- **M1** lets current from the 12 V to the output. The higher its gate, the more.
- **U1** is the brain. It looks at the pin `ref`, and as soon as this is above 2.5 V it pulls the gate down.
- **R1 and R2** give `ref` a part of the output. So the output settles where this part is 2.5 V.
- **C1** holds the output while the load changes. **R4** is no part that you solder: every electrolytic capacitor has such a
  resistance inside, called ESR.
- **RL and I1** stand for the rest of the board. It takes 0.3 A, and after 1 ms another 0.2 A for a while.

By hand: R1 and R2 are 13.3 kΩ together, and 2.495 V at the 10 kΩ of R2 need 2.495 V · 13.3 / 10 = 3.32 V at the output.

## What the drawing needs

The drawing is [`kicad_regulator.kicad_sch`](../../../examples/schematics/kicad_regulator.kicad_sch) in the folder
`examples/schematics` of Ohmic. Open it in KiCad if you have it. Four things make it ready for a simulation:

1. **Values** of resistors and capacitors, such as `3.3k` and `47u`. They need nothing else.
2. **A model** for every other symbol. In KiCad, open the properties of the symbol and press *Simulation Model...*. For `M1` and `U1`
   it names a file, `kicad_regulator.lib`, and the name in that file. `V1` and `I1` are sources from KiCad's own list.
3. **Ground.** The symbol `GND` is the node 0 of the simulation.
4. **An analysis**, as a text anywhere on the sheet. Lines that begin with a dot are statements:

   ```text
   .tran 1u 3m
   .meas tran level find v(/out) at=0.9m
   .meas tran dip min v(/out) from=0.9m to=2m
   .print tran v(/out) i(V1)
   ```

The label `out` on the sheet is the node `/out` here: KiCad puts a slash before the names of labels.

## Run it

Your own computer can simulate the drawing. This needs the [program](../../guide/getting-started.md), but not KiCad:

```sh
ohmic check kicad_regulator.kicad_sch
ohmic run kicad_regulator.kicad_sch
```

The first command looks for mistakes only. The second one prints:

```text
Transient: 3020 points, time from 0 s to 3 ms
  value       minimum      maximum         last
  v(/out)    3.3197 V    3.33622 V    3.32795 V
  i(v1)    -551.72 mA  -268.714 mA  -308.452 mA
Measurements
  level  3.32795
  dip     3.3197
```

The [simulator](https://cyberdynecorp.github.io/ohmic/#/simulator) in the browser opens the drawing as well. Drop
`kicad_regulator.kicad_sch`, `kicad_regulator.kicad_pro` and `kicad_regulator.lib` onto it together.

## What the program reads

A simulator works on a netlist, so Ohmic makes one of the drawing. `ohmic netlist kicad_regulator.kicad_sch` shows it. Here it is
with its file of models, and it runs on this page:

```spice file=kicad_regulator.lib
* Models for kicad_regulator.kicad_sch, as the makers of the parts would offer them. Both parts are made up.

* VR25: a regulator with three pins. It draws current from K to A as soon as REF is 2.5 V above A.
* Pins: K A REF
.subckt VR25 K A REF params: VREF=2.495
* 2 uA flow into the pin REF
RIN REF A 1.25meg
CIN REF A 5p
* An amplifier of 2.5 A/V, which gets weaker above 2 kHz
G1 A N value={2.5m*(V(REF,A)-VREF)}
R1 N A 1k
C1 N A 80n
* The output draws up to 100 mA, and never gives any
G2 K A value={min(max(V(N,A),0),0.1)*(1-exp(-max(V(K,A),0)/0.3))}
.ends

* NF60: a power MOSFET for 60 V
.model NF60 vdmos nchan vto=2.8 kp=12 rd=30m rs=10m rg=5 lambda=3m
+ cgs=0.6n cgdmax=0.6n cgdmin=40p cjo=0.4n is=10p tcvth=5m
```

```spice deck
.title KiCad schematic
.include "kicad_regulator.lib"
.tran 1u 3m
.meas tran level find v(/out) at=0.9m
.meas tran dip min v(/out) from=0.9m to=2m
.print tran v(/out) i(V1)
C1 /out Net-_C1-Pad2_ 47u
I1 /out GND PULSE( 0 0.2 1m 1u 1u 1m 10m )
M1 /in /gate /out NF60
R1 /out /ref 3.3k
R2 /ref GND 10k
R3 /in /gate 1k
R4 Net-_C1-Pad2_ GND 0.2
RL /out GND 11
XU1 /gate GND /ref VR25
V1 /in GND DC 12
.end
```

<!-- slide: RL /out GND [6.6 to 100] -->

Compare it with the drawing. Every symbol is one line. `U1` became `XU1`, because the model of U1 is a subcircuit and the first letter
of a line says what a part is. The point between C1 and R4 has no label, so it got the name `Net-_C1-Pad2_`.

The output has 3.328 V<!-- = level -->. When the load takes 0.2 A more, it falls to 3.320 V<!-- = dip --> for a moment.

When a result surprises you, look at the netlist first. A wire that misses its pin by a hair looks right in the drawing. In the netlist
the two ends have different names.

## When something is missing

Every message names the symbol. Take the model of M1 away in KiCad, and `ohmic run` says that the symbol `M1` has no model for the simulation. Give
it one, or mark it *Exclude from simulation*, as you do with connectors and mounting holes.

The guide lists [what is read from a drawing](../../guide/schematics.md#what-is-read), and the versions of KiCad that Ohmic knows.
Those who draw chips with [Xschem](../../guide/schematics.md#xschem) export a netlist, which also runs as it is.

## Try it

- Let the load take 2 A more in place of 0.2 A, and look at `dip`.
  <!-- try: with I1 /out GND PULSE( 0 2 1m 1u 1u 1m 10m ) -->
- Somebody connects R1 to the input and not to the output. The drawing looks almost the same, and there is no message, but the output
  stays at 0: U1 sees far more than 2.5 V and keeps the gate down.
  <!-- try: with R1 /in /ref 3.3k -->

## Question

The board needs 5 V instead. Which value does R1 need?

<!-- ask R1 in ohms within 3 %: level is 5V with R1 /out /ref [10k] -->

<details>
<summary>Answer</summary>

R2 has 2.495 V, so 0.25 mA flow through it. The other 2.5 V are for R1, and 2.5 V / 0.25 mA is 10 kΩ. The simulation gives
5.01 V<!-- = level with R1 /out /ref 10k -->.

</details>
