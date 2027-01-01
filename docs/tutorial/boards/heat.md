# Heat and short circuits

The regulator takes 12 V and gives 3.3 V. Where does the rest go? Into the transistor, as heat. After this lesson you can say how hot it gets, choose its heat sink, and
find out whether it lives through a short circuit.

## The limits from the data sheet

A model describes what a part does, not what it stands. So we copy the limits from the data sheet of NF60 to the model. This is the table *Absolute Maximum Ratings*, the
thermal resistance, and the diagram *Safe Operating Area*:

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

* NF60: a power MOSFET for 60 V, now with its heat and its limits
.model NF60 vdmos nchan vto=2.8 kp=12 rd=30m rs=10m rg=5 lambda=3m
+ cgs=0.6n cgdmax=0.6n cgdmin=40p cjo=0.4n is=10p tcvth=5m
* From the chip to the case: 2.5 K/W. The way from there to the air is in the circuit
+ rthjc=2.5 cthj=2m rthca=1meg
* Volts, volts, amperes and degrees
+ vds_max=60 vgs_max=20 id_max=12 te_max=150
* Voltage,current at the corners of each curve: for ever, and for pulses of 10 ms and 1 ms
.soa NF60 dc  4,12 60,0.8
.soa NF60 10m 3,40 60,2
.soa NF60 1m  8,50 60,6
```

## How hot does it get?

By hand: M1 has 12 V − 3.3 V = 8.7 V and 0.3 A, so it makes 2.6 W of heat. Heat flows like a current. A **thermal resistance** of 1 K/W means that the heat of one watt needs a
difference of one degree. So a heat sink is a resistor, a temperature is a voltage, and a watt is an ampere:

```spice deck
The regulator with its heat sink
.include "regulator.lib"
V1   in   0    12
M1   in   gate out tj case NF60 thermal
R3   in   gate 1k
XU1  gate 0    ref VR25
R1   out  ref  3.24k
R2   ref  0    10k
RL   out  0    11
* From the case through an insulating pad into the heat sink, and from there into air of 40 degrees
Rpad  case sink 1
Rsink sink air  15
Vair  air  0    40
.op
.losses
.ratings derate=0.8
.meas op      chip   find v(tj)
.meas losses  heat   find loss(m1)
.meas ratings stress find use(m1,te_max)
.end
```

<!-- slide Heat sink in K/W: Rsink sink air [1 to 100] -->

The word `thermal` in the line of M1 gives the transistor two more nodes, for the temperature of its chip and of its case. `.losses` makes a table of what every part turns into heat:

```text output
m1        2.61839 W
rl        997.62 mW
```

The chip gets 88 degrees<!-- = chip --> hot: 2.62 W<!-- = heat --> · (2.5 + 1 + 15) K/W = 48 degrees above the air.

`.ratings` compares everything with the limits. `derate=0.8` allows only 80 % of each, because a part that always works at its limit does not live long:

```text output
m1       te_max  59.0 %  88.4394 °C  150 °C  pass
m1          soa  14.5 %   8.68732 V    60 V  pass
```

- Without a heat sink, the transistor stands in the air with some 60 K/W. The chip would be at 206 degrees<!-- = chip with Rsink sink air 60 -->, and the table says `FAIL`.
- The board makes 1 W of use and 2.6 W of heat. For more than some watts people take a converter that switches, like the one in
  [another lesson](../verilog-ams/buck-converter.md).

## A short circuit

Someone drops a screwdriver, and the output touches ground. Now U1 sees no voltage at `ref` and lets the gate go up as far as it can. Nothing limits the current but the
transistor itself:

```spice deck
A short circuit at the output
.include "regulator.lib"
V1   in   0    12
M1   in   gate src tj case NF60 thermal
Rs   src  out  1m
R3   in   gate 1k
XU1  gate 0    ref VR25
R1   out  ref  3.24k
R2   ref  0    10k
Rc   gate x    18k
Cc   x    ref  10n
C1   out  c    22u
R4   c    0    5m
RL   out  0    11
* The screwdriver: after 1 ms, for 10 ms
S1   out  0    touch 0 metal
Vt   touch 0   pulse(0 1 1m 1u 1u 10m 1)
.model metal sw(vt=0.5 ron=20m roff=1meg)
Rpad  case sink 1
Csink sink 0    5
Rsink sink air  15
Vair  air  0    40
.tran 10u 14m
.losses
.ratings derate=0.8
.meas losses  energy find energy(m1)
.meas ratings stress find worst
.meas ratings chip   find value(m1,te_max)
.meas ratings most   find value(m1,id_max)
.print tran v(out) i(V1) v(tj)
.end
```

The current rises to 115 A<!-- = most -->, where 12 A are allowed. After ten milliseconds the chip would be at
616 degrees<!-- = chip -->. It has melted long before. Silicon at this temperature
conducts whatever the gate does: through the body diode, `i(V1)` in the plot rises to several hundred amperes. The model goes on, as it does not know that it is dead, and only the table of the ratings tells you:

```text output
m1       id_max  959.1 %   115.092 A       12 A  1.00588 ms  FAIL
m1       te_max  410.6 %  615.935 °C     150 °C  11.0013 ms  FAIL
```

## A limit for the current

Two parts help. **Rs** of 1 Ω carries the current, and the transistor **Q2** looks at its voltage. At 0.65 V, which is 0.65 A, Q2 conducts and pulls the gate towards the output:

```spice deck
A short circuit, with a limit for the current
.include "regulator.lib"
V1   in   0    12
M1   in   gate src tj case NF60 thermal
Rs   src  out  1
Q2   gate src  out small
.model small npn(is=10f bf=200)
R3   in   gate 1k
XU1  gate 0    ref VR25
R1   out  ref  3.24k
R2   ref  0    10k
Rc   gate x    18k
Cc   x    ref  10n
C1   out  c    22u
R4   c    0    5m
RL   out  0    11
S1   out  0    touch 0 metal
Vt   touch 0   pulse(0 1 1m 1u 1u 10m 1)
.model metal sw(vt=0.5 ron=20m roff=1meg)
Rpad  case sink 1
Csink sink 0    5
Rsink sink air  15
Vair  air  0    40
.tran 10u 14m
.losses
.ratings derate=0.8
.meas losses  energy find energy(m1)
.meas ratings stress find worst
.meas ratings chip   find value(m1,te_max)
.meas ratings most   find value(m1,id_max)
.print tran v(out) i(V1) v(tj)
.end
```

<!-- slide: Rs src out [0.5 to 2] -->

Now the current stays at 0.71 A<!-- = most -->, and the chip gets to 101 degrees<!-- = chip -->. The worst rating is used to 67.5<!-- = stress --> percent, and everything passes.

Rs has a price: at 0.3 A it takes 0.3 V, so the input has to be that much higher, and it makes some heat of its own.

## What the ratings do not say

They know only what you wrote. Every table ends with a line of devices that were **not checked**, here Q2 and all others. And the curves of a data sheet hold for a case of 25 °C: a hot one stands less. The
guide says [how to correct them](../../guide/losses.md#the-safe-operating-area), how a pulse is judged, and how to put these limits into a [specification](limits.md).

## Question

The screwdriver stays there for an hour. How hot does the chip get?

<!-- ask Temperature in degrees within 5 %: 187 -->

<details>
<summary>Answer</summary>

After an hour the heat sink is warm, and the capacity of Csink does not count any more. M1 has nearly 12 V and 0.71 A, so about 8 W, and 8 W · 18.5 K/W = 147 degrees above the air: some
187 °C. That is too much. The limit of 0.71 A protects the transistor for some seconds and not for an hour. Real regulators also turn themselves off when they are hot, or take a smaller
current while the output is at 0.

</details>
