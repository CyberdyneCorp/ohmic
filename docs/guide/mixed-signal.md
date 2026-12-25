# Digital parts and code models

`A` elements bring digital gates, bridges between digital and analog nodes, and a few analog blocks. Names,
ports and parameters are those of XSPICE in ngspice.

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

A `%` applies up to the end of its port. Without one, digital ports use digital nodes and analog ports use
voltages.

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

| Model | Ports | Output |
| --- | --- | --- |
| `gain` | in, out | `gain * (in + in_offset) + out_offset` |
| `summer` | [in], out | `out_gain * sum(in_gain * (in + in_offset)) + out_offset`, with lists such as `in_gain=[1 -1]` |
| `limit` | in, out | `gain * (in + in_offset)` between `out_lower_limit` and `out_upper_limit`, rounded within `limit_range` of each limit |
| `s_xfer` | in, out | `gain * (in + in_offset)` times the ratio of two polynomials in `s` |

`s_xfer` takes `num_coeff=[...]` and `den_coeff=[...]`, highest power first. `s` is divided by
`denormalized_freq`, in radians per second. At the operating point, and at the start of a transient, its
integrators have the values in `int_ic`, or zero. A low-pass filter therefore starts at zero whatever its
input is.

## Timing

Analog time steps end where the output of a `dac_bridge` starts or stops to move. The time at which an input
passes a threshold is found inside the step, so it does not depend on the step size beyond the accuracy of the
waveform itself. Digital events that reach no bridge cost no analog steps.

The operating point solves both sides in turn until neither changes the other. In a loop that oscillates through
bridges they may never agree, even where a balance between the two levels exists. The analysis then stops with a
message; start it with `uic`, as `examples/mixed_oscillator.cir` does. A loop of digital parts alone that finds no
state of rest becomes unknown instead. It stays unknown in a transient analysis, as a ring of inverters does, until a
gate, `set` or `reset` gives it a known level.
