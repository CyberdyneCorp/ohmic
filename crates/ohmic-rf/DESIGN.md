# Periodic steady states

This crate finds the steady state of circuits whose sources repeat, and of oscillators. Two methods share it:

| Method | Statement | Module | State |
| --- | --- | --- | --- |
| Shooting | `.pss` | `shooting` | Done |
| Harmonic balance, one or two tones | `.hb` | `balance` | Done |

`.pnoise`, in `noise`, finds the noise around a state that shooting found, and with two tones, in `balance::noise`, around one
of harmonic balance. `.loadpull`, in `balance::pull`, finds a state for every impedance at a port, `.env`, in
`balance::envelope`, lets the amplitudes change with time, and `.pac` and `.pxf`, in `balance::transfers`, find what small signals do around a state.

Everything around the two methods exists and is tested: statements, script commands, sources, evaluation at many
times, transforms, results and test circuits.

## Layers

`ohmic-rf` stands on `ohmic-engine` and below `ohmic-session`, which sends `.pss`, `.hb`, `.pnoise`, `.pac`, `.pxf`, `.loadpull` and `.env` to `run` and all else to
the engine. The requests, `PeriodicRequest` and `BalanceRequest`, live in `ohmic-device` with the other analyses.

Devices know nothing of these analyses. They return `f`, `q`, `G` and `C` at a time, as for `.tran`.

The engine opens a small part of itself in `ohmic_engine::toolkit`:

| Item | Use |
| --- | --- |
| `operating_point`, `transient` | First guess, and settling. `transient` returns its last point |
| `StageSolver` | Newton's method for `f(x, t) + rate q(x) + history = 0`, one stage of an integration formula, with the limiting and damping of `.tran`. `solve_linearised` uses its last factors again |
| `eigenvalues` | Those of a dense real matrix |
| `noise_sources`, `input_pattern`, `frequencies`, `power_law_area` | What `.noise` is made of |
| `lacks_digits` | Whether rounding decides a solution |
| `Evaluator` | One evaluation of devices without a solution |
| `Matrix`, `solver`, `solver_error` | The sparse pattern of the circuit, and factorisations over it, real or complex |
| `is_recoverable` | Whether a smaller step or another start may help after an error |
| `unknown_table` | Table with the names of all unknowns |

Vectors by unknown include ground, which is entry 0. In the matrix, unknown `k` is row and column `k - 1`.

## The way of a request

1. `settings::prepare` copies the circuit. It refuses digital parts, whose state has no derivative, and transmission lines, whose
   past is no state of finite size; `prepare_balance` accepts the latter. Both select the
   conserving gate charge: Meyer's depends on the path, so it need not return after a period.
2. `settings::check_storage` refuses what would take more than 2 GiB, before anything is allocated.
3. A first guess comes from `operating_point` or `transient`.
4. `PeriodicCircuit::new` finds which sources follow which period, and from when on.
5. The method iterates and returns a `Steady` or a `Balanced`.
6. `run` aligns the phase of an oscillator and writes the tables. A method never writes to `run.sink`, so an analysis that
   fails leaves no table.

`settle` may be zero; the analysis then starts at the operating point.

### Sources

`PeriodicCircuit` holds the circuit at a fixed solution and evaluates one device at a time over two periods. A device
that does not change is steady, one that repeats belongs to the first tone with that period, and any other one is an
error that names the equation. This needs no code in the devices and covers `time` in expressions. If nothing
changes with time, `is_autonomous` is true and the period is unknown.

`Start::WhenPeriodic` waits 1, 2, 4 and more periods, which passes delays and starting pulses, until every source has begun. It never starts at time zero,
where compiled models treat the evaluation as an initial condition. Shooting passes `Start::At` with the end of its settling
transient, rounded up to a whole number of periods; a source that has yet to begin is an error then.

A steady source may change later, as its corners tell (`next_breakpoint`). If it has not changed before, it has yet to begin.
If it has, and is not back at its first value, `PeriodicCircuit::warning` says so. A kick for an oscillator is back there.

Limits: the check looks at 64 times per period and between the corners that a source announces. An expression with a
short pulse of its own making can escape it. A source whose decay has not ended is an error.

### Evaluation at many times

`PeriodicCircuit::evaluate` takes an `Instant` and a `Point` for each time and fills one `Sample` each, with `f`, `q`, `G`,
`C`, the next device state and whether a device was limited. Large circuits are shared out among the threads of rayon,
each with devices of its own. Results are the same bits for any number of threads.

- Every time point has its own device state. Pass `next_state` back with the next iterate.
- Do not accept a solution while any sample is `limited`: its currents belong to other voltages.
- `Continuation` scales the independent sources and adds `gmin` across junctions, for circuits that do not converge at once.
- With two tones, each source reads the time of its own tone. A signal is then periodic in both times, although the
  circuit never repeats. A single source that contains both tones is an error; write it as two in series.

### Conventions

- `x(t) = sum of Re(X e^(j 2 pi f t))`. `X` is the peak amplitude, a cosine at time zero is real, a sine is
  `-j`, and the constant part is its value. Time zero is that of the netlist, not the start of the period.
- `Orbit::harmonics` uses the trapezoidal rule with a correction by the derivatives at the ends of each step. At a corner, where the second
  derivative is over four times that of both neighbours, each side has its own derivative.
- An oscillator has no phase of its own. `Spectrum::align` shifts time so that the fundamental of the observed quantity
  is real and positive.
- `Orbit` leaves out the end of the period. The table repeats the first point there, so that the waveform closes.
- `Orbit` keeps the device states, so that small signals and noise around the periodic state can be added later.

### Tolerances and limits

`Tolerances` turns `reltol`, `vntol` and `abstol` into an allowed error for an unknown or for an equation. The size of a
signal is its largest value over the period, not its value at one time.

- `.hb` uses a thousandth of these for the residual of every product and for the last change, so that small products are
  right too. This costs Newton's method about one iteration.
- `.pss` has a tolerance of its own, relative to the size of each unknown, as in ngspice. It limits the correction and not
  the gap between the ends of the period: in a circuit that settles slowly, a small gap can hide a large error.
- The steps within a period use `settings::tightened`, a thousandth of the tolerances. The outer iteration sees their error as
  noise and cannot converge below it. The settling transient keeps those of the user, as it need not be exact.
- `iterations` limits the outer iteration. Reaching it is an error, never a result with a warning.

### Cancellation and progress

Call `run.cancel.check()` at every time step and outer iteration; `evaluate` and `StageSolver::solve` check it too.
The harmonics of an orbit, the factors of the shooting system and the reduction of its columns check it as well.
`progress::Stage` maps the progress of a part to a range of the whole. Suggested: 0 to 0.5 for settling, the rest by iterations.

## Statements

```text
.pss frequency settling_time node points harmonics [iterations [tolerance]] [uic]
.hb  f1 harmonics [points [iterations]] [f2=... [harmonics2=...] [order=...]] [osc=node]
```

Script commands `pss` and `hb` take the same arguments.

`.pss` is that of ngspice, which has it only when built with `--enable-pss` and only for oscillators. `harmonics` counts the
constant part, so the request holds one less. Here a driven circuit works with the same statement: its sources decide.
There the frequency is exact and `node` only has to exist.

The release 47 of ngspice has no working `.hb`. The first four arguments follow the `hb` command of its later sources, and
the others have names. An oscillator needs `osc`, since `.hb` could otherwise return the unstable rest state without notice.
`osc` in a circuit that is driven, or an autonomous circuit without `osc`, is an error of `balance`.

| Table | Content | Plot name in raw files |
| --- | --- | --- |
| `pss` | Waveforms over one period | `Time Domain Periodic Steady State Analysis`, as ngspice |
| `pssfreq` | Harmonics | `Frequency Domain Periodic Steady State Analysis`, as ngspice |
| `pssinfo` | Frequency, error, stability, sizes and angles of the multipliers, one point | `Periodic Steady State Accuracy` |
| `hb` | Harmonics, or products of two tones | `Harmonic Balance Analysis` |
| `hbtime` | Waveforms over one period, for one tone | `Time Domain Harmonic Balance Analysis` |
| `hberror` | Frequency of the first tone and estimated errors, one value each | `Harmonic Balance Error Estimate` |

They come in this order. In scripts, the harmonics stay the current plot, as after `pss` in ngspice. Amplitudes are complex, where
ngspice has real magnitudes.

## Shooting

The state is the vector of charges and fluxes at the start of the period. `shooting.rs` runs this loop:

1. `converge`: Newton's method. One period of steps gives the gap between the ends and the derivatives of the end. A dense
   system turns the gap into a better start. It has a row for each column that `bundle` keeps, not for each charge.
2. `assess`: two periods or more without derivatives, which carry the error of the steps and remove the rest of the gap.
3. If the error is above `reltol`, `refine` divides the steps that cause it, or all steps if that was of little use before. The
   loop goes on from the same state.

### Steps

TR-BDF2 (Bank and others, 1985): a trapezoidal stage, then a backward difference. It is L-stable and of second order. The
two-stage SDIRK of the same order gives the current of a voltage source across a capacitor to first order only.
The trapezoidal rule alone carries errors of algebraic equations along with the factor -1, which makes `I - M` singular.

The trapezoidal stage needs the static currents at the start, which are not part of the state. During `converge` the first
step of a period therefore begins with an implicit stage. `assess` takes the currents from the end of the period before.

Where Newton's method fails within a step, the step is halved for good.

The static currents are differences of charges over a step, so that a short step leaves them with large rounding errors. A step
more than 1000 times as long as the one before, as after an edge, starts with an implicit stage, too.

An oscillator has no corners, but it may have edges. Before the first correction, and wherever plain time steps go on, each period
shows how far every unknown moves in each step. `Mesh::following` lays out the next steps so that none moves further than 2 %
of its swing. Steps grow by a tenth of the distance from an edge, so that a correction that moves the edge a little does
not leave it among long ones. A smooth oscillation keeps its even steps. What this changed, in circuits with 200 to 8000 points:

| Oscillators | Found with even steps | With steps that follow | Time for all |
| --- | --- | --- | --- |
| 42 Schmitt triggers, edges of 1 us, 100 ns and 10 ns in 220 us | 27 | 38 | 239 s, 78 s |
| 84 multivibrators with bipolar and MOS transistors | 57 | 78 | 438 s, 126 s |

With `reltol=1e-3`, the median error of the frequency of 29 of these multivibrators fell from 9e-5 to 2e-5.

### Derivatives

Both stages have the matrix `C + d h G`, whose factors are there after each solution. A column of the derivative costs two
substitutions per step. After 8, 16, 32 and more steps, `bundle` looks for dependent columns, as most disturbances have died
out by then. If a third of them is enough, the others follow by a mixing matrix.

For an oscillator, one more column has the derivative by the period, and one more equation says that the start does not move
along the waveform. This condition holds at any point of the waveform, unlike a fixed value of one quantity.

### When a correction fails

The next period shows whether a correction was good: seen with the old derivatives, the gap has to shrink. Three failures in a
row are allowed, since some waveforms get worse before they get better. After that, or if the steps cannot be taken, plain
time steps go on from the last good period, for 1, 2, 4 and up to 64 periods. For an oscillator they also measure the period. If the
whole circuit repeats only after two of the periods observed, the period is twice as long: the node shows only even harmonics.

If a correction leads an oscillator to rest, the steps go on from the last point that no correction has touched. Only when plain
steps come to rest from there does the oscillation die out.

### Error of the steps

The charge gained in a step has to be the integral of the current. The difference between both, with a parabola through three
values of the current, is the error of the step. Corners separate these parabolas. The errors are carried along the
period by the same derivatives, and the system for the start gives the error that comes back to the start, and that of
the period. The estimate is thus one of the error of the solution, not of single steps. In the linear test circuits it is 1.0 to 2.1
times the true error of the amplitudes.

### Rounding

`StageSolver` changes to twice the digits where a step needs them, and `solve_linearised` then uses the same factors. The
charges at the ends of the steps still have ordinary digits. `add_rounding` sums the squares of the errors that rounding leaves
in every charge: those of the parts that meet there, and of the currents unless these had more digits. The system for the start
turns errors of this size and random signs into those of the solution at the ends of the period. A node may be held there and
float in between, so the same errors are also carried along the period, and their mean magnitude counts. If one is above the
tolerance, the analysis fails. Errors that cancel in the circuit do not cancel in the estimate, so that it may refuse a result
that is right where a charge is more than 1e12 times that of the node it shows on.

### Limits

- Edges of 1e-4 of the period and less make the end of a period a rough function of its start, also with steps that follow
  them. The corrections then may stay above the tolerance, and the analysis fails.
- Memory and time grow with the square of the number of charges and more. GMRES without a dense matrix is not done.
- Multipliers belong to the last iterate. Those of an oscillator exclude the phase: its direction is known, and is taken out
  of the end of the period. What the phase itself is multiplied by, 1 in theory, shows the error of the derivatives.
  Where transistors switch each other within a few steps, it is far from 1 (0.1 to 3 in a multivibrator with 500 steps, 1.002 with 5000).
- Newton's method converges slowly for oscillators with a high Q whose amplitude has yet to change much: a crystal
  oscillator needs more than 50 iterations.
- The estimate does not see an expression that jumps at a time it does not announce.

## Harmonic balance

For each product, `F(f) + j 2 pi f Q(f) = 0`, where `F` and `Q` are the transforms of `f` and `q` at the points of the `Grid`.
The unknowns are real: for each node and branch the constant part, then real and imaginary part of every product.

| File in `src/balance` | Content |
| --- | --- |
| `fourier.rs`, `transform.rs` | FFT for any length, in one or two dimensions |
| `linear.rs` | Derivatives at every time, and the product of the whole matrix with a vector |
| `direct.rs`, `krylov.rs`, `solver.rs` | The two ways to solve, and the choice. `gmres.rs` beside them has the iteration |
| `newton.rs` | Residual, iteration, and what an oscillator adds |
| `settling.rs`, `oscillator.rs` | Transient analyses that give a first guess |
| `accuracy.rs` | Estimates of the error, and whether rounding decides the solution (`check_digits`) |
| `drives.rs` | Exact harmonics of sources with corners, and how much of each source is lost |
| `confirm.rs` | Whether a transient analysis stays on the oscillation found |

### Sources

Samples miss a pulse between two points in time, and doubling the points does not show this. Where a waveform is a line between the
corners that the source announces, its harmonics follow from a formula. Their difference from those of the samples is added to
the residual, also in the error estimate. If the kept harmonics hold less than 90 % of the alternating power of a source, there is
a warning. For other waveforms the power comes from 64 scattered times.

### Linear equations

The matrix couples product `k` with `l` through `G(k - l) + j 2 pi f_k C(k - l)` and the conjugate part through `k + l`. It is
the exact derivative of the residual, since both come from the same times; a test compares it with differences.

- Up to 150 000 entries it is factorised directly.
- Beyond, GMRES solves it with the block of each product, from the mean `G` and `C`, as preconditioner. The residual is
  weighed by the tolerance of each unknown. The memory for its vectors is limited to 1 GiB.
- If GMRES fails, or takes more than 100 iterations where the matrix has at most 3 million entries, the rest of the analysis uses
  the direct way. That has a limit of 10 million entries, and is an error beyond.

Never transform currents and charges in the same FFT. The rounding error of a current, multiplied by the angular frequency as if
it were a charge, is 1e-7 of the current at 1 GHz.

### Transmission lines

A line is linear, so its equations at rest stay in the samples, and `Linearised::add_dispersion` adds the rest for each product: the terms
that `.ac` adds at that frequency (`DeviceBatch::dispersion`). They are part of the residual, both ways to solve, and the error estimate.
Shooting cannot do this, because its state after a period would have to include all waves on the lines. `run` therefore gives `.pss` and `.pnoise` of such circuits
to harmonic balance (`balance::steady`, `noise::by_balance`), with a warning. `shooting::solve` itself refuses them.

In an oscillator the lines change with the frequency: `Linearised::retune` asks for their terms again, and `add_dispersion_rate` gives the derivative by the logarithm
of the frequency from a difference. The transient analyses before and after the search need the past of the lines and are left out, so the search for the amplitude starts from a
trace of 1 mV at the frequency given.

| Circuit | Reference and difference |
| --- | --- |
| Shorted line of 50 ohms and 0.2 ns with 2 pF, 0.5 % more energy than the loss | `w C = cot(w T) / Z`: 2e-6 of the frequency |
| The same with 10 %, whose harmonics move the frequency by 1.8e-4 | Transient analysis over 200 ns: below 1e-5 |
| The same line, phase noise from the resistor | `S / (4 (C w A)^2)` with the energy of the line: 2e-4 |
| Lossy line between resistors, one tone and two | `.noise`: 1e-9 |

### Convergence

1. One tone, no transmission lines: a transient analysis of up to 16 periods, until one differs from the last by less than 5 %, then Newton's method. This
   also selects the state that the circuit takes from rest, if there are several.
2. Two tones, linear circuits, transmission lines, or if this fails: Newton's method from the operating point.
3. Source stepping, reported as a fallback.

If none of these converges, all are tried once more with every signal in the unit of its own largest value (`Harmonics::keep_apart`). Two signals
share an FFT, and without this each gets the rounding errors of the other. The equation of an integral in Verilog-A has terms of 1e6 V/s, and the node
beside it may carry no current at all. This is not the rule from the start only because it moves the last digits of every result.

An oscillator adds its frequency as unknown, and as equation that the fundamental of the observed quantity is a cosine.

1. A transient analysis with a small disturbance shows amplitude and frequency. If it is steady, Newton's method follows. If a
   bias that still settles hides the oscillation, the next step starts from rest at the frequency given.
2. Otherwise a source holds the fundamental at a given amplitude (Ngoya and others, Int. J. Microwave CAE 5, 1995). The amplitude
   grows from near zero until the source has nothing to add. This takes no longer for a crystal than for a circuit of low quality.
3. A fundamental that vanished is rejected, as rest is a solution too.
4. The equations with too few harmonics have solutions far from any oscillation of the circuit, with small estimates of the error: 6.24 kHz
   instead of 4.59 kHz for a Schmitt trigger with 120 harmonics. So a transient analysis starts from the first point of the
   solution, for four periods or more. If frequency or fundamental differ by 10 % there, also with a quarter of the step, this
   is an error, and from 1 % on a warning.

### Error estimate

The solution is evaluated with twice the harmonics and times. The residual at the products left out gives their amplitudes to first
order, and their effect on the products kept is `truncation`. The residual that appears at the products kept is `aliasing`.
Each is relative to half the swing of the same unknown, and the worst unknown counts. `Accuracy::warning` gives a warning
above 1 %, or above 10 % for the largest harmonic left out.

### Measurements

Release build on a shared machine with 20 cores and a load of about 13; the best of five runs. Errors are relative to the largest
amplitude, against the stored answers. "Settled transient" is one of Ohmic with 1000 steps per period.

| Circuit | Harmonics | Time | Error | Settled transient: time | Error |
| --- | --- | --- | --- | --- | --- |
| `rc_filter` | 5 | 0.6 ms | 1.0e-15 | 4.2 ms | 4.5e-6 |
| `rlc_filter` | 5 | 1.0 ms | 1.9e-15 | 10 ms | 3.8e-4 |
| `square_rc` | 60 | 2.5 ms | below 1e-12 | 2.5 ms | 4.3e-6 |
| `van_der_pol` | 7 | 5.9 ms | 2.2e-7 | 152 ms | 3.2e-6 |
| `rectifier` | 60 | 28 ms | 6.5e-6 | 134 ms | 5.6e-5 |
| `clipper` | 40 | 18 ms | 1.0e-4 | 30 ms | 7.0e-6 |
| `mos_amplifier` | 20 | 8.5 ms | 2.6e-5 | 15 ms | 3.5e-6 |
| `bipolar_amplifier` | 20 | 12 ms | 1.9e-7 | 561 ms | 2.9e-6 |
| `lc_oscillator` | 15 | 23 ms | 8.1e-4 | 423 ms | 9.3e-6 |
| `ring_oscillator` | 20 | 24 ms | 2.9e-5 | 242 ms | 1.7e-5 |
| `two_tone_filter` | 2, 2 | 3.0 ms | 7.2e-16 | | |
| `multiplier` | 2, 2 | 3.9 ms | 1.1e-15 | | |
| `diode_mixer` | 16, 3 | 153 ms | 2.1e-5 | | |

The error against the number of harmonics falls exponentially, faster for smooth circuits. It ends at the error of the answer.

| Circuit | 5 | 10 | 20 | 40 | 80 | Error of the answer |
| --- | --- | --- | --- | --- | --- | --- |
| `rectifier` | 3.7e-1 | 7.7e-2 | 1.4e-3 | 3.1e-5 | 6.0e-6 | 1.6e-5 |
| `clipper` | 6.7e-2 | 1.8e-2 | 8.9e-4 | 1.0e-4 | 3.5e-6 | 2.2e-6 |
| `mos_amplifier` | 9.2e-3 | 4.8e-4 | 2.6e-5 | 1.8e-6 | 3.7e-7 | 7.0e-7 |
| `lc_oscillator` | 5.5e-2 | 4.4e-3 | 1.3e-4 | 4.6e-6 | 1.8e-6 | 4.9e-6 |
| `ring_oscillator` | 1.8e-3 | 6.9e-4 | 2.9e-5 | 4.0e-6 | 2.1e-6 | 6.2e-6 |

## Both methods compared

`tests/agreement.rs` compares them on every circuit they share. The table has the largest difference of the first nine harmonics
of any node or branch, relative to the largest amplitude of that signal. `.hb` has the number of harmonics given, and `.pss`
1000, 4000 or 16000 steps.

| Circuit | Harmonics | 1000 | 4000 | 16000 |
| --- | --- | --- | --- | --- |
| `rc_filter` | 10 | 1.4e-6 | 8.5e-8 | 5.3e-9 |
| `rlc_filter` | 10 | 1.8e-4 | 1.1e-5 | 7.1e-7 |
| `square_rc` | 240 | 3.4e-5 | 1.2e-5 | 1.0e-5 |
| `van_der_pol` | 20 | 3.8e-7 | 3.7e-8 | 9.1e-9 |
| `rectifier` | 120 | 3.5e-5 | 2.2e-6 | 1.4e-7 |
| `clipper` | 120 | 1.2e-6 | 2.1e-7 | 1.4e-7 |
| `mos_amplifier` | 60 | 3.2e-6 | 3.9e-6 | 3.9e-6 |
| `bipolar_amplifier` | 40 | 4.4e-6 | 2.7e-7 | 1.7e-8 |
| `lc_oscillator` | 60 | 1.2e-5 | 7.5e-6 | 9.0e-6 |
| `ring_oscillator` | 60 | 1.0e-5 | 4.2e-6 | 4.0e-6 |

Where more steps do not help, the difference is that of the harmonics left out. The frequencies of the oscillators differ by 1.5e-6
at most with 1000 steps, and by 2.8e-8 with 16000.

The same for the netlists of `examples`, with 1000 steps and 40 harmonics unless noted:

- All ten amplifiers agree within 2.4e-5.
- Oscillators: `wien_bridge` 2.8e-7, `cross_coupled_lc` 7.6e-6, `phase_shift` 1.0e-5, `hartley` 3.2e-5, `pierce_crystal` 1.3e-4,
  `colpitts_crystal` 1.6e-4.
- Pulses of current need more harmonics. With 200, `clapp` differs by 7.8e-5 and `colpitts` by 5.2e-3, which is what
  `truncation` says (4.7e-3). With 40, `colpitts` is wrong by 0.58 with a `truncation` of 0.83.
- `.hb` does not solve `astable` and `armstrong`; `.pss` does.

The `.pss` netlists of ngspice 47:

| Netlist | Result |
| --- | --- |
| `colpitt_osc_pss`, also with a script | 3.34353 MHz with its 256 steps, 3.34361 MHz by `.hb`; transients of both programs 3.34360 MHz |
| `hartley_osc_pss` | 122.329 Hz by both methods and in transients of both programs |
| `vdp_osc_pss` | Names a node that does not exist, an error. With `gib`: 4.5889 MHz with its 50 steps, 4.59025 MHz by `.hb` |
| `vackar_osc_pss` | No steady state: both methods end with an error. The oscillation dies out in ngspice too, from 8.0 V after 1 ms to 0.76 V after 12 ms |
| `ring_osc_pss`, `compl_cross_quad_osc_pss` | Need BSIM4 and name a node that does not exist |
| `19-nand-ro-IHP_ctrl` | Needs files of a foundry |

There are no netlists for `.hb`.

## Noise

Noise is small, so the circuit is linear in it: `d(C y)/dt + G y = i`, with `G` and `C` along the steady state. An output at the
frequency `w` is the mean of `y e^(-j w t)` over the period. Its derivative by a current at any time and place is the solution,
with the period of the circuit, of

```text
-C^T dp/dt + (G + j w C)^T p = e        (e picks the output)
```

| Noise | Density at the output, with the path `p` from generator to output and its strength `a` |
| --- | --- |
| White | Mean over the period of `p^2 a^2`. By Parseval's theorem this has every harmonic in it; nothing is cut off |
| Flicker | Sum over `k` of the squared Fourier coefficients of `p a`, each with the flicker noise at `f + k f0` |
| At two places of a transistor (`tnoimod=2`) | White noise, and a sum over `k` of what both together differ from it |

This differs from the usual sum over sidebands, which needs a harmonic for every frequency that folds: a switch with 1 ps of time
constant and a clock of 1 us has a million. `p` varies slowly even if the output frequency is far above the
fundamental, and is constant where the circuit is, which makes `.pnoise` equal to `.noise` for a circuit at rest.

| Module | Contents |
| --- | --- |
| `samples.rs` | `G`, `C` and generators at each time. The steady state is followed again on the steps of the noise, by `shooting/cycle.rs` |
| `adjoint.rs` | The equations for `p`, backwards in time with two L-stable stages of order two. GMRES closes the period |
| `density.rs` | The table above, and what each step may get wrong |
| `level.rs` | Two sets of steps, one with half the length, divided until both agree |
| `report.rs` | Tables |

**Steps.** Coarse and fine steps can agree and both be wrong: if a switch closes and `p` dies out within a small part of a step, no
stage sees the noise in between. Thermodynamics tells how much is missing. The noise that resistors add while `p^T C p` falls
is `2 k T` times the fall. So a step in which a large part of this is lost is divided.

An edge without a charge, such as that of a comparator in an expression, does not matter to the steady state and may lie within
one of its steps. `Cycle::resolved` divides steps until none takes an unknown through more than a fifth of its swing. What still
moves that far in 1e-9 of the period is a jump, and gives a warning.

**Oscillators.** For `w = 0` and no output the equations have one periodic solution, the perturbation projection vector. Its
product with `dq/dt` is 1 at all times, and the drift of this product shows which steps are too long. That matters: with it,
1200 steps of an astable multivibrator leave an error of 0.05 %, and without it 42 000 steps one of 0.4 %. The vector must also
come back after a period. If it does not, on any steps, something jumps at a moment that noise shifts, and the analysis fails.
GMRES needs the vector in units of its own size: otherwise a slow amplitude, as in a crystal oscillator, passes for the phase.
The variance of the time shift grows by `c`, the mean of `p^2 a^2` with densities counted on both sides of zero. The spectrum
next to harmonic `h` is

```text
L(f) = (h f0)^2 c / ((pi (h f0)^2 c)^2 + f^2)
```

Flicker noise adds to `c` a part that depends on `f` (Demir, ICCAD 1998).

The equations for driven circuits have the noise of the amplitude and of later stages as well. `phase_limit` uses them to find
the offset up to which the phase is nearly all. The output is turned by the harmonic for this, since the error of the steps
would otherwise move the resonance by about 1e-4 of the fundamental.

**Flicker noise.** `NoiseSource::from` is the end that the present current enters, so that its path changes sign with it.

`tests/noise.rs` compares with theory, `noise/tests.rs` the phase noise with the equations for driven circuits close to the harmonic.
Comparisons with noise in transient analyses, by scripts outside the repository:

| Circuit | Transient noise | Ratio of measured to computed power |
| --- | --- | --- |
| Diode mixer at 1 MHz, noise of the source resistance from 20 to 420 kHz | `trnoise`, 8000 periods, 10 frequencies | 1.009 +- 0.012 |
| LC oscillator, variance of the zero crossings after 10 and 20 periods | `trnoise`, 40 000 periods | 0.969 +- 0.022, 0.971 +- 0.032 |

`trnoise` draws straight lines between its values, which takes 1.6 % of the power at the frequency of the oscillator.

### Two tones

`balance/noise.rs` takes the steady state of harmonic balance and solves the same equations by frequency. The unknowns are small
signals at `f + a f1 + b f2` for every product of both signs, and `balance/conversion.rs` holds their matrix, with
`G(k - l) + j w(k) C(k - l)` at the products `k` and `l`. One solution of the transposed equations gives the transfer from everywhere to the output.
Turned into functions of both times on the grid of harmonic balance, it goes through the same table as above: a mean over the grid for
white noise, and the coefficients of all products that the grid can tell apart for flicker noise.

Transmission lines add their terms where both products are the same, at the signed frequency with its offset; that of a negative frequency is the conjugate. The noise of their losses follows
no power law, so it is asked for at each product (`toolkit::linear_noise`).

**One tone and oscillators.** All of this holds for one tone. In an oscillator the equations at the offset zero have the solution `dx/dt` without any source, and the transposed ones
have the perturbation projection vector as theirs. `Conversion::phase` finds it by inverse iteration and scales it with the derivative of the equations by the frequency, which has that of the
lines in it. The noise that moves the phase is then the sum of the table above with this vector in place of the transfer to the output, and `noise::phase_noise` makes the spectrum of it for both
methods. A clipped tank with flicker noise gives the same by both within 0.01 dB, with 50 harmonics and 1000 steps. With
200 steps shooting is 0.2 dB off where flicker noise counts, as its `error` compares the noise and not the steady state.

The matrix is factored for each offset, several at a time on different cores. It has one dense block, of all products by all products,
for each entry of the circuit that varies. Above 10 million entries the analysis is refused.

The error is estimated with half as many harmonics again at the first and the last offset. The steady state has nothing at these, but its
derivatives on the grid do.

`tests/tone_noise.rs` has multipliers with a known sum over sidebands, and compares with `.noise` and with the noise by shooting over a common
period, which shares neither the steady state nor the equations:

| Circuit | Ratio of the voltage densities, harmonic balance to shooting |
| --- | --- |
| Two diodes, tones of 1 and 1.3 MHz, blocker of 0.5 V, 10 and 8 harmonics | 0.99976 |
| `examples/periodic/blocked_mixer.cir`, blocker of 200 mV | 1.00005 |

One more offset of that example takes 22 ms on one core of an i9-12900H, with 8 and 5 harmonics.

## Load-pull

`balance/pull.rs` solves the circuit once with its reference impedances, by the usual way over a transient. All else starts from there.

**The tuner.** A port is the equation `v - z0 i = E`. With a reflection coefficient `R` it becomes `v - z0 i = R (v + z0 i) + E sqrt(1 - |R|^2)`.
`tuner.rs` adds the term with `R` to the entries of the matrix at each product, by the same path as transmission lines, so devices and circuit
stay as they are. `pull/places.rs` has one `R` for each port and product, those of the error estimate included. It comes from the grid, from a file by frequency, or from
the zone `a + b` of the product. An impedance or an admittance in its place would have a pole at an open or a short circuit. The root keeps the power that
the source can give. At zero frequency nothing is added.

**Two tones.** The netlist has the first tone only. The tuner of the source adds the second one to the residual, where it also takes away what
its reflection leaves of the first. So the first solution, with the reference impedances, has one tone, and the second grows on the way to the
center of the grid, together with the fixed reflections.

**The order.** Each point follows its nearest neighbour among those closer to the center (`chart.rs`). This is a tree whose levels are solved one after
the other, and the points of a level side by side. Each point has a circuit, a solver and vectors of its own, made anew, since a factorisation
or preconditioner from the last point of a thread would let the last bits depend on the number of threads. If Newton's method fails, the
reflection coefficient moves there in smaller steps. Below a hundredth of the way the point is left out, and those behind it start from its parent.

**The optimum.** A compass search from the best point of the grid, in eight directions. The output power of a limited amplifier has a ridge
where the current and the voltage limit meet, so a method with derivatives or a parabola through neighbours would be wrong there.
A direction that leads out of the grid ends at the closest place in it, or else a grid of one magnitude or one phase could not be searched.

| Check | Result |
| --- | --- |
| Source with 20 + j31.4 ohms: power at 73 points, and the conjugate as the optimum | Formula within 1e-7, and within 2e-3 of the reflection coefficient |
| Source-pull into 10 ohms and 2 nH: power into the circuit | Formula within 1e-7 |
| Class A amplifier with sharp limits: S. C. Cripps, IEEE MTT-S Digest 1983 | `I^2 R / 2` within 1e-4 where the current limits, `V^2 G / 2` within 1 % where the voltage does. The limit there has a slope of 200 S |
| Bipolar amplifier with a coil and a resistor as the load against `.hb` | 1e-6 |
| The same against 400 ns of ngspice 47, amplitude of the current at three loads | 7e-5, 1.4e-4, 9e-5 |
| Two tones into `g1 v + g3 v^3 + g5 v^5`: tones and products of the third and fifth order at 9 loads | Binomial theorem within 1e-6 |
| `k v v(out)`, which mixes the difference and the second harmonics down again, with reactive loads there | Formula within 1e-3; what this leaves out is of that size |
| Two tones of 1 and 1.1 GHz in a bipolar amplifier against a transient analysis over exactly 10 ns, 10 harmonics: tones, third, fifth order | 6e-5, 9e-4, 7e-3 of the power. With 8 harmonics 8e-5, 1.8e-3, 8e-3 |
| Tuner from a file with the values of a coil and a resistor, two tones, against `.hb` with these elements | 1e-6 |

A point of a bipolar amplifier with about 15 unknowns takes 2.1 ms with 10 harmonics and 7.4 ms with 28 on one core of an i9-12900H,
its error estimate included. On 8 threads 145 points take 0.08 s and not 0.32 s.

## Small signals

`balance/transfers.rs` solves the equations of noise with two tones, in `balance/conversion.rs`, for one signal in place of all (R. Telichevesky, K. Kundert and J. White, "Efficient AC and
noise analysis of two-tone RF circuits", DAC 1996). `.pac` has the `ac` values of the sources at one product on the right side and gives all unknowns at all products. `.pxf` solves the transposed
equations once for each offset and gives the ways from all sources at all products to one output. The grid starts at a time of its own (`Grid::first_turn`), so an amplitude turns by that of its
product on the way in and out.

An amplitude belongs to `e^(j 2 pi (f + k) t)`, also below zero. The usual way of turning those around would make the gain jump where `f + k` changes its sign.
The error is found as that of the noise, from the same equations with half as many harmonics again.

| Check (`tests/transfers.rs`) | Result |
| --- | --- |
| Pole and ideal multiplier with a delayed pump, both sidebands | Formula within 1e-9, with its phase, by `.pac` and `.pxf` |
| Bipolar amplifier with a line, whose only tone is in another part of the circuit | `.ac` within 1e-7, from the input and the supply |
| Two multipliers with two tones | 1/4 within 1e-9 |
| Diode mixer: gain by `.pxf` with 20 harmonics, and that in `.pnoise` by shooting with 800 steps | 1e-3 |
| The same: tone of 0.2 mV in a transient analysis, from the input and from the bias, at 1, 9 and 11 MHz | 2e-6 to 8e-4 |
| Amplifier of `examples/periodic/supply_ripple.cir`: ripple at 10 kHz, and half of the change of the carrier in `.hb` between 4.99 and 5.01 V | 5e-4 |

## Envelopes

With `x(t) = sum of Re(X_k(t) e^(j w_k t))` and amplitudes that change slowly, the equation of each product becomes `F_k + j w_k Q_k + dQ_k/dt = 0` (E. Ngoya and R. Larcheveque,
IEEE MTT-S Digest 1996; H. G. Brachtendorf and others, Electrical Engineering 79, 1996). Nothing is left out of it: slow only means that the steps can be long.

**The equations.** A formula of integration gives `dQ_k/dt = g Q_k + history`. So a step is a harmonic balance whose charges count with `j w_k + g` in place of `j w_k`, and
with one more constant term. `Harmonics::growth` and `Balance::before` are all that the solvers know of it, so both of them serve.

**The steps** (`envelope/steps.rs`) are those of R. Alexander's method with two stages (SIAM J. Numer. Anal. 14, 1977): second order, stable for stiff circuits, and without a
look at the start of a step, where a signal may jump. The third divided differences of the amplitudes tell the error. After a corner of a signal it is not known, so a step of
1/64 of the longest follows, and shorter ones if it turns out to have been too long. The solution at the start is steady, with the signals `1e-9` of a step after time zero, as `am` is 0 at zero.

**The sources** (`signals.rs`). Each source is asked for its values over some periods. One that repeats with the tones is part of the harmonic balance. One that changes slowly
is evaluated at the slow time only. `am`, `sffm` and `vmrf` get both times: the carrier follows the fast one, the signal the slow one (`EvalContext::slow_time`). All others see the sum of both,
which is right where an expression has the carrier and nodes have the signal. A slow signal is refused if it bends more within one period than a slow signal can.

**The figures** (`envelope/figures.rs`) come from the envelope of one product. The spectrum is a discrete transform with a window, and powers are sums over its lines. The error of the symbols is what is left after the factor of
least squares and the best delay of up to four symbols.

| Check | Result |
| --- | --- |
| AM and FM through a resonator: carrier and sidebands | Transfer function times the known sidebands: 3e-4 and 1e-3 of the carrier, with Bessel functions for FM |
| Step of the carrier into a resonator that is 1 % off: envelope over time | Formula of the free oscillation within 2e-3, but for its part that turns against the carrier, 1/(4 Q) of it, which the steps leave out |
| QPSK through `g1 v + g3 v^3` | `g1 a + 3/4 g3 a abs(a)^2` within 1e-6 |
| QPSK without distortion | Error of the symbols 1e-10 %, neighbours at -58 to -67 dB over a whole period of the bits, which is where the pulses end |
| Signal at 1 GHz times a sine at 0.9 GHz, at 0.1 GHz | Half of it within 1e-7 |
| Bipolar power amplifier, 2 Mbit/s of QPSK for 10 us, 16 harmonics against a transient analysis with 200 steps per period | 1.1e-3 at most and 4e-4 in the mean, of the largest value. 0.54 s against 10.6 s. With 50 steps the transient analysis is off by 5e-3 and takes 3.5 s |
| The same with 20 Mbit/s for 1 us, where a symbol has 100 periods | 4e-4 in the mean; 0.7 s against 1.5 s with 200 steps |

## Test circuits

`tests/decks` holds netlists with the `.pss` and `.hb` statements a user would write, and `tests/common` their answers.

```rust,ignore
let case = case("rc_filter");
let tables = case.run(&case.shooting().unwrap()).unwrap();
case.check_table(&tables[1], 1e-3);
```

| Circuit | Methods | Answer | Relative error of the answer |
| --- | --- | --- | --- |
| `rc_filter`, `rlc_filter`, `square_rc` | both | Formula | Rounding |
| `two_tone_filter`, `multiplier` | `.hb`, two tones | Formula | Rounding |
| `rectifier` | both | Settled transient | 1.6e-5 |
| `clipper` | both | Settled transient | 2.2e-6 |
| `mos_amplifier` | both | Settled transient | 7.0e-7 |
| `bipolar_amplifier` | both | Settled transient | 5.8e-7 |
| `diode_mixer` | `.hb`, two tones | Settled transient over the common period | 1.6e-6 |
| `van_der_pol` | both, oscillator | Frequency from a series, amplitudes from a transient | 6.4e-7 |
| `lc_oscillator` | both, oscillator | Settled transient | 4.9e-6 |
| `ring_oscillator` | both, oscillator | Settled transient | 6.2e-6 |

The errors are the change from 2000 to 4000 steps per period, relative to the largest amplitude (or to the frequency, if that
changes more). `check_table` compares relative to the largest amplitude too, since small harmonics carry the error of large ones.

A transient of ngspice 47 with 2000 steps per period agrees with the driven circuits within 1.4e-5 and with `van_der_pol`
within 3.6e-6. The two MOS oscillators differ from it, by 0.27 % and 2.2 % in frequency, because ngspice has Meyer's gate
charge only. With that charge, transients of Ohmic and ngspice agree within 1.2e-6.

`tests/references.rs` confirms the answers with shorter transients. Print the stored values again with

```text
cargo test --release -p ohmic-rf --test references -- --ignored --nocapture
```

## Not done

- Shooting with GMRES, for circuits with thousands of charges.
- Harmonic balance: circuits with sharp edges in many places. GMRES then needs a preconditioner that knows how the matrix changes
  over time. A chain of 400 inverters and a bipolar astable multivibrator with 60 harmonics do not converge, and an ideal switch
  gives an estimated error above 1.
- Whether a steady state found by harmonic balance is stable. Shooting tells.
- Cancelling during a direct factorisation of harmonic balance; it is noticed after it.
- Two tones in oscillators, more than two tones, and shooting for two tones.
- Small signals around an oscillation, whose phase they move without a limit, and S-parameters between harmonics.
- The losses of a tuner from a file, and values between two of its positions.
- Noise of oscillators far from the harmonic, where that of the amplitude counts. The equations for driven circuits have
  it, but next to the harmonic they are singular.
- Digital parts.
- `.env` for oscillators, whose frequency would change with time, and with transmission lines, whose delay needs the past of the envelopes. Noise around such a state.
- Which of several oscillations a circuit with transmission lines takes. A transient analysis with the past of the lines would tell.

## Failures

Solvers fail with a `PeriodicFailure` of `ohmic-base`: a case for each reason, with its data and a text that any program can show. They do not know
who asked. `run` knows the statement of the netlist, and `netlist.rs` adds what its author can change there, with the names of statements and settings.
`tests/failures.rs` compares both. A singular matrix, a time step that is too small and no convergence keep their own cases of `SimError`.
