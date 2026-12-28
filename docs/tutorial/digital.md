# Digital circuits

A chip with a million gates cannot be simulated transistor by transistor, and rarely needs to be. After this lesson
you can use gates that only know 0 and 1, give them delays, and connect them to a circuit with voltages.

## A gate drives a wire

A **NAND** gate has a low output only when all its inputs are high. This one sits between two bridges, and its output
has to charge a wire of 50 pF:

```spice deck
A gate between two bridges
V1 a 0 pulse(0 5 10n 1n 1n 40n 80n)
V2 b 0 pulse(0 5 30n 1n 1n 40n 80n)
A1 [a b]   [da db] receiver
A2 [da db] y       gate
A3 [y]     [out]   driver
R1 out  load 100
C1 load 0    50p
.model receiver adc_bridge(in_low=1.5 in_high=3.5)
.model gate     d_nand(rise_delay=4n fall_delay=3n)
.model driver   dac_bridge(out_low=0 out_high=5 t_rise=1n t_fall=1n)
.tran 0.1n 160n
.meas tran inside trig v(db) val=0.5 rise=1 targ v(y)    val=0.5 fall=1
.meas tran whole  trig v(b)  val=2.5 rise=1 targ v(load) val=2.5 fall=1
.print tran v(load) da db y
.end
```

<!-- slide: C1 load 0 [10p to 100p] -->
<!-- slide Fall delay in s: .model gate d_nand(rise_delay=4n fall_delay=[1n to 15n]) -->

- Digital parts begin with the letter `A`. Their last word names a model, and the kind of model says what the part
  does: `d_nand` here.
- `[a b]` in brackets is a list, for parts with any number of inputs.
- `da`, `db` and `y` are **digital nodes**. They have no voltage, only the **levels** 0, 1 and *unknown*. The picture
  shows them as steps, one below the other.

A node is digital or analog, never both. Between the two stands a **bridge**:

| Bridge | Does |
| --- | --- |
| `adc_bridge` | Reads a voltage. Up to `in_low` it is 0, from `in_high` on it is 1, and unknown between them. This takes 1 ns if you do not say otherwise |
| `dac_bridge` | Makes a voltage: `out_low` or `out_high`, with edges of `t_rise` and `t_fall` |

### By hand

The gate alone needs 3.0 ns<!-- = inside -->, its `fall_delay`. From the input `b` to the voltage at the load it takes
1 ns for the bridge, 3 ns for the gate and 100 Ω · 50 pF · ln 2 = 3.5 ns for the wire, together 7.5 ns, and a little
for the edges. The simulation says 7.8 ns<!-- = whole -->.

Nothing was calculated for the gate between its edges. An **event** at an input causes an event at the output, some
nanoseconds later. This is why a digital simulation is fast.

## A counter

A **flip-flop** takes over the level at its input D whenever its clock rises, and holds it until the next time.

![A clock source, a bridge A1 to logic, and two flip-flops A2 and A3. The inverted output of each leads back to its own D input, and that of A2 to the clock of A3.](counter.svg)

```spice deck
A counter of two bits
V1 clk    0 pulse(0 5 1u 10n 10n 1u 2u)
A1 [clk]  [dclk] tologic
A2 nq0    dclk null null q0 nq0 flop
A3 nq1    nq0  null null q1 nq1 flop
.model tologic adc_bridge(in_low=1.5 in_high=3.5)
.model flop    d_dff(clk_delay=10n ic=0)
.tran 10n 16u
.meas tran period0 trig v(q0) val=0.5 rise=1 targ v(q0) val=0.5 rise=2
.meas tran period1 trig v(q1) val=0.5 rise=1 targ v(q1) val=0.5 rise=2
.print tran v(clk) q0 q1
.end
```

With the inverted output at D, the flip-flop changes with every clock. So `q0` has twice the period of the clock,
4.00 us<!-- = period0 -->, and `q1` twice that, 8.00 us<!-- = period1 -->. The nodes of a flip-flop are D, clock, set,
reset, output and inverted output. `null` stands for one that is not used.

## Unknown is a level

`ic=0` told each flip-flop how to start. Real ones start with 0 or 1, and nobody knows which. `ic=2` says so honestly:

```spice deck
Two flip-flops that nobody has reset
V1 clk   0 pulse(0 5 10n 1n 1n 9n 20n)
V2 reset 0 pulse(0 5 35n 1n 1n 10n 1)
A1 [clk reset] [c r] receiver
A2 nq c null null q nq flop
A3 np c null r    p np flop
.model receiver adc_bridge(in_low=1.5 in_high=3.5)
.model flop     d_dff(ic=2 clk_delay=2n reset_delay=2n)
.tran 0.1n 120n
.meas tran q_least min v(q)
.meas tran q_most  max v(q)
.meas tran p_most  max v(p)
.print tran c r q p
.end
```

Unknown is drawn halfway up, and counts as 0.5 in a measurement. `q` stays there for ever, from 0.5<!-- = q_least -->
to 0.5<!-- = q_most -->: the inverse of unknown is unknown. `p` gets a reset at 35 ns. From then on it is known and
divides the clock.

An unknown level is not an error of the simulator. It tells you that your circuit forgot its reset, which is easier to
find here than on a finished board.

## Try it

- Make `fall_delay` of the gate 10 ns. Which of the two measurements changes, and by how much?
  <!-- try: circuit 1: with .model gate d_nand(rise_delay=4n fall_delay=10n) -->
- Give the counter a third flip-flop `A4`.
  <!-- try: circuit 2: adding A4 nq2 nq1 null null q2 nq2 flop ; .print tran q2 -->
- Set `in_low=2.4` and `in_high=2.6` in the first circuit. The unknown level at every edge becomes shorter.
  <!-- try: circuit 1: with .model receiver adc_bridge(in_low=2.4 in_high=2.6) -->

## Question

A signal `d` and its inverse go into an AND gate. Logic says that the output is always 0. The inverter needs 5 ns.
What happens when `d` rises?

<!-- ask Width of the pulse in s within 5 %: 5e-9 -->

<details>
<summary>Answer</summary>

For 5 ns both inputs are high, because the inverter still shows the old level. The output has a pulse as long as the
delay of the inverter:

```spice deck
A pulse that logic forbids
V1 a 0 pulse(0 5 20n 1n 1n 50n 100n)
A1 [a]   [d] receiver
A2 d     n   inverter
A3 [d n] y   gate
.model receiver adc_bridge(in_low=1.5 in_high=3.5)
.model inverter d_inverter(rise_delay=5n fall_delay=5n)
.model gate     d_and(rise_delay=2n fall_delay=2n)
.tran 0.1n 100n
.meas tran width trig v(y) val=0.5 rise=1 targ v(y) val=0.5 fall=1
.print tran d n y
.end
```

It is 5.0 ns<!-- = width --> wide. This is called a **hazard**. A clock input that sees it counts once too often.

</details>

All digital parts are in the guide to [mixed-signal circuits](../guide/mixed-signal.md). The [next lesson](verilog.md)
describes logic with a language in place of single gates.
