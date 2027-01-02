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

- `.hdl file` reads all modules of a file. One that ends in `.v` is [digital Verilog](verilog.md). A relative path starts at the file that contains the line. As with
  `.include`, an `.if` around the line has no effect.
- `.model name module` sets parameters of the module called `module`.
- `N1 nodes model [name=value ...]` places one. Terminals left out at the end are not connected. A module without ports, such as a test
  bench, has no nodes: `N1 model`.
- Names are not case-sensitive. A list is written `name=(1,2,3)`, a text in double quotes.
- `m` is the multiplier, called `$mfactor` in Verilog-A. `temp` or `dtemp` sets the temperature of one element. If a
  module has a parameter `m` of its own, such as the grading of a junction, set it in `.model`: at an element, `m`
  counts devices unless the module declares it with `(* type="instance" *)`.
- A parameter of an element can also stand in `.model`, where it is the default.
- Variables of the module with `desc` or `units` are quantities of the device, such as `@n1[g]`.
- Internal nodes are named `v(n1#node)`, also in `.print` and `.save`, and internal currents `i(n1#flow(branch))`.
- Scripts can change parameters with `alter` and `altermod`. A value that adds or removes an internal node must stand in the
  netlist.

`examples/varistor.cir` with `examples/varistor.va` is a complete example: a varistor that stops a surge on the mains.
`examples/pulse_modulator.cir` with `examples/pulse_modulator.va` shows events: a buck converter whose pulses a timer begins
and a crossing ends. `examples/crystal.cir` with `examples/crystal.va` places modules inside a module.
Two lessons build models of well-known chips from nothing, with sliders: the [timer 555](../tutorial/verilog-ams/timer-555.md) and the
[op-amp 741](../tutorial/verilog-ams/opamp-741.md). The full models are `examples/timer555.va` and `examples/opamp741.va`.
In the [simulator](https://cyberdynecorp.github.io/ohmic/#/simulator), drop the `.va` file into the page, beside the
netlist that names it.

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
| Over time | `ddt`, `idt` with a starting value, `idtmod`, `laplace_nd` and its relatives |
| Waveforms | `transition`, `slew`, `absdelay`, `last_crossing` |
| Events | `cross`, `above`, `timer`, `initial_step`, joined by `or` or a comma |
| Derivatives | `ddx`. All derivatives for Newton's method are exact |
| Functions | All of the mathematical ones, functions of the model, `limexp` |
| Limits | `$limit` with `pnjlim`, `fetlim` or a function of the model |
| Noise | `white_noise`, `flicker_noise`, `noise_table` with its points in the text, correlated sources |
| Random numbers | `$rdist_normal` and its relatives, `$random`, `$arandom`, see [below](#random-numbers) |
| Surroundings | `$temperature`, `$vt`, `$abstime`, `$mfactor`, `$simparam`, `$param_given`, `$port_connected`, `analysis` |
| Messages | `$strobe`, `$display`, `$write`, `$monitor`, `$debug`, `$info`, `$warning`, `$error`, `$fatal` |
| Control | `$finish`, `$stop`, `$bound_step`, `$discontinuity` |
| Preprocessor | Macros with arguments, `` `ifdef ``, `` `include `` |

Refused by name: `ac_stim`, the `zi_` filters, the event `absdelta`, `genvar`, `generate`, vectors of nodes, arrays of modules,
arrays with several dimensions, `paramset`, files, and everything digital.

## Modules inside modules

A module can place others of the same file, or of the files that it includes:

```verilog
module divider(top, out, bottom);
    inout top, out, bottom;
    electrical top, out, bottom;
    parameter real r = 10k;

    resistor #(.r(r))     upper(top, out);
    resistor #(.r(r / 2)) lower(.p(out), .n(bottom));
endmodule
```

- **Parameters** go by name, `#(.r(1k))`, or by order, `#(1k)`. A value can depend on the parameters of the module around, and follows them in sweeps,
  in `.sens` and with `alter`. `defparam lower.r = 2k;` wins over it. Bounds with `from` hold for the value that arrives. An
  override that finds no parameter is an error.
- **Ports** go by name or by order. An empty or missing one gets a node of its own; `$port_connected` is 0 there. `$param_given` is 1 for
  what the module around or `defparam` sets.
- **Nodes** that only connect instances need no declaration: they take the discipline of the ports. A name at one port alone gives a warning,
  since it is often a typing error.
- **Names** in results have a path: `v(n1#lower.mid)` is the node `mid` in `lower` of the element `N1`, and `i(n1#flow(lower.coil))` the current of a branch.
  `%m` in a text of `$strobe` writes `n1.lower`. Noise sources with the same name count as one in `.noise`, also those of different instances.
- **Everything** that works in one module works inside others, in all analyses. The compiler writes the hierarchy out as one module, so the
  results are those of the parts as separate elements. `m` at the element counts all of it.
- At most 50 modules lie inside each other. A module that places itself is an error. The compiler sees one large module, so its time and memory grow
  faster than the number of parts: 40 transistors of PSP103 in one module took 4 s and 0.5 GB. Build a large circuit of such models from elements and `.subckt`.

These are errors: arrays of modules, `$mfactor` for a single instance, and `I(<p>)` for a port `p` of an instance, whose current has no single
branch. Put a branch with `V(a, b) <+ 0` in series and read its current.

Values from the netlist reach only the parameters of the outer module.

## Events and waveforms

A statement behind `@( )` runs only when its event happens. This comparator remembers its state, and its output has edges of 10 ns:

```verilog
@(above(V(in) - high))     up = 1;
@(cross(V(in) - low, -1))  up = 0;
V(out) <+ transition(up, 0, 10n);
```

| Event | Happens |
| --- | --- |
| `cross(x, direction, time_tol, expr_tol, enable)` | When `x` passes through zero: upwards with direction `+1`, downwards with `-1`, both ways with `0` or without one |
| `above(x, time_tol, expr_tol, enable)` | When `x` rises to zero or above. Also in an operating point where `x` is positive, and in `.dc` at the first point where it becomes so |
| `timer(start, period, time_tol, enable)` | At the time `start` and then after each `period`; without a period once |

- **Accuracy.** A time step ends on the crossing or just after it, at most `time_tol` late and with `x` at most `expr_tol` from zero.
  Without tolerances the time is right within a millionth of the longest time step. A looser `time_tol` saves steps.
- **What is kept.** A variable that some event sets keeps its value from point to point, and so does one that an event reads before the text
  sets it: the event then gets the value of the point before. `@(initial_step)` is such an event, see [below](#variables-with-a-memory).
  Only finished points change it: a time step that is taken back, or an
  iteration, leaves no trace. All other variables begin anew in each evaluation. Texts are not kept: `@(initial_step)` can set one, other events cannot.
- **When it shows.** The point of the event itself still has the values from before; the next one, at most a tenth of a usual time step later, has
  the new ones. In an operating point the new values count at once. `$strobe` inside the event writes the new ones.
- **Events that cause others.** If a variable jumps at an event and moves the `x` of another one past zero, that happens at the same time, wherever it
  stands in the text. Each event happens once at one point.
- **`cross` at exactly zero.** Reaching zero counts, leaving it does not, and an `x` that begins there has not crossed it. So `cross(V(clk), +1)` never
  happens for pulses from 0 to 1 V: put the threshold between the levels.
- **Two crossings within one time step** would cancel, so Ohmic looks for them in [two ways](#oscillators-and-the-time-step). What it cannot
  find are pulses that begin and end between two points.
- **A `timer`** whose start has passed goes on at the next multiple of its period. Without a positive period it does not fire any more.
  An event may set the start to `$abstime`, and the timer fires at once. Other new values of its arguments count from the next point on.

| Function | Gives |
| --- | --- |
| `transition(x, delay, rise, fall, time_tol)` | Straight edges between the levels of `x`, which should jump. An edge that is interrupted goes on from where it is, as steep as the manual says. Time steps end at every corner |
| `slew(x, up, down)` | `x`, but never faster than `up` and `down`, in units per second; `down` is negative. With one rate it holds for both directions, without any `slew` does nothing |
| `absdelay(x, delay, maxdelay)` | `x` as it was `delay` earlier. A delay that changes needs `maxdelay`; without it the first value stays |
| `last_crossing(x, direction)` | The time of the last crossing, interpolated, or a negative number before the first. It does not shorten time steps |

Without times, `transition` changes within the next, very short time step. An `x` that changes from point to point is followed without corners.
`$discontinuity(n)` with `n` from 0 on starts anew with short steps when the condition around it becomes true.

**In the analyses:**

| Analysis | Events and variables that are kept | `transition`, `slew` | `absdelay` |
| --- | --- | --- | --- |
| `.op`, `.dc` | `above` and `initial_step` act | give `x` | gives `x` |
| `.tran` | all | all | all |
| `.ac`, `.noise` | keep what the operating point gave | gain 1 | `exp(-jωT)` |
| `.sens` | error if values are kept | as in `.op` or `.ac` | as in `.op` or `.ac` |
| `.tf` | keep what the operating point gave | gain 1 | gain 1 |
| `.disto`, `.sp` | keep what the operating point gave | gain 1 | `exp(-jωT)` |
| `.pz` | keep what the operating point gave | gain 1 | error |
| `.hb` | error | error | with a fixed delay |
| `.pss`, `.pnoise` | error | error | with a fixed delay, by [harmonic balance](analyses.md#periodic-steady-state) and with a warning |

`transition`, `slew`, `absdelay`, `last_crossing` and events cannot stand behind a condition that depends on the solution, because they
must see every point. Set a variable behind the condition and use it outside. Conditions on parameters are fine.

### Oscillators and the time step

A sine that goes through a whole period within one time step comes back to where it was, and nothing at the two ends shows that two crossings are
missing. So the time step follows what goes round:

- **`idtmod(x, start, modulus)`** wraps around at the modulus. A step takes a tenth of such a turn, also in models without events, and
  at most four tenths if `x` grows meanwhile.
- **`sin`, `cos` and `tan`** of an angle that grows with `$abstime`, `idt` or `idtmod` bound the step in the same way, if the same element has a
  `cross`, an `above` or a `last_crossing`. Without one of these, only the shape of the wave suffers from long steps.
- **A peak** that passes zero for a short time between two points shows in the curvature of `x`. The step then ends at the peak. This is for `cross` and
  `above`; `last_crossing` does not look for peaks.

`$bound_step` is therefore not needed for the crossings of an oscillator, as long as the level is within 0.99 of the amplitude of its sine.
`$bound_step(0.05 / f)` still gives a smoother curve with 20 points in each period.
A slow `idtmod`, whose turns take longer than the time steps, costs nothing.
A step below 1e-11 of the longest one of `.tran` is an error: with it the analysis would hardly get anywhere.

These crossings can still be lost without a message, because the values at the time points are the same with and without them. Bound the step with `$bound_step`, or with the fourth number of `.tran`:

- The wave comes from another element, such as a source with `sin(...)` or a model with `sin(2 * 3.14159 * f * $abstime)`, and its period is shorter than about five steps.
- The level is closer to the top of the sine than that, or `x` is a product of sines, which can come back to zero after a much shorter time than each of them.
- The angle is a voltage, such as `sin(V(phase))`, where `V(phase)` does not come from `idtmod`.
- `x` has pulses or corners that are made of `$abstime` with `%`, `abs` or `floor`. A `timer` or `transition` puts points there.

### Variables with a memory

This switch has a memory: it closes above 0.7 V and opens below 0.3 V, and in between it stays as it was.

```verilog
integer closed;
analog begin
    @(initial_step) closed = 0;
    if (V(a) > 0.7) closed = 1;
    else if (V(a) < 0.3) closed = 0;
    V(o) <+ closed;
end
```

`@(initial_step)` sets `closed`, so it keeps its value where neither condition holds. Each point begins with the value that the point before it
ended with.

- **The rule.** In the Verilog-AMS standard every variable keeps its value (3.2, with examples in 7.3). Ohmic keeps those that an event sets, `initial_step`
  included, and those that an event reads. A model says with it that it has a memory. All others begin anew in each evaluation, because a result that depends on
  the solution alone can be used in every analysis.
- **The warning.** Without the line with `@(initial_step)`, the model above gives 0 between the two voltages, and Ohmic warns that `closed` does not keep its value.
  The warning comes only if the old value would reach a result.
- **Only where it matters.** If the statements always set a variable before they read it, or its old value reaches no result, it is not kept, and the model
  works in all analyses.
- **A counter** such as `n = n + 1` outside of an event counts the points of the analysis, and their number depends on the time steps. Count at events.
- **The time of a change** is the first point at which the condition holds, up to a time step late. `@(cross(V(a) - 0.7)) ;` with an empty statement puts a
  point there.

A model that fires again and again without time in between stops the analysis with a message, and so do more than a million edges that wait in the
`transition` functions of all devices of one module, or 4 million points in their `absdelay` functions. A delay that changes remembers
as much as its `maxdelay` allows.

### Random numbers

Eight resistors that differ by 1 %, each time by the same amounts for the same seed:

```verilog
parameter integer seed = 1;
integer s, i;
real r[0:7];
analog begin
    @(initial_step) begin
        s = seed;
        for (i = 0; i < 8; i = i + 1) r[i] = $rdist_normal(s, 1k, 10);
    end
    // ...
end
```

| Function | Gives |
| --- | --- |
| `$rdist_uniform(seed, start, end)` | A number between `start` and `end`, all equally likely |
| `$rdist_normal(seed, mean, deviation)` | The bell curve |
| `$rdist_exponential(seed, mean)` | The time to the next event, if events come at any time |
| `$rdist_poisson(seed, mean)` | How many of such events happen |
| `$rdist_chi_square(seed, degrees)`, `$rdist_t(seed, degrees)` | The distributions of statistical tests, with whole degrees of freedom |
| `$rdist_erlang(seed, stages, mean)` | The time to the last one of several events |
| `$dist_uniform` and so on, with the same arguments | Whole numbers |
| `$random(seed)`, `$arandom(seed)` | Any whole number of 32 bits with a sign. The seed may be missing |

- **The seed** is an `integer` variable, and each call changes it to the seed of the next number. It can also be a parameter or a constant. Then each such
  call in the text has a hidden seed of its own, which begins with that value: `$rdist_normal(1, 0, 1)` in a loop gives different numbers, and written twice it
  gives the same ones. All calls without a seed share one, which begins with 0.
- **The same numbers in each run**, on each computer, at each point of `.step` and with any time step. They are those of digital Verilog, whose
  algorithm the standard prescribes.
- **Two elements of one model have the same numbers.** Give them different seeds in the netlist, or `.model` cards.
- **Draw at an event.** What `@(initial_step)`, `analog initial` or a declaration draws stays for the whole analysis, and works in all of them.
  In a declaration the seed must be a parameter or a constant. An event such as `timer` draws one number each time, whatever the steps around it are.
- **Outside of an event** each point in time has a new number, and Ohmic warns: how often that is depends on the time steps, so it is no noise with a known
  spectrum. Operating points, `.dc` and small signals use up none and share the first, unless the model
  itself assigns to the seed there, as in `s = $random(s)`. A seed that is calculated from the solution is an error there. So is
  such a number in a loop whose end depends on the solution, unless the seed is set anew before it.
- **Limits.** `start` lies below `end`, and means, degrees and stages above zero, as the standard asks. A mean of `$rdist_poisson` and the stages end at 500, and
  degrees of freedom at 10000. The last argument `"global"` or `"instance"` is for a `paramset`, which is not supported.

## What to know

- **Memory only through events.** A variable that no [event](#events-and-waveforms) sets or needs does not keep its value from one
  evaluation to the next. If a model relies on that, there is a warning, see [Variables with a memory](#variables-with-a-memory). Other
  state belongs into `ddt` and `idt`.
- **Quantities such as `@n1[x]`** do not exist for variables that depend on kept values. Contribute them to a node to see them.
- **The search begins at 0 V.** A model without a finite value there, such as `ln(V(a))`, ends the analysis, and `.nodeset`
  does not help. Keep the argument away from zero, as in `ln(max(V(a), 1u))`.
- **Whole numbers.** A fraction for an integer parameter is rounded, with a warning, as the standard asks.
- **Noise** with a negative power counts with its magnitude, as in ngspice.
- **Messages** belong to finished points and are shown as notes. An analysis shows at most 1000. A `$warning`
  is a warning. After `$error` the analysis goes on, but the run has failed: `ohmic run` ends with exit code 1, and
  [other interfaces](systemverilog.md#test-benches) say so in their way. `$fatal` ends the analysis, with exit code 1 as well. Both refuse the netlist
  if they follow from parameters alone.
  Of `.pss` and `.hb` only the operating point is heard: what follows are trials, which are no points in time of a real run.
- **`@(final_step)`** never comes, with a warning.
- **Size.** A model may keep up to 65,536 values at a time, more than 60 times what PSP103 needs. Beyond that there is the error `VA005`.
- **`$bound_step`** has no effect on the first step of `.tran ... uic`.
- **`$limit`** with another name than those above does not limit, with a warning.
- **`limexp`** is `exp` up to an exponent of 80. From there it goes on as a straight line.
- **A model without `$limit`** may lead the search for a solution to absurd voltages. While such a device is in the circuit, no
  voltage changes by more than 10 V in one iteration, or by the largest voltage in the circuit if that is more.
- **Loops** that run on the solution may do 5 million calculations in each evaluation. Then the result is no number, and the
  analysis fails.

## Checked models

`tools/compare_verilog.py` compares these published models with ngspice 47, which loads them compiled by OpenVAF. They
are not part of Ohmic:

```sh
NGSPICE=ngspice-47/bin/ngspice just compare-verilog models/ compiled/
```

Each model ran with cards of our own, in the sizes and polarities that it has and at -40, 27 and 125 °C, at bias points from
off to strong inversion and reversed. These are the largest differences:

| Model | Devices | Currents | Conductances | Capacitances | Noise |
| --- | --- | --- | --- | --- | --- |
| BSIM4 | 90 | below 1 pA | 8.9e-6 | 1.7e-13 | 2.9e-13 |
| PSP103 | 54 | below 1 pA | 1.0e-12 | 8.7e-15 | 3.0e-14 |
| PSP103 in bins, `swgeo=2` | 18 | below 1 pA | 5.1e-15 | 5.1e-15 | 6.9e-15 |
| PSP103 with internal charges, `swnqs` 0, 1 and 5 | 36 | below 1 pA | 1.1e-14 | 9.6e-15 | 3.0e-14 |
| PSP103 with self-heating | 12 | below 1 pA | 1.1e-12 | 8.5e-13 | 1.1e-12 |
| EKV 2.6 | 18 | 3.6e-6 | 3.7e-6 | 4.6e-8 | 1.5e-6 |
| VBIC 1.3, with `__NGSPICE__` | 18 | 2.3e-11 | 2.3e-4 | 8.6e-12 | 2.8e-10 |
| JUNCAP200 | 18 | below 1 pA | 6.3e-15 | 2.4e-15 | 4.9e-15 |
| R3 | 36 | below 1 pA | 2.2e-16 | 2.0e-16 | 3.6e-16 |
| MOSVAR | 24 | below 1 pA | 1.2e-12 | 1.9e-12 | 7.0e-13 |
| `cap_cmomf`, `cap_cmomi` | 18 | below 1 pA | 2.2e-6, at 1e-12 S | 1.1e-13 | none |

"Below 1 pA" means that all differences were smaller than the tolerance `abstol`, which was 1e-12 or less.

Circuits of the same transistors:

| Model | Transfer curve of an inverter | Its response to a pulse | Period of a ring oscillator |
| --- | --- | --- | --- |
| EKV 2.6 | 9.9e-7 | 8.6e-6 | 3.0e-4 |
| BSIM4 | 1.5e-6 | 6.8e-6 | 3.0e-6 |
| PSP103 and its variants | 1.4e-6 | 2.4e-7 | 1.8e-5 |

With steps of 2 ps instead of 0.5 ps the pulses of these three differ by up to 1.3e-3, so what is left comes from the time steps. The
transistors of [IHP SG13G2](pdk.md#ihp-sg13g2) were compared with the cards of the foundry.

### Open models of the Compact Model Coalition

These also run from their unchanged source. Each page gives the file without registration:

| Model | Version | Source | License | Load it with | Module, terminals |
| --- | --- | --- | --- | --- | --- |
| BSIM-BULK | 107.2.1 | [UC Berkeley](https://bsim.berkeley.edu/models/bsimbulk/) | ECL-2.0 | `.hdl "bsimbulk.va"` | `bsimbulk`, d g s b t |
| BSIM-CMG | 112.1.0 | [UC Berkeley](https://bsim.berkeley.edu/models/bsimcmg/) | ECL-2.0 | `.hdl "bsimcmg.va"` | `bsimcmg_va`, d g s e t |
| BSIM-IMG | 103.1.0 | [UC Berkeley](https://bsim.berkeley.edu/models/bsimimg/) | ECL-2.0 | `.hdl "bsimimg.va"` | `bsimimg`, d fg s bg t |
| BSIM-SOI | 4.7.1 | [UC Berkeley](https://bsim.berkeley.edu/models/bsimsoi/) | Berkeley's own | `.hdl "bsimsoi.va"` | `bsimsoi`, d g s e p b t |
| BSIM-SOI, symmetric | 101.0.0 | [UC Berkeley](https://bsim.berkeley.edu/models/bsimsoi/) | ECL-2.0 | `.hdl "bsimsoi.va"` | `bsimsoi`, d g s e b t |
| PSP | 104.0.0 | [CEA-Leti](https://www.cea.fr/cea-tech/leti/pspsupport) | of NXP and CEA-Leti | `.hdl "psp104.va"` | `psp104va`, d g s b |
| L-UTSOI | 102.7.0 | [CEA-Leti](https://www.cea.fr/cea-tech/leti/l-utsoisupport) | ECL-2.0 | `.hdl "L_UTSOI_102.va"` | `l_utsoi`, d g s b t |
| HICUM/L2 | 2.34 | [TU Dresden](https://www.iee.et.tu-dresden.de/iee/eb/hic_new/hic_source.html) | in the file | `.hdl "hicumL2V2p34.va"` | `hic2_full`, c b e s t |
| MEXTRAM | 505.2.0 | [Auburn University](https://www.eng.auburn.edu/~niuguof/mextram/) | of NXP, TU Delft and Auburn | `.hdl "bjt505.va"` | `bjt505_va`, c b e s |
| ASM-HEMT | 101.0.0 | [IIT Kanpur](https://www.iitk.ac.in/asm/) | ECL-2.0 | `.hdl "asmhemt.va"` | `asmhemt`, d g s b t |
| MVSG-RF | 1.0.0 | [nanoHUB](https://nanohub.org/publications/14) | NEEDS | `.hdl "mvsg_rf.va"` | `mvsg_rf_1_0_0`, d g s |

The terminal t is the temperature: left out, it heats up by itself. The other files of PSP, L-UTSOI and MEXTRAM add charges that
lag behind (`psp104_nqs.va`, `L_UTSOI_102_nqs.va`), self-heating (`psp104t.va`, `bjt505t.va`) or leave out the substrate (`bjtd505.va`). `type=-1` in `.model` makes the p or pnp device. The
two files of BSIM-SOI have the same module name, and so have the two of L-UTSOI, so a netlist can load only one of each pair.
MVSG-RF is not the standard of the coalition, MVSG_CMC, but its predecessor from MIT.

They were compared in the same way, over the options of each model. The currents of all of them agree within 1 pA or a relative
error of 4e-7:

| Model | Devices | Conductances | Capacitances | Noise | Pulse at an inverter or amplifier | Period of a ring oscillator |
| --- | --- | --- | --- | --- | --- | --- |
| BSIM-BULK | 180 | 2.2e-6 | 6.9e-14 | 3.1e-14 | 2.6e-5 | 3.7e-5 |
| BSIM-CMG | 114 | 2.8e-8 | 3.4e-12 | 7.2e-13 | 1.3e-7 | 6.6e-7 |
| BSIM-IMG | 66 | 3.5e-8 | 2.6e-11 | 8.9e-13 | 2.1e-4 | 1.1e-5 |
| BSIM-SOI 4.7 | 126 | 7.1e-6 | 3.5e-10 | 9.2e-14 | 1.0e-4 | 3.5e-4 |
| BSIM-SOI 101 | 114 | 2.3e-4 | 7.7e-6 | 6.9e-14 | 4.8e-5 | 3.9e-4 |
| PSP104 | 246 | 5.0e-4 | 2.2e-13 | 1.6e-12 | 7.7e-5 | 8.6e-7 |
| L-UTSOI | 90 | 3.9e-11 | 1.6e-9 | 2.8e-9 | 7.1e-5 | 3.2e-8 |
| HICUM/L2 | 42 | 2.8e-7 | 3.7e-11 | 4.1e-11 | 3.3e-6 | |
| MEXTRAM | 60 | 5.6e-7 | 4.1e-12 | 1.5e-11 | 8.2e-4 | |
| ASM-HEMT | 24 | 3.3e-6 | 1.6e-9 | 3.4e-7 | 1.6e-5 | |
| MVSG-RF | 48 | 5.1e-4 | by `.ac` only | none in the model | 6.8e-7 | |

The transfer curves agree within 4e-6 and the gain over frequency within 3e-10. Self-heating is among the devices of every model
but MVSG-RF, where it is part of the first card. The conductances of BSIM-SOI are rounding in ngspice; those of PSP104 with `cf`
and MVSG-RF come from differences of currents, for the reasons below.

Berkeley publishes results of other simulators with some of its models. With their cards and circuits Ohmic gives:

- **BSIM-SOI 101**, the test suite of the coalition for n and p, 384 tests each at up to three temperatures: 377 of each agree
  within 7e-5, in currents, conductances, capacitances and noise. Almost all have a body contact with `bodymod` 1 or 2. In the
  other 7 the body floats, and its voltage depends on the `gmin` of the simulator. There Ohmic agrees with ngspice. Errors are
  relative to each value, but at least 1 fA, 1e-14 S and 1e-20 F.
- **BSIM-SOI 4.7.1**, the same suite: all 206 tests for n and 135 of 152 for p within 6e-5. The other 17 set the parameter
  `kuo`, which the model does not have.
- **BSIM-CMG 110**, an earlier version: the currents of both polarities at -55, 27 and 100 °C, the gain over frequency and the
  noise agree with HSPICE in all four digits that are printed. The period of a ring oscillator of 17 stages is 106.4 ps, not
  107.7 ps. With steps of 1 ps, as HSPICE had there, Ohmic gives 107.2 or 108.9 ps, depending on the method.

Not checked, because the source needs a registration, a questionnaire or a member of the coalition: HiSIM2 (which is [built in](netlist.md#hisim2)), HiSIM_HV (of which [2.2.0 is built in](netlist.md#hisim_hv)), HICUM/L0,
HICUM/L2 from 2.4 on, MVSG_CMC, and the newest versions of PSP (104.1), L-UTSOI (102.9), MEXTRAM (from 505.3) and ASM-HEMT
(from 101.4). The checked cards are our own; none is that of a real process.

### Where the programs differ

Or where both are surprising:

- **Several devices with `m`:** the noise of VBIC with `m=3` is nine times that of one device in ngspice. Ohmic gives
  three times, like three devices side by side.
- **Tight `abstol`:** with 1e-15, ngspice finds a wrong operating point for BSIM4 with `rgatemod=3`, with 0.7 mA through a gate. For
  VBIC and MOSVAR it often finds none.
- **VBIC in `.tran`:** with `abstol=1e-14`, ngspice stopped in 14 of 24 runs of a switching transistor. Where it
  finished, it came to Ohmic's result as `reltol` fell from 1e-4 to 1e-8: from 9.7 ps to 1 to 15 fs in the time of an
  edge. For one step size, Ohmic's own results changed by 1 fs.
- **PSP103 with `swnqs`:** the first time step of ngspice leaves the operating point by a third of a volt, and comes back.
- **BSIM4 in Verilog-A is not our built-in BSIM4.** The file differs from Berkeley's code by 1.1 to 1.4 % in the
  current of our card in strong inversion and by up to 4.6 % in weak inversion. ngspice shows the same between its own
  model and this file.
- **BSIM4 with `rbodymod=1`** cannot be solved, by ngspice neither: noise sources in that file short-circuit the
  resistors of the substrate.
- **PSP104 with `cf`** (or `cfl`): the conductances that ngspice shows differ by up to 4 % from the slopes of its own
  currents, and so do its capacitances by up to 7 % and its `.ac`. Those of Ohmic are the slopes.
- **BSIM-BULK with `tnoimod=1`:** the noise that reaches the drain over the charge at the gate is missing in ngspice: up to 22 %
  at 1 GHz in a reversed transistor. A model of ten lines, whose noise follows by hand, shows the same.
- **MVSG-RF:** ngspice often takes a false operating point for true, with no or twice the current and internal nodes at 170 V. A
  `.dc` sweep from 0 V brings it to Ohmic's values.
- **BSIM-SOI with a body contact:** ngspice finds no operating point of version 101 with `bodymod=1` or `2`. The results of
  Berkeley above confirm these. In version 4.7, `rbodymod=1` needs the contact `p` in ngspice.
- **MEXTRAM without substrate:** ngspice comes to Ohmic's response to a pulse as its steps become shorter, from 5e-3 at
  0.5 ps to 8e-4 at 0.02 ps.
- **L-UTSOI with charges:** ngspice crashes in the ring oscillator. Ohmic gives 1938 ps, and 1937 ps without these charges.
- **PSP104 with charges** needs `.options reltol=1e-4` or `method=gear` in chains of fast inverters. Otherwise the trapezoidal
  rule lets the charges of the channel change their sign, and the steps become too short to come to an end. ngspice stops
  with an error there from two transistors on.

## Speed

Chains of inverters over 2 ns with steps of 5 ps, on one core of a desktop computer with much other work (load average 10), which makes all times longer: the least of 5 runs in turn, of 2 or 3 from 1000 transistors of the
published models on. The times contain the start of the program and the compilation of the model, which ngspice had done before:

| Circuit | Ohmic | ngspice 47 |
| --- | --- | --- |
| PSP103, 100 transistors | 0.26 s | 0.48 s |
| PSP103, 1000 | 1.3 s | 5.2 s |
| PSP103, 4000 | 4.2 s | 27 s |
| BSIM4 in Verilog-A, 100 transistors | 0.10 s | 0.26 s |
| BSIM4 in Verilog-A, 1000 | 0.38 s | 2.1 s |
| BSIM4 in Verilog-A, 4000 | 1.4 s | 14 s |
| BSIM-BULK, 1000 | 1.7 s | 23 s |
| BSIM-CMG, 1000 | 0.51 s | 6.3 s |
| BSIM-IMG, 1000 | 1.2 s | 19 s |
| BSIM-SOI 4.7, 100 | 0.13 s | 2.7 s |
| BSIM-SOI 101, 100 | 0.22 s | 2.6 s |
| PSP104, 1000 | 1.3 s | 4.1 s |
| L-UTSOI, 1000 | 2.2 s | 8.2 s |

- **A long chain rests** for the most part: a pulse is in a few inverters at a time. In the version before, where no transistor in Verilog-A did, the 1000 of PSP103 took 4.7 s. Where all switch at once, the gain is
  smaller: see [the measurements](../performance.md#the-same-counter-in-ihp-sg13g2) and [Transistors at rest](accuracy.md#transistors-at-rest).
- **Loading** takes longest for L-UTSOI, with 0.15 s, and 0.08 s for PSP103. The bipolar transistors and those of gallium nitride take below 0.05 s. ngspice needs below 0.01 s, but OpenVAF compiles these models
  once in 0.3 to 49 s.
- **Memory:** these circuits of 1000 transistors needed 29 to 36 MB in Ohmic, with one signal saved (39 to 61 MB in the version before).
- **Equal transistors** are evaluated in groups of up to 16, so that circuits with a few transistors of many kinds gain less.

## Compiled models

ngspice loads models that OpenVAF has compiled to machine code, from files that end in `.osdi`. Ohmic never opens such a file, because it could do anything on your computer. In its place it reads
the source of the model, a file with the same name that ends in `.va`. So a netlist for ngspice runs as it is, if the source is at hand:

```spice
A transistor of IHP SG13G2, as written for ngspice
.lib "/pdk/ihp-sg13g2/libs.tech/ngspice/models/cornerMOSlv.lib" mos_tt
X1 d g 0 0 sg13_lv_nmos w=1u l=0.13u
Vd d 0 1.2
Vg g 0 1.2
.control
pre_osdi /pdk/ihp-sg13g2/libs.tech/ngspice/osdi/psp103.osdi
op
print i(vd)
.endc
.end
```

```text
note: the Verilog-A source `/pdk/ihp-sg13g2/libs.tech/verilog-a/psp103/psp103.va` gives the model `psp103va`
```

One rule holds for all the ways to name a compiled model:

| Where | Form |
| --- | --- |
| In `.control`, also of an included file | `pre_osdi file.osdi`, `osdi file.osdi`, with one file or several |
| In the netlist | `.osdi file.osdi`, `.pre_osdi file.osdi` |
| In [`.spiceinit`](schematics.md#design-kits), which only the program `ohmic` reads | `osdi file.osdi`, `pre_osdi file.osdi` |

**Where the source is looked for.** For `psp103.osdi` it is a file `psp103.va`

- beside the compiled file, or
- in a folder `verilog-a`, or in a folder directly in that one, such as `verilog-a/psp103`. The folder `verilog-a` is beside the compiled file or in one of the four folders above.

The compiled file itself need not exist. A relative name starts at the file that has the command, then at the netlist, then at the current folder. `$NAME`, `${NAME}` and `{$NAME}` stand for
variables of the environment, but not for those that a script sets.

**The source must belong to the compiled file.** Ohmic cannot see whether it does. With a source of another version, or one that was changed after it was compiled, the results differ from those of ngspice, and no message
says so. The note names the file that was read, so look there first if results differ.

What can go wrong:

| Case | What happens |
| --- | --- |
| No source | The warning `W0404` with the places that were searched. The netlist still runs if it does not use the model. If it does, there is an error at the model or the `N` element, too |
| Several files with that name | The warning `W0404` names them, and none is read. Choose one with `.hdl` |
| The source has a mistake | An error that shows the line in the source, if the netlist uses the model. Otherwise it is not compiled, unless a model is still missing and the names of its modules come from a macro or another file |
| `.hdl` already reads a file with that name | That one counts, without a message |
| The module has the name of a built-in type of `.model`, such as `gain` | The built-in type counts, and the warning `W0402` says so if the netlist has `N` elements |

- The models are known from the start, also if the command is the last one of the script, or inside an `if`. ngspice needs `pre_osdi` for that, as `osdi` comes too late for the netlist itself.
- `.osdi` and `.pre_osdi` are statements of other programs; ngspice 47 itself knows only the commands.
- A note names the file that was read, also for a netlist that `source` loads. `ohmic tui` has it in the list of messages, or above what a script prints, and the page below the results. In the answers of the [server](server.md#requests), in Rust and in Python it is in [`notes`](../library/python.md#compiled-models).
- A source is found only under the name of the compiled file. Where a kit gave it another name, use `.hdl`.
- On the [server](server.md#what-a-netlist-may-do) and in the [browser](browser.md) the sources are looked for only among the files that a netlist may read there. Both refuse scripts, so write `.osdi` there.

[Process design kits](pdk.md#ihp-sg13g2) says how closely such netlists for IHP SG13G2 agree with ngspice 47.
