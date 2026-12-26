# Digital parts and code models

`A` elements bring digital gates, bridges between digital and analog nodes, and analog blocks. Names,
ports and parameters are those of XSPICE in ngspice. The [reference](https://cyberdynecorp.github.io/ohmic/docs/reference/code-models/) lists
all parameters with their defaults. The digital devices `U` of PSpice have [a page of their own](pspice-digital.md).

```spice deck
An RC delay between two gates
V1 in 0 pulse(0 3 10n 1n 1n 40n)
A1 [in]    [a]   receiver
A2 a       na    inverter
A3 [na]    [out] driver
R1 out slow 1k
C1 slow 0 10p
A4 [slow]  [b]   receiver
A5 [a ~b]  pulse gate
.model receiver adc_bridge(in_low=1 in_high=2)
.model inverter d_inverter(rise_delay=0.5n fall_delay=0.3n)
.model driver   dac_bridge(out_low=0 out_high=3 t_rise=0.5n t_fall=0.5n)
.model gate     d_and
.tran 0.1n 100n
.end
```

## Ports

`Aname ports model` lists the ports in the order of the tables below. All parameters belong into the
`.model` statement.

| Written | Meaning |
| --- | --- |
| `a` | One node |
| `[a b c]` | A list, for ports that take several nodes |
| `~a` | A digital node, inverted |
| `null` | A port left open, where the table allows it |
| `%v a`, `%vd(a b)` | The voltage of a node, or between two |
| `%i a`, `%id(a b)` | A current from the node through the device to ground, or to the second node |
| `%vnam v1` | An input that reads the current of a voltage source |
| `%g a`, `%gd(a b)` | A port that reads the voltage to ground, or between two nodes, and sets the current there |
| `%h a`, `%hd(a b)` | A port that reads the current and sets the voltage |

A `%` applies up to the end of its port. Without one, digital ports use digital nodes and analog ports use
voltages; where the tables name another type, that one is the default.

A subcircuit with a multiplier, as in `X1 a cell m=2`, cannot contain a port of the types `%i`, `%id`, `%g`, `%gd`,
`%h` or `%hd`. This is an error, since the current would have to be multiplied. It leaves out `aswitch`, `pswitch`,
`ilimit`, `zener`, `lcouple`, `core`, `capacitoric` and `inductoric`, which always have such a port. Write several `X`
elements instead.

A node is digital or analog, never both. To connect the two sides use an `adc_bridge` or `dac_bridge`.
Expressions cannot read digital nodes.

## Digital nodes

A node is 0, 1 or unknown, and driven with one of four strengths: strong, resistive, high impedance or
undetermined. When several outputs share a node the stronger one wins. If equally strong ones disagree the node
is unknown.

In results a digital node is `v(name)` with the value 0, 1, or 0.5 when it is unknown. Where it changes there
are two rows with the same time. `.meas` works with `val=0.5` or, to skip unknown levels, with `val=0.75`.

## Digital models

| Model | Ports | Parameters beside the delays |
| --- | --- | --- |
| `d_buffer`, `d_inverter` | in, out | `inertial_delay` |
| `d_and`, `d_nand`, `d_or`, `d_nor`, `d_xor`, `d_xnor` | [in], out | `inertial_delay` |
| `d_tristate` | in, enable, out | `inertial_delay` |
| `d_dff` | data, clk, set, reset, out, inverted out | `ic`: 0, 1, or 2 for unknown |
| `d_dlatch` | data, enable, set, reset, out, inverted out | `ic` |
| `d_source` | [out] | `input_file`: name of a table |

The set, reset and output ports of `d_dff` and `d_dlatch` can be `null`.

All delays are 1 ns unless given, and at least 1 ps. Gates have `rise_delay` and `fall_delay`, a tristate buffer
has `delay`. Flip-flops and latches add these to `clk_delay`, `data_delay`, `enable_delay`, `set_delay` or
`reset_delay`, depending on what caused the change. With `inertial_delay=true` a pulse shorter than the delay
disappears, and one exactly as long as the delay passes; otherwise all pulses pass.

A `d_source` file has one line per time, with a state for each output. The path is relative to the netlist.

```text
* time  clock  data
0       0s     1s
10n     1s     1s
20n     0s     Uz
```

The letters are `s`, `r`, `z` and `u` for the four strengths.

## Bridges

| Model | Ports | Parameters |
| --- | --- | --- |
| `adc_bridge` | [in], [out] | `in_low` 0.1, `in_high` 0.9, `rise_delay`, `fall_delay` 1n |
| `dac_bridge` | [in], [out] | `out_low` 0, `out_high` 1, `out_undef`, `t_rise`, `t_fall` 1n |

- An `adc_bridge` gives 0 at or below `in_low`, 1 at or above `in_high`, and unknown in between. With `in_low`
  above `in_high` it has hysteresis: 1 from `in_low` up, 0 from `in_high` down, and no change in between.
- A `dac_bridge` moves in a straight line, at the slope that takes it from one end to the other within `t_rise` or
  `t_fall`. With several inputs and one output it converts a number whose first input counts most.

## Analog models

Inputs take `%v`, `%vd`, `%i`, `%id` or `%vnam`, and outputs `%v`, `%vd`, `%i` or `%id`, unless a type is named.
All models work in every analysis. For small signals each has the slope that it has at the operating point.

### Arithmetic

| Model | Ports | Output |
| --- | --- | --- |
| `gain` | in, out | `gain * (in + in_offset) + out_offset` |
| `summer` | [in], out | `out_gain * sum(in_gain * (in + in_offset)) + out_offset`, with lists such as `in_gain=[1 -1]` |
| `mult` | [in], out | The same with a product instead of the sum |
| `divide` | num, den, out | `out_gain * num_gain * (num + num_offset) / (den_gain * (den + den_offset)) + out_offset`. The divisor keeps a distance of `den_lower_limit` from zero, rounded within `den_domain` |
| `limit` | in, out | `gain * (in + in_offset)` between `out_lower_limit` and `out_upper_limit`, rounded within `limit_range` of each limit |
| `climit` | in, cntl_upper, cntl_lower, out | The same between `cntl_lower + lower_delta` and `cntl_upper - upper_delta` |
| `pwl` | in, out | Straight lines through the points `x_array` and `y_array`, with corners rounded within `input_domain`. Beyond the ends the last line goes on, or stays level with `limit=true` |
| `multi_input_pwl` | [in] `%vd`, out `%vd` | A table `x`, `y` for the smallest input with `model="and"`, or the largest with `"or"`. `"nand"` and `"nor"` read the values of `y` from the last to the first |

With `fraction=true` a range is a share: of the distance between the limits, of `den_lower_limit`, or of the shorter
line at a corner. This is the default for `pwl`, `hyst` and `core`.

`gain` can make noise. `noise_voltage` is added to a voltage output and `noise_current` flows into the input, both
per square root of a hertz. Their power grows by `1 + (noise_corner / f)^noise_exponent` towards low frequencies.

### Memory and time

| Model | Ports | Output |
| --- | --- | --- |
| `hyst` | in, out | From `out_lower_limit` to `out_upper_limit` while the input goes from `in_low` to `in_high`, both shifted up by `hyst` for a rising input and down for a falling one |
| `slew` | in, out | The input, but no faster than `rise_slope` and `fall_slope` per second |
| `int` | in, out | The integral of `gain * (in + in_offset)` from `out_ic`, between the limits of `limit` if they are given |
| `d_dt` | in, out | `gain` times the rate of change, plus `out_offset`, between such limits |
| `s_xfer` | in, out | `gain * (in + in_offset)` times the ratio of two polynomials in `s` |
| `delay` | in, out, cntrl | The input `delay` seconds ago |

- `s_xfer` takes `num_coeff=[...]` and `den_coeff=[...]`, highest power first. `s` is divided by
  `denormalized_freq`, in radians per second.
- At the operating point, and at the start of a transient, the integrators of `s_xfer` have the values in `int_ic`,
  or zero, and that of `int` has `out_ic`. A low-pass filter therefore starts at zero whatever its input is.
- An `int` stops once it has passed its limit by `limit_range`, whatever the time step. When the input changes its sign
  the output leaves the limit as soon as the integral has made up for that.
- A `delay` with `has_delay_cnt=true` goes from `delmin` to `delmax` while `cntrl` goes from 0 to 1. Without `delmax`
  it takes the stop time of `.tran`, or of the `tran` that a [script](scripts.md) runs; `.op` and `.dc` need neither.
  Without `has_delay_cnt` the port `cntrl` can be left out. `.pz` rejects a `delay`.
- `d_dt` can ring from step to step after a sharp bend of its input, as the current of a capacitor does.
  `.options method=gear` stops that.

### Oscillators and pulses

| Model | Ports | Output |
| --- | --- | --- |
| `sine`, `triangle`, `square` | cntl_in, out | A wave from `out_low` to `out_high` |
| `oneshot` | clk, cntl_in, clear, out | A pulse from `out_low` to `out_high` after the clock passes `clk_trig` |

The frequency follows the input through a table, `cntl_array` and `freq_array`. `triangle` rises during `duty_cycle`
of each period and then falls. `square` is low first and then high for that share, with `rise_time` and `fall_time`.
At rest the phase is zero, and small signals do not pass.

The width of the pulse follows `cntl_in` through `cntl_array` and `pw_array`. It counts from the end of the rise
to the start of `fall_delay`; `rise_delay`, `rise_time` and `fall_time` complete the shape. `pos_edge_trig=false`
waits for a falling clock. With `retrig=true` a clock edge during the pulse starts the width again. A `clear` above
`clk_trig` ends the pulse. `cntl_in`, which is 0 then, and `clear` can be `null`.

### Switches, supplies and magnetics

| Model | Ports | Meaning |
| --- | --- | --- |
| `aswitch` | cntl_in, out `%gd` | A resistor from `r_off` at `cntl_off` to `r_on` at `cntl_on`. The resistance changes by equal factors, or in a straight line with `log=false`. It goes on beyond both ends unless `limit=true` |
| `pswitch` | cntl_in `%gd` or `%g`, out `%gd` | The same on a smooth curve that ends at both ends, with an input resistance `r_cntl_in` |
| `ilimit` | in, pos_pwr, neg_pwr, out `%g` or `%gd` | An amplifier. Its output stays between the two supplies, has the resistance `r_out_source` or `r_out_sink`, gives at most `i_limit_source` or takes `i_limit_sink`, and draws this current from the supply. The supplies can be `null` |
| `zener` | z `%gd` | A diode with the breakdown voltage `v_breakdown` |
| `lcouple` | l `%hd` or `%h`, mmf_out `%hd` | A winding with `num_turns`. The voltage at `mmf_out` is the magnetomotive force, and the current there the flux |
| `core` | mc `%gd` or `%g` | A piece of iron between two such nodes: a table `h_array`, `b_array` with `area` and `length`, or with `mode=2` the curve of `hyst` |
| `capacitoric`, `inductoric` | cap `%hd`, ind `%gd` | `c` or `l`, which holds `ic` at the operating point |
| `cmeter`, `lmeter` | in, out | The sum of all capacitors at a node, or the inductance of all inductors there in parallel, times `gain` |

`cmeter` and `lmeter` count capacitors and inductors, also behind voltage sources of 0 V, before the analysis starts.
They see what the simulation uses: the value with its model, `scale`, `m` and the temperature. They do not follow a
later change by a sweep of the element or by `alter`.

```spice deck
A transformer whose core saturates
V1 in 0 sin(0 5 1k)
R1 in p 10
A1 (p 0) (m1 0)     primary
A2 (out 0) (m1 m2)  secondary
A3 (m2 0)           iron
R2 out 0 100
.model primary   lcouple(num_turns=100)
.model secondary lcouple(num_turns=50)
.model iron core(h_array=[-1000 -500 -300 0 300 500 1000]
+                b_array=[-1.7 -1.6 -1.3 0 1.3 1.6 1.7] area=1e-4 length=0.1)
.tran 2u 3m
.end
```

## Timing

Analog time steps end where the output of a `dac_bridge`, `square`, `triangle` or `oneshot` has a corner, where one comes
out of a `delay`, and where an `int` reaches its limit. The time at which an input
passes a threshold is found inside the step, so it does not depend on the step size beyond the accuracy of the
waveform itself. Digital events that reach no bridge cost no analog steps.

The operating point solves both sides in turn until neither changes the other. In a loop that oscillates through
bridges they may never agree, even where a balance between the two levels exists. The analysis then stops with a
message; start it with `uic`, as `examples/mixed_oscillator.cir` does. A loop of digital parts alone that finds no
state of rest becomes unknown instead. It stays unknown in a transient analysis, as a ring of inverters does, until a
gate, `set` or `reset` gives it a known level.
