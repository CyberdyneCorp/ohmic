# When a model fails

A new model rarely works at once. After this lesson you can read the messages, repair the usual causes, and check a
model before you trust it. At the end you load one that others have written.

## The text has a mistake

Three modules with one mistake each, and what Ohmic says about them:

| Mistake | Message |
| --- | --- |
| No semicolon behind `g = 1 / r` | ``expected `;`, found `I` ``, at the *next* statement |
| `G` in place of `g` | ``there is no `G` here`` |
| No `` `include "disciplines.vams" `` | ``there is no discipline or statement `electrical` `` |

Every message names the file and the line. For a missing semicolon or `end`, look one line above.

## The current jumps

This clamp should draw nothing below 1 V and 10 mA above:

```verilog file=clamp.va
`include "disciplines.vams"

module clamp(p, n);
    inout p, n;
    electrical p, n;
    parameter real level = 1;                   // V
    parameter real full  = 10m;                 // A

    analog
        if (V(p, n) > level)
            I(p, n) <+ full;
        else
            I(p, n) <+ 0;
endmodule
```

```spice deck
A clamp that jumps
.hdl "clamp.va"
.model limiter clamp level=1 full=10m
V1 in 0 5
R1 in a 1k
N1 a  0 limiter
.op
.end
```

```text output
error: op: no convergence after 100 iterations; worst at `a`
```

Draw the two currents over the voltage. `R1` delivers 4 mA at 1 V. The clamp takes 0 mA just below and 10 mA just
above. There is **no voltage at which the two are equal**, so no simulator can find one. The cure is not a better
option but a better model. Give the edge a width:

```verilog file=soft_clamp.va
`include "disciplines.vams"

module soft_clamp(p, n);
    inout p, n;
    electrical p, n;
    parameter real level = 1;                   // V
    parameter real full  = 10m;                 // A
    parameter real width = 10m from (0:inf);    // V
    parameter integer verbose = 0 from [0:1];

    analog begin
        I(p, n) <+ full / 2 * (1 + tanh((V(p, n) - level) / width));
        if (verbose)
            $strobe("%g V draw %g A", V(p, n), I(p, n));
    end
endmodule
```

```spice deck
A clamp with a soft edge
.hdl "soft_clamp.va"
.model limiter soft_clamp level=1 full=10m verbose=1
V1 in 0 5
R1 in a 1k
N1 a  0 limiter
.op
.end
```

Now `v(a)` is 998 mV<!-- = op v(a) -->, and the clamp draws the 4 mA.

`$strobe` prints values when a point is finished, `%g` standing for a number. Here it writes
`0.997977 V draw 0.00400202 A`. This is the simplest way to look into a model.

## Other usual causes

- **A corner.** `max(V(a), 0)` does not jump, but its slope does. It often works, and sometimes the search goes back
  and forth between both sides. Smooth forms such as `(x + sqrt(x * x + 1u)) / 2` are safer.
- **No value at 0 V.** The search begins with all voltages at zero, where `ln(V(a))` and `1 / V(a)` have none. The
  message is ``the value at `a` is not finite``. Write `ln(max(V(a), 1u))`.
- **An exponential without a limit.** Use `limexp` or `$limit`, as in the lesson about [diodes](nonlinear-devices.md).
- **A node that nothing holds.** If a parameter switches off the only path to an internal node, its voltage is
  undefined.

## Four checks

A model that runs is not yet a model that is right. The soft clamp passes three of these and fails one:

1. **Zero in, zero out.** A part without a supply carries no current at 0 V. Here tanh(−100) is −1 to the last digit,
   so it holds. With `width=1` it does not: the clamp would draw 1.2 mA at 0 V.
2. **Both directions.** Turn the part around. The clamp does nothing for negative voltages. Is that what you meant?
3. **Two ways to one number.** The slope of a `.dc` sweep must be the gain of `.ac` at a low frequency. The charge in
   `.tran` must be the integral of the current.
4. **Temperature and size.** Repeat the first three at −40 °C and 125 °C, and at both ends of every parameter.

The fourth fails: nothing in this model depends on the temperature, but everything in silicon does. Whether that
matters is your decision. It should be one, and not an oversight.

Here is the third check. The current over the voltage has a slope, and `.ac` must find the same number:

```spice deck
The slope in two ways
.hdl "soft_clamp.va"
.model limiter soft_clamp level=1 full=10m width=0.2
V1 a 0 dc 0.9 ac 1
N1 a 0 limiter
.dc V1 0.8 1 1m
.ac dec 1 1 10
.meas dc slope deriv i(v1) at=0.9
.meas ac small find  ir(v1)   at=1
.print dc i(v1)
.end
```

<!-- slide Width in V: .model limiter soft_clamp level=1 full=10m width=[0.05 to 1] -->

The slope of the curve is −19.7 mA<!-- = slope --> for each volt, and `.ac` finds −19.7 mA<!-- = small --> for a
signal of 1 V. By hand: `full` / (2 · `width`) · (1 − tanh²(−0.5)) = 25 mA/V · 0.786 = 19.7 mA/V.

## Models that others have written

Universities and manufacturers publish the models of modern transistors as Verilog-A. The use is the same, only the
file has some thousand lines:

```spice
.hdl "bsimbulk.va"
.model nch bsimbulk type=1 l=50n
N1 d g s b t nch w=1u
```

BSIM-BULK comes from the University of California, Berkeley. The guide lists [which models were
checked](../../guide/verilog-a.md#checked-models), where to get them, and the order of their terminals. The files are
not part of Ohmic. With the program, put the file beside the netlist. In the
[simulator](https://cyberdynecorp.github.io/ohmic/#/simulator), drop it into the page.

Before you use such a model, read the comments at its head for the version, the terminals and the licence. Then draw
one curve that its manual shows, and compare.

## Question

A colleague repairs "no convergence" in the first clamp with `.options reltol=0.1`. What do you tell him?

<details>
<summary>Answer</summary>

That it cannot help. The option tells how close is close enough, but here the two currents differ by at least 4 mA at
every voltage. Even if a loose tolerance let the search stop, its answer would not be a solution. When a circuit has
none, change the circuit or the model.

</details>

The list of everything that a model may use is in the [guide](../../guide/verilog-a.md#what-a-model-may-use). This is the end
of the analog half of the course. The [next lesson](mixed-simulation.md) adds logic.
