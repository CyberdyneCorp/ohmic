# From chip to chip

Two chips on a board, 15 cm of trace between them, and a clock that arrives with bumps. Will it work? The makers of
the chips do not give away their transistors, but they give an **IBIS file**. After this lesson you can put such a file
into a circuit, read an echo at the receiver, end it with one resistor, and check that this also holds for the
slowest and the fastest chip.

## What a maker tells about a pin

An IBIS file has tables. How much current does the output take at each voltage while it pulls down, and while it pulls
up? How fast are its edges? What does the input do? The package of the chip is in there, too. This one was made up for
the lesson:

```ibis file=board.ibs
[IBIS Ver]      4.2
[File Name]     board.ibs
[Component]     Demo
[Manufacturer]  Ohmic
[Package]       | typ   min     max
R_pkg           100m    80m     120m
L_pkg           3nH     2.5nH   3.5nH
C_pkg           0.6pF   0.5pF   0.7pF
[Pin]  signal   model
1      CLK      OUTPUT
2      RX       INPUT
[Model Selector] OUTPUT
FAST            edges of 0.4 ns
GENTLE          edges of 2 ns
|
[Model]         FAST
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
[Model]         GENTLE
Model_type      Output
C_comp          2.6pF   2.7pF   2.5pF
[Voltage Range] 3.3V    3.0V    3.6V
[Pulldown]
-3.3            -78m    -66m    -90m
 0.0              0m      0m      0m
 0.5             25m     18m     33m
 1.0             41m     29m     56m
 2.0             54m     37m     74m
 6.6             80m     60m    100m
[Pullup]
-3.3             90m     80m     96m
 0.0              0m      0m      0m
 0.5            -25m    -17m    -34m
 1.0            -44m    -30m    -60m
 2.0            -64m    -41m    -93m
 6.6            -95m    -65m   -140m
[Ramp]
R_load = 50
dV/dt_r         1.36/2n     1.04/3n     1.64/1.5n
dV/dt_f         1.36/2n     1.04/3n     1.64/1.5n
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

Every value stands there three times: `typ`, `min` with a slow and hot chip at a low supply, and `max` with a fast and
cold one at a high supply. Look at the row `0.5` of `[Pulldown]`: 25 mA at 0.5 V, so this output acts like 20 Ω near
ground.

`[Model Selector]` says that pin 1 has two settings, as many chips let you choose in a register. `FAST` and `GENTLE`
have the same currents, but edges of 0.4 ns and 2 ns.

## Driver, trace, receiver

![A clock source sets the input of the driver B1. Its pin drives a line of 50 Ω and 1 ns, at whose end the receiver B2 stands. Both chips have the supply vdd and ground.](board.svg)

```spice deck
From chip to chip over 15 cm
V1 in  0  pulse(0 1 1n 0.1n 0.1n 15n 30n)
B1 vdd 0  pin in     file="board.ibs" pin=1 model=FAST
T1 pin 0  rx  0      z0=50 td=1n
B2 vdd 0  rx  level  file="board.ibs" pin=2
.tran 50p 30n 0 50p
.meas tran peak max v(rx)
.meas tran low  min v(rx)
.meas tran late trig v(in) val=0.5 rise=1 targ v(level) val=0.5 rise=1
.print tran v(pin) v(rx) v(level)
.end
```

<!-- slide Delay of the trace in ns: T1 pin 0 rx 0 z0=50 td=[0.1 to 2]n -->

A `B` with `file=` is a chip. The nodes of the driver are its supply, its ground, its pin and what it shall send. That
is 0 or 1, not a voltage of the chip. The receiver has its rails, its pin, and a node that shows what it
understands. The chips bring their own supply, so `vdd` needs no source.

The supply is 3.3 V, but the receiver sees 4.06 V<!-- = peak -->. After the falling edge it sees
−0.72 V<!-- = low -->. This is the echo from the [last lesson](lines.md): the input of a chip is nearly an open end, where
the wave doubles, and an output of some 20 Ω sends almost half of what comes back out again, upside down. The clamps of
the receiver cut off the highest bumps, but they are there for accidents and not for every edge.

`level` changes 1.66 ns<!-- = late --> after the clock: 1 ns for the trace, and the rest for the edge and the packages.

## One resistor

The driver and a resistor behind it should make 50 Ω together. By hand: 0.5 V / 25 mA is 20 Ω, both when it pulls down
and when it pulls up. Further on in the tables the current grows more slowly, and 1 V / 44 mA is 23 Ω. So about 28 Ω
are missing:

```spice deck
One resistor beside the driver
.param corner=0
V1 in  0  pulse(0 1 1n 0.1n 0.1n 15n 30n)
B1 vdd 0  pin in     file="board.ibs" pin=1 model=FAST typ={corner}
Rs pin a  28
T1 a   0  rx  0      z0=50 td=1n
B2 vdd 0  rx  level  file="board.ibs" pin=2 typ={corner}
.tran 50p 30n 0 50p
.meas tran peak max v(rx)
.meas tran low  min v(rx)
.meas tran late trig v(in) val=0.5 rise=1 targ v(level) val=0.5 rise=1
.print tran v(pin) v(rx) v(level)
.end
```

<!-- slide: Rs pin a [1 to 100] -->

Now the receiver sees at most 3.41 V<!-- = peak -->, and −0.10 V<!-- = low --> below. The clock arrives after
1.75 ns<!-- = late -->, not even 0.1 ns later. The resistor belongs close to the driver: only there does the echo meet it
right at the end of the line.

Too much is not good either. With 100 Ω the wave that sets off is too small. The receiver waits on a step
in the middle until the echo has been to the driver and back.

## Three corners

No chip on your board is the typical one. `typ={corner}` takes the column of the file: 0 is `typ`, 1 is `min` and 2 is
`max`. Every board you build has to work with all of them.

- The slow chip has no bumps at all, but the clock comes after 2.29 ns<!-- = circuit 2: late with .param corner=1 -->.
  <!-- try: circuit 2: with .param corner=1 -->
- The fast one has more bumps, since its output has only 15 Ω, and the 28 Ω no longer make 50. The peak is
  3.97 V<!-- = circuit 2: peak with .param corner=2 --> at a supply of 3.6 V.
  <!-- try: circuit 2: with .param corner=2 -->

One resistor cannot be right for all three. One that is right for `typ` does fairly well in both others.

## Try it

- Set the output of the first circuit to `GENTLE`. The bumps get smaller, but do not go away: an edge of 2 ns still
  is not long beside the 2 ns that an echo needs.
  <!-- try: circuit 1: with B1 vdd 0 pin in file="board.ibs" pin=1 model=GENTLE -->
- Do the same with a trace of 3 cm, which has 0.2 ns. Now no resistor is needed. Slow edges cost nothing if nobody waits
  for them.
  <!-- try: circuit 1: with B1 vdd 0 pin in file="board.ibs" pin=1 model=GENTLE ; T1 pin 0 rx 0 z0=50 td=0.2n -->
- Take 100 Ω for `Rs` in the second circuit, and look for the step at the receiver.
  <!-- try: circuit 2: with Rs pin a 100 -->

## Question

A colleague wants the resistor at the other end: 50 Ω from the receiver to ground, and none at the driver.

```spice deck
50 ohms at the receiver
.param corner=0
V1 in  0  pulse(0 1 1n 0.1n 0.1n 15n 30n)
B1 vdd 0  pin in     file="board.ibs" pin=1 model=FAST typ={corner}
T1 pin 0  rx  0      z0=50 td=1n
Rt rx  0  50
B2 vdd 0  rx  level  file="board.ibs" pin=2 typ={corner}
.tran 50p 30n 0 50p
.meas tran high find v(rx) at=14n
.print tran v(pin) v(rx) v(level)
.end
```

The echo is gone. A receiver with `Vinh = 2.0V` takes anything above 2 V as high. What voltage has the high level in the
slow corner, and does the clock arrive?

<!-- ask High level in V within 3 %: circuit 3: high with .param corner=1 -->

<details>
<summary>Answer</summary>

The 50 Ω draw a direct current, and the output has to deliver it. In the column `min` of `[Pullup]` the supply is
3.0 V. At 1 V below it, the pin is at 2 V and the load wants 40 mA, but the output has only 30 mA. At 1.3 V below, it
has 33 mA and the load wants 34 mA. So they meet near 1.7 V. The simulation says
1.68 V<!-- = circuit 3: high with .param corner=1 -->.

That is below 2 V: `level` stays at 0 and the clock never arrives. With the typical chip there are
2.25 V<!-- = circuit 3: high -->, and everything seems fine. This is what corners are for.

</details>

## Two wires for one signal

Faster links use two traces side by side. One driver moves its two pins in opposite directions, 100 Ω join the far ends, and the receiver looks only at the difference. Noise that both traces catch
drops out. In a file the table `[Diff Pin]` names such pins, and `pair=1` in place of `pin=1` makes both of them one part, with one node more:

```text
B1 vdd 0  p n  in    file="chip.ibs" pair=1
```

The example [`pair_line.cir`](../../examples/ibis/pair_line.cir) sends random bits this way. Change its resistor at the end to 50 Ω, and see how much less is left of each bit.

The guide says what the simulator takes from [IBIS files](../guide/ibis.md), and how to get from a file to a netlist.
