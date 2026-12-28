# SystemVerilog

Verilog believes whatever you write. A forgotten branch becomes a memory, and a state with the number 5 of three states
is fine. SystemVerilog is the same language with more words, and many of them say what you mean, so that the
simulator can object. After this lesson you can write a state machine in it and read its warnings.

The file must end in `.sv`. In a file that ends in `.v`, the new words are plain names, as they always were.

## A meter for capacitors

A resistor charges an unknown capacitor, and a counter runs until the voltage has reached half of the supply. The larger the
capacitor, the longer that takes:

```verilog file=meter.sv
`timescale 1ns / 1ps

typedef enum logic [1:0] {EMPTY, CHARGE, SHOW} state_t;

module meter(
    input  logic clk, full,
    output logic empty, charge
);
    state_t state = EMPTY;
    logic [7:0] count = '0;

    always_ff @(posedge clk) begin
        count <= count + 1'b1;
        unique case (state)
            EMPTY: if (count == 5) begin
                state <= CHARGE;
                count <= '0;
            end
            CHARGE: if (full) begin
                state <= SHOW;
                $display("%0d.%0d nF", count / 10, count % 10);
            end
            SHOW: ;
        endcase
    end

    always_comb begin
        empty = state == EMPTY;
        charge = state == CHARGE;
    end
endmodule
```

- `logic` is a bit with the four levels 0, 1, `x` and `z`. It takes the place of both `reg` and `wire`: you need not think about
  which one an output is.
- `typedef enum` makes a type of its own with three names. A plain number cannot be put into it by mistake.
- `'0` is a zero of any width.
- `always_ff` says: these are flip-flops. If a second block changed `state` too, that would be an error.
- `always_comb` says: this is logic without a memory. It needs no list of signals; it follows everything that it reads.
- `unique case` says: always exactly one branch fits. If none does, there is a warning with the time.

```spice deck
A meter for capacitors
.hdl "meter.sv"
Vclk clk 0 pulse(0 5 0.5u 1n 1n 499n 1u)
N1 clk cap empty charge meter
R1 charge cap 14.38k
S1 cap 0 empty 0 closed
.model closed sw(vt=2.5 ron=10 roff=1g)
C1 cap 0 4.7n
.tran 0.1u 300u
.meas tran time trig v(charge) val=2.5 rise=1 targ v(cap) val=2.5 rise=1
.print tran v(cap) v(charge) v(empty)
.end
```

```text output
note: 4.7 nF
```

<!-- slide: C1 cap 0 [1n to 20n] -->

**By hand:** half of the supply is reached after R · C · ln 2. The resistor has 14.38 kΩ and the pin of the module 50 Ω, so that
is 10 us for each nanofarad. For 4.7 nF it is 47 us, and the simulation has 47.0 us<!-- = time -->. The clock has a
period of 1 us, so the counter shows the capacitance in tenths of a nanofarad.

## A forgotten branch

This module looks at a supply. Two dividers bring it to the middle between 0 V and 5 V at 3 V and at 4 V, and two inputs tell
on which side it is:

```verilog file=window.sv
module window(
    input logic above3, above4,
    output logic good
);
    always_comb
        case ({above4, above3})
            2'b00: good = 0;
            2'b01: good = 1;
            2'b11: good = 0;
        endcase
endmodule
```

```spice deck
Is the supply between 3 V and 4 V?
.hdl "window.sv"
Vin in 0 pwl(0 0 1m 5)
R1 in a3 10k
R2 a3 0  50k
R3 in a4 30k
R4 a4 0  50k
N1 a3 a4 good window
R5 good 0 10k
.tran 1u 1m
.meas tran from when v(good)=2.5 rise=1
.meas tran to   when v(good)=2.5 fall=last
.print tran v(in) v(good)
.end
```

```text output
warning[VA101]: `good` keeps its value on some way through this `always_comb`, so it is a latch
  = help: give it a value at the start, or write `always_latch`
```

The curve is right: `good` rises at 600 us<!-- = from -->, when the input has 3 V, and falls at 800 us<!-- = to -->, at 4 V. But
the module does not say what happens for `2'b10`. "Above 4 V but not above 3 V" cannot be, so we forgot it, and the language does what it
always did: `good` keeps its old value. That needs a memory, a **latch**. On a chip it would be there, and its content would depend on
which of two wires is a little faster.

With `always @*`, as in Verilog, nobody would tell you. `always_comb` promised logic without a memory, so there is a warning.
Give the missing case an answer, and the warning is gone:

- Write `default: good = 0;` as the last branch.
  <!-- try: circuit 2: in window.sv: 2'b11: good = 0; -> default: good = 0; -->
- Or give `good` a value first, which the branches can change.
  <!-- try: circuit 2: in window.sv: case ({above4, above3}) -> begin good = 0; case ({above4, above3}) ; endcase -> endcase end -->

## Things that belong together

A **package** holds what several modules use, and a **structure** joins several signals into one:

```verilog
package bus;
    typedef struct packed {
        logic       is_write;
        logic [6:0] address;
        logic [7:0] data;
    } request_t;

    function automatic logic parity(input request_t request);
        return ^request;
    endfunction
endpackage

module memory import bus::*; (input logic clk, input request_t request, output logic [7:0] data);
    logic [7:0] cells [128];
    always_ff @(posedge clk)
        if (request.is_write) cells[request.address] <= request.data;
        else data <= cells[request.address];
endmodule
```

A **packed** structure is also a plain vector, with its first member on top. That is why `^request` can join all of its 16 bits, and
why the netlist gives such a port 16 nodes, the bit `is_write` first. The guide shows [interfaces](../guide/systemverilog.md#what-works), which go further: one port
with all wires of a bus, and with the functions that use it.

## Try it

- Measure 12 nF. What does the counter show?
  <!-- try: circuit 1: with C1 cap 0 12n -->
- A clock that is ten times as fast gives one digit more. Then the text needs `count / 100` and `count % 100`, and the counter more
  bits.
  <!-- try: circuit 1: with Vclk clk 0 pulse(0 5 0.05u 1n 1n 49n 0.1u) and in meter.sv: logic [7:0] count -> logic [11:0] count ; %0d.%0d nF -> %0d.%02d nF ; count / 10, count % 10 -> count / 100, count % 100 -->
- Let a second block set `state`. That was allowed in Verilog, and the last one won. Here it is an error.
  <!-- try to fail: circuit 1: in meter.sv: always_comb begin -> always_ff @(negedge clk) state <= EMPTY; always_comb begin -->

## Question

What is the largest capacitor that the meter can measure, before its counter of 8 bits begins anew?
<!-- ask C1 in F within 2 %: 25.5e-9 -->

<details>
<summary>Answer</summary>

8 bits count to 255, so 25.5 nF. A capacitor of 30 nF shows as 4.4 nF, without any message: the language does not protect you
from everything. A careful meter would have a state `TOO_LARGE`.
<!-- try: circuit 1: with C1 cap 0 30n ; .tran 0.1u 400u -->

</details>

The guide to [SystemVerilog](../guide/systemverilog.md) lists what works and what does not. A larger example is
`examples/dual_slope.cir`, a voltmeter whose accuracy depends neither on its capacitor nor on its clock.
