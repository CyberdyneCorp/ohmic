# Analog and digital together

The first six lessons described analog parts. Most chips also have logic, and the interesting faults sit where the two
meet. After this lesson you can choose among three ways to simulate both at once, and you know how a simulator joins
them.

## A pulse that an RC circuit measures

A **one-shot** answers a short trigger with a pulse of a fixed length. Its logic does not know how long that is. It
switches a voltage on, and a resistor and a capacitor tell when it is time to switch it off. The logic is
[Verilog](../verilog.md), in a file that ends in `.v`:

```verilog file=oneshot.v
`timescale 1ns / 1ps

module oneshot(start, full, charge);
    input start, full;
    output reg charge;

    initial charge = 0;

    always @(posedge start) charge <= 1;
    always @(posedge full)  charge <= 0;
endmodule
```

```spice deck
A pulse whose length comes from an RC circuit
.hdl "oneshot.v"
Vstart start 0 pulse(0 5 5u 10n 10n 1u 40u)
N1 start cap drive oneshot
R1 drive cap 10k
C1 cap   0   1n
.tran 0.1u 100u
.meas tran width  trig v(drive) val=2.5 rise=1 targ v(drive) val=2.5 fall=1
.meas tran second trig v(drive) val=2.5 rise=2 targ v(drive) val=2.5 fall=2
.meas tran peak   max v(cap)
.print tran v(start) v(drive) v(cap)
.end
```

<!-- slide: C1 cap 0 [200p to 3n] -->

The signal goes around in a circle: the digital output `charge` drives the RC circuit through the node `drive`, and
the module reads the voltage `cap` as its input `full`. Neither half could be simulated alone.

### By hand

An output of a module has 50 Ω, and an input is 1 above 2.5 V. So the capacitor charges towards 5 V through 10.05 kΩ,
and reaches the half after 10.05 us · ln 2 = 6.97 us. The simulation says 6.97 us<!-- = width -->, and the voltage
never gets higher than 2.50 V<!-- = peak -->. The second pulse is a little shorter, 6.78 us<!-- = second -->. The
question below is about the reason.

## Three ways

The logic could be written in other ways:

| Way | Take it for |
| --- | --- |
| **Gates in the netlist**: the `A` elements of XSPICE, from the lesson on [digital circuits](../digital.md) | A few gates, and netlists that ngspice should read too |
| **Verilog beside SPICE**: a `.v` file, as here | Logic of any size, above all if it exists already |
| **Modules with both halves**: a `.vams` file, from the next lesson on | Blocks that are analog and digital themselves, such as comparators, converters and sensors |

One netlist can use all three. Here is the same one-shot from single parts:

```spice deck
The same pulse from gates and bridges
Vstart start 0 pulse(0 5 5u 10n 10n 1u 40u)
A1 [start cap] [trigger full] receiver
A2 one trigger null full charge null flop
A3 one high
A4 [charge] [source] driver
R0 source drive 50
R1 drive  cap   10k
C1 cap    0     1n
.model receiver adc_bridge(in_low=2.5 in_high=2.5)
.model flop     d_dff(ic=0)
.model high     d_pullup
.model driver   dac_bridge(out_low=0 out_high=5)
.tran 0.1u 100u
.meas tran width trig v(drive) val=2.5 rise=1 targ v(drive) val=2.5 fall=1
.print tran v(start) v(cap) charge
.end
```

A flip-flop takes over a constant 1 when the trigger comes, and `full` resets it. The pulse is
6.97 us<!-- = width --> long again. What the module got without asking is written out here: the bridges `A1` and `A4`,
their levels, and the 50 Ω. That is more to write, and more to choose.

## How the two halves meet

The analog half goes forward in **time steps**. Each solves the whole circuit, and their length changes all the time.
The digital half jumps from **event** to event, and nothing happens in between. Two rules keep them together:

- **No step passes an event.** When a digital output is going to change, the analog half ends a step there. The change
  makes a corner in its waveforms.
- **A crossing ends a step.** When the voltage at a digital input passes its threshold within a step, that step is
  taken back and done again, up to the crossing. Only then does the input change.

So `charge` falls when the capacitor has 2.5 V, and not at the end of some step. This costs time: every edge needs a
few short steps. A fast clock that touches the analog part makes a simulation slow, and one that stays among gates
does not.

## Try it

- Make `C1` 2 nF. The pulse becomes 13.9 us<!-- = circuit 1: width with C1 cap 0 2n --> long.
- Load the capacitor with a resistor, `R2 cap 0 9k`. The voltage would only rise to 2.4 V. What happens to the pulse?
  <!-- try: circuit 1: adding R2 cap 0 9k -->
- Press **Open in the simulator** for the second circuit. The oscilloscope draws the level `charge` above the voltages.

## Question

Why is the second pulse shorter, and what happens if a trigger comes every 12 us?

<!-- ask Second pulse in s within 5 %: circuit 1: second with Vstart start 0 pulse(0 5 5u 10n 10n 1u 12u) -->

<details>
<summary>Answer</summary>

After a pulse the capacitor needs time to empty, and the next one begins with what is left. After 33 us this is still
2.5 V · e^−3.3 = 0.09 V. With `Vstart start 0 pulse(0 5 5u 10n 10n 1u 12u)` only 5 us remain, and 1.52 V are left. Then
the second pulse takes 10.05 us · ln((5 − 1.52) / 2.5) = 3.3 us, simulated
3.34 us<!-- = circuit 1: second with Vstart start 0 pulse(0 5 5u 10n 10n 1u 12u) -->. In the logic alone, both pulses
look the same. This fault only shows when both halves run together. Real one-shots empty the capacitor with a
transistor.

</details>
