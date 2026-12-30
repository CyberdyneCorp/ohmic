# S-parameters and matching

At high frequencies nobody measures voltages and currents: a probe would change the circuit. Instruments send a wave
into it and look at what comes back and what goes through. After this lesson you can read these numbers, match an
antenna to a cable, and check a coupler on a circuit board.

## Ports

A **port** is a place where a wave enters or leaves, with a source and a resistance of its own, nearly always 50 Ω.
The **S-parameters** are the ratios of waves:

| Name | Ratio | Also called |
| --- | --- | --- |
| S11 | What comes back from port 1, to what was sent into it | Reflection, or Γ of the [lesson about lines](lines.md) |
| S21 | What leaves port 2, to what was sent into port 1 | Transmission |

In decibels, −10 dB of reflection means that a tenth of the power comes back, −20 dB a hundredth.

## Matching

An antenna acts like 200 Ω, and the cable to it has 50 Ω. By hand Γ = 150 / 250 = 0.6, so 36 % of the power would come
back. A coil and a capacitor can make 50 Ω of the 200 Ω, though only near one frequency:

![A port of 50 Ω, a coil of 13.78 nH from p1 to a, and a capacitor of 1.378 pF and a resistor of 200 Ω from a to ground.](matching.svg)

```spice deck
Matching 200 ohms to 50 at 1 GHz
V1 p1 0 portnum 1 z0 50
L1 p1 a 13.78n
C1 a  0 1.378p
R1 a  0 200
.sp lin 181 200meg 2g
.meas sp match find db(s_1_1) at=1g
.meas sp from  when db(s_1_1)=-10 fall=1
.meas sp to    when db(s_1_1)=-10 rise=1
.print sp s_1_1
.end
```

<!-- slide: L1 p1 a [10n to 20n] -->
<!-- slide: C1 a 0 [1p to 2p] -->

`portnum 1 z0 50` makes a port of the source `V1`. `.sp` has the form of `.ac`. Its result `s_1_1` is S11.

### By hand

1. `C1` beside the 200 Ω makes the resistance smaller. How much it has to do is told by Q = √(200 / 50 − 1) = 1.732.
2. The capacitor needs a reactance of 200 / Q = 115.5 Ω, which is 1.378 pF at 1 GHz.
3. Together they look like 50 Ω in series with a capacitance of Q · 50 = 86.6 Ω. A coil of the same reactance cancels
   it: 13.78 nH.

At 1 GHz almost nothing comes back: S11 is −69 dB<!-- = match -->, and would be zero with more digits in the values.
Below −10 dB it stays from 745 MHz<!-- = from --> to 1202 MHz<!-- = to -->. A larger ratio of resistances needs a
larger Q, and gives a narrower band.

## The Smith chart

S11 is a complex number: it has a size and a phase. The **Smith chart** draws it in a circle. Press **Open in the
simulator** and choose the view *Smith chart*.

- The **centre** is a perfect match, and the rim means that everything comes back.
- The left end is a short circuit, the right end an open one.
- The upper half is inductive, the lower half capacitive.

The curve begins right of the centre near 200 Ω at 200 MHz, passes the centre at 1 GHz, and moves outwards again. Each
part moves you along a circle: that is how matching circuits were designed with a pencil, and how most engineers still
think about them.

## A coupler on a circuit board

On a board, a line is a strip of copper above a plane of copper, a **microstrip**. Its width sets the impedance. Four
strips, each a quarter of a wave long, make a **branch-line coupler**. It splits a signal into two equal halves, and
leaves the fourth port alone:

```text
port 1 ==== wide ==== port 2
   |                     |
 narrow               narrow
   |                     |
port 4 ==== wide ==== port 3
```

```spice deck
Branch-line coupler of microstrip on alumina
V1 p1 0 portnum 1 z0 50
V2 p2 0 portnum 2 z0 50
V3 p3 0 portnum 3 z0 50
V4 p4 0 portnum 4 z0 50
A1 %hd(p1 0) %hd(p2 0) %vd(p1 0) %vd(p2 0) wide
A2 %hd(p4 0) %hd(p3 0) %vd(p4 0) %vd(p3 0) wide
A3 %hd(p1 0) %hd(p4 0) %vd(p1 0) %vd(p4 0) narrow
A4 %hd(p2 0) %hd(p3 0) %vd(p2 0) %vd(p3 0) narrow
.model wide   mlin(w=1.155m l=5.622m h=0.635m er=9.8 t=10u rho=0.022u tand=2e-4)
.model narrow mlin(w=0.605m l=5.827m h=0.635m er=9.8 t=10u rho=0.022u tand=2e-4)
.sp lin 201 3g 7g
.meas sp through   find db(s_2_1) at=5g
.meas sp coupled   find db(s_3_1) at=5g
.meas sp isolation find db(s_4_1) at=5g
.meas sp match     find db(s_1_1) at=5g
.print sp s_1_1 s_2_1 s_3_1 s_4_1
.end
```

The model `mlin` takes what a workshop can measure: width `w` and length `l` of the strip, the height `h` of the board
and its material `er`, the thickness `t` of the metal and its losses. The two kinds of terms in the lines `A1` to `A4`
are the same ports twice, first to drive and then to measure them.

Half of the power is −3.01 dB. At 5 GHz port 2 gets −3.07 dB<!-- = through --> and port 3 −3.07 dB<!-- = coupled -->.
The missing 0.06 dB heat the copper and the board. Port 4 gets −49 dB<!-- = isolation -->: the two ways to it differ
by half a wave and cancel each other.

## Files of measurements

`ohmic run coupler.cir -o coupler.s4p` writes the S-parameters as a **Touchstone** file, the format of all instruments
and tools for high frequencies.

## Try it

- In the first circuit, make `R1` 50 and remove `L1` and `C1`, writing `V1 a 0 portnum 1 z0 50`. S11 is zero at every
  frequency, which is −∞ dB.
  <!-- try: circuit 1: with V1 a 0 portnum 1 z0 50 ; R1 a 0 50 and without L1 ; C1 -->
- Exchange the two parts: a capacitor in series and a coil to ground can match as well. What changes for direct
  current?
  <!-- try: circuit 1: with C1 p1 a 1.838p ; L1 a 0 18.38n -->
- Make all strips of the coupler 5 % longer. To which frequency does it move?
  <!-- try: circuit 2: with .model wide mlin(w=1.155m l=5.903m h=0.635m er=9.8 t=10u rho=0.022u tand=2e-4) ; .model narrow mlin(w=0.605m l=6.118m h=0.635m er=9.8 t=10u rho=0.022u tand=2e-4) -->

## Question

S11 of an amplifier is −6 dB. Which part of the power enters it?

<!-- ask Power that enters in % within 2 %: 74.9 -->

<details>
<summary>Answer</summary>

−6 dB is a quarter of the power that comes back, so three quarters enter. For a wave that is Γ = 0.5, as from a
resistance of 150 Ω or of 16.7 Ω. S11 in decibels does not tell which of the two. The Smith chart does: the first lies
right of the centre, the second left.

</details>

The guide has [S-parameters](../guide/analyses.md#s-parameters) with noise, and the other [microstrip
parts](../guide/mixed-signal.md#lines-and-microstrip).
