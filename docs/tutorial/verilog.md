# Verilog

Nobody draws a processor from flip-flops. Engineers describe what it does in a language, and a program finds the
gates. The most common such language is Verilog. After this lesson you can write a counter and a small state machine,
and let both work with analog parts.

## A counter

The file `counter.v` describes one **module**:

```verilog file=counter.v
`timescale 1ns / 1ps

module counter(clk, reset, q);
    input clk, reset;
    output reg [3:0] q;

    always @(posedge clk or posedge reset)
        if (reset)
            q <= 0;
        else
            q <= q + 1;
endmodule
```

- `` `timescale 1ns / 1ps `` says that times in this file are in nanoseconds, exact to a picosecond.
- `[3:0]` makes `q` four **bits** wide, a **bus**. Bit 3 counts most.
- `reg` is a signal that keeps its value until somebody changes it.
- `always @(posedge clk or posedge reset)` means: whenever `clk` or `reset` goes from 0 to 1, do what follows.
- `<=` gives `q` its new value once all blocks have looked at the old ones. Use it wherever a clock is involved. Then
  it does not matter which block comes first.

The netlist gives each bit a node, the highest first, and adds the four bits with resistors:

```spice deck
A counter makes a staircase
.hdl "counter.v"
Vclk  clk 0 pulse(0 5 50n 1n 1n 49n 100n)
Vrst  rst 0 pulse(5 0 20n 1n 1n 1)
N1 clk rst [q3 q2 q1 q0] counter
R3 q3 sum 10k
R2 q2 sum 20k
R1 q1 sum 40k
R0 q0 sum 80k
.tran 1n 2u
.meas tran five find v(sum) at=500n
.meas tran top  max  v(sum)
.print tran v(sum) v(q3) v(q2) v(q1) v(q0)
.end
```

There are no bridges here. Where a pin of a module meets a resistor or a source, Ohmic puts one in between by itself,
with 0 V and 5 V. A pin is 1 above 2.5 V, and an output has 50 Ω.

**By hand:** the resistors have the weights 8, 4, 2 and 1, so `sum` is 5 V · `q` / 15. After five clocks that is
1.67 V, and the simulation has 1.67 V<!-- = five -->. The top step, 15, is at 5.0 V<!-- = top -->. This is the
simplest **digital-to-analog converter**.

## Reading a bus

Four curves of 0 and 1 are hard to read. Press **Open in the simulator**: its oscilloscope shows the bus `n1.q` as one
row with its number in it, and you can choose hexadecimal, decimal or binary.

On your computer, `ohmic run counter.cir -o waves.vcd` writes a **value change dump** (VCD). This is a list of all
changes of all digital signals, and most programs for digital circuits read it, among them the free viewer GTKWave. A
module can write one too, with its inner signals:

```verilog
initial begin
    $dumpfile("inside.vcd");
    $dumpvars;
end
```

These lines work in the program. The page writes no files and says so in a warning.

## A state machine

A **state machine** is always in one of a few states, and its inputs decide which comes next. This one charges a
capacitor until it is full, lets it rest for ten clocks, and starts again:

```verilog file=charger.v
`timescale 1ns / 1ps

module charger(clk, full, on);
    input clk, full;
    output on;

    localparam CHARGE = 0, REST = 1;
    reg state;
    reg [3:0] count;

    initial begin
        state = CHARGE;
        count = 0;
    end

    assign on = state == CHARGE;

    always @(posedge clk)
        case (state)
            CHARGE:
                if (full) begin
                    state <= REST;
                    count <= 10;
                    $display("%0d ns: full", $time);
                end
            REST:
                if (count == 1)
                    state <= CHARGE;
                else
                    count <= count - 1;
        endcase
endmodule
```

- `localparam` gives the states names.
- `initial` runs once, at the start.
- `assign` connects: `on` follows `state` at all times, without a clock.
- `case` chooses the lines that belong to the present state.
- `$display` writes a message, with `%0d` for a number.

```spice deck
A charger with two states
.hdl "charger.v"
Vclk clk 0 pulse(0 5 0.5u 1n 1n 499n 1u)
N1 clk cap on charger
R1 on  cap 10k
C1 cap 0   1n
.tran 0.1u 100u
.meas tran rest   trig v(on) val=2.5 fall=2 targ v(on) val=2.5 rise=2
.meas tran charge trig v(on) val=2.5 rise=2 targ v(on) val=2.5 fall=3
.meas tran low    min v(cap) from=30u
.meas tran high   max v(cap) from=30u
.print tran v(cap) v(on)
.end
```

<!-- slide: R1 on cap [5k to 20k] -->

The voltage of the capacitor is the input `full`. It counts as 1 above 2.5 V. At the start it
is full, because `.tran` begins at the operating point, where `on` is high.

**By hand:** the rest takes ten clocks, 10 us (simulated 10.0 us<!-- = rest -->). That is one time constant, so the
voltage falls to 2.53 V / e = 0.93 V: 0.93 V<!-- = low -->. Back to 2.5 V it takes 10 us · ln((5 − 0.93) / 2.5) =
4.9 us, but the machine only looks when the clock rises, so the charging lasts 5.00 us<!-- = charge -->, and the
voltage gets a little too high, to 2.53 V<!-- = high -->.

This is what a mixed simulation is for. The analog part alone does not know about the clock, and the digital part
alone does not know how fast the capacitor is.

## Try it

- Write `count <= 5` in the machine. How low does the voltage fall now?
  <!-- try: circuit 2: in charger.v: count <= 10 -> count <= 5 -->
- Let the counter count to 9 only: `q <= q == 9 ? 0 : q + 1;`.
  <!-- try: circuit 1: in counter.v: q <= q + 1 -> q <= q == 9 ? 0 : q + 1 -->
- Take the reset away, with `Vrst rst 0 0` in the first netlist. All bits stay unknown, as in the
  [last lesson](digital.md#unknown-is-a-level), and an output that is unknown gives 2.5 V<!-- = circuit 1: top with Vrst rst 0 0 -->.

## Question

What does the counter do if you write `N1 clk rst [q0 q1 q2 q3] counter`?

<details>
<summary>Answer</summary>

It counts as before, but every bit arrives at the wrong resistor: the fastest one now has the largest weight. The
staircase becomes a wild pattern. There is no message, because any order is valid. The order in the netlist is that of
`[3:0]`, the highest bit first.
<!-- try: circuit 1: with N1 clk rst [q0 q1 q2 q3] counter -->

</details>

The guide to [Verilog](../guide/verilog.md) lists what works. The [next lesson](systemverilog.md) shows SystemVerilog, where many mistakes give a message. The language for analog equations is a relative of this
one: the course [Verilog-A and Verilog-AMS](README.md#verilog-a-and-verilog-ams) teaches it, and then
[both together](verilog-ams/mixed-simulation.md) in one circuit and one module.
