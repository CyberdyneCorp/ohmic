# A converter that regulates its output

A chip wants 3.3 V, and the supply has 12 V. A resistor between them would turn most of the energy into heat. A **buck converter**
switches the supply on and off so fast that a coil and a capacitor see only the average. Every computer board has several. In this
lesson you build one with two switches, give it a digital controller, and calculate why it does not swing.

## The idea

![The supply of 12 V feeds two switches in series, each with a body diode. The node sw between them leads through the inductor L1 to the output, where the capacitor C1 with its resistance and the load are. The output voltage becomes a number, goes through a PID controller, and a PWM with dead time drives both switches.](../buck-blocks.svg)

- The **upper switch** connects the coil to 12 V, and the **lower switch** to ground. They take turns, 100,000 times a second.
- The **inductor** and the **capacitor** let the average pass. If the upper switch is closed for 30 % of the time, that is 3.6 V.
- The **controller** measures the output, and chooses for how long the upper switch is closed.

The part of the period in which the upper switch is closed is the **duty cycle**. To give a signal through the length of
its pulses is called *pulse width modulation*, or **PWM**.

## The power stage

The two switches are one analog module. Real ones are transistors, and each has a diode inside, its **body diode**:

```verilog file=bridge.vams
`include "constants.vams"
`include "disciplines.vams"

module bridge(vin, sw, hs, ls);
    inout vin, sw;
    electrical vin, sw, gnd;
    ground gnd;
    input hs, ls;
    wire hs, ls;
    parameter real r_on  = 50m from (0:inf);    // Ohm, closed
    parameter real r_off = 1M  from (0:inf);    // Ohm, open
    parameter real slope = 5n  from (0:inf);    // s, to switch on or off
    parameter real diode = 1p  from [0:inf);    // A, saturation current of the body diodes
    real upper, lower;

    analog begin
        upper = transition(hs ? 1 / r_on : 1 / r_off, 0, slope);
        lower = transition(ls ? 1 / r_on : 1 / r_off, 0, slope);
        I(vin, sw) <+ V(vin, sw) * upper - diode * (limexp(V(sw, vin) / $vt) - 1);
        I(sw, gnd) <+ V(sw, gnd) * lower - diode * (limexp(V(gnd, sw) / $vt) - 1);
    end
endmodule
```

`hs` and `ls` close the *high side* and the *low side*. This module makes them, with a fixed duty cycle for now:

```verilog file=pwm.vams
`timescale 1ns / 1ps

module pwm(hs, ls);
    output reg hs, ls;
    parameter real period = 10000;      // ns
    parameter real dead   = 200;        // ns
    parameter real duty   = 0.3;        // Part of the period

    initial begin hs = 0; ls = 0; end

    always begin
        #(dead) hs = 1;
        #(duty * period) hs = 0;
        #(dead) ls = 1;
        #((1 - duty) * period - 2 * dead) ls = 0;
    end
endmodule
```

```spice deck
The power stage alone
.hdl "bridge.vams"
.hdl "pwm.vams"
.param duty=0.3
Vin vin 0 12
N1 hs ls pwm duty={duty}
N2 vin sw hs ls bridge
L1 sw 1 47u ic=1.75
Rl 1 out 80m
C1 out 2 100u ic=3.3
Rc 2 0 20m
Rload out 0 1.65
.tran 50n 1m uic
.meas tran mean avg v(out) from=0.9m to=1m
.meas tran low  min i(L1) from=0.9m to=1m
.meas tran high max i(L1) from=0.9m to=1m
.meas tran swing param='high-low'
.meas tran least min v(out) from=0.95m to=1m
.meas tran most  max v(out) from=0.95m to=1m
.meas tran ripple param='most-least'
.meas tran node min v(sw) from=0.9m to=1m
.meas tran supply max par('-i(Vin)') from=0.9m to=1m
.print tran v(out) v(sw) i(L1)
.end
```

<!-- slide Duty cycle: .param duty=[0.05 to 0.9] --> <!-- slide: L1 sw 1 [22u to 220u] ic=1.75 --> <!-- slide: Rc 2 0 [2m to 100m] -->

**The output** is 3.32 V<!-- = mean -->, and not 0.3 · 12 V = 3.6 V. A load of 2 A flows through 50 mΩ of a switch and 80 mΩ of the coil, which
takes 0.26 V. The body diodes take the rest.

**The current** in the coil goes up and down by 0.54 A<!-- = swing -->. While the lower switch is closed, the coil has the output voltage plus those
0.26 V. So it loses 3.58 V · 7 us / 47 uH = 0.53 A in each period. Twice the inductance halves it.

**The ripple** of the output is 11.6 mV<!-- = ripple -->. The changing current flows into the capacitor, and that has a resistance of its own, here
`Rc`. It makes 0.54 A · 20 mΩ = 10.8 mV. The capacitor adds only a little, because its own voltage is highest at another time. Whoever
adds the well-known I · T / (8 · C) = 6.7 mV to it calculates too much. With 50 mΩ the ripple is
26 mV<!-- = ripple with Rc 2 0 50m -->: a capacitor with a small resistance is often better than a large one.

## Dead time and body diodes

![Four waveforms over one period. Both gate signals are off in short dead times before and after the pulse of hs. There, the voltage at sw is a diode below ground. The current of the coil rises while hs is on, and falls otherwise.](../dead-time.svg)

Both switches must never be closed together: they would connect 12 V to ground. A real switch needs a while to open, so
the PWM waits 200 ns after opening one before it closes the other. Without this **dead time**, both conduct for a few nanoseconds, and the supply
gives 57 A<!-- = supply with N1 hs ls pwm duty={duty} dead=0 --> in place of 2.3 A<!-- = supply -->. In a real converter, that is how switches die.

But the current of a coil cannot stop. Where does it go while both switches are open? Through the body diode of the lower switch. So `sw`
goes down to -0.74 V<!-- = node -->, as you see at both ends of each pulse. Take the diodes away, and the coil drives its current through the open
switches, 1 MΩ each. The node goes to -40 kV<!-- = node with N2 vin sw hs ls bridge diode=0 -->. A model without these diodes is not a little less exact. It is
wrong.

The diodes lose more than a closed switch does: 0.74 V · 2 A, for 4 % of the time, is 59 mW. A longer dead time is safer, and costs more:
<!-- try: with N1 hs ls pwm duty={duty} dead=1000 -->

## The controller

The duty cycle has to follow the load and the supply, so something must measure the output and correct it:

```verilog file=controller.vams
`include "disciplines.vams"
`timescale 1ns / 1ps

module controller(fb, hs, ls);
    input fb;
    electrical fb;
    output reg hs, ls;
    parameter real target = 3.3;            // V
    parameter integer bits  = 10;           // Of the converter, whose full scale is 6.6 V
    parameter integer steps = 100;          // Of the PWM in a period of 10 us
    parameter integer dead  = 2;            // Steps
    parameter integer soft  = 100;          // Periods until the reference is at the target
    parameter integer carry = 1;            // Carry fractions of a step to the next period
    parameter real kp = 0.05, ki = 0.012, kd = 0.7;
    integer n, now, last, duty;
    real step, sum, wanted, rest;

    function integer code(input real volts);
        code = $floor(volts / 6.6 * (1 << bits));
    endfunction

    initial begin
        hs = 0; ls = 0; n = 0; last = 0; sum = 0; rest = 0;
        step = 10000.0 / steps;

        // The first measurement comes one step after the start
        #(step) forever begin
            if (n < soft) n = n + 1;
            now    = code(target * n / soft) - code(V(fb));     // The error
            sum    = min(max(sum + ki * now, 0), 0.9 * steps);
            wanted = min(max(kp * now + sum + kd * (now - last), 0), 0.9 * steps);
            last   = now;
            duty   = $floor(wanted + rest);
            rest   = carry ? wanted + rest - duty : 0;

            #(dead * step) if (duty > 0) hs = 1;
            #(duty * step) hs = 0;
            #(dead * step) ls = 1;
            #((steps - 2 * dead - duty) * step) ls = 0;
        end
    end
endmodule
```

Once in each period it turns the output into a number and compares it with the target. The error goes through a **PID** controller, which adds up three
parts:

- `kp` times the error: what is wrong *now*.
- `ki` times the sum of all errors: what *stays* wrong. This part moves until the error is zero.
- `kd` times the change of the error: where it is *going*.

The result is a number of steps, 100 of which are a period. The load takes 0.5 A at first, 2 A after 2 ms, and 0.5 A again after 3 ms:

```spice deck
A buck converter that regulates its output
.hdl "bridge.vams"
.hdl "controller.vams"
.param kp=0.05
.param ki=0.012
.param kd=0.7
Vin vin 0 12
N1 out hs ls controller kp={kp} ki={ki} kd={kd}
N2 vin sw hs ls bridge
L1 sw 1 47u
Rl 1 out 80m
C1 out 2 100u
Rc 2 0 20m
Vload load 0 pulse(0.5 2 2m 1u 1u 1m 2m)
Bload out 0 i={v(load)*min(max(v(out)/0.5,0),1)}
.tran 1u 4m
.meas tran start max v(out) from=0 to=1.9m
.meas tran mean avg v(out) from=1.6m to=1.9m
.meas tran low  min v(out) from=1.6m to=1.9m
.meas tran high max v(out) from=1.6m to=1.9m
.meas tran wander param='high-low'
.meas tran least min v(out) from=2m to=3m
.meas tran dip param='mean-least'
.meas tran most max v(out) from=3m to=4m
.print tran v(out) i(L1) v(load)
.end
```

<!-- slide Gain kp: .param kp=[0.01 to 0.2] --> <!-- slide Gain ki: .param ki=[0.002 to 0.04] --> <!-- slide Gain kd: .param kd=[0.05 to 1.5] --> <!-- slide: C1 out 2 [47u to 470u] -->

1. **The start.** The target rises for 1 ms, and the output follows it. Without this *soft start*, the output goes to
   4.1 V<!-- = start with N1 out hs ls controller kp={kp} ki={ki} kd={kd} soft=1 -->, which the chip behind it may not survive.
2. **More load.** The output falls to 2.94 V<!-- = least -->, and comes back.
3. **Less load.** It rises to 3.67 V<!-- = most -->. Look at `i(L1)`: it even goes below zero for a moment, back into the supply. A diode in place of the lower
   switch could not do that.

`Bload` is an electronic load, which takes the same current at every voltage. Below 0.5 V it takes less, as real ones do. An ideal current
source would pull the output below zero before the converter has started.

## Why it does not swing

The derivative part looks like a detail. Take it away:
<!-- try: with .param kd=0 -->

The output swings by volts. It is the same as with a [resonant circuit](../rc-and-rlc.md): the coil and the capacitor resonate at
1 / (2π√(L · C)) = 2.3 kHz, and beyond that frequency the output comes almost half a period late. A controller that pushes against what it saw half
a period ago pushes in the wrong direction.

So ask the loop at each frequency: if a small sine goes into the controller, how large does it come back, and how late? If it comes back just as large, the
loop feeds itself, unless the phase is far enough from half a period. The distance is the **phase margin**. With 45 degrees or more a loop comes to rest
quickly, and below zero it swings.

A netlist with switches has no answer in `.ac`, as a small signal sees them standing still. So take the average over a period in place of the
switches: `sw` has the duty cycle times 12 V. The controller is the same, and `absdelay` gives the values of the last period.

```verilog file=averaged.va
`include "disciplines.vams"

module averaged(vin, sw, fb);
    inout vin, sw;
    input fb;
    electrical vin, sw, fb, gnd, now, sum;
    ground gnd;
    parameter real target = 3.3, bits = 10, steps = 100;
    parameter real kp = 0.05, ki = 0.012, kd = 0.7;
    parameter real period = 10u;                        // s
    parameter real delay  = 2.95u;                      // s, from the sample to the end of the pulse
    real wanted;

    analog begin
        V(now) <+ (target - V(fb)) / 6.6 * pow(2, bits);
        V(sum) <+ absdelay(V(sum), period) + ki * V(now);
        wanted = kp * V(now) + V(sum) + kd * (V(now) - absdelay(V(now), period));
        V(sw) <+ V(vin) * absdelay(wanted, delay) / steps;
    end
endmodule
```

**The delay** is that from the sample to the moment that the controller can still move, the end of the pulse: 200 ns of dead time, and 27.5 % of
10 us.

```spice deck
The loop in small signals
.hdl "averaged.va"
.param kd=0.7
.param delay=2.95u
.model avg averaged kd={kd} delay={delay}
Vin vin 0 12
N1 vin sw fb avg
L1 sw 1 47u
Rl 1 out 130m
C1 out 2 100u
Rc 2 0 20m
Iload out 0 2
Vtest fb out dc 0 ac 1
.ac dec 100 200 50k
.meas ac cross  when vdb(out)=vdb(fb) cross=last
.meas ac after  find vp(out) when vdb(out)=vdb(fb) cross=last
.meas ac before find vp(fb)  when vdb(out)=vdb(fb) cross=last
.meas ac margin param='(after-before)*57.29578'
.print ac vdb(out) vdb(fb)
.end
```

<!-- slide Gain kd: .param kd=[0.1 to 1.5] --> <!-- slide Delay in s: .param delay=[1u to 25u] -->

`Vtest` stands in the way from the output to the controller. It has no voltage at rest, so the loop stays closed. `Rl` has the
50 mΩ of the closed switch, too. Where both curves meet, the signal comes back as large as it was: at 5.07 kHz<!-- = cross -->. The margin there is
68.8 degrees<!-- = margin -->. Without the derivative part it is -31 degrees<!-- = margin with .param kd=0 -->.

**By hand**, at 5.07 kHz: the controller turns the phase forward by 63 degrees, as the derivative part is the largest one there. The filter turns it back by 169. The delay
costs 360 · 5.07 kHz · 2.95 us = 5 degrees. That makes -111, which is 69 above -180.

The delay matters. A controller that takes a whole period longer for its calculation has only
51 degrees<!-- = margin with .param delay=12.95u --> left. That is why the model says exactly when it measures and when it acts.

### Measured with the switches

An average is an idea about the converter. Does the real one agree? Put a small sine at the same place, as the instruments for this do, and let the switches
run. `.meas` finds how much of the sine is on each side:

```spice deck
A sine in the feedback measures the loop
.hdl "bridge.vams"
.hdl "controller.vams"
.param f=5k
.param w='6.283185307*f'
Vin vin 0 12
N1 fb hs ls controller bits=14 kp={0.05/16} ki={0.012/16} kd={0.7/16}
N2 vin sw hs ls bridge
L1 sw 1 47u
Rl 1 out 80m
C1 out 2 100u
Rc 2 0 20m
Bload out 0 i={2*min(max(v(out)/0.5,0),1)}
Vtest fb out sin(0 20m {f})
.tran 1u 4m
.meas tran oc avg par('v(out)*cos(w*time)') from=2m to=4m
.meas tran os avg par('v(out)*sin(w*time)') from=2m to=4m
.meas tran fc avg par('v(fb)*cos(w*time)') from=2m to=4m
.meas tran fs avg par('v(fb)*sin(w*time)') from=2m to=4m
.meas tran gain   param='sqrt((oc*oc+os*os)/(fc*fc+fs*fs))'
.meas tran margin param='(atan2(fs,fc)-atan2(os,oc))*57.29578'
.print tran v(out) v(fb)
.end
```

At 5 kHz the sine comes back 1.01<!-- = gain --> times as large, 68.8 degrees<!-- = margin --> away from -180. The average has
1.02<!-- = circuit 3: average adding .meas ac near find vdb(out) at=5k and adding .meas ac far find vdb(fb) at=5k and adding .meas ac average param='pow(10,(near-far)/20)' --> and
68.8 degrees<!-- = circuit 3: average adding .meas ac near find vp(out) at=5k and adding .meas ac far find vp(fb) at=5k and adding .meas ac average param='(near-far)*57.29578' -->. At 10 kHz it measures
0.48<!-- = gain with .param f=10k -->, and the average has
0.47<!-- = circuit 3: average adding .meas ac near find vdb(out) at=10k and adding .meas ac far find vdb(fb) at=10k and adding .meas ac average param='pow(10,(near-far)/20)' -->. The feedback converter has 14 bits here, with gains that fit, because the sine is only
as large as three steps of the one with 10 bits.

## Steps that are too coarse

The PWM knows only whole steps. One of them, 1 % of the period, moves the output by 120 mV. One step of the feedback converter is 6.6 V / 1024 = 6.4 mV. So
the controller sees errors that it cannot correct: with one duty cycle the output is too low, with the next one too high. It goes back and forth for ever. This
is a **limit cycle**.

The controller above avoids most of that. It keeps the fraction of a step that it could not give, and adds it to the next period. So 28.4 steps
become 28 in three of five periods and 29 in two, and the filter takes the average. The output stays within
19 mV<!-- = circuit 2: wander --> with it, ripple included, and wanders by 42 mV<!-- = circuit 2: wander with N1 out hs ls controller kp={kp} ki={ki} kd={kd} carry=0 --> without. The other way
is a finer PWM. With 2000 steps in a period, one is 6 mV, less than one of the feedback converter, and even without the
fractions 17 mV<!-- = circuit 2: wander with N1 out hs ls controller steps=2000 dead=40 kp={20*kp} ki={20*ki} kd={20*kd} carry=0 --> are left. But such a PWM needs a clock of 200 MHz.

## How deep does it fall?

When the load jumps by 1.5 A, the coil cannot follow at once. Until the loop has reacted, the capacitor gives the difference. A loop reacts within
about 1 / (2π · 5.07 kHz) = 31 us, and in this time 1.5 A take 1.5 A · 31 us / 100 uF = 0.47 V from the capacitor. The simulation has 0.37 V<!-- = circuit 2: dip -->, as the
loop does not wait until the end. The estimate shows what helps: a larger capacitor, or a faster loop. But a larger capacitor also makes the loop slower, unless the gains
follow.

## Try it

- Double the derivative part. The dip is smaller, but noise and coarse steps get through more easily.
  <!-- try: circuit 2: with .param kd=1.4 -->
- Take a capacitor of 220 uF and leave the gains. The output swings longer after each step of the load. <!-- try: circuit 2: with C1 out 2 220u -->
- Give the power stage almost no load. The current of the coil goes below zero in each period, and flows back through the lower switch.
  <!-- try: circuit 1: with Rload out 0 33 -->

The [examples](https://cyberdynecorp.github.io/ohmic/#/simulator?example=buck_sync_digital) have the converter as one module with a clock and a reset. Its test
bench checks the start, both steps of the load, the mean, the ripple, the dead time and the phase margin. The
[timer](timer-555.md), the [op-amp](opamp-741.md), the [SAR converter](sar-adc.md) and the [PLL](pll.md) have such models, too. The
[front page](https://cyberdynecorp.github.io/ohmic/#buck) has it with knobs.

## Question

The controller needs time for its calculation. How long may the delay from the sample to the end of the pulse be, if 45 degrees have to
be left?

<!-- ask Delay in s within 3 %: circuit 3: margin is 45 with .param delay=[16u] -->

<details>
<summary>Answer</summary>

There are 68.8 degrees with 2.95 us, so 23.8 may go. A delay does not change the size of a sine, so the loop still crosses at 5.07 kHz, where 1 us costs
360 · 5.07 kHz · 1 us = 1.82 degrees. That is another 13.1 us, and 16.0 us together: 45.0 degrees<!-- = circuit 3: margin with .param delay=16.0u -->.

</details>

This is the end of the course. The [examples](https://cyberdynecorp.github.io/ohmic/#/simulator) of the simulator are a good place to
go on: take one, and change it.
