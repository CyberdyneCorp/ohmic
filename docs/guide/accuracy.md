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
| `moscharge` | `meyer` | Gate charge of level 1 MOS transistors: `meyer` as in ngspice, or `conserving` |
| `wnflag` | 0 | With 1, the [bin](netlist.md#models-in-bins) of a BSIM4 transistor follows from `w/nf` |
| `temp`, `tnom` | 27 °C | Circuit temperature, and the temperature at which model parameters hold |

The defaults are those of ngspice, which has no `moscharge`. Other ngspice options have no effect and give a warning.

## What to expect

- Linear circuits at a fixed time or frequency are exact to about 12 digits.
- An operating point is much closer than `reltol` in practice, because the last step of Newton's method
  is far more accurate than the one before.
- In a transient analysis the time step dominates. Measurements join the computed points with
  straight lines, so a coarse waveform gives coarse measurements. Set `max_step` to a hundredth of
  the fastest time constant to get about 0.1 %. In `examples/rc_step.cir` the error is below 0.01 %.
- The error of a time step is judged for every stored charge by itself: each capacitor and each charge
  inside a transistor. Points and errors are then much the same as in ngspice.
- The period of an oscillator depends on the time step more than on `reltol`. Half the `max_step` gives about a
  quarter of the error. See [the measurements](../performance.md#the-period-of-oscillators).
- `gmin` leaks: 1 V across a junction adds 1 pA.

## Very tight tolerances

Numbers have about 16 digits. Over a time step of a femtosecond, the last digit of a charge can be a larger
current than `abstol` allows. Ohmic accepts such a step when the equations hold to within rounding errors, because
no other solution fits them better. Tolerances such as `reltol=1e-7` therefore cost time, but do not stop an analysis.

## Charge on floating MOS gates

ngspice adds up Meyer's gate capacitances over time. That charge depends on the path of the
voltages, so a node without a DC path, as in switched-capacitor circuits, charge pumps and memory
cells, slowly drifts. Ohmic does the same by default, to give the same results.
`.options moscharge=conserving` computes the charge from the present voltages instead, which removes
this drift. Switching times then differ from ngspice: by 4 % to 6 % in a ring oscillator that is loaded
mostly by its own gates.

**To check a result, halve `max_step` or set `reltol=1e-4`, and compare.**

## When there is no solution

If Newton's method fails, Ohmic tries gmin stepping, then source stepping, then lets the circuit
settle in a pseudo-transient. If all of them fail, the message names the node furthest from a
solution. In a circuit with [transistors that heat themselves](netlist.md#power-mosfets), it first does all this with
their junctions held at a fixed temperature, and then releases them step by step.

Try these, in this order:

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
