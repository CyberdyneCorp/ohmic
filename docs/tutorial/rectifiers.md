# Rectifiers

The mains deliver a sine, but electronics want a constant voltage. After this lesson you can turn one into the other,
and choose the capacitor for it.

## One diode

![A 10 V, 50 Hz source from in to ground, a diode from in to out, and a 1000 µF capacitor and a 100 Ω resistor from out to ground.](half-wave.svg)

`R1` stands for whatever uses the voltage. It is called the **load**.

```spice deck
Half-wave rectifier
V1 in  0   sin(0 10 50)
D1 in  out dpower
C1 out 0   1000u
R1 out 0   100
.model dpower d(is=1n n=1.8 rs=0.05)
.tran 50u 100m 0 50u
.meas tran top    max v(out) from=60m to=100m
.meas tran ripple pp  v(out) from=60m to=100m
.meas tran mean   avg v(out) from=60m to=100m
.meas tran peak   min i(v1)  from=60m to=100m
.meas tran start  min i(v1)
.print tran v(in) v(out)
.end
```

<!-- slide: C1 out 0 [220u to 4.7m] -->
<!-- slide: R1 out 0 [20 to 1k] -->

### What to look at

- The capacitor is charged at the top of each sine, to 9.11 V<!-- = top -->. That is the peak of 10 V less one diode.
  With 0.9 V the diode takes more than usual, because the current is large at this moment.
- Between two peaks, the diode blocks and the capacitor feeds the load alone. Its voltage falls. The difference between
  the highest and lowest value is the **ripple**: 1.48 V<!-- = ripple -->.
- The measurements only look at the time after 60 ms, when the circuit has settled.

### By hand

The mean voltage is 8.37 V<!-- = mean -->, so the load takes about 84 mA. For almost a whole period of 20 ms, the
capacitor delivers it. A current I changes the voltage of a capacitor by I · t / C = 84 mA · 20 ms / 1000 uF = 1.7 V.
The true value is a little smaller, since the diode begins to conduct before the period is over.

### What the formula does not show

Add `i(v1)` to the line of `.print`. The diode has to deliver in a short moment what the load uses in 20 ms. Its
current peaks reach 1.5 A, more than seventeen times the mean (`peak` is −1.47 A<!-- = peak -->). At switching on,
with an empty capacitor, it is even more: `start` is −3.08 A<!-- = start -->. Diodes and transformers fail when
somebody forgets this.
<!-- try: with .print tran v(in) v(out) i(v1) -->

## Four diodes

Half of the sine is lost so far. Four diodes in a **bridge** use both halves: whichever end of the source is higher is
connected to `out`.

![A 10 V, 50 Hz source between a and b. Diodes D1 and D2 lead from a and b to out, D3 and D4 from ground to a and b. A capacitor and a resistor go from out to ground.](full-wave.svg)

```spice deck
Bridge rectifier
V1 a   b   sin(0 10 50)
D1 a   out dpower
D2 b   out dpower
D3 0   a   dpower
D4 0   b   dpower
C1 out 0   1000u
R1 out 0   100
.model dpower d(is=1n n=1.8 rs=0.05)
.tran 50u 100m 0 50u
.meas tran top    max v(out) from=60m to=100m
.meas tran ripple pp  v(out) from=60m to=100m
.print tran v(a,b) v(out)
.end
```

<!-- slide: C1 out 0 [220u to 4.7m] -->
<!-- slide: R1 out 0 [20 to 1k] -->

`v(a,b)` is the voltage between two nodes. Neither end of this source is connected to ground.

- The capacitor is charged twice in a period, so the ripple is less than half: 0.63 V<!-- = ripple -->.
- The current now passes two diodes on its way, and the highest voltage is only 8.19 V<!-- = top -->.

## Try it

- Take the capacitor out by putting a `*` in front of its line. Now you see what the diodes alone do.
  <!-- try: without C1 -->
- Make the load ten times stronger, with `R1` 10. What happens to the ripple?
  <!-- try: with R1 out 0 10 -->

## Question

How large must `C1` of the first circuit be for a ripple of about 0.5 V?

<!-- ask C1 in F within 10 %: circuit 1: ripple is 0.5V with C1 out 0 [3300u] -->

<details>
<summary>Answer</summary>

Ripple and capacitance are inversely proportional. From 1.48 V to 0.5 V is a factor of three, so 3000 uF. The next
usual value is 3300 uF, and it gives 0.49 V<!-- = circuit 1: ripple with C1 out 0 3300u -->.

</details>
