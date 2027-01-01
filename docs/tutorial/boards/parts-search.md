# Let the computer choose

The [lesson on the loop](loop-gain.md) ended with a question: which Rc and Cc keep the regulator calm with every load, and still correct it quickly? You could
try values for an hour. After this lesson you let the program do that, and you know why its answer needs a second look.

You need the [program](../../guide/getting-started.md) for the search. The circuit itself runs here.

## The circuit and its numbers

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
The loop of the regulator, awake or asleep
.include "regulator.lib"
.param vin=12 rload=11 rc=1k cc=10n
V1  in   0    {vin}
M1  in   gate out NF60
R3  in   gate 1k
XU1 gate 0    ref VR25
Vloop out sense 0
R1  sense ref 3.24k
R2  ref  0    10k
Rc  gate x    {rc}
Cc  x    ref  {cc}
C1  out  c    22u
R4  c    0    5m
RL  out  0    {rload}
I1  out  0    pulse(0 0.2 0.1m 1u 1u 1)
.stb Vloop dec 10 100 10meg
.tran 5u 0.4m
.meas stbinfo margin find phase_margin
.meas tran start find v(out) at=0.09m
.meas tran low   min v(out)
.meas tran dip   param='start-low'
.print tran v(out)
.end
```

<!-- saved as loop.cir -->

<!-- slide Rc in ohms: .param vin=12 rload=11 rc=[100 to 100k] cc=10n -->

Two numbers say how good it is. `margin` has to be large enough. `dip`, how far the output falls when the load takes 0.2 A more, should be small: it is
44 mV<!-- = dip --> here, and 188 mV<!-- = dip with .param vin=12 rload=3.3k rc=1k cc=10n --> when the board was asleep.

Move the slider. A larger Rc makes the dip smaller. Somewhere the margin goes down again, and with another load at another place.

## Ask for the best values

The specification is that of the [last lesson](limits.md) with two new statements:

```text file=search.spec
.title Compensation of the regulator
.netlist loop.cir
.condition rload=11,3.3k

.variable rc min=100 max=100k series=E12
.variable cc min=100p max=100n series=E6

.limit margin min=60 unit=deg
.minimize dip unit=V
```

- `.variable` names a value to find, with its range. `series=E12` allows only resistors that a shop has.
- `.limit` has to hold in every condition, here with the board awake and asleep.
- `.minimize` says what to make as small as possible among all values that keep the limits.

```sh
ohmic optimize search.spec
```

```text
Compensation of the regulator
  variable  value   min   max  scale
  rc          27k   100  100k  E12
  cc         6.8n  100p  100n  E6

  result  limit   required         worst       margin  where
  pass    margin  >= 60 deg  67.5801 deg  7.58008 deg  condition 2 (rload=3.3k)

Smallest dip: 37.6808 mV, condition 2 (rload=3.3k)

pass: every limit holds, after 196 simulations of 98 sets of values
The search found nothing better near these values. Another --seed may find a better optimum elsewhere.
To use the values: ohmic run loop.cir --param rc=27k --param cc=6.8n
```

After a second we have 27 kΩ and 6.8 nF. The dip is a fifth of what it was. Are we done?

## The gap in the question

The program did what we asked, and nothing else. We asked about two loads at 12 V and 27 °C. So check the answer under all conditions that the board will meet:

```text file=check.spec
.title The compensation under all conditions
.netlist loop.cir
.condition rload=6.6,11,3.3k vin=9,12,15 temper=-20,25,70
.limit margin min=60 unit=deg
.limit dip max=60m unit=V
```

```sh
ohmic verify check.spec --param rc=27k --param cc=6.8n
```

```text
The compensation under all conditions
  result  limit   required         worst        margin  where
  MISSED  margin  >= 60 deg  16.5091 deg  -43.4909 deg  condition 1 (rload=6.6, vin=9, temper=-20)
  pass    dip     <= 60 mV     39.127 mV     20.873 mV  condition 21 (rload=3.3k, vin=9, temper=70)

MISSED: 1 of 2 limits at 27 simulated points
To look at the worst point: ohmic verify check.spec --param rc=27k --param cc=6.8n --condition 1 --waveforms worst.raw
```

At 0.5 A and −20 °C the margin is only 17 degrees, which is a circuit that rings. With more current M1 is a stronger amplifier, and the loop becomes faster than
the rest can follow. The search went as close to this edge as we let it.

This happens with every optimiser: **it uses each gap in the question.** So put the worst conditions into it. The report names one. The other one is at the smallest
load, where the margin was small before, and hot:

```text file=better.spec
.title Compensation of the regulator, with its worst conditions
.netlist loop.cir
.condition rload=6.6,3.3k temper=-20,70 vin=9

.variable rc min=100 max=100k series=E12
.variable cc min=100p max=100n series=E6

.limit margin min=60 unit=deg
.minimize dip unit=V
```

```sh
ohmic optimize better.spec
```

```text
Compensation of the regulator, with its worst conditions
  variable  value   min   max  scale
  rc          18k   100  100k  E12
  cc          10n  100p  100n  E6

  result  limit   required         worst      margin  where
  pass    margin  >= 60 deg  61.1268 deg  1.1268 deg  condition 4 (rload=3.3k, temper=70, vin=9)

Smallest dip: 53.7521 mV, condition 4 (rload=3.3k, temper=70, vin=9)

pass: every limit holds, after 432 simulations of 108 sets of values
The search found nothing better near these values. Another --seed may find a better optimum elsewhere.
To use the values: ohmic run loop.cir --param rc=18k --param cc=10n
```

```sh
ohmic verify check.spec --param rc=18k --param cc=10n
```

```text
The compensation under all conditions
  result  limit   required         worst      margin  where
  pass    margin  >= 60 deg  61.1268 deg  1.1268 deg  condition 21 (rload=3.3k, vin=9, temper=70)
  pass    dip     <= 60 mV    53.7521 mV  6.24792 mV  condition 21 (rload=3.3k, vin=9, temper=70)

pass: 2 limits at 27 simulated points
```

Now all 27 conditions pass. The dip became larger, from 38 mV to 54 mV. That is the price for a circuit that also works in the cold.

## By hand

Rc and Cc make the capacitor invisible above a certain frequency: 1 / (2π · 18 kΩ · 10 nF) = 880 Hz. Above it, U1 and Rc work like an
amplifier with the gain Rc / (R1 ∥ R2) = 18 / 2.45, about 7, and no longer like an integrator. From 1 mA to 0.2 A, M1 needs some 0.2 V more between gate and
output. A seventh of this, nearly 30 mV, is what the output has to fall to get it. The rest is what C1 loses before the loop answers.

## Question

Why not simply take `.minimize dip` without the limit for the margin? The dip shows when the output rings, after all.

<details>
<summary>Answer</summary>

`dip` is only the lowest point after the step. It does not see what comes later: a circuit that rings for a long time can have a small first dip. With 27 kΩ and 6.8 nF at 0.5 A and −20 °C the dip is small, and
still the margin is only 17 degrees. Write a limit for everything that matters to you, or the search will find out what you forgot.

</details>

The guide to [finding values](../../guide/optimization.md) has all statements, what the search does, and how far to trust it.
