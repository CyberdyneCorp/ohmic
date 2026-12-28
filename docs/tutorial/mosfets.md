# MOSFETs

Nearly every transistor on earth is a MOSFET in a digital chip. After this lesson you can use one as a switch, build
the simplest logic gate, and measure how fast it is.

## The transistor

A MOSFET has a **gate**, a **drain** and a **source**. The voltage between gate and source controls the current from
drain to source, and no current flows into the gate itself. Below the **threshold** voltage it is off.

```spice deck
Drain current of an n-channel transistor
VGS g 0 1
VDS d 0 0
M1  d g 0 0 n w=2u l=1u
.model n nmos(vto=0.7 kp=120u lambda=0.05)
.dc VDS 0 3.3 0.05
.step VGS list 1 1.5 2 2.5
.meas dc sat find i(vds) at=3
.print dc i(vds)
.end
```

<!-- slide Threshold in V: .model n nmos(vto=[0.3 to 1.2] kp=120u lambda=0.05) -->

- `M1 d g 0 0 n w=2u l=1u` lists drain, gate, source and **bulk**. The bulk is the silicon below the transistor. For an
  n-channel transistor it belongs to the lowest voltage in the circuit.
- `w` and `l` are the width and length of the channel in metres. You choose them when you design a chip.
- `.step` repeats the analysis for four gate voltages. [Lesson 11](sweeps.md) returns to it.

`VDS` delivers the current, so `i(vds)` is negative and the picture stands on its head. Write `.print dc -i(vds)` to
turn it over. The current of each curve first grows steeply and then becomes nearly constant. The flat part is called
**saturation**. By hand, the current there is `kp`/2 · `w`/`l` · (V(gate) − `vto`)² · (1 + `lambda` · V(drain)). For a
gate at 1.5 V and a drain at 3 V, this is 120 uA/V² · 0.64 V² · 1.15 = 88.3 uA. The simulation says
−88.3 uA<!-- = sat point 1 -->, because the transistor *is* this formula here: it is model **level 1**, the oldest and
simplest. Transistors of modern chips need [BSIM models](../guide/netlist.md#bsim3-and-bsim4) with hundreds of
parameters, which come from the factory.

## The inverter

Two transistors make a gate that turns a high voltage into a low one, and the other way round. The lower one is
n-channel and connects the output to ground when the input is high. The upper one is **p-channel**, conducts when its
gate is far *below* its source, and connects the output to the supply when the input is low.

![A p-channel transistor M2 from the 3.3 V supply to out, an n-channel transistor M1 from out to ground, both gates at in, and a 50 fF capacitor from out to ground.](inverter.svg)

```spice deck
A CMOS inverter
VDD vdd 0 3.3
V1  in  0 pulse(0 3.3 1n 0.1n 0.1n 5n 10n)
M1  out in 0   0   n w=2u l=1u
M2  out in vdd vdd p w=5u l=1u
CL  out 0 50f
.model n nmos(vto=0.7  kp=120u lambda=0.05)
.model p pmos(vto=-0.7 kp=48u  lambda=0.05)
.dc V1 0 3.3 0.01
.meas dc switch when  v(out)=1.65
.meas dc slope  deriv v(out) at=1.65
.tran 10p 20n 0 10p
.meas tran fall trig v(in) val=1.65 rise=1 targ v(out) val=1.65 fall=1
.meas tran rise trig v(in) val=1.65 fall=1 targ v(out) val=1.65 rise=1
.meas tran charge integ i(vdd) from=5n to=15n
.print dc v(in) v(out)
.print tran v(in) v(out)
.end
```

<!-- slide: CL out 0 [10f to 200f] -->
<!-- slide Width of M2 in m: M2 out in vdd vdd p w=[2u to 10u] l=1u -->

### What to look at

**`dc`** is the transfer curve: output over input. It switches at 1.65 V<!-- = switch -->, half of the supply, and
there it is steep: the output changes −46<!-- = slope --> times as much as the input. A poor signal at the input
therefore becomes a good one at the output, which is why a million gates in a row still work.

Holes move more slowly than electrons, so `kp` of the p-channel transistor is smaller. It gets 2.5 times the width to
make up for it: 48 · 5 = 120 · 2.

**`tran`** shows the delay. `CL` stands for the wires and the gates that follow. The output passes the middle
117 ps<!-- = fall --> after the input does, in both directions.

### By hand

At first the transistor is in saturation with 3.3 V at the gate: 60 uA/V² · 2 · 2.6² V² = 0.81 mA, and up to 0.94 mA
with `lambda`. To take 1.65 V from 50 fF, it needs 50 fF · 1.65 V / 0.9 mA = 92 ps. In addition the input needs 50 ps
after its middle until it is fully high. So 100 ps to 140 ps are plausible.

In each period, the supply fills `CL` once, with 50 fF · 3.3 V = 165 fC. The simulation finds the same: `charge` is
−165 fC<!-- = charge -->. This is why a chip gets warm in proportion to its clock frequency.

## Try it

- Make `M2` as small as `M1`, with `w=2u`. The switching point moves, and the output rises more slowly than it falls.
  <!-- try: with M2 out in vdd vdd p w=2u l=1u -->
- Write `.print dc i(vdd)`. Current flows through both transistors only near the switching point.
  <!-- try: with .print dc i(vdd) -->

## Question

What is the delay with twice the load, `CL` at 100 fF?

<!-- ask Delay in s within 10 %: fall with CL out 0 100f -->

<details>
<summary>Answer</summary>

Less than twice as long: 210 ps<!-- = fall with CL out 0 100f -->. Discharging takes twice the time, but the part of
the delay that comes from the slow edge of the input stays the same.

</details>
