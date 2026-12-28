# Op-amps and feedback

An operational amplifier, or op-amp, has a huge gain that nobody knows exactly. Feedback turns it into a small gain
that everybody knows. After this lesson you can do that, and pack a circuit into a **subcircuit** to use it like a
part.

![An op-amp. The 0.1 V source drives its plus input. A 9 kΩ resistor leads from the output to its minus input, and a 1 kΩ resistor from there to ground.](feedback.svg)

```spice deck
A non-inverting amplifier
.subckt opamp plus minus out gain=100k pole=10
Rin  plus minus 1meg
G1   0 x plus minus 1m
R1   x 0 {gain/1m}
C1   x 0 {1m/(2*pi*gain*pole)}
E1   y 0 x 0 1
Rout y out 50
.ends

V1 in  0  dc 0.1 ac 1
X1 in  fb out opamp
R1 fb  0  1k
R2 out fb 9k
.op
.ac dec 20 10 10meg
.meas ac low    find vm(out) at=10
.meas ac corner when vm(out)=7.07
.print ac v(out) v(fb)
.end
```

<!-- slide: R2 out fb [1k to 100k] -->

## The subcircuit

SPICE has no op-amp of its own, so this one is made of simple parts between `.subckt` and `.ends`. The first line
gives its name, its outer nodes, and parameters with their default values.

- `G1` is a current source controlled by a voltage: 1 mA for each volt between `plus` and `minus`.
- `R1` turns this current into a voltage 100,000 times as large. An expression in braces, such as `{gain/1m}`, is worked
  out before the simulation.
- `C1` lets the gain fall above 10 Hz, as in real op-amps.
- `E1` is a voltage source controlled by a voltage. It passes the voltage of `x` on, so that the load does not disturb
  it.

`X1 in fb out opamp` puts one of them into the circuit. The nodes are in the order of the first line. To change a
parameter, add for example `gain=1meg` at the end. Nodes and parts inside have names of their own that clash with
nothing outside: the inner `R1` is not the outer one. From outside, its node `x` is called `x1.x`.

## By hand

The op-amp multiplies the voltage between its inputs by 100,000. For a sensible output, that voltage must be nearly
zero. So `fb` follows `in`, and because `R1` and `R2` divide the output by ten, the output must be ten times the
input. **The gain is 1 + R2 / R1**, and the op-amp does not appear in it.

The simulation gives `v(out)` = 0.9999 V<!-- = op v(out) --> for 0.1 V. The missing 0.0001 V are the price of a gain
that is large and not infinite: 10 / 100,000 is a hundredth of a percent.

## Gain against bandwidth

Look at the magnitude. `v(fb)` is always a tenth of `v(out)`, which is 20 dB less. The gain is flat at
10.00<!-- = low --> and then falls. The corner is at 99.4 kHz<!-- = corner -->.

By hand: the op-amp alone has a gain of 100,000 up to 10 Hz, and above that ten times less for each decade. So the
product of gain and frequency is always 1 MHz, and a gain of 10 is available up to 100 kHz.

## The limits of the supply

The first model knows no limits. A real op-amp cannot deliver more than its supply. This one stops at 12 V, thanks to
`tanh`, a function that is straight in the middle and flat at both ends:

```spice deck
An inverting amplifier meets its supply
.subckt opamp plus minus out gain=100k limit=12
Rin plus minus 1meg
B1  out  0 v={limit*tanh(gain*v(plus,minus)/limit)}
.ends

.param r=10k
V1 in 0   sin(0 1 1k)
R1 in fb  1k
R2 fb out {r}
X1 0  fb  out opamp
.tran 5u 2m 0 5u
.step param r list 5k 10k 20k
.meas tran top max v(out)
.print tran v(out)
.end
```

<!-- slide Amplitude in V: V1 in 0 sin(0 [0.1 to 2] 1k) -->

`B1` is a source whose voltage is any expression of other voltages. In this circuit the input goes to the minus side,
so the gain is −R2 / R1, and a rising input gives a falling output.

With 5k and 10k the output reaches 5.00 V<!-- = top --> and 10.0 V<!-- = top point 1 -->. With 20k it should be 20 V,
but it ends flat at 12.0 V<!-- = top point 2 -->. This is called **clipping**.

## Try it

- Write `gain=1k` behind `opamp` in the line of the first `X1`. How far is the output from 1 V now?
  <!-- try: circuit 1: with X1 in fb out opamp gain=1k -->
- Remove `R1` of the first circuit and set `R2` to 1. The output follows the input almost exactly. What is such a
  *voltage follower* good for?
  <!-- try: circuit 1: with R2 out fb 1 and without R1 fb 0 -->

## Question

Which bandwidth does the first amplifier have with a gain of 100, when `R2` is 99k?

<!-- ask Bandwidth in Hz within 5 %: circuit 1: corner with R2 out fb 99k ; .meas ac corner when vm(out)=70.7 -->

<details>
<summary>Answer</summary>

The product stays at 1 MHz, so about 10 kHz. To measure it, change the target to 70.7 as well:
9.98 kHz<!-- = circuit 1: corner with R2 out fb 99k ; .meas ac corner when vm(out)=70.7 -->. If you need both the gain
and 100 kHz, use two amplifiers in a row or a faster op-amp.

</details>
