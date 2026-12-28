# A module with both halves

A sampler reads a voltage when a clock tells it to. The clock is digital, the voltage is not, so where does the module
belong? In Verilog-AMS it can be both. After this lesson you can write such a module, and you know which half may do
what.

## A sampler

This module rounds a voltage down to one of sixteen steps at every clock, and gives the step out as a voltage again.
Its file ends in `.vams`:

```verilog file=sampler.vams
`include "disciplines.vams"
`timescale 1ns / 1ps

module sampler(clk, in, out);
    input clk, in;
    output out;
    logic clk;
    electrical in, out;
    parameter real full = 5    from (0:inf);    // V
    parameter real ramp = 100n from (0:inf);    // s
    reg [3:0] code;

    initial code = 0;

    always @(posedge clk)
        code <= $rtoi(V(in) / full * 16);

    analog
        V(out) <+ transition(full * code / 16, 0, ramp);
endmodule
```

The **digital half** is everything in `initial`, `always` and `assign`, as in [Verilog](../verilog.md). The **analog
half** is what `analog` begins, as in the first six lessons. New are the places where they touch:

- `logic clk;` gives the clock a discipline. `electrical` nets have a voltage and belong to the analog half, `logic`
  nets have the levels 0, 1, unknown and open, and belong to the digital one.
- `V(in)` stands in digital code. It is the voltage at this moment.
- `code` stands in analog code. There it is a number from 0 to 15.
- `transition` makes a ramp of each jump. A `reg` changes in no time, and the lesson on
  [events](events.md#two-rules) said what an output that jumps does to a simulator.
- `$rtoi` cuts the fraction off. Without it, a number that goes into a `reg` is rounded to the nearest one.

```spice deck
A sine in sixteen steps
.hdl "sampler.vams"
Vclk clk 0 pulse(0 5 5u 10n 10n 5u 10u)
Vin  in  0 sin(2.5 2 1k)
N1 clk in out sampler
R1 out 0 10k
.tran 1u 1m
.meas tran held find v(out) at=108u
.meas tran top  max v(out)
.print tran v(in) v(out)
.end
```

<!-- slide Frequency in Hz: Vin in 0 sin(2.5 2 [500 to 5k]) -->

`N1` names the module itself. A `.model`, as for Verilog-A, is possible but not needed.

### By hand

The clock rises at 105 us. The input has 2.5 V + 2 V · sin(2π · 0.105) = 3.73 V there, and 3.73 / 5 · 16 = 11.9. So the
code is 11, and the output 11 · 5 V / 16 = 3.44 V: 3.44 V<!-- = held -->. The highest input, 4.5 V, gives 14.4, so the
highest step is 14, or 4.38 V<!-- = top -->.

## Reading across the border

Each half can read what the other one has:

| In digital code | In analog code |
| --- | --- |
| Voltages and currents: `V(in)`, `V(a, b)`, `I(a, b)` | Nets, `reg` and numbers: `code`, `code[3]`, `!clk` |
| `real` and `integer` that analog code sets | `real` and `integer` that digital code sets |

Reading is all. To *change* something, each half has its own means: digital code assigns with `=` and `<=`, analog code
contributes with `<+`. A clock cannot set a voltage. It sets a `reg`, and analog code makes a voltage of it.

## Who owns a variable

A `reg` always belongs to the digital half. An `integer` or a `real` belongs to the half that assigns it, and only one
half may. This module counts pulses, and wants to start anew when a voltage is low:

```verilog file=both.vams
`include "disciplines.vams"

module both(clk, in, out);
    input clk, in;
    output out;
    logic clk;
    electrical in, out;
    integer count;

    always @(posedge clk) count = count + 1;

    analog begin
        if (V(in) < 1) count = 0;
        V(out) <+ transition(count, 0, 100n);
    end
endmodule
```

```spice deck
A variable with two owners
.hdl "both.vams"
Vclk clk 0 pulse(0 5 1u 10n 10n 1u 2u)
Vin  in  0 2
N1 clk in out both
R1 out 0 10k
.tran 0.1u 10u
.end
```

```text output
error[VA010]: `count` is set here in the digital half and elsewhere in the analog one
= help: a variable belongs to one half; the other one can read it and set its own
error[VA010]: `count` is set here in the analog half and elsewhere in the digital one
```

If this were allowed, nobody could say which value counts when both assign at the same time. The cure: let the digital
half do both, since it can read the voltage. Take the line with `if` out, and write

```verilog
initial count = 0;
always @(posedge clk) count = V(in) < 1 ? 0 : count + 1;
```

## Two traps in the names

- A `.vams` file has the reserved words of both languages. `edge`, a parameter in our [comparator](events.md) in
  Verilog-A, is a word of Verilog, so the ramp has another name here.
- In analog code `100n` is a time in seconds. In digital code, delays such as `#100` count in the unit of
  `` `timescale ``, here nanoseconds.

## Try it

- Give the sampler more steps: `reg [7:0] code;` and 256 in place of both 16. The staircase becomes a sine again.
  <!-- try: circuit 1: in sampler.vams: reg [3:0] code -> reg [7:0] code ; full * 16 -> full * 256 ; code / 16 -> code / 256 -->
- Repair `both.vams` as above. `v(out)` climbs by 1 V with each clock.
  <!-- try: circuit 2: in both.vams: count = count + 1; -> count = V(in) < 1 ? 0 : count + 1; initial count = 0; ; if (V(in) < 1) count = 0; -> -->
- Leave out `initial code = 0;`. The message is about bits that are `x`. The last lesson of this course comes back to
  it.
  <!-- try to fail: circuit 1: in sampler.vams: initial code = 0; -> -->

## Question

What does the first circuit show with `Vin in 0 sin(2.5 2.6 1k)`, whose peak is 5.1 V?

<details>
<summary>Answer</summary>

5.1 / 5 · 16 is 16.3, and the code should be 16. Four bits end at 15, and what does not fit is cut off: 16 becomes 0.
At the peak of the sine the output falls to 0 V. Real converters stop at the highest code. Write it so: read the number
into an `integer` first, and take `code <= k > 15 ? 15 : k;`. At the lower end the same is needed for numbers below
zero.
<!-- try: circuit 1: with Vin in 0 sin(2.5 2.6 1k) -->

</details>
