# When a simulation fails or lies

Sometimes you get a message in place of a result. Sometimes you get a result that is wrong, and that is worse. After
this lesson you can deal with both. The circuits here are broken on purpose, and the messages are those that Ohmic
really gives.

## The netlist cannot be read

```spice deck
A missing model and a wrong number
V1 in  0   5
R1 in  out 1k
D1 out 0   1N4148
R2 out 0   4k7
.op
.end
```

```text output
error[E0606]: the model `1n4148` is not defined
  = help: read its file with `.include` or `.lib`; in a schematic, the simulation model of the symbol in KiCad does it, or a code block in Xschem
error[E0202]: `4k7` is neither a number nor a parameter
  = help: write `4.7k`; a letter cannot stand for the decimal point
```

The program also shows the line and the place. Two very common cases:

- **A model is missing.** SPICE knows kinds of parts, but no products. Add a `.model` line, or the file of the vendor.
  [Lesson 14](other-netlists.md) shows how.
- **A number is not one.** The `4k7` printed on parts means 4.7k.
  <!-- try: adding .model 1N4148 d(is=2.52n rs=0.568 n=1.752) and with R2 out 0 4.7k -->

## No unique solution

![A 1 mA current source from ground to a, and a 1 nF capacitor from a to ground.](floating.svg)

```spice deck
Current with no way back
I1 0 a 1m
C1 a 0 1n
.op
.end
```

```text output
error: op: the circuit has no unique solution at `a`
```

At an operating point, no current flows through a capacitor. So the 1 mA has nowhere to go, and there is no voltage at
`a` that satisfies the equations. The usual causes of this message:

- a node without a path for direct current to ground, as here. A large resistor to ground, such as 1 GΩ, gives it one.
  Look at the result, though: here it would be 1.0 MV<!-- = op v(a) adding R1 a 0 1g -->, because the real mistake is
  a current that has nowhere to go;
- a voltage source across a coil, or in parallel with another voltage source. A small resistor in series helps.

The second case looks like this:

```spice deck
Two voltages in one place
V1 a 0 5
V2 a 0 3
R1 a 0 1k
.op
.end
```

```text output
error: op: the circuit has no unique solution at `v2`
```

## Parts that float

A transformer passes changes of voltage on, but it does not connect its two sides:

```spice deck
A transformer without a ground on one side
V1 p  0  sin(0 10 1k)
L1 p  0  1
L2 s1 s2 1
K1 L1 L2 0.999
R1 s1 s2 1k
.op
.end
```

```text output
warning: op: nothing connects `s1` to ground, so the voltages of the part of the circuit around it are arbitrary; add a large resistor to ground
```

This is a **warning**: there is a result, but look at it with care. The voltage between `s1` and `s2` is right. The
voltage of `s1` against ground means nothing, because there is no connection. Connect one end of the second side to
ground if the real circuit does, or through a large resistor if it does not.
<!-- try: adding R2 s2 0 1g -->

## No convergence

[Lesson 6](diodes.md) told how the simulator guesses and improves. This can fail. The next circuit should be an
oscillator. `R1`, `R2` and `R3` hold `ref` at 3.33 V while the output is high, and at 1.67 V while it is low. `C1`
charges until it passes `ref`, the output switches over, `C1` discharges, and so on.

```spice deck
A comparator that switches in no time
VCC vcc 0   5
B1  out 0   v={v(cap) < v(ref) ? 5 : 0}
R1  out ref 10k
R2  vcc ref 10k
R3  ref 0   10k
R4  out cap 10k
C1  cap 0   10n
.tran 1u 1m
.print tran v(out) v(cap)
.end
```

```text output
error: tran: no convergence after 100 iterations; worst at `b1`
```

`condition ? a : b` means *a* if the condition holds, and otherwise *b*. `.tran` first looks for an operating point,
where nothing changes any more. Is there one with 5 V at the output? Then `cap` would be 5 V too, which is above
`ref`, so the output must be 0 V. And with 0 V, `cap` would be 0 V and below `ref`, so the output must be 5 V. Each
guess contradicts itself, and the simulator goes back and forth until it gives up.

No real comparator jumps like this. Its output moves steeply, but through every value between, and every node has some
capacitance. Give the model what nature has:

```spice deck
A comparator with a slope and a little capacitance
VCC vcc 0   5
B1  out 0   v={2.5 + 2.5*tanh(1000*(v(ref)-v(cap)))}
R1  out ref 10k
R2  vcc ref 10k
R3  ref 0   10k
C2  ref 0   10p
R4  out cap 10k
C1  cap 0   10n ic=0
.tran 1u 1m uic
.meas tran period trig v(out) val=2.5 rise=2 targ v(out) val=2.5 rise=3
.meas tran swing  pp v(out) from=0.5m to=1m
.print tran v(out) v(cap)
.end
```

<!-- slide: C1 cap 0 [2n to 20n] ic=0 -->

Now it oscillates with a period of 138 us<!-- = period -->. By hand it is 2 · R4 · C1 · ln 2 = 139 us.

When you meet "no convergence":

1. Look at the part that the message names. Often it is a typing error, such as a wrong unit.
2. Remove what is too ideal. Give edges a rise time, replace `? :` with `tanh`, and give nodes that switch a small
   capacitance.
3. Help with a first guess, as in `.nodeset v(out)=5`.
4. The [guide](../guide/accuracy.md#when-there-is-no-solution) lists options to try after that.

## Results that lie

Now the dangerous cases. None of these gives a message.

**The steps are too long.** [Lesson 3](time.md) showed a sine that looked slow and clean, and was neither. *Test: let
the longest step be half as long, and compare.*

**The circuit balances on a needle.** Take `uic` out of the last circuit, so that it starts from its operating point.
The output then stays at 2.5 V for ever, and `swing` is 0.00 V<!-- = swing with .tran 1u 1m -->. With 2.5 V everywhere
nothing pushes the comparator to either side, just as a pencil could stand on its tip. A real circuit has noise and
small differences that push it off. A simulated oscillator often needs a push: a supply that rises with a pulse, or an
initial condition with `uic`, as above. *Test: ask yourself what starts it.*

**The model does not know the limits of the part.** This diode blocks 1000 V:

```spice deck
A small diode at a thousand volts
V1 a 0 1000
R1 a k 1k
D1 0 k dsmall
.model dsmall d(is=2.5n n=1.75 rs=0.5)
.op
.end
```

`v(k)` is 1.000 kV<!-- = op v(k) -->, and all seems well. A real small diode breaks down at about 100 V. The model
does not say so, because nobody wrote it down. With `bv=100` among its parameters, `v(k)` is
101 V<!-- = op v(k) with .model dsmall d(is=2.5n n=1.75 rs=0.5 bv=100) -->, and a current of
0.90 A<!-- = op i(v1) with V1 a 0 -1000 ; D1 k 0 dsmall ; .model dsmall d(is=2.5n n=1.75 rs=0.5 bv=100) --> destroys
the diode. The simulator does not tell you that either: in a simulation nothing ever burns. *Test: compare every
voltage, current and power with the data sheet.*

**The tolerance is too coarse.** The simulator stops improving when a result is good to about a thousandth. That is
enough for most purposes, but not to find a distortion of 0.001 %. *Test: add `.options reltol=1e-5`, and compare.*

## Question

A colleague shows you a simulated power supply with an efficiency of 99.9 %. Which three things do you ask?

<details>
<summary>Answer</summary>

For example these. Do the switch, the diodes and the coils in the model have resistance, and does the switch need time
to switch? Ideal parts lose nothing. Has the circuit settled in the time that was measured, or is it still living on
the charge of its capacitors? And does the result stay the same with steps half as long?

</details>
