# Analyses and measurements

A netlist may ask for several analyses. They run in the order written.

| Statement | What it computes |
| --- | --- |
| `.op` | The operating point |
| `.dc V1 start stop step [V2 start stop step]` | Operating points over the value of a source, a resistor or `temp`. The first sweep varies fastest |
| `.tran step stop [start [max_step]] [uic]` | Waveforms over time |
| `.ac dec\|oct\|lin points start stop` | Small-signal response over frequency |
| `.noise v(out[,ref]) V1 dec\|oct\|lin points start stop` | Noise density at the output, and referred to source `V1` |

- `points` counts per decade or octave, or in total for `lin`.
- In `.tran`, the simulator chooses its own time steps, never longer than `max_step`. The default is the
  smaller of `step` and a fiftieth of the time shown. `start` only leaves out earlier results. `uic` starts from the `ic=`
  values without finding an operating point; the first row is then the first step after time zero.
- `.ac` and `.noise` linearise the circuit at its operating point. Sources take part with their `ac` value.
- In a nested `.dc`, the value of the second source is a column of its own, such as `sweep(v2)`.
- The noise columns are `onoise_spectrum` and `inoise_spectrum`, in volts (or amperes, at the input of a
  current source) per root hertz. A second table with one row has the totals over the sweep,
  `onoise_total` and `inoise_total`, unless there is only one frequency.

## Choosing what to keep

`.save v(out) i(V1)` keeps only these columns, in every analysis. `.print tran v(out)` and `.plot` do the
same for the analysis they name. When nothing in the lists fits an analysis, all of its columns are kept.

A name is `v(node)`, `v(a,b)` for a difference, `i(source)`, or a part of a complex value: `vm` magnitude,
`vdb` decibels, `vp` phase in radians, `vr` real and `vi` imaginary part, and the same with `i`. The
noise results go by their own names, as in `.print noise onoise_spectrum`.

## Sweeping a value

`.step` repeats all analyses for several values of a parameter, an element or the temperature:

```spice deck
Divider with a stepped load
.param load=1k
V1 in  0   10
R1 in  out 1k
R2 out 0   {load}
.op
.step param load 1k 5k 1k
.end
```

| Form | Values |
| --- | --- |
| `.step param r 1k 5k 1k` | From, to and increment |
| `.step dec param r 1 1k 10` | From, to and points per decade; `oct` for octaves |
| `.step param r list 1k 2k 5k` | A list |

In place of `param r`, name what to change:

| Target | What changes |
| --- | --- |
| `V1`, `I1` | The DC value of a source. A waveform such as `sin(...)` does not follow, which gives a warning |
| `R1`, `C1`, `L1` | The value of a resistor, capacitor or inductor. One in a subcircuit is `x1.r1` |
| `temp` | The temperature in degrees Celsius. In results and options its name is `temper` |

For a model parameter or a coupled inductor, write the value as `{x}` and step the parameter `x`.

With several `.step` statements, every combination runs and the first varies fastest. Points run in
parallel. Corners and random variations are options of [`ohmic sweep`](command-line.md#sweeps).

## Harmonics

`.four 1k v(out) i(V1)` takes the last period of 1 kHz from the waveforms of `.tran`. It gives the mean value,
the first nine harmonics with their phase in degrees, and the total harmonic distortion in percent. The
waveform is read at 200 evenly spaced times, so let `max_step` be a two-hundredth of the period or less.

```spice deck
Harmonics of a soft limiter
V1 in  0   sin(0 1 1k)
B1 out 0   v={tanh(v(in))}
R1 out 0   1k
.tran 5u 3m 0 5u
.four 1k v(out)
.end
```

The run must last a whole period or longer. Each variable has its own table in the text report and an entry in
`fourier` with `--json`; in a sweep the text report lists the distortion as `thd(v(out))`.

## Measurements

`.meas` takes numbers from the results. The analysis and a name come first:

| Statement | Result |
| --- | --- |
| `.meas tran d trig v(in) val=0.5 rise=1 targ v(out) val=0.5 fall=1` | Time between two events |
| `.meas tran t when v(out)=0.5 [rise=2]` | When something happens |
| `.meas tran x find v(out) at=1m` | A value at a point, or `when v(in)=0.5` |
| `.meas tran s deriv v(out) at=1m` | A slope |
| `.meas ac g max vdb(out) [from= to=]` | `max min pp avg rms integ max_at min_at` over a range |
| `.meas tran p param='x*2'` | An expression of earlier measurements and parameters |
| `.meas noise n param='onoise_total'` | A noise total |

`rise`, `fall` and `cross` take a number or `last`. Averages weigh each interval by its length. An event that never
happens gives a warning and no value.

```spice deck
Rise time of an RC circuit
V1 in  0   pulse(0 1 0 1n 1n 1 2)
R1 in  out 1k
C1 out 0   1n
.tran 10n 10u 0 10n
.meas tran rise trig v(out) val=0.1 rise=1 targ v(out) val=0.9 rise=1
.end
```
