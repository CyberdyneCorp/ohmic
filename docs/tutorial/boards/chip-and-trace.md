# A chip on the board

The supply is ready, so a chip can use it. It sends a clock over a trace to another chip. After this lesson you can put the model of a
digital pin on the supply that you built, and you know what the small capacitor beside every chip is for.

The lesson [From chip to chip](../board-signals.md) explains IBIS files, traces and echoes one by one. Here they meet the rest of the board.

## The file of the chip

The maker gives an **IBIS file** with tables for each kind of pin: the current at each voltage, and the speed of the edges. This one was made up, with one output and one input:

```ibis file=chips.ibs
[IBIS Ver]      4.2
[File Name]     chips.ibs
[Component]     Demo
[Manufacturer]  Ohmic
[Package]       | typ   min     max
R_pkg           100m    80m     120m
L_pkg           3nH     2.5nH   3.5nH
C_pkg           0.6pF   0.5pF   0.7pF
[Pin]  signal   model
1      CLK      OUTPUT
2      RX       INPUT
|
[Model]         OUTPUT
Model_type      Output
C_comp          2.6pF   2.7pF   2.5pF
[Voltage Range] 3.3V    3.0V    3.6V
[Pulldown]      | volts at the pin, and the current into it
-3.3            -78m    -66m    -90m
 0.0              0m      0m      0m
 0.5             25m     18m     33m
 1.0             41m     29m     56m
 2.0             54m     37m     74m
 6.6             80m     60m    100m
[Pullup]        | volts below the supply
-3.3             90m     80m     96m
 0.0              0m      0m      0m
 0.5            -25m    -17m    -34m
 1.0            -44m    -30m    -60m
 2.0            -64m    -41m    -93m
 6.6            -95m    -65m   -140m
[Ramp]
R_load = 50
dV/dt_r         1.36/0.4n   1.04/0.7n   1.64/0.25n
dV/dt_f         1.36/0.4n   1.04/0.7n   1.64/0.25n
|
[Model]         INPUT
Model_type      Input
Vinl = 0.8V
Vinh = 2.0V
C_comp          2.6pF   2.7pF   2.5pF
[Voltage Range] 3.3V    3.0V    3.6V
[GND Clamp]
-3.3            -170m   -170m   -170m
-0.7              -5m     -5m     -5m
-0.5               0m      0m      0m
 0.0               0m      0m      0m
[POWER Clamp]
-3.3             170m    170m    170m
-0.7               5m      5m      5m
-0.5               0m      0m      0m
 0.0               0m      0m      0m
[End]
```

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

## The whole board

```spice deck
A driver on the supply of the board
.include "regulator.lib"
.param rs=1m
* The regulator, with the values that the lessons found
V1  in   0    12
M1  in   gate out NF60
R3  in   gate 1k
XU1 gate 0    ref VR25
R1  out  ref  3.24k
R2  ref  0    10k
Rc  gate x    18k
Cc  x    ref  10n
C1  out  c    22u
R4  c    0    5m
RL  out  0    11
* 3 cm of copper to the driver, and a capacitor beside it
Lw  out  a    20n
Rw  a    vdd  20m
Cd  vdd  d    100n
Ld  d    dd   1n
Rd  dd   0    20m
* The clock inside the driver, its pin, 12 cm of trace, and the receiver
Vc  clk  0    pulse(0 1 20n 0.1n 0.1n 15n 30n)
B1  vdd  0    pin clk file="chips.ibs" pin=1 power=off
Rs  pin  t    {rs}
T1  t    0    rx 0 z0=50 td=0.8n
B2  vdd  0    rx level file="chips.ibs" pin=2 power=off
.tran 50p 80n 0 50p
.meas tran high  max v(rx)
.meas tran low   min v(rx)
.meas tran noise pp  v(vdd)
.print tran v(rx) v(vdd) v(level)
.end
```

<!-- slide Series resistor in ohms: .param rs=[1m to 60] -->

- `B1` is pin 1 of the file, the driver. `power=off` says that its supply is not an ideal one of its own, but node `vdd` of our circuit.
- `Lw` and `Rw` are the copper between the regulator and the chip. A centimetre of a thin trace has some 7 nH.
- `T1` is the trace to the receiver `B2`: 12 cm take 0.8 ns.

## The signal

The receiver sees up to 4.2 V<!-- = high -->, and down to −0.7 V<!-- = low -->. Its supply is 3.3 V. The edge arrives at an input that takes no current, is thrown back, and adds to
itself. Inputs have diodes against that, but these diodes are no place for a current at every edge.

A resistor at the driver ends the echo. The driver has some 20 Ω of its own, and the trace has 50 Ω, so about 30 Ω are missing. With 33 Ω the highest voltage is
3.4 V<!-- = high with .param rs=33 --> and the lowest is 0.0 V<!-- = low with .param rs=33 -->.
<!-- try: with .param rs=33 -->

## The supply

Now look at `v(vdd)`. At each edge the driver suddenly wants 40 mA, and the regulator is no help: its loop needs microseconds, as the lesson on [the loop](loop-gain.md) showed.
Even the 22 uF at its output are too far away, behind the 20 nH of the copper. The charge comes from `Cd`, the 100 nF beside the chip.

Its supply moves by 249 mV<!-- = noise --> all the same, and by 192 mV<!-- = noise with .param rs=33 --> with the resistor of 33 Ω.

Take the capacitor away. The supply swings by 3.4 V<!-- = noise without Cd -->, as much as the supply itself, and the chip stops working.
<!-- try: without Cd -->

So every digital chip gets its own 100 nF, as near as possible. This is the cheapest part on the board, and the one that is forgotten most.

## How far to trust this

The tables of an IBIS file are measured with a quiet supply. When the supply moves, the voltage at the pin is still good, but the bounce of the supply itself is only a rough
picture. The guide shows [how large the error was](../../guide/accuracy.md#buffers-from-ibis-files) against a cell of transistors. Use it to compare two boards, and not to promise
a number in millivolts.

## What you have now

One small board, and seven questions about it: [does it work](drawing.md), [are the models right](vendor-parts.md), [is it stable](loop-gain.md), [how many boards are good](limits.md),
[which values are best](parts-search.md), [does it survive](heat.md), and what its chips do to it. Ask them about your own.

## Question

`Cd` has 100 nF and an inductance of 1 nH in its legs and holes. Would a capacitor of 1 uF, in a larger package with 3 nH, be better?

<details>
<summary>Answer</summary>

No: the supply then moves by 671 mV<!-- = noise with Cd vdd d 1u ; Ld d dd 3n -->. For an edge of 0.4 ns the inductance counts and not the capacitance. A current that rises by
40 mA in 0.4 ns makes 0.1 V at 1 nH, and 0.3 V at 3 nH. Boards therefore have small capacitors near the pins, and large ones farther away for the slow changes.

</details>
