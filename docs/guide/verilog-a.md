# Models in Verilog-A

A device model can be written in Verilog-A, the language in which most published transistor models come. Ohmic reads its
source text and needs no other compiler. This works in the program, on the [server](server.md) and in the
[browser](browser.md), in every analysis.

## Use

`square_diode.va` describes a diode whose current grows with the square of its voltage:

```text
`include "constants.vams"
`include "disciplines.vams"

module square_diode(a, c);
    inout a, c;
    electrical a, c, i;
    parameter real k = 1m from (0:inf);     // A/V^2
    parameter real rs = 0 from [0:inf);     // ohm
    parameter real cj = 1p from [0:inf);    // F
    (* desc = "Conductance", units = "S", multiplicity = "multiply" *) real g;
    real v, id;
    analog begin
        v = V(i, c);
        id = v > 0 ? k * v * v : 0;
        g = ddx(id, V(i));
        I(i, c) <+ id + ddt(cj * v);
        I(i, c) <+ white_noise(2 * `P_Q * id, "shot");
        if (rs > 0)
            I(a, i) <+ V(a, i) / rs;
        else
            V(a, i) <+ 0;
    end
endmodule
```

A netlist beside it uses the model:

```spice
Detector with a diode of our own
.hdl "square_diode.va"
.model det square_diode k=2m cj=0.5p
V1 in 0 dc 1 ac 1
R1 in out 1k
N1 out 0 det rs=10
.op
.save v(out) @n1[g]
.end
```

`ohmic run` prints this:

```text
Operating point
  v(out)  503.309 mV
  @n1[g]    1.99337m
```

- `.hdl file` reads all modules of a file. A relative path starts at the file that contains the line. As with
  `.include`, an `.if` around the line has no effect.
- `.model name module` sets parameters of the module called `module`.
- `N1 nodes model [name=value ...]` places one. Terminals left out at the end are not connected.
- Names are not case-sensitive. A list is written `name=(1,2,3)`, a text in double quotes.
- `m` is the multiplier, called `$mfactor` in Verilog-A. `temp` and `dtemp` set the temperature of one
  element. A parameter of the module with one of these names goes first. The `m` of a subcircuit always
  multiplies the elements inside, whatever `m` means in the module.
- A parameter of an element can also stand in `.model`, where it is the default.
- Variables of the module with `desc` or `units` are quantities of the device, such as `@n1[g]`.
- Internal nodes are named `v(n1#node)`, and internal currents `i(n1#flow(branch))`.
- Scripts can change parameters with `alter` and `altermod`. A value that adds or removes an internal node must stand in the
  netlist.

A mistake in the model is shown with its line in the `.va` file. If the text comes from a macro, the message says from which.

## Files and macros

`` `include `` finds files next to the one that contains it. `constants.vams` and `disciplines.vams` are built in, for models
that come without them.

Some models have parts for one simulator only. `define=` after the file sets a macro for them, without a value or with one
that has no blanks:

```text
.hdl "vbic_1p3.va" define=__NGSPICE__ define=LEVELS=2
```

VBIC 1.3 limits its voltages only with that macro, and converges better then. `__OHMIC__` is always defined.

## What a model may use

This is the part of the Verilog-AMS standard 2.4 for compact models:

| Subject | Supported |
| --- | --- |
| Contributions | `<+` to flows and potentials, also by turns, and equations `V(a) : I(b) == 0` |
| Nodes and branches | Named branches, internal nodes, `ground`, flows into terminals `I(<a>)`. `V(a, b) <+ 0` joins two nodes |
| Over time | `ddt`, `idt` with a starting value, `laplace_nd` and its relatives |
| Derivatives | `ddx`. All derivatives for Newton's method are exact |
| Functions | All of the mathematical ones, functions of the model, `limexp` |
| Limits | `$limit` with `pnjlim`, `fetlim` or a function of the model |
| Noise | `white_noise`, `flicker_noise`, `noise_table` with its points in the text, correlated sources |
| Surroundings | `$temperature`, `$vt`, `$abstime`, `$mfactor`, `$simparam`, `$param_given`, `$port_connected`, `analysis` |
| Messages | `$strobe`, `$display`, `$write`, `$monitor`, `$debug`, `$info`, `$warning`, `$error`, `$fatal` |
| Control | `$finish`, `$stop`, `$bound_step`, `$discontinuity`, `@(initial_step)` |
| Preprocessor | Macros with arguments, `` `ifdef ``, `` `include `` |

Refused by name: `transition`, `slew`, `absdelay`, `last_crossing`, `ac_stim`, the `zi_` filters, the events `cross`,
`above` and `timer`, modules inside modules, `genvar`, vectors of nodes, arrays with several dimensions, random numbers,
files, and everything digital.

## What to know

- **No memory.** A variable does not keep its value from one evaluation to the next. A model that counts in a variable gets a
  warning. State belongs into `ddt` and `idt`.
- **Messages** belong to finished points and are shown as notes. An analysis shows at most 1000. A `$warning`
  is a warning. `$error` and `$fatal` end the analysis, or refuse the netlist if they follow from parameters alone.
  Of `.pss` and `.hb` only the operating point is heard.
- **`@(final_step)`** never comes, with a warning.
- **`$bound_step`** has no effect on the first step of `.tran ... uic`.
- **`$limit`** with another name than those above does not limit, with a warning.
- **`limexp`** is `exp` up to an exponent of 80. From there it goes on as a straight line.
- **A model without `$limit`** may lead the search for a solution to absurd voltages. While such a device is in the circuit, no
  voltage changes by more than 10 V in one iteration, or by the largest voltage in the circuit if that is more.
- **Loops** that run on the solution may take 5 million steps for each evaluation. Then the result is no number, and the
  analysis fails.

## Checked models

These published models were compared with ngspice 47, which loaded them compiled by OpenVAF. Each was in one small
circuit with `.dc`, `.ac`, `.noise` and `.tran`, with `reltol=1e-6`, except MOSVAR: with that tolerance ngspice finds no operating
point for it. The columns are the largest differences relative to the largest value.

| Model | `.ac` | `.noise` | `.dc` |
| --- | --- | --- | --- |
| BSIM4, also with `rdsmod=1 rgatemod=1` | 1e-13 | 5e-12 | 3e-7 |
| PSP103, also with self-heating or internal charges | 1e-13 | 8e-10 | 2e-7 |
| EKV 2.6 | 5e-9 | 9e-8 | 2e-7 |
| VBIC 1.3, with `__NGSPICE__` | 2e-8 | 2e-7 | 3e-7 |
| JUNCAP200 | 7e-14 | 2e-7 | 2e-11 |
| R3 | 7e-14 | 2e-8 | 6e-13 |
| MOSVAR | 3e-10 | 2e-7 | 3e-10 |
| The capacitors `cap_cmomf` and `cap_cmomi` | 2e-12 | 2e-7 | 7e-13 |

Waveforms of `.tran` differ by the choice of time steps, with 0.002 ns between points by 6e-5 or less for the four models
that were tried so. BSIM4 with `rbodymod=1` cannot be solved, by ngspice neither: noise sources
in that file short-circuit the resistors of the substrate.

## Compiled models

`.osdi` and `.pre_osdi` of ngspice load models that OpenVAF has compiled to machine code. Ohmic refuses them, because
such a file could do anything on your computer. Give the source of the model with `.hdl` instead.
