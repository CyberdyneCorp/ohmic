# How good is a converter?

The [converter with four bits](converter.md) had its capacitors, switches and logic in separate parts. This lesson puts a
converter with ten bits into one module of Verilog-AMS, gives it the errors of a real chip, and measures them in the
way data sheets do: with a ramp and with a sine.

## What is inside

![The input goes through a switch to a hold capacitor. A comparator compares its voltage with that of a DAC. The search sets the bits at the DAC, one for each clock, and gives out the code.](../sar-blocks.svg)

- A **switch** and a **hold capacitor** keep the input still while the converter works.
- The **DAC** makes a voltage from a number: it adds one weight for each bit that is 1. The largest weight is half of the
  reference, the next one a quarter, and so on.
- The **comparator** says which voltage is higher.
- The **search** tries one bit for each clock.

One step of the code is called **LSB**, from *least significant bit*. With ten bits and 3.3 V it is 3.3 V / 1024 = 3.2 mV.

```verilog file=adc.vams
`include "disciplines.vams"
`timescale 1ns / 1ps

module adc(vin, vref, clk, code, done);
    parameter integer bits = 10 from [2:16];
    input vin, vref, clk;
    electrical vin, vref, hold, dac;
    output reg [bits-1:0] code;
    output reg done;
    parameter real r_on  = 100 from (0:inf);    // Ohm, the closed switch
    parameter real r_off = 1T  from (0:inf);    // Ohm, the open one
    parameter real c     = 2p  from (0:inf);    // F, the hold capacitor
    parameter real sigma = 0   from [0:inf);    // Error of the weights, such as 0.01 for 1 %
    parameter integer seed = 1;
    reg sample;
    reg [bits-1:0] trial;                       // The weights that are on the balance
    integer place, k, s;
    real sum, weight[0:bits-1];

    initial begin
        sample = 1;
        trial  = 0;
        place  = bits - 1;
        code   = 0;
        done   = 0;
    end

    always @(posedge clk)
        if (sample) begin                       // Open the switch and put on the first weight
            sample <= 0;
            done   <= 0;
            place  <= bits - 1;
            trial  <= 1 << (bits - 1);
        end else if (place > 0) begin           // Keep it or not, and put on the next one
            trial[place]     <= V(hold, dac) >= 0;
            trial[place - 1] <= 1;
            place            <= place - 1;
        end else begin                          // The last one: done
            trial[0] <= V(hold, dac) >= 0;
            code     <= trial - (V(hold, dac) < 0);
            done     <= 1;
            sample   <= 1;
        end

    analog begin
        @(initial_step) begin
            s = seed;
            for (k = 0; k < bits; k = k + 1)
                weight[k] = (1 << k) * $rdist_normal(s, 1, sigma);
        end
        sum = 0;
        for (k = 0; k < bits; k = k + 1)
            sum = sum + trial[k] * weight[k];
        V(dac) <+ V(vref) * transition(sum, 1n, 2n) / (1 << bits);

        I(vin, hold) <+ V(vin, hold) * transition(sample ? 1 / r_on : 1 / r_off, 0, 0.5n);
        I(hold)      <+ c * ddt(V(hold));
    end
endmodule
```

The search is digital, the rest is analog. `$rdist_normal(s, 1, sigma)` draws a random number near 1, one for each weight.
It stands at `@(initial_step)`, so the weights are drawn once and then stay, as in a chip that has left the factory. The guide has more on
[random numbers](../../guide/verilog-a.md#random-numbers).

## The search, bit by bit

```spice deck
One conversion
.hdl "adc.vams"
Vref ref 0 3.3
Vin  in  0 1
Vclk clk 0 pulse(0 5 50n 1n 1n 24n 50n)
N1 in ref clk [c9 c8 c7 c6 c5 c4 c3 c2 c1 c0] done adc
.tran 1n 640n
.meas tran found find v(n1#dac) at=595n
.print tran v(n1#hold) v(n1#dac)
.end
```

<!-- slide Input in V: Vin in 0 [0 to 3.3 step 0.01] -->

`v(n1#dac)` comes closer to the held voltage with each clock. The input of 1 V is 310.3 LSB. This is what happens to it:

| Weight | On the balance | Is the input higher? | Sum that stays |
| --- | --- | --- | --- |
| 512 | 512 | no | 0 |
| 256 | 256 | yes | 256 |
| 128 | 384 | no | 256 |
| 64 | 320 | no | 256 |
| 32 | 288 | yes | 288 |
| 16 | 304 | yes | 304 |
| 8 | 312 | no | 304 |
| 4 | 308 | yes | 308 |
| 2 | 310 | yes | 310 |
| 1 | 311 | no | 310 |

The code is 310, and the DAC ends at 310 · 3.3 V / 1024 = 999.0 mV<!-- = found -->. Ten questions are enough for 1024 answers. That
is why this kind is in nearly every microcontroller. Its name is **SAR**, for *successive approximation register*.

Every input between 310 and 311 LSB gives this code. So even a perfect converter is up to half an LSB away from the middle of its
code. Nothing can take away this **quantisation error**, except more bits.

## Weights that are not equal

On a chip the weights are capacitors, and no two of them are exactly alike. That is called **mismatch**. A weight that is
too large or too small moves all codes that use it, so some codes become wider and others narrower:

![A staircase of codes over the input. One step is too wide, one code is missing, and the step after it is twice as wide.](../code-widths.svg)

- **DNL**, differential nonlinearity: by how much the width of a code differs from one LSB. At -1 the code has no width and
  never comes.
- **INL**, integral nonlinearity: the sum of all DNL up to a code. It says how far the staircase has moved there.

To measure them, let the input rise evenly and count how often each code comes. This module does it, with a converter of six bits, for which
512 samples are enough:

```verilog file=ramp.vams
`include "disciplines.vams"
`timescale 1ns / 1ps
`include "adc.vams"

module ramp;
    parameter integer bits = 6;
    parameter real sigma = 0;
    parameter integer seed = 1;
    localparam integer codes = 1 << bits, samples = 8 * codes;
    electrical vin, vref;
    reg clk;
    wire [bits-1:0] code;
    wire done;
    integer hits [0:codes-1];
    integer n, k;
    real level, average, dnl, inl, low, high, lowest, highest;

    adc #(.bits(bits), .sigma(sigma), .seed(seed))
        dut(.vin(vin), .vref(vref), .clk(clk), .code(code), .done(done));

    analog begin
        V(vref) <+ 3.3;
        V(vin)  <+ transition(level, 0, 1n);
    end

    always #25 clk = ~clk;

    initial begin
        clk = 0;
        for (k = 0; k < codes; k = k + 1) hits[k] = 0;
        for (n = 0; n < samples; n = n + 1) begin
            level = 3.3 * (n + 0.5) / samples;
            @(posedge done) #1 hits[code] = hits[code] + 1;
        end
        // The two codes at the ends do not count
        average = 0;
        for (k = 1; k < codes - 1; k = k + 1) average = average + hits[k];
        average = average / (codes - 2);
        inl = 0; low = 0; high = 0; lowest = 0; highest = 0;
        for (k = 1; k < codes - 1; k = k + 1) begin
            dnl = hits[k] / average - 1;
            inl = inl + dnl;
            low     = min(low, dnl);
            high    = max(high, dnl);
            lowest  = min(lowest, inl);
            highest = max(highest, inl);
        end
        $display("DNL %.2f to %.2f, INL %.2f to %.2f LSB", low, high, lowest, highest);
        $finish;
    end
endmodule
```

```spice deck
A ramp counts the codes
.hdl "ramp.vams"
N1 ramp sigma=0.02 seed=3
.tran 100n 10m
.print tran v(n1#dut.hold) v(n1#dut.dac)
.end
```

<!-- slide Error of the weights: N1 ramp sigma=[0 to 0.05 step 0.005] ? -->

```text output
note: DNL -1.00 to 0.48, INL -0.58 to 0.67 LSB
```

The weights are off by 2 % or so, and this converter has a missing code. The largest weight counts most: 2 % of 32 LSB is 0.64 LSB, and
all of it shows between the codes 31 and 32, where the largest weight comes on and all others go off. With `sigma=0` all numbers are 0.
<!-- try: with N1 ramp sigma=0 seed=3 -->

**Another chip** has other weights. `seed` chooses them, and each seed gives the same chip in every run. Number 1 has no missing code:
<!-- try: with N1 ramp sigma=0.02 seed=1 -->

**Why the first and the last code do not count.** The first code also comes for every input below 0 V, and the last one for every
input above the reference. How often they come says how far the ramp went, and nothing about the converter. So nobody
can give them a width, and the average is taken without them.

All weights have the same relative error here. In a real chip a large weight is made of many equal
capacitors, whose errors partly cancel, so its relative error is smaller.

## A sine tells the rest

A ramp is slow. It does not show what happens with a signal that moves. For that the converter gets a sine, and one asks how much of the
output is the sine, and how much is anything else, noise and distortion together. This ratio is **SNDR**.

What does a perfect converter reach? Its error lies evenly between -½ and ½ LSB, which has an RMS value of 1/√12 LSB. The
largest sine has an amplitude of 2^N / 2 LSB. The ratio of the two is

**6.02 · N + 1.76 dB**, so 61.96 dB for ten bits.

Turned around, (SNDR - 1.76) / 6.02 says how many bits a perfect converter would need to be as good as this one: the
**effective number of bits**. The sine below has 98 % of the range, which costs 0.18 dB, so 9.97 bits are to be expected.

```verilog file=sine.vams
`include "constants.vams"
`include "disciplines.vams"
`timescale 1ns / 1ps
`include "adc.vams"

module sine;
    parameter integer bits = 10;
    parameter integer samples = 256;
    parameter real cycles = 7;                  // In the whole record
    parameter real sigma = 0;
    parameter integer seed = 1;
    parameter real r_off = 1T;
    electrical vin, vref;
    reg clk;
    wire [bits-1:0] code;
    wire done;
    integer n, line;                            // The sine is one line of the spectrum
    real turn, x, sum, squares, a, b, signal, noise, ratio;

    adc #(.bits(bits), .sigma(sigma), .seed(seed), .r_off(r_off))
        dut(.vin(vin), .vref(vref), .clk(clk), .code(code), .done(done));

    analog begin
        V(vref) <+ 3.3;
        // 98 % of the range
        V(vin) <+ 1.65 + 1.617 * sin(2 * `M_PI * cycles * $abstime / (samples * (bits + 1) * 50n));
    end

    always #25 clk = ~clk;

    initial begin
        clk = 0; line = cycles; sum = 0; squares = 0; a = 0; b = 0;
        for (n = 0; n < samples; n = n + 1) begin
            @(posedge done) #1;
            x       = code;
            turn    = 2 * `M_PI * line * n / samples;
            sum     = sum + x;
            squares = squares + x * x;
            a       = a + x * cos(turn);
            b       = b + x * sin(turn);
        end
        signal = 2 * (a * a + b * b) / samples / samples;
        noise  = squares / samples - pow(sum / samples, 2) - signal;
        ratio  = 10 * $log10(signal / noise);
        $display("SNDR %.2f dB, %.2f effective bits", ratio, (ratio - 1.76) / 6.02);
        $finish;
    end
endmodule
```

```spice deck
A sine measures noise and distortion
.hdl "sine.vams"
N1 sine sigma=0
.tran 100n 1m
.print tran v(n1#vin) v(n1#dut.hold)
.end
```

<!-- slide Error of the weights: N1 sine sigma=[0 to 0.01 step 0.001] -->

```text output
note: SNDR 61.52 dB, 9.93 effective bits
```

The result differs a little from the formula, as 256 samples do not meet all errors equally often. With weights that are off by
0.2 %, 9.7 bits are left, and with 1 % only 8. The converter still gives out ten bits, but the last two mean nothing.
<!-- try: with N1 sine sigma=0.01 -->

`x = code` in the module is there for a reason. `code * code` would be calculated with the ten bits of `code`, and
lose the rest. A `real` has no such limit.

## Whole cycles need no window

`line` is the number of whole cycles in the record. Only at this one frequency does the module look for the sine, and it calls all of the
rest an error. That is right because the record holds **whole cycles**. The mathematics behind a spectrum repeats the
record for ever:

![Above, a record with two cycles continues without a seam when it is repeated. Below, one with 2.3 cycles has a jump at every seam.](../whole-cycles.svg)

After 7 cycles the sine is where it began, so the repeated record is still one sine. After 7.5 cycles it is not. There is a jump at
every seam, and its power spreads over all frequencies. The converter did not change, but it seems to have no bits at all:
<!-- try: with N1 sine cycles=7.5 -->

Who cannot choose the frequency multiplies the record with a **window**, which fades it in and out. That hides the seam, but it
makes the line of the sine wider, and one has to count its neighbours too. In a test you can choose, so choose whole cycles.

There is a second trap. With 64 cycles in 256 samples each cycle is sampled at the same four places. The same four codes come again
and again, always with the same errors, and these look like a part of the sine. The result is 24.6 bits for a converter that has ten:
<!-- try: with N1 sine cycles=64 -->

So the number of cycles and the number of samples must have no common factor. For 256 samples, take an odd number of cycles.

## The switch and the hold capacitor

Now a fast sine, with 101 cycles in the record. That is close to half of the sampling rate, the highest frequency that a
converter can tell from a lower one:
<!-- try: with N1 sine cycles=101 -->

The result is as good as before, although the switch needs 0.5 ns to open and the input moves by up to 3.6 mV in this time, more than one LSB.
Opening late by the same time in every sample only means that the sine is sampled later. A delay is no distortion.

An open switch still conducts a little. Here that was 1 TΩ. With 10 MΩ, the capacitor of 2 pF follows the input with a time constant
of 20 us, while the search takes half a microsecond:
<!-- try: with N1 sine cycles=101 r_off=10meg -->

Now 7.4 bits are left. The slow sine from before does not notice, as it hardly moves during a search. A test with a constant
voltage would never find this fault. The circuit below shows it for one sample. The input falls to 0 V as soon as the switch is open:

```spice deck
The input moves on while the switch is open
.hdl "adc.vams"
Vref ref 0 3.3
Vin  in  0 pwl(0 3 60n 3 61n 0)
Vclk clk 0 pulse(0 5 50n 1n 1n 24n 50n)
.param open=10meg
N1 in ref clk [c9 c8 c7 c6 c5 c4 c3 c2 c1 c0] done adc r_off={open}
.tran 1n 545n
.meas tran before find v(n1#hold) at=60n
.meas tran after  find v(n1#hold) at=545n
.meas tran droop  param='before-after'
.print tran v(in) v(n1#hold) v(n1#dac)
.end
```

<!-- slide Open switch in Ω: .param open=[1meg to 1g] -->

The held voltage falls by 72 mV<!-- = droop -->, or 22 LSB, while the search goes on. The first bits were right when they were
decided, and the last ones have to make up for it. They cannot, as together they are too small.

## Try it

- Give the first netlist an input of 1.652 V, just above half of the reference. Only the largest bit stays. At 1.648 V, just below, all
  the others stay: the two codes have no bit in common.
  <!-- try: circuit 1: with Vin in 0 1.652 --> <!-- try: circuit 1: with Vin in 0 1.648 -->
- Double the hold capacitor in the last netlist: add `c=4p`. The droop halves, but the closed switch needs twice the time to charge it.
  <!-- try: circuit 4: with N1 in ref clk [c9 c8 c7 c6 c5 c4 c3 c2 c1 c0] done adc r_off={open} c=4p -->
- Take `bits=8` for the sine. The formula says 7.97 effective bits.
  <!-- try: circuit 3: with N1 sine bits=8 -->

The [examples](https://cyberdynecorp.github.io/ohmic/#/simulator?example=sar_adc_10b) have the full converter, with a reset, a start signal and
an offset of the comparator. Its test bench checks every code and writes a file, from which `sar_adc_analysis.py` calculates the same numbers in Python. The
[front page](https://cyberdynecorp.github.io/ohmic/#converter) has it with knobs.

## Question

How large must the resistance of the open switch be in the last netlist, so that the held 3 V fall by only half an LSB, 1.61 mV? The time is 485 ns.

<!-- ask Resistance in Ω within 5 %: circuit 4: droop is 1.61mV with .param open=[452meg] -->

<details>
<summary>Answer</summary>

For so small a change the current stays the same: 3 V / R. It takes away the charge 3 V / R · 485 ns, which must be 2 pF · 1.61 mV. So
R = 3 V · 485 ns / (2 pF · 1.61 mV) = 452 MΩ. The simulation has a droop of 1.61 mV<!-- = circuit 4: droop with .param open=452meg --> with it.

</details>

This is the end of the course. The [examples](https://cyberdynecorp.github.io/ohmic/#/simulator) of the simulator are a good place to
go on: take one, and change it.
