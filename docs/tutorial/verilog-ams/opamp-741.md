# The op-amp 741 and its limits

The 741 is the operational amplifier that everybody learns with. It has a huge gain, but it is slow in two different
ways, and its output ends below the supply. In this lesson each of these limits becomes one line of a Verilog-A model, and you
see which part of the curve that line decides.

[Op-amps and feedback](../opamps.md) explains what feedback does. You need no more than that and
[charges](charges.md).

## One capacitor decides

A real 741 has twenty transistors, but only one capacitor of 30 pF in the middle decides how fast it is. The input stage
turns the voltage between the inputs into a current, the current charges the capacitor, and the output shows the capacitor's voltage.

```verilog file=opamp.va
`include "disciplines.vams"
`include "constants.vams"

module opamp(inp, inm, out, vcc, vee);
    inout inp, inm, out, vcc, vee;
    electrical inp, inm, out, vcc, vee;
    electrical mid;                              // Upper end of the capacitor
    parameter real gain   = 100k from (0:inf);   // Without feedback
    parameter real gbw    = 1M   from (0:inf);   // Gain times bandwidth, Hz
    parameter real sr     = 0.5M from (0:inf);   // Slew rate, V/s
    parameter real offset = 1m;                  // V
    parameter real drop   = 2    from [0:inf);   // From the supply to the limit, V
    parameter real c      = 30p  from (0:inf);   // F
    parameter real r_in   = 2M   from (0:inf);   // Ohm
    parameter real r_out  = 75   from (0:inf);
    real gm, i_max, high, low, over;

    analog begin
        gm    = 2 * `M_PI * gbw * c;
        i_max = sr * c;
        high  = V(vcc) - drop;
        low   = V(vee) + drop;

        // Input stage: a current that has a limit
        I(inp, inm) <+ V(inp, inm) / r_in;
        I(mid) <+ -i_max * tanh(gm * (V(inp, inm) + offset) / i_max);

        // Capacitor, and the resistance that makes the gain finite
        I(mid) <+ c * ddt(V(mid));
        I(mid) <+ (V(mid) - (high + low) / 2) * gm / gain;

        // Limits
        over = max(V(mid) - high, 0) + min(V(mid) - low, 0);
        I(mid) <+ i_max * over / 10m;

        // Output
        I(out) <+ (V(out) - V(mid)) / r_out;
    end
endmodule
```

| What the data sheet says | Its line in the model |
| --- | --- |
| Gain without feedback: 100,000 | `(...) * gm / gain`: a resistance of `gain / gm` beside the capacitor |
| Gain times bandwidth: 1 MHz | `gm = 2 * π * gbw * c` |
| Slew rate: 0.5 V/us | `i_max = sr * c`, and the `tanh` around the current |
| Offset: 1 mV | `+ offset` |
| Output 2 V below the supply | `over`, and the current that it causes |

## An amplifier with a gain of two

![The op-amp with a source at its plus input. Rf leads from the output to the minus input, Rg from there to ground, and Rl loads the output.](../gain-of-two.svg)

```spice deck
A step of 5 V through an op-amp with a gain of 2
.hdl "opamp.va"
.model m741 opamp gbw=1meg sr=0.5meg
Vcc vcc 0 15
Vee vee 0 -15
Vin in  0 pulse(0 5 10u 100n 100n 60u 1m) ac 1
Rf  out inm 10k
Rg  inm 0   10k
Rl  out 0   10k
N1  in inm out vcc vee m741
.tran 0.2u 120u 0 0.2u
.ac dec 20 100 100meg
.meas tran offset find v(out) at=5u
.meas tran top    find v(out) at=65u
.meas tran up     trig v(out) val=2 rise=1 targ v(out) val=8 rise=1
.meas tran speed  param='6/up/1e6'
.meas ac corner   when vdb(out)=3.01 fall=1
.print tran v(in) v(out)
.print ac v(out)
.end
```

<!-- slide Slew rate in V/s: .model m741 opamp gbw=? sr=[0.1meg to 10meg] -->
<!-- slide Gain times bandwidth in Hz: .model m741 opamp gbw=[0.2meg to 10meg] sr=? -->
<!-- slide Step in V: Vin in 0 pulse(0 [0.05 to 5] 10u 100n 100n 60u 1m) -->

### Offset and gain

Before the step the input is at 0 V, but the output has 2.0 mV<!-- = offset -->. The amplifier believes that 1 mV is at its
input, and it doubles that. After the step the output has 10.00 V<!-- = top -->.

### Bandwidth

For small signals, `tanh(x)` is nearly `x`. The current is `gm` times the input, and the capacitor makes a voltage of it:
gm / (2π f · c). That is one at the frequency `gbw`, and ten times more for each decade below. With feedback, the gain of 2 lasts until
the amplifier alone has no more than 2 left, so **bandwidth = `gbw` / gain** = 0.5 MHz. The simulation has
493 kHz<!-- = corner -->, as the output resistance takes a little.

### Slew rate

Look at the output after the step. It is no exponential curve but a **straight line**. For a moment 5 V are between the inputs, and the
input stage gives all the current that it has: `i_max`. A constant current makes a straight line, and its slope is
`i_max / c` = `sr`. From 2 V to 8 V it rises with 0.494<!-- = speed --> V/us.

So there are two kinds of slowness, and they look different:

| | Bandwidth | Slew rate |
| --- | --- | --- |
| Limits | How fast a small signal can be | How steep the output can be |
| A step gives | An exponential curve | A straight line |
| A sine becomes | Smaller, but stays a sine | A triangle |
| Twice the input | Gives twice the output | Gives the same slope |

Move the slider of the step to 0.05 V. The line becomes a curve with a time constant of 0.3 us, and now `gbw` counts and `sr` does not.

## A sine that is too large

A sine with the amplitude A and the frequency f is steepest where it passes zero, with 2π · f · A. If that is more than the slew rate,
the output cannot follow. The limit is **f = sr / (2π · A)**. For 10 V at the output it is only 8 kHz, far below the bandwidth of 500 kHz.

```spice deck
A sine that the slew rate makes a triangle
.hdl "opamp.va"
.model m741 opamp
Vcc vcc 0 15
Vee vee 0 -15
Vin in  0 sin(0 5 20k)
Rf  out inm 10k
Rg  inm 0   10k
Rl  out 0   10k
N1  in inm out vcc vee m741
.tran 0.2u 200u 100u 0.2u
.meas tran peak max v(out)
.print tran v(in) v(out)
.end
```

<!-- slide Amplitude in V: Vin in 0 sin(0 [0.1 to 6] ?) -->
<!-- slide Frequency in Hz: Vin in 0 sin(0 ? [5k to 200k]) -->

The output should reach 10 V. It rises for half a period of 25 us at 0.5 V/us, which makes 12.5 V from the lowest to the highest point, and a
peak of 6.25 V. The simulation has 6.1 V<!-- = peak -->.

## Where the limit belongs

With an input of 10 V the output should be 20 V, and it stops 2 V below the supply. The obvious way to write that is a limit at the
output: show the voltage of the capacitor, but at most 13 V. The model does something else. When `mid` is above
`high`, a strong current takes away what the input stage delivers, and **the capacitor itself** stops.

```spice deck
An op-amp comes back from its limit
.hdl "opamp.va"
.model m741 opamp
Vcc vcc 0 15
Vee vee 0 -15
Vin in  0 pulse(0 10 10u 100n 100n 90u 1m)
Rf  out inm 10k
Rg  inm 0   10k
Rl  out 0   10k
N1  in inm out vcc vee m741
.tran 0.2u 300u 0 0.2u
.meas tran highest max v(out)
.meas tran back    trig v(in) val=5 fall=1 targ v(out) val=10 fall=1
.print tran v(in) v(out)
.end
```

The output stays at 12.87 V<!-- = highest -->. The input falls at 100 us, and the output passes 10 V after
5.8 us<!-- = back -->: 3 V at 0.5 V/us.

Now put the limit at the output instead. The highest voltage is the same, but the way back to 10 V takes
69 us<!-- = back in opamp.va: I(mid) <+ i_max * over / 10m; -> and in opamp.va: V(mid)) / r_out -> (V(mid) - over)) / r_out -->.
What happened? While the output stood at its limit, the input stage went on charging the capacitor, to 45 V, far beyond the
supply. On the way back all of that has to go before anybody sees something at the output. A real 741 cannot do that, because no part
of it has more than its supply.

The rule goes beyond op-amps: **a limit has to hold the quantity that remembers**, here the charge. Otherwise the model stores
what does not exist. The integral part of a controller has the same fault, where it is called *windup*.

## Try it

- Set `gain=1k` in the `.model` line of the first circuit. How far is the output from 10 V now, and why does the bandwidth stay?
  <!-- try: circuit 1: with .model m741 opamp gbw=1meg sr=0.5meg gain=1k -->
- Make `Rf` 90k and the step 0.5 V. The gain is 10, and the bandwidth a fifth of what it was:
  99 kHz<!-- = circuit 1: corner with Rf out inm 90k ; Vin in 0 pulse(0 0.5 10u 100n 100n 60u 1m) ac 1 ; .meas ac corner when vdb(out)=16.99 fall=1 -->.
  <!-- try: circuit 1: with Rf out inm 90k ; Vin in 0 pulse(0 0.5 10u 100n 100n 60u 1m) ac 1 -->
- Give the supply only 5 V on each side, with `Vcc vcc 0 5` and `Vee vee 0 -5`. Where does the output of the first circuit end?
  <!-- try: circuit 1: with Vcc vcc 0 5 ; Vee vee 0 -5 -->

The full model has a supply current and takes the current of the load from the supplies. It is among the
[examples](https://cyberdynecorp.github.io/ohmic/#/simulator?example=opamp741_amplifier), and the
[front page](https://cyberdynecorp.github.io/ohmic/#chips) has it with knobs. What neither has: bias currents of the inputs, a limit of the
common voltage of both inputs, and the 25 mA at which a real 741 stops to protect itself.

## Question

Up to which frequency does the output follow a sine that has an amplitude of 5 V at the *output*?

<!-- ask Frequency in Hz within 5 %: 15915 -->

<details>
<summary>Answer</summary>

0.5 V/us / (2π · 5 V) = 15.9 kHz. The gain does not appear: only what the output has to do counts. An op-amp with a slew rate of 10 V/us goes
up to 318 kHz with the same signal.

</details>

This is the end of the course. The [examples](https://cyberdynecorp.github.io/ohmic/#/simulator) of the simulator are a good place to
go on: take one, and change it.
