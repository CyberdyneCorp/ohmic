# Diodes

A diode lets current pass in one direction only. After this lesson you can sweep a voltage, describe a real part with
`.model`, and estimate any circuit with a diode in your head.

## The curve

The simplest way to learn about a part is to put a voltage across it and look at the current.

```spice deck
Current of a diode over its voltage
V1 a 0 0
D1 a 0 dsmall
.model dsmall d(is=2.5n n=1.75 rs=0.5)
.dc V1 0 0.8 5m
.meas dc at600 find i(v1) at=0.6
.meas dc at700 find i(v1) at=0.7
.meas dc v1    when i(v1)=-1m
.meas dc v10   when i(v1)=-10m
.print dc i(v1)
.end
```

<!-- slide n: .model dsmall d(is=2.5n n=[1.5 to 2] rs=0.5) -->

- `D1 a 0 dsmall` is a diode. Its first node is the **anode**, where current enters, its second the **cathode**. The
  last word names a model.
- `.model dsmall d(...)` describes this model. `d` is the kind, a diode. The values in parentheses are its parameters,
  which make one type of diode different from another. Any number of diodes can share a model.
- `.dc V1 0 0.8 5m` computes the operating point again and again, while `V1` goes from 0 V to 0.8 V in steps of 5 mV.

### What to look at

The current of the source is negative, as always when it delivers, so the curve goes down. Up to about 0.5 V there is
almost none. Then it grows faster and faster: −1.41 mA<!-- = at600 --> at 0.6 V and −11.5 mA<!-- = at700 --> at 0.7 V.

### By hand

The current of a diode is `is` · e^(V / (n · 25.9 mV)). `is` and `n` are the parameters above, and 25.9 mV comes from
the temperature of 27 °C. So the same *step* in voltage always *multiplies* the current. For ten times the current it
is 1.75 · 25.9 mV · ln 10 = 104 mV.

The simulation needs 584 mV<!-- = v1 --> for 1 mA and 693 mV<!-- = v10 --> for 10 mA, which is 109 mV more. The other
5 mV fall across `rs`, the resistance of the silicon and the wires: 0.5 Ω · 9 mA.

For estimates this means: **a silicon diode that conducts a few milliamperes has about 0.6 V to 0.7 V**. Even a large
change of the current moves this only a little.

## In a circuit

A voltage source right across a diode is dangerous outside of a simulator, since a little too much voltage gives a
huge current. In real circuits a resistor sets the current.

![A 5 V source from in to ground, a 1 kΩ resistor from in to a, and a diode from a to ground.](diode.svg)

```spice deck
A diode with its resistor
V1 in 0 5
R1 in a 1k
D1 a  0 dsmall
.model dsmall d(is=2.5n n=1.75 rs=0.5)
.op
.end
```

<!-- slide: R1 in a [100 to 100k] -->

**By hand:** guess 0.7 V for the diode. Then 4.3 V are left for the resistor, and the current is 4.3 mA.

**Simulated:** `v(a)` is 653 mV<!-- = op v(a) -->, and the current 4.35 mA (`i(v1)` is −4.35 mA<!-- = op i(v1) -->).
The guess was off by 1 %.

`v(d1#internal)` in the list is a node inside the diode, between `rs` and the junction itself.

The equation for this circuit cannot be solved for the current with a formula. The simulator guesses, sees how far the
currents are from adding up to zero, improves the guess, and repeats until nothing changes any more. This is
**Newton's method**. It mostly works within a few rounds. [Lesson 13](trouble.md) shows what happens when it does not.

## Try it

- Turn the diode around: `D1 0 a dsmall`. Now `v(a)` is 5 V, and only a leakage of a few nanoamperes flows.
  <!-- try: with D1 0 a dsmall -->
- Make `R1` 100k, then 100. The current changes nearly a thousand times, but the voltage of the diode only from
  444 mV<!-- = op v(a) with R1 in a 100k --> to 774 mV<!-- = op v(a) with R1 in a 100 -->.

## Question

Add `.temp 85` to the second circuit, for a hot day inside a box. Does the voltage of the diode rise or fall?

<details>
<summary>Answer</summary>

It falls, to 549 mV<!-- = op v(a) adding .temp 85 -->: about 1.8 mV less for each degree. The factor e^(V / ...)
becomes weaker with the temperature, but `is` grows much faster. This is why a diode can serve as a thermometer.

</details>
