# Lines and reflections

A signal needs time to travel, about 5 ns for a metre of cable. If this is not much shorter than its edges, a wire is
a **transmission line**. After this lesson you can predict its echoes, and get rid of them.

## Echoes on a cable

A line has an impedance of its own, here 50 Ω. A step that enters it does not know yet what is at the far end. It sees
only the line, and the line acts like a resistor.

![A pulse source with 10 Ω in series drives one end of a transmission line of 50 Ω and 5 ns. The other end has only 1 MΩ to ground.](cable.svg)

```spice deck
Echoes on a cable
V1 in 0   pulse(0 5 1n 0.1n 0.1n 100n 200n)
R1 in a   10
T1 a  0   b 0 z0=50 td=5n
R2 b  0   1meg
.tran 50p 60n 0 50p
.meas tran first  find v(b) at=8n
.meas tran second find v(b) at=18n
.print tran v(a) v(b)
.end
```

<!-- slide: R1 in a [5 to 200] -->
<!-- slide: R2 b 0 [10 to 1meg] -->

`T1 a 0 b 0` lists both ends, each with its signal and its return. `z0` is the impedance and `td` the delay.

The 5 V arrive as 8.33 V<!-- = first --> at the far end, and 10 ns later there are 2.78 V<!-- = second -->.

### By hand

At first the line acts like 50 Ω, so a wave of 5 V · 50 / 60 = 4.17 V sets off. What comes back from an end with the
resistance R is the wave times the **reflection coefficient**

Γ = (R − 50 Ω) / (R + 50 Ω).

At the open end it is 1. The wave and its echo add up to 8.33 V. At the source it is (10 − 50) / (10 + 50) = −2/3: the
echo turns around, reduced and upside down, and so on until everything has come to rest at 5 V.

| End of the line | Γ | Echo |
| --- | --- | --- |
| Open | 1 | The whole wave |
| 50 Ω | 0 | None |
| Short circuit | −1 | The whole wave, upside down |

So there are two cures. Make the resistance at the **source** 50 Ω, and the echo from the far end is swallowed when it
returns. Or put 50 Ω at the **far end**, and no echo begins. The first costs no power at rest, the second gives a
clean signal along the whole line.

## Where two lines meet

An echo also comes from the middle, wherever the impedance changes: at a plug, or where a trace on a board becomes
wider.

```spice deck
From a line of 50 ohms to one of 75
V1 in 0 pulse(0 2 1n 0.1n 0.1n 100n 200n)
R1 in a 50
T1 a  0 m 0 z0=50 td=5n
T2 m  0 b 0 z0=75 td=5n
R2 b  0 75
.tran 50p 40n 0 50p
.meas tran sent   find v(a) at=5n
.meas tran back   find v(a) at=15n
.meas tran passed find v(b) at=15n
.meas tran late   find v(a) at=25n
.print tran v(a) v(b)
.end
```

<!-- slide Impedance of T2 in Ω: T2 m 0 b 0 z0=[25 to 150] td=5n -->

A wave of 1.00 V<!-- = sent --> sets off. At the joint, Γ = (75 − 50) / (75 + 50) = 0.2, so 0.2 V come back, and 1.2 V
go on. After 10 ns the source sees 1.20 V<!-- = back -->, and the far end gets 1.20 V<!-- = passed -->. There the 75 Ω
swallow it, and nothing more happens: `late` is 1.20 V<!-- = late -->, too.

This is how faults in cables are found. The time of the echo tells the place, and its size what is wrong there. The
instrument is called a time domain reflectometer.

## A line that transforms

A sine meets its own echo. At the frequency where the line is a **quarter of a wavelength** long, the echo needs half
a period for the way there and back, and arrives exactly opposite. A high resistance at the end then looks like a low
one at the beginning.

```spice deck
A quarter of a wave turns 100 ohms into 25
V1 a 0 dc 0 ac 1
T1 a 0 b 0 z0=50 td=2.5n
R1 b 0 100
.ac lin 400 1meg 400meg
.meas ac quarter find im(v1) at=100meg
.meas ac half    find im(v1) at=200meg
.print ac i(v1)
.end
```

<!-- slide: R1 b 0 [10 to 250] -->

The delay of 2.5 ns is a quarter of the period at 100 MHz. The source of 1 V then delivers 40.0 mA<!-- = quarter -->:
it sees 25 Ω, which is 50² / 100. At 200 MHz, half a wave, it is 10.0 mA<!-- = half -->, and the line seems not to be
there.

## Try it

- Set `R1` of the first circuit to 50, then set it back and set `R2` to 50. Both end the echoes. Compare the voltages
  at `b`.
  <!-- try: circuit 1: with R1 in a 50 -->
  <!-- try: circuit 1: with R2 b 0 50 -->
- Give the first pulse edges of 20 ns, `pulse(0 5 1n 20n 20n 100n 200n)`. The echoes nearly vanish. When may you
  ignore that a wire is a line?
  <!-- try: circuit 1: with V1 in 0 pulse(0 5 1n 20n 20n 100n 200n) -->
- Put a capacitor of 10 pF from `b` to ground, as the input of a chip has one.
  <!-- try: circuit 1: adding C1 b 0 10p -->

## Question

In the second circuit, `T2` is damaged at its end and its 75 Ω are missing. What does the source see, and when?

<!-- ask Voltage after 20 ns in V within 3 %: circuit 2: late with R2 b 0 1g -->

<details>
<summary>Answer</summary>

At first the same: 1 V, and 1.2 V after 10 ns. The wave of 1.2 V reaches the open end after 10 ns, doubles there, and
its echo of 1.2 V travels back. At the joint the part 1 − 0.2 = 0.8 of it passes into the first line, which is 0.96 V.
So after 20 ns the source sees 1.2 V + 0.96 V = 2.16 V. In the simulation it is
2.16 V<!-- = circuit 2: late with R2 b 0 1g -->.

</details>

Lines with losses, coupled lines and lines on circuit boards are in the
[guide](../guide/netlist.md#transmission-lines).
