# A transistor amplifier

A bipolar transistor lets a small current control a large one. After this lesson you can set its operating point,
compute its gain, and see why the simulator needs the first to find the second.

![An NPN transistor with a 4.7 kΩ collector and a 1 kΩ emitter resistor at 12 V. Two resistors of 47 kΩ and 10 kΩ set the voltage of its base. The signal arrives through a 10 µF capacitor, and 100 µF bridge the emitter resistor.](amplifier.svg)

```spice deck
An amplifier with one transistor
VCC vcc 0 12
V1  in  0 dc 0 ac 1 sin(0 10m 1k)
C1  in  b 10u
R1  vcc b 47k
R2  b   0 10k
RC  vcc c 4.7k
RE  e   0 1k
CE  e   0 100u
Q1  c b e small
.model small npn(is=10f bf=200 vaf=80 cje=8p cjc=4p tf=400p)
.op
.ac dec 20 10 100meg
.tran 5u 3m 0 5u
.meas ac   gain  find vm(c) at=1k
.meas tran top    max v(c) from=2m to=3m
.meas tran bottom min v(c) from=2m to=3m
.print ac v(c)
.print tran v(c)
.end
```

<!-- slide Signal in V: V1 in 0 dc 0 ac 1 sin(0 [1m to 100m] 1k) -->
<!-- slide: RC vcc c [1k to 8.2k] -->

`Q1 c b e small` names the **collector**, the **base** and the **emitter**, always in this order. `npn` is the type,
and `bf` the current gain: the collector current is about 200 times the base current.

One netlist can ask for several analyses. This one has three, and the page lets you choose between their pictures.

## The operating point

A transistor conducts only when its base is about 0.7 V above its emitter. A signal of a few millivolts cannot do
that. So resistors make the transistor conduct a little all the time, also without a signal. This is called **bias**.

**By hand:** `R1` and `R2` divide 12 V to 12 · 10 / 57 = 2.1 V. The emitter follows 0.7 V below, at 1.4 V, so 1.4 mA
flow through `RE` and also through `RC`. The collector is at 12 V − 4.7 kΩ · 1.4 mA = 5.4 V.

**Simulated:** `v(b)` is 2.05 V<!-- = op v(b) -->, `v(e)` 1.39 V<!-- = op v(e) --> and `v(c)`
5.51 V<!-- = op v(c) -->. The base takes a little current from the divider, which the estimate left out.

The collector has room to move in both directions, and this is what the bias is for.

## The gain

Around its operating point, the transistor turns small changes of the base voltage into changes of the collector
current. The ratio is the **transconductance**: the collector current divided by 25.9 mV, here 1.39 mA / 25.9 mV =
54 mA/V. `CE` holds the emitter still for signals. The changing current flows through `RC`, and so does the current
that leaks through the transistor itself (`vaf` describes this, and it acts like a resistor of about 60 kΩ beside
`RC`). Together: 54 mA/V · 4.36 kΩ = 234.

The simulation gives 232<!-- = gain --> at 1 kHz. Look at the picture of `ac magnitude`: the gain falls below 100 Hz,
where the capacitors no longer pass the signal, and above 10 MHz, where the capacitances inside the transistor take
over.

`.ac` found the operating point first, and then replaced the transistor by its slopes there. That is why every `.ac`
begins with an `.op`, whether you ask for it or not. If the operating point is wrong, so is everything after it.

## What `.ac` hides

`V1` has an amplitude of 10 mV in the `.tran` analysis. 232 times that would be 2.3 V up and 2.3 V down. The waveform
goes up to 7.61 V<!-- = top -->, which is 2.1 V up, but down to 3.03 V<!-- = bottom -->, which is 2.5 V down. The
transistor has more gain when it carries more current. This is **distortion**, and only `.tran` shows it.
[Lesson 12](noise-and-distortion.md) measures it.

## Try it

- Raise the signal to `sin(0 50m 1k)`. The output is squeezed at the top, below 12 V, and cut off at the bottom, where
  the transistor conducts as much as it can.
  <!-- try: with V1 in 0 dc 0 ac 1 sin(0 50m 1k) -->
- Change `bf` to 100, as if you had taken another transistor of the same type. The operating point hardly moves: `v(c)`
  is 5.76 V<!-- = op v(c) with .model small npn(is=10f bf=100 vaf=80 cje=8p cjc=4p tf=400p) -->. That is the purpose
  of `RE`.

## Question

What happens to the gain without `CE`? Estimate it first.

<!-- ask Gain without CE within 15 %: gain without CE -->

<details>
<summary>Answer</summary>

Now the changing current flows through `RE` too, and the emitter moves along with the base. The gain is about `RC` /
`RE` = 4.7. Simulated: 4.58<!-- = gain without CE -->. Much is lost, but what remains depends on two resistors and
hardly on the transistor.

</details>
