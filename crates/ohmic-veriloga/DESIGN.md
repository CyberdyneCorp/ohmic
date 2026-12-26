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
| Text to tokens; macros, includes, conditions | `lexer`, `preprocess`, `library` | done |
| Tokens to a syntax tree | `parse`, `tree` | done |
| Names, types and rules; tree to form | `check` | done |
| The form | `form` | done, meant to stay |
| Slow evaluation of the form, as reference | `reference` | done |
| Simplification, derivatives, separation by what a value depends on | | missing |
| Program with registers, over batches of devices | | missing |
| `DeviceModel` of Ohmic, `.hdl` in netlists | | missing |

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
`.hdl` should have a way to define macros.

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

**Not supported**, each refused by its name: `transition`, `slew`, `absdelay`, `last_crossing`, `ac_stim`, the `zi_`
filters, the events `cross`, `above`, `timer`, modules inside modules, `genvar` and generated parts, vectors of nodes,
arrays with several dimensions or as arguments, random numbers, files, tables from files, names in other scopes,
`paramset`, and everything digital.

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
- `$vt` and `` `P_K / `P_Q `` differ in the sixth digit, depending on which measurement of the constants is taken. The
  evaluator has the ratio as an input. A device should take the constants of the other models of Ohmic.
- The type of a parameter without one is that of its default value. The form marks it (`is_type_declared`), since a
  fraction for `parameter x = 1` must become an error, not a rounded value.

## What later stages need to know

**Derivatives** are not in the form, except `ddx`, which the model asks for. The next stage should add, for every
assignment to a real variable, assignments to its derivatives by the unknowns it depends on, and simplify afterwards. Unknowns are
`Quantity`: node potentials and the flows of branches whose flow is read (`uses.reads_flow`). A branch potential has
the slopes 1 and -1. `ddx` in a contribution needs second derivatives. `reference::Dual` has the rules, checked
against differences. A slope of zero stays zero, also where the function is infinitely steep, as `sqrt` at 0.

**Charges.** `ddt(q)` puts q into the part under the time derivative. The value of a real expression is
`still + d(charge)/dt + noise`. Sums and factors that do not depend on the solution keep this shape, and
variables may carry it. A factor that depends on the solution does not: `x * ddt(q)` needs an unknown `u` with the
equation `u = d(q)/dt`. The evaluator refuses it. None of the published models needed it at the points that were
tried.

**Integrals.** `idt(x, y0)` is an unknown y of its own with `dy/dt = x`. In an operating point y is `y0` if it is
there; without it the equation is `x = 0`. PSP103 with nine internal charges works in this way.

**Noise.** Each source is an entry of `Module::noise` with its power, and `ExprKind::Noise` is its value, which is
zero except in noise analysis. The factor with which it reaches a branch is found as for the charge. One source that
reaches two branches is correlated between them.

**Switches and collapse.** What a branch does is decided by the last contributions that run. Nothing in the form says
which nodes collapse; it follows from it. When the conditions around the contributions depend only on parameters
and temperature, the kind of each branch is known before the solution. A branch whose potential is then a constant
zero, whose flow nobody reads, joins its nodes. If a condition depends on the solution, the branch
needs an unknown flow, with the equation `V = value` or `I = value`. A branch that is read but never driven has flow zero.

**Dependence.** Values depend on constants, parameters, the temperature and `$mfactor`, or on the solution and time. The first
kinds should move out of the evaluation. In BSIM4 nearly all of that stands under `@(initial_step)`; in PSP103 and VBIC
it stands freely.

**Events.** The body of `initial_step` holds setup. A device has no memory of variables between evaluations, so the setup
must be done whenever parameters or the temperature change, and its results kept with the device. Variables that
are read before they are set in an evaluation have their initial value. A model that counts evaluations in a variable
does not work; that should become a warning when the dependences are known. `final_step` runs at the last point.

**Limits.** `$limit` returns its first value at the solution. `Limiting` has the method, and a function of the model
gets the new and the last value.

**Messages.** `Print` has parts of text and formats (`print::Format` writes them). `$strobe` belongs to accepted points.
`$error` and `$fatal` in the setup should refuse the device.

**Programs over batches.** The plan is a list of instructions on registers, where each register holds one number per
device, in the way of `DeviceBatch`. Conditions on parameters are resolved when the program is made, one program per
set of outcomes. Conditions on the solution become a choice between two values if both sides are cheap and safe, or
else a mask. Loops whose end depends on the solution are rare and may run per device. The program must stay
free of pointers and closures, so that machine code or a shader can be made from it later.

## Limits against hostile text

`Limits` bounds bytes, files, tokens (which also counts the work of macros) and elements of arrays. Fixed are: 32
includes and 100 texts inside each other, 128 levels of statements and parentheses, 512 operators that depend on each other, 64
levels of calls, 20 errors and 100 warnings, and 300 characters per message. So all walks may recurse; the
deepest model fits into the 2 MB stack of a test in a debug build. Whoever evaluates a model needs a bound for
loops, as `reference` has.

## Tests

- `tests/evaluate.rs`: small models with values worked out by hand.
- `tests/errors.rs`: the text of errors with macros and includes, the code of every kind of mistake, names of all that is
  refused, and the limits.
- `tests/fuzz.rs`: random text, words in any order and a changed complete model.
- `src/coverage.rs`: counts every operator, function and statement in the text after the preprocessor and in the form,
  which must agree, for `tests/models/everything.va`. With `OHMIC_VERILOGA_MODELS=folder` it does the same for
  all models in that folder. Published models are not in this repository.
- `cargo run -p ohmic-veriloga --example check -- [-DNAME] file.va` shows what is in a model.

The evaluator was compared once with ngspice 47, which loaded the same models compiled by OpenVAF: direct currents,
and conductances and charges at 1 MHz, at 27 °C for all and at -40, 85 and 125 °C for some.

| Model | Largest relative difference |
| --- | --- |
| EKV 2.6, JUNCAP200, PSP103, PSP103 with self-heating or internal charges, R3 | 1e-10 |
| BSIM4 with `rdsmod` 0 and 1 and `rgatemod` 0, 1 and 3 | 4e-9 |
| VBIC 1.3 | 3e-8 for currents and charges; small conductances only to the rounding of ngspice |
| MOSVAR | 2e-12 for charges; its direct current is zero |

Noise, transients, the CMOM capacitors and BSIM4 with `rbodymod=1` were not compared.
