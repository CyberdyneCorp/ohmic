# The corners of a process

No two wafers are the same. On one the oxide is a little thicker and every transistor is slow, on the next one all are fast. After this lesson you can test a circuit for all of them, with the
temperatures and supplies that it will meet, and you know why the slowest case is not always the hot one.

## Three wafers

The factory promises limits and not values. The PDK has a section for each extreme: `tt` typical, `ss` with slow NMOS and slow PMOS, `ff` with both fast. Real ones also have `sf` and `fs`, in which one is slow and the
other fast. Together they are called **corners**.

```spice file=process.lib
* A process made up for these lessons, in the range of 90 nm. Lengths are in metres.
.lib tt
.param vthn=0.30 vthp=-0.30 oxide=2.2n speed=1
.lib "process.lib" transistors
.endl
.lib ss
.param vthn=0.34 vthp=-0.34 oxide=2.3n speed=0.92
.lib "process.lib" transistors
.endl
.lib ff
.param vthn=0.26 vthp=-0.26 oxide=2.1n speed=1.08
.lib "process.lib" transistors
.endl

.lib transistors
.subckt nfet d g s b params: w=0.5u l=90n
M1 d g s b nch w={w} l={l} ad={w*0.25u} as={w*0.25u} pd={2*w+0.5u} ps={2*w+0.5u}
.ends
.subckt pfet d g s b params: w=1.25u l=90n
M1 d g s b pch w={w} l={l} ad={w*0.25u} as={w*0.25u} pd={2*w+0.5u} ps={2*w+0.5u}
.ends
.model nch nmos level=54 version=4.8 toxe={oxide} toxp={oxide-0.4n} dtox=0.4n ndep=1.8e18
+ vth0={vthn} u0={32m*speed} vsat=110k xj=60n lpe0=40n k1=0.42 k2=10m dvt0=1.2 dvt1=1.6 dsub=0.4
+ eta0=20m etab=-20m ua=0.6n ub=1.6e-18 uc=20p a0=1.2 ags=0.2 keta=-30m voff=-0.1 nfactor=1.4
+ pclm=0.8 rdsw=140 cgso=0.1n cgdo=0.1n cgsl=50p cgdl=50p cjs=1.1m cjsws=60p cjswgs=0.2n
.model pch pmos level=54 version=4.8 toxe={oxide+0.1n} toxp={oxide-0.4n} dtox=0.5n ndep=1.4e18
+ vth0={vthp} u0={9m*speed} vsat=90k xj=60n lpe0=40n k1=0.4 k2=-10m dvt0=1 dvt1=1.4 dsub=0.5
+ eta0=30m etab=-20m ua=1.2n ub=0.8e-18 uc=10p a0=1.1 ags=0.3 keta=-10m voff=-0.11 nfactor=1.5
+ pclm=0.9 rdsw=260 cgso=0.1n cgdo=0.1n cgsl=50p cgdl=50p cjs=1.2m cjsws=70p cjswgs=0.2n
.endl
```

```spice deck
An inverter in the corners
.lib "process.lib" tt
.param supply=1.2
Vdd vdd 0 {supply}
Vin in 0 pulse(0 {supply} 0.1n 20p 20p 2n 4n)
Xp out in vdd vdd pfet w=1.25u l=90n
Xn out in 0   0   nfet w=0.5u l=90n
Cl out 0 5f
.temp 27
.tran 1p 4n
.meas tran fall trig v(in) val={supply/2} rise=1 targ v(out) val={supply/2} fall=1
.meas tran rise trig v(in) val={supply/2} fall=1 targ v(out) val={supply/2} rise=1
.print tran v(in) v(out)
.end
```

<!-- saved as inverter.cir -->

<!-- slide Supply in volts: .param supply=[0.5 to 1.3] -->

The typical inverter falls in 22.6 ps<!-- = fall -->. A slow one takes 26.3 ps<!-- = fall with .lib "process.lib" ss -->, a fast one 19.5 ps<!-- = fall with .lib "process.lib" ff -->.
<!-- try: with .lib "process.lib" ss -->

## All of them at once

Temperature and supply change the delay as well. A supply of 1.2 V may be 10 % lower or higher, and a chip has to work from −40 °C to 125 °C. That makes 3 · 3 · 3 = 27 cases. Write them down once, in a
[specification](../boards/limits.md):

```text file=corners.spec
.title The inverter in every corner
.netlist inverter.cir
.corner typical
.corner slow lib tt=ss
.corner fast lib tt=ff
.condition temper=-40,27,125 supply=1.08,1.2,1.32
.limit fall max=35p unit=s
.limit rise max=35p unit=s
```

`lib tt=ss` means: where the netlist says `tt`, read `ss`. Everything behind `lib` is such a pair, so parameters of a corner stand before it.

```sh
ohmic verify corners.spec
```

```text
The inverter in every corner
  result  limit  required       worst       margin  where
  MISSED  fall   <= 35 ps  37.3961 ps  -2.39609 ps  condition 12 (slow: temper=125, supply=1.08)
  MISSED  rise   <= 35 ps  41.5295 ps  -6.52954 ps  condition 12 (slow: temper=125, supply=1.08)

MISSED: 2 of 2 limits at 27 simulated points
To look at the worst point: ohmic verify corners.spec --condition 12 --waveforms worst.raw
```

The slowest case is the one that you would guess: slow transistors, hot, and with a low supply. The rising edge needs 41.5 ps, nearly twice as long as in the typical case, and a clock has to wait for it.

## Is hot always slow?

Heat does two things to a transistor:

- The electrons are disturbed more often and get slower. That makes the current **smaller**.
- The threshold falls. That makes the current **larger**.

With 1.2 V at the gate the first one wins. With a supply that is hardly above the threshold, the second one does. At 0.5 V the slow inverter falls in 569 ps<!-- = fall with .lib "process.lib" ss ; .param supply=0.5 ; .temp -40 --> at −40 °C, and in
428 ps<!-- = fall with .lib "process.lib" ss ; .param supply=0.5 ; .temp 125 --> at 125 °C. The hot one is faster.

This is no speciality of low voltages. We ran the inverter of SKY130 from the [last lesson](open-pdk.md) the same way, with slow transistors and 1.62 V:

| SKY130, slow, 1.62 V | −40 °C | 125 °C |
| --- | --- | --- |
| Falls in | 34.0 ps | 45.5 ps |
| Rises in | 79.0 ps | 58.4 ps |

The NMOS is slowest when hot, and the PMOS when cold. So there is no single worst case, and only running all of them finds both. The 27 cases took 2 seconds.

## Within one chip

Corners move all transistors together. Two transistors side by side also differ a little, by chance, which is called **mismatch**. It decides how good an amplifier or a comparator is. PDKs have sections for that too, `tt_mm` in SKY130, and with `.samples` in the
specification every transistor gets random values of its own: [mismatch in the guide](../../guide/pdk.md#corners-and-mismatch-in-one-run).

## Question

For a flip-flop, a signal that comes too **early** is as bad as one that comes too late. In which of the 27 cases is our inverter the fastest?

<details>
<summary>Answer</summary>

Fast transistors, −40 °C and 1.32 V. The fall takes 15.3 ps<!-- = fall with .lib "process.lib" ff ; .param supply=1.32 ; .temp -40 -->, against 37.4 ps<!-- = fall with .lib "process.lib" ss ; .param supply=1.08 ; .temp 125 --> in the
slowest case. The same gate can be faster by a factor of 2.4 on another day, and a chip has to work with both.

</details>
