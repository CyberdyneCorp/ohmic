# Where the halves meet

What voltage is a 1? Digital code does not say. Something has to turn levels into voltages and back, and its choices
decide whether two chips understand each other. After this lesson you know the bridges that come by themselves, and can
write your own.

## Bridges that come by themselves

A **buffer** gives its input on. Here is one on each side of a long wire, which has 1 kΩ and 100 pF:

```verilog file=buffer.v
module buffer(a, y);
    input a;
    output y;
    assign y = a;
endmodule
```

```spice deck
Two chips and a wire
.hdl "buffer.v"
V1 in   0    pulse(0 5 50n 1n 1n 500n 1u)
N1 in   near buffer vhigh=5
R1 near far  1k
C1 far  0    100p
N2 far  out  buffer vhigh=5
.tran 1n 1u
.meas tran up   trig v(in) val=2.5 rise=1 targ v(out) val=0.5 rise=1
.meas tran down trig v(in) val=2.5 fall=1 targ v(out) val=0.5 fall=1
.meas tran most max v(out)
.print tran v(in) v(far) out
.end
```

<!-- slide: C1 far 0 [20p to 200p] -->

`out` touches only the module, so it stays a digital node with levels. The other nodes have voltages. Between such a
node and a pin, Ohmic puts a bridge:

| Pin | Bridge |
| --- | --- |
| Input | Reads 1 above the middle between the two levels, 0 below. It draws no current |
| Output | The voltage of its level behind 50 Ω. Unknown gives the middle, and open almost nothing |
| `inout` | Both at once |

The levels are 0 V and 5 V. `vhigh` and `vlow` at the element change them, and with them the threshold.

**By hand:** 1.05 kΩ and 100 pF are 105 ns, and the way to half the voltage takes 105 ns · ln 2 = 72.8 ns. The
simulation says 73 ns<!-- = up --> up and 72 ns<!-- = down --> down, since the
wire has not quite reached 5 V when it turns.

## Two chips that do not understand each other

Write `N1 in near buffer vhigh=1.8`. Now the first chip has a supply of 1.8 V. It drives the wire to 1.8 V, and the
second one waits for 2.5 V. `v(out)` is never higher than
0<!-- = most with N1 in near buffer vhigh=1.8 -->. No message warns you, because the circuit does exactly what you
wrote. On a real board, this fault would cost a day.

**Give every module the levels of its supply.** The 5 V are only right for a chip with 5 V.

## Bridges of your own

Inside a `.vams` file, digital and analog modules can be connected directly. The simple bridges come there, too. But a
real input has a **hysteresis**, and a real output is slower than 1 ns. For this the language has a module of a special
kind, the `connectmodule`:

```verilog file=board.vams
`include "disciplines.vams"
`timescale 1ns / 1ps

connectmodule driver(d, a);
    input d;
    output a;
    logic d;
    electrical a;
    parameter real high = 5;                    // V
    parameter real ohms = 50 from (0:inf);
    electrical source;

    analog begin
        V(source) <+ transition(d === 1'b1 ? high : 0, 0, 1n);
        I(source, a) <+ V(source, a) / ohms;
    end
endmodule

connectmodule receiver(a, d);
    input a;
    output d;
    electrical a;
    logic d;
    reg d;
    parameter real low  = 2;                    // V
    parameter real high = 3;                    // V

    initial d = V(a) > high;
    always @(cross(V(a) - high, +1)) d = 1;
    always @(cross(V(a) - low, -1))  d = 0;
endmodule

connectrules three_volts;
    connect driver   #(.high(3.3), .ohms(100));
    connect receiver #(.low(0.8), .high(2.0));
endconnectrules

module buffer(a, y);
    input a;
    output y;
    assign y = a;
endmodule

module trace(p, q);
    inout p, q;
    electrical p, q;

    analog begin
        I(p, q) <+ V(p, q) / 1k;
        I(q) <+ ddt(100p * V(q));
    end
endmodule

module board(in, far, out);
    input in;
    inout far;
    output out;
    electrical near, far;

    buffer u1(in, near);
    trace  w1(near, far);
    buffer u2(far, out);
endmodule
```

Read it from the end:

- `board` places three modules inside itself. `buffer u1(in, near);` is an **instance**: a module, a name of its own, and
  the nets at its ports.
- `near` and `far` are `electrical`, but `u1` and `u2` are digital. At these two places a bridge is needed.
- `connectrules` says which one. Every `connect` names a connect module, with other parameters if you like. The simulator
  takes the first whose directions and disciplines fit: `driver` from `logic` to `electrical`, `receiver` for the other way.
- `receiver` has two thresholds. Between 0.8 V and 2.0 V it keeps its level.
- `d === 1'b1` is true for a 1 and false for 0, unknown and open. A plain `d` would stop the simulation when it is unknown.

```spice deck
The same wire with bridges of our own
.hdl "board.vams"
V1 in  0 pulse(0 5 50n 1n 1n 500n 1u)
N1 in far out board
R1 far 0 10meg
.tran 1n 1u
.meas tran up   trig v(in) val=2.5 rise=1 targ v(out) val=0.5 rise=1
.meas tran down trig v(in) val=2.5 fall=1 targ v(out) val=0.5 fall=1
.meas tran top  max v(far)
.print tran v(in) v(far) out
.end
```

### By hand

Now 1.1 kΩ charge 100 pF, which is 110 ns, towards 3.3 V. The way up to 2.0 V takes 110 ns · ln(3.3 / 1.3) = 102.5 ns,
and half a nanosecond for the ramp: 103 ns<!-- = up -->. When the input falls, the wire has
3.26 V<!-- = top -->, and down to 0.8 V it takes 110 ns · ln(3.26 / 0.8) = 155 ns: 155 ns<!-- = down -->. The way
down takes half as long again as the way up. The simple bridges showed almost no difference.

The rules hold inside the module. The outer pins `in` and `out` meet the netlist, and keep the simple bridges.

## Try it

- Raise the upper threshold to `.high(3.0)`. It is close to the top now, and the rise takes about 264 ns.
  <!-- try: circuit 2: in board.vams: .high(2.0) -> .high(3.0) -->
- Delete the block from `connectrules` to `endconnectrules`. The simple bridges come back, with 5 V and 73 ns.
- Delete only the line `connect receiver`. The message names the place that has no bridge now.
  <!-- try to fail: circuit 2: in board.vams: connect receiver #(.low(0.8), .high(2.0)); -> -->

## Question

A net has one digital output and ten digital inputs, with a wire in between that is `electrical`. How many receivers does
the simulator place?

<!-- ask Receivers within 1 %: 1 -->

<details>
<summary>Answer</summary>

One. All inputs at a net share a bridge, unless the rule says `connect receiver split`. Then each gets its own. For our
receiver both are the same, as it draws no current. If it had the capacitance of a real input, 5 pF for example, ten of
them would load the net with 50 pF, and only `split` would show it.

</details>

The [guide](../../guide/verilog-ams.md#where-a-digital-port-meets-an-analog-net) has the full rules, also for other
disciplines.
