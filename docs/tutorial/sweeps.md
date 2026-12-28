# Parameters and sweeps

Designing means asking the same question for many values. After this lesson the simulator does this for you.

## A value with a name

![A 10 V source, a 50 Ω resistor from in to out, and a load from out to ground.](load.svg)

A source with an inner resistance of 50 Ω feeds a load. Which load gets the most power?

```spice deck
Which load takes the most power
.param load=50
V1 in  0   10
R1 in  out 50
R2 out 0   {load}
.op
.step param load list 10 25 50 100 250
.meas op vout  find v(out)
.meas op power param='vout*vout/load'
.end
```

<!-- slide: R1 in out [10 to 200] -->

- `.param load=50` gives a value a name, a **parameter**.
- `{load}` uses it. Inside braces you can calculate, as in `{2*load+100}`.
- `.step param load list ...` runs all analyses once for each value. `.step param load 10 100 10` would go from 10 to
  100 in steps of 10.
- `.meas ... param='...'` calculates with earlier measurements.

### What to look at

The table has a column for each value. The power is highest at 50 Ω: 500 mW<!-- = power point 2 -->. At half and at
twice this load it is 444 mW<!-- = power point 1 --> in both cases.

By hand: with equal resistors, half of the voltage is left, and (5 V)² / 50 Ω = 0.5 W. A smaller load has more
current, but too little voltage. A larger one has more voltage, but too little current.

## Measuring a waveform

`.meas` can do more than find a value. Here it measures the **rise time**, from 10 % to 90 % of the way:

```spice deck
How slow is this filter
.param c=1n
V1 in  0   pulse(0 1 0 1n 1n 1 2)
R1 in  out 10k
C1 out 0   {c}
.tran 0.2u 250u
.step param c list 1n 2.2n 4.7n
.meas tran t10  when v(out)=0.1 rise=1
.meas tran t90  when v(out)=0.9 rise=1
.meas tran rise param='t90-t10'
.print tran v(out)
.end
```

<!-- slide: R1 in out [1k to 20k] -->

The forms that you need most:

| Statement | Gives |
| --- | --- |
| `.meas tran x find v(out) at=1m` | The value at a time |
| `.meas tran x when v(out)=2 fall=1` | The time of an event |
| `.meas tran x trig v(a) val=1 rise=1 targ v(b) val=1 rise=1` | The time between two events |
| `.meas tran x max v(out) from=1m to=2m` | An extreme. Also `min`, `pp` from peak to peak, `avg`, `rms` |

`tran` stands for the analysis, so `ac` or `dc` work as well. The [guide](../guide/analyses.md#measurements) lists all
forms.

By hand, a voltage needs ln 9 = 2.197 time constants from 10 % to 90 %. With 10 kΩ and 1 nF, that is 21.97 us. The
simulation gives 22.0 us<!-- = rise --> for 1 nF, 48.3 us<!-- = rise point 1 --> for 2.2 nF and
103.3 us<!-- = rise point 2 --> for 4.7 nF.

## Real parts are not exact

A resistor with "1 %" printed on it may be 1 % off. The function `agauss(value, variation, sigma)` draws a random
value. In the program, `ohmic sweep` runs a circuit hundreds of times with random values and prints how much the
results spread. This is called a **Monte Carlo** analysis:

```sh
ohmic sweep examples/monte_carlo_filter.cir --monte-carlo 500 --vary r=gauss:1% --vary c=gauss:2%
```

The [guide](../guide/command-line.md#sweeps) describes it. This page cannot run it.

## Try it

- Find the best load more closely, with `.step param load 40 60 2`.
  <!-- try: circuit 1: with .step param load 40 60 2 -->
- Replace `.param c=1n` with `.param tau=10u c={tau/10k}` and step `tau` instead. Parameters can depend on others.
  <!-- try: circuit 2: with .param tau=10u c={tau/10k} ; .step param tau list 10u 22u 47u -->

## Question

In the first circuit, use `.step param load list 1 100 10k` instead. The voltage keeps rising with the load. Why is
this not a contradiction to the peak of the power?

<details>
<summary>Answer</summary>

Without a load there is the full voltage of 10 V, but no current, and so no power. At a short circuit there is the
full current of 200 mA, but no voltage. The power is the product and is zero at both ends, so its peak must lie
between. At 10 kΩ it is only 9.9 mW<!-- = circuit 1: power with .step param load list 10k -->.

</details>

[Structure](spice-language/structure.md) in the course on the SPICE language shows what else parameters can do: functions,
blocks with values of their own, and conditions.
