# Test benches

A curve on the screen shows that a circuit worked once. A **test bench** is a module that looks for you: it drives the circuit, compares what
comes back, and speaks up when something is wrong. After this lesson you can write one that checks a rule at every clock, and one
that remembers what it sent.

The language for this is the second half of [SystemVerilog](systemverilog.md). Such modules are never built. They only run in the simulation.

## A rule that always holds

The contacts of a button bounce: they open again for a moment before they stay closed. This module believes a new level only when three clocks
in a row have seen it:

```verilog file=button.sv
module debounce(input logic clk, button, output logic pressed = 0);
    logic [1:0] count = 0;
    always_ff @(posedge clk)
        if (button == pressed) count <= 0;
        else if (count == 2) begin
            pressed <= button;
            count <= 0;
        end else count <= count + 1'b1;
endmodule
```

The checker stands beside it and only listens:

```verilog file=checker.sv
module watch(input logic clk, button, pressed);
    default clocking @(posedge clk); endclocking

    steady: assert property ($rose(pressed) |-> $past(button, 1) && $past(button, 2) && $past(button, 3))
        else $error("nobody held the button that long");
    follows: assert property ((button && !pressed)[*3] |=> pressed);
    cover property ($rose(pressed));
endmodule
```

- `assert property` checks its rule at every event of a clock, here that of the `default clocking`.
- `a |-> b` says: whenever `a` is true, `b` must be true too. With `|=>` it must be true one clock later.
- `$past(button, 2)` is the value two clocks before, and `$rose` is true when a bit was not 1 at the last clock and is 1 now.
- `[*3]` means three clocks in a row.
- `cover` does not check. It counts how often something happened, because a rule about something that never happens is always kept.

```spice deck
A button that bounces, and a module that watches
.hdl "button.sv"
.hdl "checker.sv"
Vclk clk 0 pulse(0 5 0.5u 1n 1n 499n 1u)
Vb b 0 pwl(0 0 5u 0 5.1u 5 6.6u 5 6.7u 0 8u 0 8.1u 5 40u 5 40.1u 0 41.6u 0 41.7u 5 43u 5 43.1u 0)
N1 clk b pressed debounce
N2 clk b pressed watch
R1 pressed 0 10k
.tran 0.1u 60u
.meas tran delay trig at=8.05u targ v(pressed) val=2.5 rise=1
.print tran v(b) v(pressed)
.end
```

```text output
note: checker.sv:7:5: the cover in `watch` was true 1 time
```

**By hand:** the button closes for good at 8.05 us. The clock looks at 8.5, 9.5 and 10.5 us, and the third time it believes it. So
`pressed` rises 2.45 us<!-- = delay --> after the button has closed. No rule is broken, and nothing is said about them. The note comes from `cover`: the button was
pressed once, and not three times.

Now make a mistake in the design:

- Let it believe two clocks. The curve still looks right, but the checker finds at 7.5 us that the first bounce came through, and names the
  rule by its place in the file.
  <!-- try to fail: circuit 1: in button.sv: count == 2 -> count == 1 -->
- Let it wait for one clock more. Then the other rule is broken, `follows`. It has no `else`, so the message is one that Ohmic writes, with
  the time at which the three clocks began.
  <!-- try to fail: circuit 1: in button.sv: count == 2 -> count == 3 -->

A run with a broken rule has failed: `ohmic run` ends with exit code 1, so a script can run a hundred of them and tell you which ones to look at.

## Remember what you sent

A cable gives back what goes in, but later. When a bit arrives, the next one is under way already. So the test bench keeps what it has sent in a
**queue**, a list that grows and shrinks. This is called a scoreboard:

```verilog file=link.sv
`timescale 1ns / 1ns

module link(output logic out = 0, input logic back);
    logic sent[$];
    int wrong = 0, count = 0;

    task automatic send(int bits);
        repeat (bits) begin
            out = $urandom_range(1);
            sent.push_back(out);
            #100;
        end
    endtask

    task automatic check(int bits);
        // 130 ns through the cable, and then late in the bit.
        #220;
        repeat (bits) begin
            count++;
            if (back !== sent.pop_front()) wrong++;
            #100;
        end
    endtask

    initial begin
        fork
            send(60);
            check(60);
        join
        $display("%0d of %0d bits are wrong", wrong, count);
        assert (sent.size() == 0);
        $finish;
    end
endmodule
```

- `logic sent[$]` is the queue. `push_back` adds a bit at its end, and `pop_front` takes the oldest one.
- `fork ... join` runs both tasks at the same time and goes on when both have ended.
- `$urandom_range(1)` is 0 or 1. The numbers are the same in each run, so that you can repeat what you found.

```spice deck
Random bits through a cable
.hdl "link.sv"
N1 out end link
T1 out 0 far 0 z0=50 td=130n
R2 far end 1k
C2 end 0 20p
.tran 1n 7u
.print tran v(out) v(end)
.end
```

```text output
note: 0 of 60 bits are wrong
```

<!-- slide: C2 end 0 [2p to 400p] -->

The output of the module has 50 Ω, as the cable does, so no echo stays in it. The receiver sits behind R2 and C2, a low pass of 1 kΩ · 20 pF = 20 ns. The bench looks 90 ns after each change, which is long enough.

## Try it

- Make the capacitor larger, 200 pF. Ten bits are wrong now. The slider shows how the waves shrink.
  <!-- try: circuit 2: with C2 end 0 200p -->
- Compare too early, 135 ns after the first bit was sent. Then its rounded edge has just begun, and the bench finds 28 mistakes that the
  cable did not make. A bench can be wrong, too.
  <!-- try: circuit 2: in link.sv: #220; -> #135; -->
- Let the checker of the button stop its message: `else $error(...)` can be left out, and Ohmic says which rule failed.

## Question

From which capacitor on does the receiver begin to see wrong bits? It has 90 ns from the change to the moment when it looks, and the level
must pass the middle by then. Do not forget the 50 Ω of the output.
<!-- ask C2 in F within 5 %: 123.7e-12 -->

<details>
<summary>Answer</summary>

A low pass reaches the middle after R · C · ln 2. With 1050 Ω that is 90 ns for 124 pF. At 120 pF all bits are right, and at 150 pF eight of the 60 are
wrong: those that follow several equal bits, because the capacitor then starts from the full level.
<!-- try: circuit 2: with C2 end 0 150p -->

</details>

The guide has all of [the language for test benches](../guide/systemverilog.md#test-benches): messages with a severity, mailboxes, clocking blocks and more
kinds of rules. `examples/converter_bench.cir` is a larger one: it sends bytes over a bus with rules of its own to a converter, and compares the voltage of its ladder of resistors.
