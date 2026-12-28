# Writing a netlist

After this lesson you can turn any drawing of a circuit into a netlist, and you know the one mistake with units that
everybody makes once.

![A 5 V battery feeds two dividers side by side. A 0 V source and a 470 Ω resistor join their middle nodes, left and right.](bridge.svg)

Two dividers with a bridge between their middles: no simple formula gives the current through `R5`. The netlist is
written less neatly than the last one, on purpose, to show what is allowed.

```spice deck
A bridge of five resistors
* The battery
Vbat top 0     5      ; volts
* Two dividers side by side
R1   top left  1k
R2   left 0    2.2k
R3   top right 1K
R4   right 0
+    3.3kOhm
* The bridge between them
Vsense left x  0
R5     x right 470
.op
.end
```

<!-- slide: R4 right 0 [1k to 10k] -->
<!-- slide: R5 x right [100 to 10k] -->

## What to look at

- `v(left)` is 3.580 V<!-- = op v(left) --> and `v(right)` 3.678 V<!-- = op v(right) -->.
- `i(vsense)` is the current through the bridge: −207.6 uA<!-- = op i(vsense) -->.

`Vsense` is a trick worth knowing. SPICE reports the currents of voltage sources, and a source of 0 V changes nothing
in the circuit. So it is an ammeter: put one wherever you want to know a current. Current from `left` to `x` counts as
positive. Here it flows the other way, from the higher voltage at `right` to the lower one at `left`.

## By hand

Take `R5` out. The dividers alone would give 5 V · 2.2 / 3.2 = 3.44 V on the left and 5 V · 3.3 / 4.3 = 3.84 V on the
right. Seen from its middle, a divider acts like a source with its two resistors in parallel behind it: 688 Ω on the
left, 767 Ω on the right. So the current is 0.400 V / (688 + 470 + 767) Ω = 208 uA, as simulated.

## The rules

- **Nodes.** Give every point where parts meet a name, a word or a number, and write it at each part that is connected
  there. The same name means the same node, wherever the lines stand. The order of the lines does not matter, apart
  from the title and `.end`.
- **Ground.** Every circuit needs the node `0`. `gnd` is another name for it.
- **Names of parts.** The first letter is the kind of part, and the rest is yours: `R1`, `Rload`, `Vbat`. No two parts
  may have the same name.
- **Case** does not matter. `1K` is `1k`, and `Vbat` is `VBAT`.
- **Comments** are lines that start with `*`, and everything after `;`.
- **Long lines** go on in the next one after a `+`.

## Numbers

A letter right after a number scales it. The most common ones are `k` for a thousand, `m` for a thousandth, `u` for a
millionth, `n` for 10⁻⁹ and `p` for 10⁻¹². What follows is a unit for the reader, and SPICE ignores it: `3.3kOhm` is
`3.3k`. No space may stand between the number and its letter.

One trap catches everybody: **`M` means milli, not mega**, because case does not matter. One megohm is `1meg`. The course on
the SPICE language has the [whole list](spice-language/form.md#numbers), with three more traps.

See what it does:

```spice deck
Two resistors of a megohm, or not
V1 a 0 5
R1 a b 1M
R2 b 0 1M
.op
.end
```

`v(b)` is 2.5 V<!-- = op v(b) -->, just as expected, and hides the mistake. Only the current tells: `i(v1)` is
−2.5 kA<!-- = op i(v1) -->, since two milliohms are nearly a short circuit. With `1meg` in both lines it is
−2.5 uA<!-- = op i(v1) with R1 a b 1meg ; R2 b 0 1meg -->. There is no message, because the netlist is valid. Looking
at a current now and then is a good habit.

## Try it

- Repair the netlist above with `1meg`.
  <!-- try: circuit 2: with R1 a b 1meg ; R2 b 0 1meg -->
- In the bridge, change `R4` until no current flows through it. You can work the value out first: the two dividers must
  have the same ratio. With 2.2k they do, and `i(vsense)` is zero except for rounding.
  <!-- try: circuit 1: with R4 right 0 2.2k -->
- Misspell a node, `rihgt` for example. `R5` then ends at a node of its own, where nothing else is, and carries no
  current. SPICE cannot know that you meant another node.
  <!-- try: circuit 1: with R5 x rihgt 470 -->

## Question

What current flows if you write `R1 a b 1MEG` and `R2 b 0 1Mohm`?

<!-- ask Size of the current in A within 2 %: circuit 2: size of op i(v1) with R1 a b 1MEG ; R2 b 0 1Mohm -->

<details>
<summary>Answer</summary>

5 V / 1 MΩ = 5 uA: `i(v1)` is −5.0 uA<!-- = op i(v1) with R1 a b 1MEG ; R2 b 0 1Mohm -->. `1MEG` is a megohm in any
case. `1Mohm` is *milli*, since only the letters `meg` right after the number mean mega, and `ohm` is ignored.

</details>

The course on the SPICE language takes these rules further, from [the form of a netlist](spice-language/form.md) to a
large one taken apart line by line.
