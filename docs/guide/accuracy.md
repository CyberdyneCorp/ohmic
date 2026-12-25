# Accuracy and tolerances

A simulation stops improving a solution when it is within tolerance. `.options` sets the limits:

| Option | Default | Meaning |
| --- | --- | --- |
| `reltol` | 1e-3 | Relative tolerance of voltages and currents |
| `vntol` | 1 uV | Absolute tolerance of voltages |
| `abstol` | 1 pA | Absolute tolerance of currents |
| `chgtol` | 1e-14 C | Absolute tolerance of charges |
| `trtol` | 7 | How far the estimated error of a time step may exceed the tolerance. Smaller is more accurate and slower |
| `gmin` | 1e-12 S | Conductance across every junction |
| `itl1`, `itl2`, `itl4` | 100 | Iterations for an operating point, a DC sweep point and a time step |
| `method` | `trap` | Integration: `trap` or `gear` |
| `maxord` | 2 | Highest order of integration, up to 6 with `gear` |
| `temp`, `tnom` | 27 °C | Circuit temperature, and the temperature at which model parameters hold |

The defaults are those of ngspice. Other ngspice options have no effect and give a warning.

## What to expect

- Linear circuits at a fixed time or frequency are exact to about 12 digits.
- An operating point is much closer than `reltol` in practice, because the last step of Newton's method
  is far more accurate than the one before.
- In a transient analysis the time step dominates. Measurements join the computed points with
  straight lines, so a coarse waveform gives coarse measurements. Set `max_step` to a hundredth of
  the fastest time constant to get about 0.1 %. In `examples/rc_step.cir` the error is below 0.01 %.
- `gmin` leaks: 1 V across a junction adds 1 pA.

**To check a result, halve `max_step` or set `reltol=1e-4`, and compare.**

## When there is no solution

If Newton's method fails, Ohmic tries gmin stepping, then source stepping, then lets the circuit
settle in a pseudo-transient. If all of them fail, the message names the node furthest from a
solution. Try these, in this order:

1. Look for a mistake near that node: a missing path to ground, a wrong unit such as `1M` for one megohm.
2. Give a first guess with `.nodeset`.
3. Raise `itl1`.
4. Raise `gmin` to 1e-10, if the circuit tolerates the leakage.

"The circuit has no unique solution" usually means a node without a DC path to ground, a loop of
voltage sources and inductors, or two voltage sources in parallel.

## Repeatability

The same netlist gives the same bits on the same machine, whatever the number of threads. Random
runs use a generator of our own (SplitMix64) that depends only on `--seed`. Between platforms, the last digits may
differ, because functions such as `exp` do.
