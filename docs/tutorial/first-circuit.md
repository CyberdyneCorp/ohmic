# A first circuit

A circuit simulator computes the voltages and currents of a circuit that you describe to it. After this lesson you
have simulated one, read its result, and checked it by hand.

The circuit is a **voltage divider**: a battery and two resistors. The resistors share the voltage of the battery.

![A 9 V source from in to ground, a 2 kΩ resistor from in to out, and a 1 kΩ resistor from out to ground.](divider.svg)

SPICE reads a circuit as text, a **netlist**. Each line names one part, says where its ends are connected, and gives
its value. Press **Run**:

```spice deck
A voltage divider
V1 in  0   9
R1 in  out 2k
R2 out 0   1k
.op
.end
```

<!-- slide: R2 out 0 [100 to 10k] -->
<!-- slide Battery in V: V1 in 0 [-12 to 12 step 0.5] -->

## Line by line

- The first line is the title. It can say anything, but it must be there: a part in the first line would be taken for
  the title and be missing.
- `V1 in 0 9` is a voltage source of 9 V. The first letter of a name gives the kind of part, here `V` for a voltage
  source. Its plus side is connected to `in`, its minus side to `0`.
- `R1 in out 2k` is a resistor of 2 kΩ between `in` and `out`. `k` means a thousand.
- `.op` is a request and not a part, as the dot shows. It asks for the **operating point**: the voltages and currents
  when nothing changes any more.
- `.end` ends the netlist.

A point where parts meet is a **node**. You choose its name. Only `0` is fixed: it is **ground**, the node from which
all voltages are measured.

## What to look at

- `v(out)` is the voltage between node `out` and ground: 3.000 V<!-- = op v(out) -->.
- `i(v1)` is the current of the source: −3.000 mA<!-- = op i(v1) -->.

Why is it negative? In SPICE a current is positive when it flows *into* the first node of a part and through it to the
second. A battery that delivers current pushes it *out* of its first node, so its current is negative. This holds for
every source, and you will meet it often.

## By hand

The two resistors are in series, so the same current flows through both. Ohm's law gives it: 9 V / (2 kΩ + 1 kΩ) =
3 mA. This current makes 3 mA · 1 kΩ = 3 V across `R2`. The simulator agrees.

It did not use the formula for a divider, because it does not know that this is one. For every node it wrote down that
the currents into it add up to zero, and then it solved these equations together. That works for two resistors just as
for ten thousand transistors.

## Try it

- Press **Change**, make `R2` 2k as well, and run again. Two equal resistors halve the voltage:
  4.500 V<!-- = op v(out) with R2 out 0 2k -->.
- Make the battery `-9`. What happens to the signs?
  <!-- try: with V1 in 0 -9 -->

## Question

A divider is rarely alone: something uses its voltage. Add a line `R3 out 0 2k` below `R2`. What is `v(out)` now, and
why is it not 3 V any more?

<!-- ask v(out) in V within 2 %: op v(out) adding R3 out 0 2k -->

<details>
<summary>Answer</summary>

It falls to 2.25 V<!-- = op v(out) adding R3 out 0 2k -->. `R3` is parallel to `R2`, and 1 kΩ beside 2 kΩ act like
667 Ω. The divider is now 9 V · 667 / (2000 + 667) = 2.25 V. A divider keeps its voltage only if the load takes much
less current than flows through the divider itself.

</details>
