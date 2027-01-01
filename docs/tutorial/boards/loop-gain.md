# Will it oscillate?

A regulator compares its output with a reference and corrects it. If the correction comes too late, it pushes at the wrong moment, and
the output swings by itself. After this lesson you can measure how far a circuit is from that, and repair one that does it.

## A cheaper capacitor

C1 of our [regulator](drawing.md) is an electrolytic capacitor of 47 uF with 0.2 Ω inside. Somebody replaces it with a ceramic one: 22 uF, smaller,
and nearly without resistance. It looks like an improvement.

```spice file=regulator.lib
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
The regulator with a ceramic capacitor
.include "regulator.lib"
V1  in   0    12
M1  in   gate out NF60
R3  in   gate 1k
XU1 gate 0    ref VR25
* A source of 0 V in the wire that leads back
Vloop out sense 0
R1  sense ref 3.3k
R2  ref  0    10k
C1  out  c    22u
R4  c    0    5m
RL  out  0    11
I1  out  0    pulse(0 0.2 0.2m 1u 1u 1)
.stb Vloop dec 20 100 10meg
.tran 0.2u 0.5m 0 0.2u
.meas stbinfo margin    find phase_margin
.meas stbinfo crossover find phase_margin_frequency
.meas tran    swing     pp v(out) from=0.4m
.meas tran    dip       min v(out)
.print tran v(out)
.print stb  db(loop_gain) phase
.end
```

```text output
warning: stb: the circuit is not stable: a small disturbance of its operating point grows, whatever the margins say
```

The load changes at 0.2 ms, and from then on the output swings by 2.9 V<!-- = swing -->, for ever. A chip for 3.3 V would not survive that. At an
operating point or in a slow sweep you would have seen nothing.

## The gain of the loop

Follow a small change around the loop: from the output over R1 to `ref`, through U1 to the gate, and through M1 back to the output. How much larger it is
when it returns is the **loop gain**. Two things count:

- At low frequencies the gain is large, and it works against the change. That is what makes the output exact.
- Each capacitor on the way makes the signal smaller and later as the frequency rises. If it is late by half a turn, 180 degrees, and still as large as it was,
  it drives itself.

`.stb` measures this without cutting the loop. Put a source of 0 V into the wire that carries the signal, here `Vloop`, and name it. The result in short is the
**phase margin**: how many degrees are left at the frequency where the loop gain is 1.

| Phase margin | The circuit |
| --- | --- |
| below 0 | swings by itself |
| 20 degrees | rings for a long time after every change |
| 45 degrees | rings a little |
| 60 degrees and more | is calm |

Here it is −32 degrees<!-- = margin --> at 221 kHz<!-- = crossover -->.

With the old capacitor it was 26 degrees<!-- = margin with C1 out c 47u ; R4 c 0 0.2 -->. The regulator that we took for good was ringing, too, only for a
short time. The 0.2 Ω saved it: above 17 kHz the electrolytic capacitor is a resistor, and a resistor does not delay anything.

## Slow it down on purpose

The usual cure is a capacitor from the gate to `ref`. It makes U1 slow in a controlled way, so that the gain is below 1 before the other delays count. A
resistor in series with it, Rc, gives back some phase, as the 0.2 Ω did:

```spice deck
The regulator with a compensation
.include "regulator.lib"
V1  in   0    12
M1  in   gate out NF60
R3  in   gate 1k
XU1 gate 0    ref VR25
Vloop out sense 0
R1  sense ref 3.3k
R2  ref  0    10k
Rc  gate x    1k
Cc  x    ref  10n
C1  out  c    22u
R4  c    0    5m
RL  out  0    11
I1  out  0    pulse(0 0.2 0.2m 1u 1u 1)
.stb Vloop dec 20 100 10meg
.tran 0.2u 0.5m 0 0.2u
.meas stbinfo margin    find phase_margin
.meas stbinfo crossover find phase_margin_frequency
.meas tran    swing     pp v(out) from=0.4m
.meas tran    dip       min v(out)
.print tran v(out)
.print stb  db(loop_gain) phase
.end
```

<!-- slide: Cc x ref [100p to 100n] -->

The margin is 92 degrees<!-- = margin -->, and the output is calm. The price: the loop gain is 1 at 4.7 kHz<!-- = crossover --> already, so a fast change of the load is not
corrected in time. The output falls to 3.284 V<!-- = dip -->, where the first regulator had 3.32 V.

## Try it

- Take out the capacitor Cc. The warning is back.
  <!-- try: circuit 2: without Cc -->
- A smaller Cc makes the loop faster again. With 1 nF the margin is only 44 degrees<!-- = circuit 2: margin with Cc x ref 1n -->.

## Question

At night the board sleeps and takes 1 mA instead of 0.3 A: RL is 3.3 kΩ. Is the second regulator still calm?

<!-- ask Phase margin in degrees within 5 %: circuit 2: margin with RL out 0 3.3k -->

<details>
<summary>Answer</summary>

No. The margin is only 14 degrees<!-- = circuit 2: margin with RL out 0 3.3k -->, and the output falls to
3.14 V<!-- = circuit 2: dip with RL out 0 3.3k --> when the board wakes up. With 1 mA M1 hardly conducts, so C1 makes the output follow more slowly, and one more delay comes into
the range where the loop gain is above 1.

So a loop has to be measured at the smallest load as well as at the largest. Which Rc and Cc are good for both? The lesson after the next one lets the
[computer look for them](parts-search.md).

</details>

The guide has more about [where the source goes](../../guide/analyses.md#loop-gain), and about amplifiers with several loops.
