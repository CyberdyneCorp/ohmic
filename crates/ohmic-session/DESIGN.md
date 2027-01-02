# Specifications: design

A specification says which measurements of a netlist must stay within which limits, and under which conditions. `ohmic verify file.spec` answers with pass
or fail, the margin, the worst condition and the yield. This note is about how that is built; [the guide](../../docs/guide/specifications.md) is about its use.

## What it builds on

| Part | Comes from |
| --- | --- |
| Statements, comments, continuation lines, places of errors | `split_cards` and `parse_blocks` of `ohmic-syntax`. The file is made of statements with a dot, as a netlist |
| Measurements | `.meas` of the netlist. Those of the specification go to the end of the netlist through `Changes::statements`, as those of a script |
| Conditions | `Variation`, `grid` and `product`. The points of `.step` and `.alter` in the netlist multiply with those of the specification |
| Random values | `agauss`, `gauss`, `aunif`, `unif` and `limit` of the netlist |
| Threads, order, cancelling | `Session::run_points` |

`Variation` gets two new parts, which every sweep can use:

- `sections`: other sections in the `.lib` statements of the netlist, `tt` to `ss`. Only statements outside of libraries count, so that a library that
  uses its own sections stays whole. The text of the netlist is read once for each set of sections, and kept.
- `sample`: the number of a random circuit, and perhaps a seed. It takes the place of `random_run`, and also counts if the netlist has `.options seed`, which
  otherwise fixes the values: a yield from the same circuit over and over would be worthless.

## Meaning

- A **condition** is one combination of a corner, the values of `.condition` and the points of the netlist.
- A **sample** is one chip or board. It has the same random values under every condition, because these depend on the seed, the sample and the place in the text.
  It passes if every limit holds under every condition in which it applies. Shared and independent variation is what the netlist says: a parameter with a random
  function is drawn for each use, and one that is computed from it once for all.
- The **margin** is the distance to the nearest limit, negative outside. No value is worse than any value.
- Nothing without a number passes: an analysis that fails, a measurement that finds nothing. A failed analysis fails every limit under that condition.
- Names, values and sections that do not exist are errors before anything runs. So is a limit that applies nowhere.

## Yield

The interval is that of Clopper and Pearson (Biometrika 26, 1934), whose coverage is never below its confidence. That of Wilson is narrower, but falls below for
yields near 1, which are the usual ones. The bounds are quantiles of the beta distribution, found by bisection on the incomplete beta function (continued
fraction, DLMF 8.17.22).

Stopping early looks at the results several times, and each look is a chance to stop at a lucky moment. The looks are at fixed numbers of samples, each about half
as many again as the one before, so there are at most *K*, known in advance. Each uses the error 1/*K* of the whole. By Bonferroni's inequality all *K* intervals hold together with at least the
confidence asked for, so the one at which the run stops does too. The price is a wider interval. The share of good samples itself is slightly biased by the stop, and the
report says so. Looks do not depend on the number of threads.

For each limit and condition only the count, the mean, the sum of squares (Welford, Technometrics 4, 1962) and the worst sample are kept, so the
memory does not grow with the number of samples.

## Verdict

| | Pass | Missed | Undecided |
| --- | --- | --- | --- |
| Without samples | Every limit holds everywhere | One does not | Interrupted |
| With samples | No sample fails | One fails | Interrupted |
| With samples and a required yield | The interval lies above it | The interval lies below it | The interval contains it |

Undecided is not a pass, and has the exit code of a missed limit.

## Left out

Search for the worst point between the given conditions, importance sampling for very high yields, and tolerances `dev` and `lot` of PSpice models, which the
compiler of netlists ignores with a warning.

# Finding values: design

`ohmic optimize` looks for values with which a specification passes ([guide](../../docs/guide/optimization.md)). A simulation gives no derivatives of measurements, may fail, and has noise
in its last digits. So the methods use values alone, and compare them more than they trust them.

| Part | Method |
| --- | --- |
| First places, and those without a model | Latin hypercube: McKay, Beckman and Conover, Technometrics 21, 1979 |
| Whole range | Differential evolution: Storn and Price, J. Global Optimization 11, 1997, with `current-to-pbest` of JADE: Zhang and Sanderson, IEEE Trans. Evolutionary Computation 13, 2009 |
| Comparing two sets | Rules of Deb, Computer Methods in Applied Mechanics and Engineering 186, 2000. Fewer missing results come first, then a smaller sum of misses, then the objective |
| Near the best set | Cubic radial basis functions with a polynomial, a model for each result, in a trust region: ORBIT (Wild, Regis and Shoemaker, SIAM J. Scientific Computing 30, 2008) and CONORBIT (Regis and Wild, Optimization Methods and Software 32, 2017) |

These are implementations from the papers, and simpler in places: differential evolution also finds the best place on a model, and the trust region shrinks without a test of how good the model was.

- **Values.** Each variable is a place from 0 to 1. A place becomes a value before the simulation: the nearest of a series, or a number of six digits that a netlist can hold, with more digits if the range is narrow. Models see the place of that
  value. So rounding is a part of the search, and the printed result is a set that was simulated.
- **Series.** A step of one value often breaks a limit that the others could repair. So each step is also tried with the others where a model expects them. If all variables have series and the
  combinations fit into the number of sets, all are tried.
- **Conditions.** Every limit under every condition is a result of its own, with its own model. The objective is the worst one.
- **Threads.** Sets are made in groups whose size depends on the number of variables only, and random numbers are drawn between the groups. So a seed gives the same answer for any number of threads.
- **Left out.** The yield as a goal, several objectives, and the continuation of an interrupted search.

# Parts that matter, and faults: design

[`ohmic rank` and `ohmic faults`](../../docs/guide/what-if.md) simulate a list of points, as `ohmic verify` does, each with one change of the elaborated netlist.

- **Changes of parts** belong to the elaboration (`ohmic_circuit::parts`), not to the text. The value of an element changes after its expression, and a fault adds resistors whose names end in `(open)`, `(leak)` or `(short)`. So nothing else of the netlist
  can change, and parts in subcircuits need no flattened copy.
- **Ends of tolerances.** A random function gives its middle in the netlist and its end if it is the one that moves. Every place where one is called is a source of its own.
- **Two-sided differences** with the whole tolerance instead of a derivative: a small step drowns in the tolerances of the solver, and the whole one shows whether the circuit is linear. One more simulation with a tenth of `reltol` tells how large the error of the solver is, and smaller
  changes count as lost. The spread of one part is that of the parabola through the three results, for which a source knows its kurtosis.
- **Floating pins.** An open pin whose voltage decides something has no answer. The engine puts 1 A into the cut pin and looks how much of it returns over the open resistance: with nearly all of it the pin has no other
  way. Each open pin also has a second simulation with leakage to ground, and limits that hold with only one of them are not known.
- **Left out**: two faults at once, and shorts between parts that are not connected, as their number grows with the square. Failure rates need data that a netlist does not have.
