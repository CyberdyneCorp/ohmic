# Design of the Verilog-A compiler

A compact model in Verilog-A becomes a device of Ohmic: from its source text, in safe Rust, without a
C compiler or LLVM, on the command line, in the server and in the browser.

The sources are the Verilog-AMS Language Reference Manual 2.4 (Accellera, 2014), above all chapters 3 to 5, 9 and
10 and annexes C and D, and IEEE 1364-2005 for the preprocessor. No code or internal document of another compiler
was read. OpenVAF was only run, as a black box, to make models for ngspice; what was learned from its results
is marked below.

## Stages

| Stage | Module | State |
| --- | --- | --- |
| Text to tokens; macros, includes, conditions. `ohmic-verilog` shares these | `lexer`, `preprocess`, `library` | done |
| Tokens to a syntax tree | `parse`, `tree` | done |
| Names, types and rules; tree to form | `check` | done |
| The form | `form` | done, meant to stay |
| Slow evaluation of the form, as reference | `reference` | done |
| Following a model for one device: a graph of values with derivatives | `trace`, `graph` | done |
| Unknowns, equations, node collapse | `structure`, `equations` | done |
| Programs with registers, over batches of devices | `program` | done |
| Devices of Ohmic, for `.hdl` in netlists (`ohmic_circuit::verilog`) | `device` | done |

`compile` runs the first three. It gives a `Library` of modules with warnings, or a `Failure` with all errors. The
grammar stops at its first mistake; the checker collects up to 20.

**Places.** Every token has a place: a stretch of a file and the use of a macro that brought it here.
A use has a place itself, so a message can show the line in the file, then every macro and include on the way. An
argument of a macro keeps the place where it was written. Expressions and statements of the form keep their places,
so later stages can report errors in the same way (`Problem::render`).

**Included files** come from a `SourceFiles` that the caller provides, which decides what may be read. A file that it
does not have is taken from the built-in ones: `constants.vams` and `disciplines.vams`, and `constants.h`,
`disciplines.h` and `discipline.h` for older models. Both are our own text with the names and values of annex D.

**Macros.** `__VAMS_ENABLE__`, `__VAMS_COMPACT_MODELING__` and `__OHMIC__` exist. A caller can define more. Some
models have code for one simulator only: VBIC 1.3 of the IHP kit uses `$limit` only if `__NGSPICE__` is defined.
`define=` of `.hdl` defines macros.

## The form

`form.rs` documents every part. The principles:

- No syntax. Names are indices, a `for` is a loop with a step, blocks are gone, and `V(b, a)` is the negative of the
  one branch between `a` and `b`. Ground is no node.
- Types are explicit. The two operands of an operation have the same type. Conversions are operations. Conditions are
  whole numbers; a real condition is compared with zero.
- Expressions are one flat list per module, operands before users. Each belongs to one place in the statements. It
  must be evaluated only when its statement runs, because of short circuits, side effects of functions and divisions
  behind a condition.
- Nothing is dropped. What the compiler does not know is an error with its name. What cannot matter, such as
  `` `timescale ``, is a warning. Attributes other than `desc`, `units`, `type` and `multiplicity` are ignored, as the
  standard wants.

**Not supported**, each refused by its name: `ac_stim`, the `zi_` filters, the event `absdelta`, arrays of modules, `genvar` and generated parts, vectors of nodes,
arrays with several dimensions or as arguments, files, tables from files, names in other scopes,
`paramset`, and everything digital.

### Modules inside modules

`hierarchy` works on the tree, between the parser and the checker, which knows only flat modules:

1. `Order` sorts the modules so that inner ones come first. It refuses loops, more than 50 levels, and more names than `Limits::values`, before
   anything is copied: 40 levels of two instances each would be 10^12 modules.
2. `name_nets` declares the nodes that only connect instances, and compares disciplines.
3. The checker looks at each module alone, so a mistake is told once and with the names of its author.
4. `write_out` copies each instance into the module around it. Names get a path (`x1.gain`), ports become the nodes outside, and parameters become local
   ones with the value from outside. So the parameters of the outer module still decide about everything when a device is made, and are
   not numbers as in the hierarchy of `ohmic-verilog`. `Item::Part` keeps unnamed branches of instances apart, as there.
5. The flat module is checked and takes the place of the first one.

Two ports of one instance at the same node stay two nodes, joined by a potential of 0. A branch between them is then legal, and the joined nodes cost
nothing, as `structure` merges them. An undeclared type of a parameter follows its default, not the value from outside, if that default is real: `1` for a
real `r` divides like a real number, as it does from a netlist.

### Decisions where the standard is open or models differ

- `**` always has a real result. The standard gives no type for two whole numbers; a whole one would turn
  `10 ** -3` into 0. OpenVAF was seen to do the same.
- A flow contribution that is noise alone does nothing if the branch has a potential contribution. By the letter of
  5.6.5 it would discard the potential and open the branch. BSIM4 has `V(d, di) <+ 0` and later
  `I(di, d) <+ white_noise(...)`, and works only in this way. The opposite case follows the standard: a
  potential of noise alone discards an earlier flow. BSIM4 with `rbodymod=1` does that and shorts its substrate network;
  the matrix of ngspice with the OSDI model is singular there too.
- OpenVAF was also seen to keep `V(a, b) <+ 0` if a flow with a value follows. That is not done here: the last
  kind of contribution wins, as in the standard.
- Whole numbers wrap around at 32 bits.
- A backslash with blanks after it still joins two lines, and a nature may lack the semicolon behind its name.
  Published models need both.
- `$vt` and `` `P_K / `P_Q `` differ in the sixth digit, depending on which measurement of the constants is taken. A device
  takes the constants of the other models of Ohmic for `$vt`, and a model gets those of the standard from its macros.
- A branch whose flow is read, but that nothing drives, is a short circuit: the flow probe of 5.4.2.1.
- A parameter declared as `integer` rounds a fraction, as 3.4.1 asks, and the netlist gets a warning. The cards of the
  IHP kit have `level=103.6`. The type of a parameter without a declared one is that of its default value. There a
  fraction for `parameter x = 1` is an error, since the standard would make the parameter real.
- A negative power of noise counts as positive, and turns the source of flicker noise around. PSP has that when its drain
  and source change places. The standard does not say; ngspice was measured to do the same.

## From the form to a device

**Following a model** (`trace`). The parameters and the temperature of the device are known, so conditions on them are decided, loops over them
unrolled and functions written out. Each value becomes a node of a graph, in which equal values exist once. There are
literals, values that are fixed for a device, and live ones, which depend on the solution or on time. Every decision that
rests on a fixed value is noted as a guard. Another device for which all guards hold uses the same graph
with fixed numbers of its own; for others, a new one is made. Such a `Variant` stays with the model. Two transistors
that differ in width share one, but if `rdsmod` differs they do not.

If a condition is live, both sides are followed, and the results are chosen by the condition.

**Structure.** The model is followed three times. The first time shows what each branch does, and with it which nodes are one and which flows, derivatives
and filters need an unknown. The second time, no product disappears because of a zero, so that it finds all places in
the matrix that another device or a later value of a parameter may need. The third gives the values.
A new value of a parameter in a sweep must need the same unknowns; otherwise it is an error.

**Values** of real expressions have the form `still + d(charge)/dt + noise`. Sums, and factors that do not depend on the
solution, keep it. For anything else, such as `x * ddt(q)`, there is an unknown `u` with the equation `u = d(q)/dt`. `idt(x, y0)` is
an unknown y with `dy/dt = x`; in an operating point y is `y0`, and without that the equation is `x = 0`.
One noise source that reaches two branches gets an unknown too, so that both parts are correlated.

**Switches.** If a live condition decides whether a branch has a potential or a flow, its flow is an unknown, and the
condition chooses the equation. If parameters decide, and the potential is a constant zero whose flow nobody
reads, the nodes are one.

**Derivatives** (`graph::derive`) are values of the same graph, so they can be derived again, as `ddx` inside a contribution
needs. `ddx` by one of several joined nodes keeps the others where they are, as the source says: BSIM-SOI derives by a body
that it ties to the source. So the axes between such nodes stay, but no equation gets a column from them. A node that no
equation has, such as an open terminal that an option leaves alone, is held at zero. A slope of zero stays zero, also where the function is infinitely steep, as `sqrt` at 0.

If two or more unknowns reach a value only through one earlier value, its slope by that value is made once and
multiplied by the slopes of the earlier one. Such a chain stops at two kinds of operation, because a product of 0 and
a slope that is not a number would appear where the plain derivative has a zero: at a choice with a side that depends
on no unknown, whose other side may be undefined, and at functions that can be infinitely steep.

**Programs** (`program`). What is fixed is calculated once per device and kept in a table. The rest becomes a list of
steps on registers. A register holds one number for each of 16, 8, 4 or 1 devices. The memory of a program has the registers first and then the fixed numbers it needs, so that a step finds
both in the same way, by positions of 16 bits. A model that needs more than 65,536 of them together is an error. Devices whose tables have the same bits share one, and stand beside each other. What only one side of a choice needs
stands in a block that is skipped if no device takes that side; so a division behind a condition does no harm, as its
result is not chosen. A loop whose end depends on the solution repeats until all lanes are done, at most 5 million
calculations in all, and once a loop had no end, the other devices do not begin theirs. Steps are ordered so that equal operations follow each other, and a run of them is one instruction with
a list of registers, which saves most of the time for choosing what to do. A block behind a condition ends such a run, so one with little work is calculated in any case. A product that only one sum uses becomes
part of that sum. There are separate programs for time steps, points at rest, noise, output variables and messages.
All are plain data without pointers, so that machine code or a shader could be made of them.

**No memory by default.** Variables that are read before they are set have their initial value in each evaluation, unless an event sets them or
is what reads them. The manual needs the second case for its example of `last_crossing`.
The checker warns if such a variable is set later in the text, and that `final_step` never comes.

**`initial_step`.** Its body runs in every evaluation, and what follows from parameters belongs to the fixed values. Its messages come only at the first
point. A variable that it sets is kept if it depends on the solution or the time, or if ordinary statements change it in a way that
matters. By the manual (3.2, 4.6.2, and `avar = avar; // hold value` in 7.3.2) every variable keeps its value. Doing that for all would take the periodic analyses from most
published models, and derivatives of values that they set on one side of an `if` and read on the same side of another.

`trace/carried.rs` finds what matters. Each read of a cell that may still have its value from before the point is noted, with the value
that was assumed. If the variable has another value at the end, the model is followed once more with it kept, and only if its slot then reaches an
equation, an event, a text or an output is it kept for good, or gets a warning when no event has to do with it. BSIM4 needs the last step:
`dVth_dVd = 0` in its `initial_step` and `dVth_dVd = dVth_dVd - ...` later would count up from point to point, but no result reads it.

**Limits of voltages.** `$limit` keeps the last value in the state of the device. The equations are linearised at the limited value and expressed at
the real one, as the contract of devices asks. A curved model without `$limit` says so by `is_unlimited`, and the
engine then takes shorter steps. `limexp` goes on as its tangent beyond an exponent of 80.

## Memory and events

The contract of devices says that evaluation has no side effects, that a device does not integrate, and that the engine owns time.
All three still hold. What a device remembers are numbers in its own **slots** among the drives of the circuit, beside those of
the digital part. In the graph a slot is `Source::Memory(k)`, a constant during Newton's method. `Source::Moving` is 1 at points of a transient after
its start and chooses between `x` and a waveform.

**The compiler** (`trace/memory.rs`) turns each use into slots and equations. `cross`, `above` and `timer` are a flag that says whether the event
happens now, and a *watch*, a list of values that the device calculates at finished points: the expression, tolerances and enable.
A kept variable is a slot for its value and a watch for the value after the statements have run. `transition` and `slew` read the straight line of the present
edge from slots; `slew` finds its end by hidden crossings. `absdelay` has an unknown for its input, and reads its past from a parabola. A
`first_look` over the model finds the kept variables, because an event late in the text makes a variable kept at its beginning.
Every point must see each of them, so a condition on the solution around them is an error.

**The device** (`device/recall.rs`) is a `Recall`, a trait of `ohmic-device`. The engine calls it only between points:

| Call | When | Does |
| --- | --- | --- |
| `begin`, `settle`, `conclude` | operating point, points of `.dc` | acts on `above` and `initial_step` until nothing changes |
| `next_corner` | before a step | the next timer, edge or late corner of a delay |
| `write` | before each attempt at a step | puts the past at that time into the slots |
| `inspect` | after a solved step | the time of a crossing that lies too far back; the engine takes the step back and ends it there |
| `accept` | when the step stands | runs the model again with the flags of the events set, stores the results |
| `resume` | after another analysis has used the slots | restores them |

Only `accept` changes what is remembered, so a rejected step or an iteration cannot leave a trace. After the events of a point have replaced what
is kept, it looks again, as the new values may cause others. Each happens once per point. `mixed::Events` in the engine joins all recalls with the digital part and takes the earliest corner of all.

**Times.** A crossing is located by a parabola or a line through the last points, and the step ends a little after it. The default
`time_tol` is 1e-6 of the longest step. Corners closer than 1e-10 of it are one. A timer counts its periods from its start, so many of
them do not drift. A new value counts from the next point: a jump is a steep line across the short step after a corner, not two values at one time.
Both ends of it are corners, unless a `transition` alone reads the variable. Without the second one, the trapezoidal rule would let the current of a capacitor there change its sign from step to step.

**What goes round.** A device is asked for the value of an event only at the ends of a step, so a step of a whole period hides two crossings. An oscillator of
100 MHz with `.tran 100n` lost 1754 of 2000 of them, and a PLL with a divider never settled for 186 lost ones in 500,000 steps. `trace/turning.rs` finds how many turns a second
everything takes: the integrand of an `idtmod` over its modulus, and, if the model has a `cross`, `above` or `last_crossing`, the rate of each angle under a sine, cosine or tangent.
That rate is a value of the graph (`Graph::rate`): the derivative by time, where time itself moves with 1, an integral with its integrand, and voltages rest.
The manual (9.17.2) leaves it to the model to bound the step. Here the next step takes `TURN` of a turn at most, by the way of `$bound_step`. If the rate at the
end of the step shows that it took more than `MOST_TURN`, as where an oscillator starts, the step is taken back. That needs a memory, which every model with events has. Since a
sine crosses zero twice in a turn, less than half a turn cannot hide a pair. A rate that is infinite or no number bounds nothing.
A pair of crossings around a peak is found by the parabola through the last three points: if its peak lies on the other side of zero, the step ends there.
`TURN` is a tenth for that: with a fifth, `cross(sin(...) - 0.95)` saw 3 of 200 periods, as the parabola through so few points stays too low.
Points that no such peak adds are where they were without the search, so other models have the same results to the last bit.

**Small signals.** `transition` and `slew` have the gain 1, `absdelay` has `exp(-j w t)`, through `dispersion` as the transmission lines. Events do
not happen, so kept values are constants. That is not true for `.sens` and the periodic analyses: these refuse.

**Hostile models.** 100,000 events with less than 1e-5 of the longest step between them, a million waiting edges and 4 million points of delays in
the devices of a batch end the analysis. An event that causes itself through a node needs about 1.5e-6 of that step.

**A digital half.** `ohmic-verilog` makes one flat module of tokens from the analog parts of a mixed module, and `compile_tokens` reads it. `Border`
names the variables that the digital half sets, which get slots like kept ones but are never written here, and those that it reads. The events of
the digital half are counters: a watch of the kind `Change` fires when one has another value. Markers named `PART` keep the unnamed branches of
instances apart. The rest is in `crates/ohmic-verilog/MIXED.md`. `absdelta` is still missing.

**Messages.** The engine asks for `remarks` at finished points. Those of `$error` and `$fatal` that follow from parameters refuse the device while
the netlist is loaded.

### Random numbers

A draw is two operations without side effects on a seed and a shape: the number, and the seed after it. The seed is a variable like others, so
what is said above about kept variables holds for it: only points that stand change it, and no iteration, step that is taken back, thread or order of
devices can use up a number. The generator is `Distribution` in `ohmic-base`, the one of clause 17.9.3 of IEEE 1364-2005, which digital Verilog has too.

- `trace/random.rs` makes the number from a draw of the standard distribution, by a sum and a product. So its slope by a mean that follows a voltage is
  exact, and the drawn part has none. The bits are those of the published algorithm.
- With a seed that is a parameter or a constant, `check/random.rs` declares a hidden variable for the seed, one for each place in the text and each instance.
  Copies from a `genvar` loop have the same place, and share it. All calls without a seed share one that begins at 0.
- In a parameter or before the first point the draw is a fixed number, and costs nothing afterwards.
- Outside of events, a seed that is kept gives a new number at each point, with a warning. A seed that moves with the solution is an error: the number would
  jump between two iterations. So is a kept seed in a loop that ends by the solution, and one that cannot be kept for another reason. `Operation::Advance` holds the seeds after and before the draw. Points at rest take the second one, so that `.ac`
  sees the number of its operating point.

## Limits against hostile text

`Limits` bounds bytes, files, tokens (which also counts the work of macros) and elements of arrays. Fixed are: 32
includes and 100 texts inside each other, 128 levels of statements and parentheses, 512 operators that depend on each other, 64
levels of calls, 20 errors and 100 warnings, and 300 characters per message. Following a model goes into the functions that it
calls, so there the statements, expressions and functions around one place are counted together, up to 700. So all walks may recurse.
Without functions, the deepest model fits into the 2 MB stack of a test in a debug build. With functions it needs up to 4.2 MB there, and less than 1 MB
in a release build. `Limits::values` bounds the nodes of the graphs, and
with them the steps that following a model takes, for all new variants of a circuit together, whatever file they come from:
4 million, and 1 million on the server and in the browser. That is enough for about 100 and 25 variants of PSP103. A model keeps
64 variants for the next circuit, and no more values than one circuit may have. Between two devices, the build looks whether it was cancelled.

## Tests

- `tests/evaluate.rs`: small models with values worked out by hand.
- `tests/errors.rs`: the text of errors with macros and includes, the code of every kind of mistake, names of all that is
  refused, and the limits.
- `tests/fuzz.rs`: random text, words in any order and a changed complete model.
- `src/coverage.rs`: counts every operator, function and statement in the text after the preprocessor and in the form,
  which must agree, for `tests/models/everything.va`. With `OHMIC_VERILOGA_MODELS=folder` it does the same for
  all models in that folder. Published models are not in this repository.
- `src/device/against_reference.rs`: values and derivatives of the programs against `reference`, and derivatives against
  differences, with random parameters, temperatures and voltages.
- `crates/ohmic-session/tests/verilog_events.rs`: times of crossings, areas of pulses, delays and small signals by hand or against
  SPICE elements, a comparator, a sampler, a modulator, an oscillator and a phase detector, and what every analysis says.
- `crates/ohmic-session/tests/verilog.rs`: resistor, capacitor, inductors, diode and MOS level 1 in Verilog-A against the
  built-in ones in every analysis, and what else a netlist can do with models.
- `cargo run -p ohmic-veriloga --example check -- [-DNAME] file.va` shows what is in a model.

## Agreement

The programs against the reference, at 60 to 90 points per model, relative to the terms of each sum: BSIM4 7e-10,
PSP103, PSP104 and their variants 4e-7, BSIM-IMG 3e-9, both BSIM-SOI 3e-10, BSIM-BULK 8e-11, the others below 2e-12. In L-UTSOI
one slope in the equation of its noise misses the limit of 1e-6 of its terms: it is 1e-10 beside others of 0.4, and rounding.
Devices with unknowns for noise or for `ddt` in a product, as HICUM and MEXTRAM have, cannot be compared in this way. The slopes differ from measured ones by more than 1e-4 at 5 of
855 points, all in PSP103. There the measurement is at fault: with a step of 1e-4 V it agrees, and with ever smaller
steps it scatters more, as rounding of some 1e-17 A in the currents explains.

The [guide](../../docs/guide/verilog-a.md#checked-models) has the comparison of single devices and circuits with ngspice 47.

## Speed

The [guide](../../docs/guide/verilog-a.md#speed) compares the times with those of ngspice 47, and [the study](../../docs/performance.md#the-same-counter-in-ihp-sg13g2) shows where the time of a circuit
goes. The program of PSP103 for time steps has about 6500 calculations in 1650 steps, 420 to 500 registers and 280 fixed numbers. It takes 190,000 clock cycles for 16 devices, 3 µs for each. To measure models without
a circuit, with the size of their programs and the time to make them:

```sh
OHMIC_VERILOGA_MODELS=folder cargo test --release -p ohmic-veriloga speed -- --ignored --nocapture
```

Loading one PSP103 transistor takes about 0.1 s, of which 20 ms are for the preprocessor and 50 to 70 ms for the graph and the programs of each variant.

**Rest and threads.** A batch with programs of 1000 calculations or more takes part in what the engine does with the transistors of BSIM: they rest while their voltages hardly change, and
many of them use several threads. The engine asks for the devices that are awake, and they run in lanes as always. What a lane calculates never depends on its neighbours, and the
engine adds the results in one order, so the bits are the same for any number of threads. `device/variant.rs` decides whether a model may rest (`can_rest`).

**Tried and dropped**, with the gain for PSP103:

| Idea | Result |
| --- | --- |
| Functions of our own for `exp`, `ln` and `pow` on all lanes | 3 % faster, other last digits everywhere |
| Fixed numbers of runs of a fixed length, for loops without a counter | No gain |
| A memory of 65,536 places whatever the program needs, which saves the checks of positions | 4 % faster, 4 MB for each thread |
| Positions of 32 bits | 10 % slower than 16 |
| Other rules for the order of steps: the longest run first, or mixtures | 0 to 30 % slower |
| The register that was free last, in place of the lowest | No difference |
| One reciprocal for a quotient and its slopes, in place of several divisions | 2 % more calculations, no gain |
| Skipping only blocks of two or five times the present size | The same within the noise |

An instruction set beyond SSE2 needs `unsafe` or a build for one processor. In such a build the program was 7 % faster. Of the derivatives none is
superfluous: 1364 values of PSP103 depend on three voltages, and 1247 on one.
