# A complete converter

An **analog-to-digital converter** turns a voltage into a number. The kind in most microcontrollers needs a comparator,
some logic and a few capacitors. This lesson builds one with four bits, each part in the language that suits it, and then
tests it as a manufacturer would.

## Weighing a voltage

The converter works like a balance with weights of 8, 4, 2 and 1. It puts on the heaviest weight and asks: is the input
still heavier? If so, the weight stays, else it goes. Then comes the next one. After four questions the weights that
stayed are the number. This is **successive approximation**.

| Part | Language |
| --- | --- |
| Capacitors as weights, and two switches | SPICE |
| The balance: a comparator | Verilog-AMS, with both halves |
| The hand that places the weights | Verilog |

The comparator looks at two voltages and decides when the clock falls. Its analog half is the capacitance of its
inputs:

```verilog file=comparator.vams
`include "disciplines.vams"
`timescale 1ns / 1ps

module comparator(plus, minus, clk, is_above);
    input plus, minus, clk;
    output is_above;
    electrical plus, minus;
    logic clk;
    reg is_above;
    parameter real offset = 0;                  // V
    parameter real c = 1f from [0:inf);         // F

    initial is_above = 0;

    always @(negedge clk)
        is_above <= V(plus, minus) > offset;

    analog begin
        I(plus)  <+ c * ddt(V(plus));
        I(minus) <+ c * ddt(V(minus));
    end
endmodule
```

The logic acts when the clock rises. So the capacitors have half a period to settle before the comparator looks, and
its answer has the other half to arrive.

```verilog file=sar.v
`timescale 1ns / 1ps

module sar(clk, is_above, sample, trial, code);
    input clk, is_above;
    output reg sample;
    output reg [3:0] trial, code;
    reg [3:0] weight;                           // The bit that is on the balance
    integer count [0:15];                       // How often each code came
    integer k;

    initial begin
        sample = 1;
        trial  = 0;
        code   = 0;
        weight = 0;
        for (k = 0; k < 16; k = k + 1)
            count[k] = 0;
        #48500;
        for (k = 0; k < 16; k = k + 1)
            $write("%0d ", count[k]);
        $display;
    end

    always @(posedge clk)
        if (sample) begin                       // Put on the first weight
            sample <= 0;
            weight <= 8;
            trial  <= 8;
        end else if (weight != 0) begin         // Keep it or not, and try the next
            trial  <= (is_above ? trial : trial & ~weight) | weight >> 1;
            weight <= weight >> 1;
        end else begin                          // Done: take a new sample
            code   <= trial;
            count[trial] = count[trial] + 1;
            trial  <= 0;
            sample <= 1;
        end
endmodule
```

- `trial` holds the weights that are on the balance, one bit for each.
- `trial & ~weight` takes the last one off, `| weight >> 1` puts the next one on.
- `count` is an array, or **memory**: sixteen numbers. The second part of `initial` waits for 48,500 ns and writes them.

## The circuit

```spice deck
A converter with four bits
.hdl "comparator.vams"
.hdl "sar.v"
Vclk clk 0 pulse(0 5 50n 1n 1n 49n 100n)
Vin  in  0 pwl(0 0 48u 5)
* Sample and hold
S1    in    hold sample 0 closed
S2    level 0    sample 0 closed
Chold hold  0    5p
.model closed sw(vt=2.5 vh=0.5 ron=100 roff=1T)
* Balance and logic
N1 hold level clk above comparator
N2 clk above sample [t3 t2 t1 t0] [c3 c2 c1 c0] sar
* Weights
C3   level t3 800f
C2   level t2 400f
C1   level t1 200f
C0   level t0 100f
Cend level 0  100f
.tran 10n 49u
.meas tran first trig v(c0) val=0.5 rise=1 targ v(c1) val=0.5 rise=1
.meas tran seven trig v(c0) val=0.5 rise=4 targ v(c3) val=0.5 rise=1
.print tran v(in) v(level) c3 c0
.end
```

<!-- slide: C3 level t3 [600f to 1000f] -->

```text output
note: 5 5 5 5 5 5 5 5 5 5 5 5 5 5 5 5
```

While `sample` is 1, `hold` follows the input, and both sides of all weights are at 0 V. Then the logic lifts the lower
end of some capacitors to 5 V. They divide this voltage with the rest: all together have 1600 fF, so `C3` alone lifts
`level` by 5 V · 800 / 1600 = 2.5 V, half of the range. `level` is 5 V · `trial` / 16, and the comparator asks whether
`hold` is higher.

Look at `v(level)`: it goes up in the staircase of a search, and comes closer to the input with each step. Below it are the highest and
the lowest bit of the code.

## Reading the bus

Press **Open in the simulator**. The oscilloscope shows the buses `n2.trial` and `n2.code` as rows with numbers. Zoom in
on one conversion near 34 us. The input is 3.5 V, and `trial` tries 8, 12, 10 and 11. The code is 11, as 3.5 / 5 · 16 =
11.2.

On your computer, `ohmic run adc.cir -o adc.vcd` saves all digital signals in a **value change dump**, for a viewer such
as GTKWave. The numbers are 4 bits wide there, too.

## Counting the codes

How do you know that a converter is right? You could compare every code with the input. Manufacturers do something
simpler: they let the input rise evenly and **count how often each code comes**. If all steps are equally wide, all counts
are equal.

**By hand:** a conversion takes one clock for the sample, four for the bits and one for the end, together 0.6 us. The
input needs 48 us for 16 codes, 3 us for each. That is five conversions for each code, and the message says so. The time
between two codes is 3.0 us<!-- = first -->.

Now make a mistake that every chip has: a capacitor of the wrong size. With `C3 level t3 900f`, all weights
together are 1700 fF. Code 7 ends at 9/17 of the range, where weight 8 begins to stay. It began at 7/17. So it is
twice as wide as all others. The count for 7 is 10 now, and the code lasts
6.0 us<!-- = seven with C3 level t3 900f -->. How much the worst step differs from a right one is called
**differential nonlinearity**. Here it is almost a whole step.

## Try it

- Give the comparator an offset: `N1 hold level clk above comparator offset=0.1`. All codes shift, and the counts at the
  two ends change.
  <!-- try: with N1 hold level clk above comparator offset=0.1 -->
- Make the clock five times as fast, `Vclk clk 0 pulse(0 5 50n 1n 1n 9n 20n)`. Every code comes 25 times now, and the last one
  a few times more, as the input stays at 5 V at the end. Which part will be the first that cannot follow if you go on?
  <!-- try: with Vclk clk 0 pulse(0 5 50n 1n 1n 9n 20n) -->
- Take `Vin in 0 sin(2.5 2.4 50k)`. The counts are high at both ends, since a sine stays longest near its peaks.
  <!-- try: with Vin in 0 sin(2.5 2.4 50k) -->

A version with eight bits is among the examples of the [simulator](https://cyberdynecorp.github.io/ohmic/#/simulator),
"Converter with analog and digital Verilog-AMS". There one module holds the comparator, the logic and an analog output, and
only the capacitors and switches are SPICE.

## Question

What happens to the codes if `C3` is too *small*, with 700 fF?

<details>
<summary>Answer</summary>

Weight 8 now lifts `level` to 7/15 of 5 V, and the weights 4, 2 and 1 together do the same. Every voltage that is above
7/15 keeps weight 8, and none below comes to 7. So code 7 **never appears**: its count is 0. After 6 comes 8, and
3.0 us<!-- = seven with C3 level t3 700f ; .meas tran seven trig v(c3) val=0.5 rise=1 targ v(c0) val=0.5 rise=4 -->
later 9. This is a **missing code**. A control loop that wants to hold its input at 7 jumps between 6 and 8 for ever.

</details>
