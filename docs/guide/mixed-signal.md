# Digital parts and code models

`A` elements bring digital gates, bridges between digital and analog nodes, and analog blocks. Names,
ports and parameters are those of XSPICE in ngspice. The [reference](https://cyberdynecorp.github.io/ohmic/docs/reference/code-models/) lists
all parameters with their defaults. The digital devices `U` of PSpice have [a page of their own](pspice-digital.md),
and so have [modules in Verilog](verilog.md), [in SystemVerilog](systemverilog.md) and [those with analog and digital parts](verilog-ams.md).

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
| `~a` | A digital node, inverted; for a real number, its negative |
| `null` | A port left open, where the table allows it |
| `%v a`, `%vd(a b)` | The voltage of a node, or between two |
| `%i a`, `%id(a b)` | A current from the node through the device to ground, or to the second node |
| `%vnam v1` | An input that reads the current of a voltage source |
| `%g a`, `%gd(a b)` | A port that reads the voltage to ground, or between two nodes, and sets the current there |
| `%h a`, `%hd(a b)` | A port that reads the current and sets the voltage |
| `%real a` | A node with a [real number](#real-numbers); the ports that take one need no `%` |

A `%` applies up to the end of its port. Without one, digital ports use digital nodes and analog ports use
voltages; where the tables name another type, that one is the default.

A subcircuit with a multiplier, as in `X1 a cell m=2`, cannot contain a port of the types `%i`, `%id`, `%g`, `%gd`,
`%h` or `%hd`. This is an error, since the current would have to be multiplied. It leaves out `aswitch`, `pswitch`,
`ilimit`, `ota`, `zener`, `sidiode`, `potentiometer`, `memristor`, `lcouple`, `core`, `capacitoric`, `inductoric`, `bidi_bridge`,
`seegen` and the [lines](#lines-and-microstrip), which always have such a port. Write several `X` elements instead.

A node is digital or analog. To connect the two sides use an `adc_bridge`, a `dac_bridge` or a `bidi_bridge`.
A source such as `B` or `E` that reads a digital node gets its voltage through a bridge like those below, and the node
then has a voltage. Other expressions cannot read digital nodes.

Where digital ports of `A` elements stand at an analog node, Ohmic adds one bridge, as ngspice does:

| The digital ports | Bridge | Digital side |
| --- | --- | --- |
| Only read the node | `adc_bridge` with `in_low` and `in_high` of `vcc/2` | `a$atod` |
| Only drive it | `dac_bridge` with `out_low=0` and `out_high=vcc` | `a$dtoa` |
| Both | `bidi_bridge` with the levels of both | `a$bidi` |

`vcc` is the parameter that the first of these elements sees, in its subcircuit or a caller of it. Without one it is
3.3 V, with a warning. Ground is a 0 at a digital input. A port
for [real numbers](#real-numbers) and the pins of `U` elements get no such bridge.

A script chooses other bridges with `pre_set`, which counts before the netlist is read, wherever it stands and also where the script does not run:

```spice
.control
pre_set auto_bridge_d_out = ( ".model ttl dac_bridge(out_low = 0.4 out_high = %g)"
+                             "abridge%d [ %s ] [ %s ] ttl" )
pre_set auto_bridge_d_in = ( ".include input.sub" "xbridge%d %s %s input vcc=%g" 1 )
.endc
```

| Variable | Meaning |
| --- | --- |
| `auto_bridge_d_in`, `_d_out`, `_d_inout` | A model, or a file with a subcircuit, and the element. `%d` is a number, `%s` the node and `%g` the voltage of a 1 |
| `auto_bridge_ttl_d_in` and so on | The same for gates of the family `ttl`: with `family="ttl"` in their `.model`, or in a parameter `family` that their subcircuit sees |
| `auto_bridge_parm_d` | The name of the parameter in place of `vcc` |
| `auto_bridge` | 0: no bridges, so that such a node is an error |
| `digital_delay_type` | How gates treat pulses shorter than their delay: 1 swallows them unless `inertial_delay=false`, 2 passes all on, 3 swallows all |

A family without a variable takes the subcircuit `bridge_ttl_d_in` from the file `bridge_ttl_d_in.subcir` beside the netlist, if there is one, and
`_d_out` and `_d_inout` likewise. Its ports are the input and the output, and its parameter `vcc` is the voltage of a 1.

Files that a model names are searched beside the netlist, like included ones. Most models keep a copy of their own, so what
they read of the same files beyond the first time may be 1 GiB in all, and 32 MiB in a web page or on a server.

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
| `d_tff` | t, clk, set, reset, out, inverted out | `ic`. With 1 at `t` the clock inverts it |
| `d_jkff`, `d_srff` | j, k or s, r, then clk, set, reset, out, inverted out | `ic` |
| `d_dlatch` | data, enable, set, reset, out, inverted out | `ic` |
| `d_srlatch` | s, r, enable, set, reset, out, inverted out | `ic` |
| `d_open_c`, `d_open_e` | in, out | Drives only 0, or only 1, and otherwise lets go. `inertial_delay` |
| `d_pullup`, `d_pulldown` | out | A resistive 1 or 0, which any strong output overrides |
| `d_fdiv` | in, out | `div_factor` 2 clocks for one period, `high_cycles` 1 of them high, `i_count` 0 edges at the start |
| `d_lut` | [in], out | `table_values`: a letter for each combination, as in `"0110"` |
| `d_genlut` | [in], [out] | The same for several outputs, one after the other |
| `d_state` | [in], clk, reset, [out] | `state_file`, `reset_state` 0 |
| `d_ram` | [data in], [data out], [address], write enable, [select] | `select_value` 1, `ic` 2 |
| `d_source` | [out] | `input_file`: name of a table, or of a value change dump with `signals` |
| `d_osc` | cntl_in, out | A clock that a voltage tunes, with `duty_cycle` and `init_phase` in degrees |
| `d_pwm` | cntl_in, out | A clock of a fixed `frequency` whose duty cycle a voltage sets |

Set, reset and the outputs of flip-flops and latches can be `null`, as can the inputs and the reset of `d_state`.

All delays are 1 ns unless given, and at least 1 ps. Gates have `rise_delay` and `fall_delay`, a tristate buffer
has `delay`, and an open output `open_delay` for letting go. Flip-flops and latches add these to `clk_delay`,
`data_delay`, `sr_delay`, `enable_delay`, `set_delay` or `reset_delay`, depending on what caused the change. With `inertial_delay=true` a pulse shorter than the delay
disappears, and one exactly as long as the delay passes; otherwise all pulses pass.

A `d_source` file has one line per time, with a state for each output. The path is relative to the netlist.

```text
* time  clock  data
0       0s     1s
10n     1s     1s
20n     0s     Uz
```

The letters are `s`, `r`, `z` and `u` for the four strengths.

With `signals` the file is a value change dump (VCD), as other simulators and Ohmic [write](command-line.md#value-change-dumps) it. The names
stand one after the other, with their scopes. A vector takes one output for each bit, the highest first, and `[3:0]` or `[2]` behind
its name chooses among them:

```spice
A1 [clk d3 d2 d1 d0] stimulus
.model stimulus d_source(input_file="bench.vcd" signals="bench.clk bench.data[3:0]")
```

`x` is a strong unknown level, and `z` drives nothing. Every change comes at the time that the file gives.
Before the first one the outputs are unknown. Real numbers cannot be played.

### Tables, state machines and memories

- In `d_lut` and `d_genlut` the first input counts least: the letters stand for `00`, `10`, `01`, `11` of two inputs.
  `X` is an unknown level and, in `d_genlut`, `Z` an output that does not drive. An input that is not known makes the
  output unknown. A table has up to 20 inputs. `d_genlut` takes lists for `rise_delay`, `fall_delay` and `input_delay`,
  one value for each output or input; the last one also holds for those that are missing.
- A `state_file` starts each state with its number, the states of all outputs, and the first way out: the inputs and,
  after a word such as `->`, the next state. Lines with further ways out have only the inputs and the next state. `x`
  fits any level. When no way fits, the state stays.

  ```text
  * state  outputs  input    next
  0        0s 0s    0     -> 0
                    1     -> 1
  1        1s 0s    x     -> 0
  ```

- A `d_ram` works while the number on its select lines, the first one counting least, is `select_value`; otherwise its
  outputs let go. It writes while the write enable is 1 and shows what it holds after `read_delay`, 100 ns. An address
  that is not known gives unknown data. `ic` is the content at the start: 0, 1, or 2 for unknown. A memory has up to
  2^24 bits, and all of a netlist together 2^26.

### Digital clocks

`d_osc` follows its input through `cntl_array` and `freq_array`, as the [analog oscillators](#oscillators-and-pulses) do,
and `d_pwm` through `cntl_array` and `dc_array`. In each period the output is 0 first and then 1 for the duty cycle.

```spice deck
Pulse width modulation and a clock divider
V1 in 0 sin(0.5 0.3 5k)
A1 in     pwm    modulator
A2 [pwm]  [out]  driver
R1 out filtered 2k
C1 filtered 0 10n
V2 tune 0 0.5
A3 tune   clock  oscillator
A4 clock  third  divider
.model modulator  d_pwm(frequency=1meg cntl_array=[0 1] dc_array=[0 1])
.model driver     dac_bridge(out_low=0 out_high=3)
.model oscillator d_osc(cntl_array=[0 1] freq_array=[1meg 3meg])
.model divider    d_fdiv(div_factor=3)
.tran 20n 400u
.meas tran mean avg v(filtered) from=200u to=400u
.meas tran period trig v(third) val=0.5 rise=2 targ v(third) val=0.5 rise=3
.end
```

## Bridges

| Model | Ports | Parameters |
| --- | --- | --- |
| `adc_bridge` | [in], [out] | `in_low` 0.1, `in_high` 0.9, `rise_delay`, `fall_delay` 1n |
| `dac_bridge` | [in], [out] | `out_low` 0, `out_high` 1, `out_undef`, `t_rise`, `t_fall` 1n |
| `bidi_bridge` | [a] `%g` or `%gd`, [d], [dir] | Those of the [bridge in both directions](#a-bridge-in-both-directions) |

- An `adc_bridge` gives 0 at or below `in_low`, 1 at or above `in_high`, and unknown in between. With `in_low`
  above `in_high` it has hysteresis: 1 from `in_low` up, 0 from `in_high` down, and no change in between.
- Its unknown level has a direction: a slow edge that comes from 0 is on the way to 1. So a flip-flop takes such an edge of its
  clock once. Until the clock reaches 1, an output that is about to change is unknown.
- An `adc_bridge` with one input and several outputs, up to 32, gives a number. It divides the range from `in_low` to
  `in_high` into equal parts, and the first output counts most. A fast input passes through every number.
- A `dac_bridge` moves in a straight line, at the slope that takes it from one end to the other within `t_rise` or
  `t_fall`. With several inputs and one output it converts a number whose first input counts most.

### A bridge in both directions

A `bidi_bridge` joins an analog and a digital node that both sides may drive, as a data line of a bus. It has as many
channels as nodes in its lists.

- Towards the digital side it is an `adc_bridge` with `in_low` 0.1, `in_high` 0.9, `rise_delay` and `fall_delay`. `strength` 0
  drives strongly, 1 resistively, and 2 not at all.
- Towards the analog side it pulls to `out_low` 0 or `out_high` 3.3 while *other* outputs drive the digital node, and lets go when
  there is none. A strong
  level pulls through `r_stl` or `r_sth`, 20 ohms, with at most `drive_low` or `drive_high`, 20 mA. A resistive one pulls through `r_low`
  or `r_high`, 10 kΩ, and an unknown one to both sides at once. High impedance lets go. `t_rise` and `t_fall`, 1 ns, are
  the times to turn these currents on and off.
- `dir` takes a digital node for each channel: 0 leads to the analog side only, 1 to the digital side only, unknown to both. Without
  this list, or with `null` in its place, every channel works in both directions. `direction` 0 or 1 sets this for all channels and
  `dir` has no effect then; 2 leaves it to `dir`.
- `input_load` and `smooth` have no effect, with a warning.

Two such bridges at one digital node hold each other: once a level has passed, each hears the other one.

### Real numbers

Between these models a node carries a number instead of a level. It costs no analog time steps, like a level. When
several outputs share such a node, their numbers add up, and `~` at a port changes the sign.

| Model | Ports | Output |
| --- | --- | --- |
| `d_to_real` | in, enable, out | `zero` or `one`, half way between them for an unknown level, and 0 unless `enable` is 1. `enable` can be `null` |
| `real_delay` | in, clk, out | The input at the last rising clock, and 0 before the first one |
| `real_gain` | in, out | `gain * (in + in_offset) + out_offset`, and `ic` at the start |
| `real_to_v` | in, out | A voltage or current, `gain` times the number. It takes `transition_time` for each change |

The first three have a `delay` of 1 ns. A node has a level or a number, never both. In results it is `v(name)` too, and
the commands `eprint`, `edisplay` and `eprvcd` of a [script](scripts.md) and [VCD files](command-line.md#value-change-dumps) show it.

## Analog models

Inputs take `%v`, `%vd`, `%i`, `%id` or `%vnam`, and outputs `%v`, `%vd`, `%i` or `%id`, unless a type is named.
All models work in every analysis, with three exceptions: `xfer` has no `.tran`, [periodic steady
states](analyses.md#periodic-steady-state) refuse those that remember the past, and [strips](#lines-and-microstrip) are simpler over time. For small signals each has the slope that
it has at the operating point.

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
| `spice2poly` | [in] `%vd`, `%id` or `%vnam`, out `%vd` or `%id` | `m` times a polynomial with the coefficients `coef`, in the order of `poly` in SPICE2: for two inputs 1, a, b, a², ab, b², a³ and so on. It needs at least two of them |
| `table2d` | inx, iny, out `%i` | `gain` times a value from a [table](#tables-and-waveforms-in-files), plus `offset` |
| `table3d` | inx, iny, inz, out `%i` | The same with three inputs |

With `fraction=true` a range is a share: of the distance between the limits, of `den_lower_limit`, or of the shorter
line at a corner. This is the default for `pwl`, `hyst` and `core`.

Between the points of `table2d` and `table3d` the output is linear along each axis, and its derivatives are those of just
this function. Beyond the ends of an axis it stays level.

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
| `astate` | in, out | The input `astate_no` time steps ago, from 0 to 3. For small signals it is the input |
| `xfer` | in, out | The input times a response from a table over frequency |

- `s_xfer` takes `num_coeff=[...]` and `den_coeff=[...]`, highest power first. `s` is divided by
  `denormalized_freq`, in radians per second.
- At the operating point, and at the start of a transient, the integrators of `s_xfer` have the values in `int_ic`,
  or zero, and that of `int` has `out_ic`. A low-pass filter therefore starts at zero whatever its input is.
- An `int` stops once it has passed its limit by `limit_range`, whatever the time step. When the input changes its sign
  the output leaves the limit as soon as the integral has made up for that.
- A `delay` with `has_delay_cnt=true` goes from `delmin` to `delmax` while `cntrl` goes from 0 to 1. Without `delmax`
  it takes the stop time of `.tran`, or of the `tran` that a [script](scripts.md) runs; `.op` and `.dc` need neither.
  Without `has_delay_cnt` the port `cntrl` can be left out. `.pz` rejects a `delay`.
- `xfer` takes rows of a frequency and a pair of numbers, from the list `table` or the Touchstone file `file`. A pair is a
  magnitude in decibels and a phase in degrees. `db=false` takes the magnitude itself, `rad=true` radians, and `r_i=true`
  a real and an imaginary part; a file says this itself, with the unit of its frequency. In files with more columns,
  `span` is the length of a row and `offset` the place of the pair in it. Between two rows the real and the imaginary
  part follow straight lines. Below the first row and above the last one they stay. An operating point uses the real part at
  0 Hz. `.tran` and periodic steady states are an error, as such a table does not say what happens in time.
- `d_dt` can ring from step to step after a sharp bend of its input, as the current of a capacitor does.
  `.options method=gear` stops that.

### Tables and waveforms in files

| Model | Ports | Output |
| --- | --- | --- |
| `pwlts` | out | Straight lines through times `x_array` and values `y_array`, rounded like `pwl`. Beyond the ends the last line goes on, or stays level with `limit=true` |
| `filesource` | [out] | A waveform for each output from `file` |

A `filesource` file has a time and a value for each output in a line. `#` and `;` begin a comment, and `*` at the start
of a line. `amploffset` and `amplscale` have a value for each output; 0 and 1 stand for those that are missing, with a warning.

```text
# time  first  second
0       0      1
1u      0.5    1      ; and so on
2u      -0.2   0
```

`timerelative=true` takes the time since the line before. `timescale` and `timeoffset` apply to the time, and the lists
`amplscale` and `amploffset` to each output. The output follows straight lines, or stays until the next time with
`amplstep=true`. Before the first time and after the last one it stays at the first and the last value. A file
has up to 2^21 numbers.

The file of `table2d` has the number of columns, the number of rows, the positions of the columns, those of the rows, and
then the values row by row. Positions rise. Lines that begin with `*` are comments. That of `table3d` has three sizes and three
lists of positions, and then such a table for each position of `inz`. A table has up to 2^22 values. Models that name
the same file share it.

```text
* columns and rows
3 2
* inx, then iny
0 1 2
0 5
* values
0 1 2
0 3 6
```

### Oscillators and pulses

| Model | Ports | Output |
| --- | --- | --- |
| `sine`, `triangle`, `square` | cntl_in, out | A wave from `out_low` to `out_high` |
| `oneshot` | clk, cntl_in, clear, out | A pulse from `out_low` to `out_high` after the clock passes `clk_trig` |
| `seegen` | ctrl, mon `%v`, [out] `%i` or `%id` | The current that a particle leaves in a chip, for each output in turn |

The frequency follows the input through a table, `cntl_array` and `freq_array`. `triangle` rises during `duty_cycle`
of each period and then falls. `square` is low first and then high for that share, with `rise_time` and `fall_time`.
At rest the phase is zero, and small signals do not pass.

The width of the pulse follows `cntl_in` through `cntl_array` and `pw_array`. It counts from the end of the rise
to the start of `fall_delay`; `rise_delay`, `rise_time` and `fall_time` complete the shape. `pos_edge_trig=false`
waits for a falling clock. With `retrig=true` a clock edge during the pulse starts the width again. A `clear` above
`clk_trig` ends the pulse. `cntl_in`, which is 0 then, and `clear` can be `null`.

The current of `seegen` is `I0 (exp(-t / tfall) - exp(-t / trise))`, from the node of an output through the device. `I0` is `inull` or, without it, follows
from the energy that the particle loses, `let` in MeV cm²/mg, along the depth `cdepth` in micrometres and at the `angle` in
radians: `let * cdepth * 1.035e-14 C / cos(angle) / (tfall - trise)`. The manual of ngspice does not have this model, so the description comes from measurements.

- The first output has its pulse at `tdelay`, and each further one `tperiod` later. `perlim=false` starts again after the last
  one. `tperiod` is needed, and at least five times `trise + tfall`.
- With `ctrl` the sequence starts when this input rises past `ctrlthres`, and starts again at the next such edge.
- `scaling=[...]` together with `scdelay=[...]` makes one event of all outputs: each has its share of the current
  and its own delay after `tdelay`. `ctrl`, `tperiod` and `perlim` have no effect then.
- `mon` shows the current of the pulse in volts, and for one event that of the last output. `ctrl` and `mon` can be `null`.

### Switches, supplies and magnetics

| Model | Ports | Meaning |
| --- | --- | --- |
| `aswitch` | cntl_in, out `%gd` | A resistor from `r_off` at `cntl_off` to `r_on` at `cntl_on`. The resistance changes by equal factors, or in a straight line with `log=false`. It goes on beyond both ends unless `limit=true` |
| `pswitch` | cntl_in `%gd` or `%g`, out `%gd` | The same on a smooth curve that ends at both ends, with an input resistance `r_cntl_in` |
| `ilimit` | in, pos_pwr, neg_pwr, out `%g` or `%gd` | An amplifier. Its output stays between the two supplies, has the resistance `r_out_source` or `r_out_sink`, gives at most `i_limit_source` or takes `i_limit_sink`, and draws this current from the supply. The supplies can be `null` |
| `ota` | inp `%gd`, out `%g` or `%gd` | A transconductance `gm` with the resistances `rin` and `rout`. A positive input draws current out of the first node of the output |
| `zener` | z `%gd` | A diode with the breakdown voltage `v_breakdown` |
| `sidiode` | ds `%gd` | A diode of straight lines: the resistance `roff`, `ron` from `vfwd` up, and `rrev` beyond the breakdown at `vrev` |
| `potentiometer` | r0, wiper, r1, all `%g` | The resistance `r`, of which the share `position` lies between r0 and the wiper. With `log=true` that part is `r * 10^(-position * log_multiplier)` |
| `memristor` | memris `%gd` | A resistance between `rmin` and `rmax` that its voltage moves |
| `lcouple` | l `%hd` or `%h`, mmf_out `%hd` | A winding with `num_turns`. The voltage at `mmf_out` is the magnetomotive force, and the current there the flux |
| `core` | mc `%gd` or `%g` | A piece of iron between two such nodes: a table `h_array`, `b_array` with `area` and `length`, or with `mode=2` the curve of `hyst` |
| `capacitoric`, `inductoric` | cap `%hd`, ind `%gd` | `c` or `l`, which holds `ic` at the operating point |
| `cmeter`, `lmeter` | in, out | The sum of all capacitors at a node, or the inductance of all inductors there in parallel, times `gain` |

- An `ota` makes noise: `en` is a voltage at its input, `in_noise` a current through it, and `incm` a current from each of
  its nodes to ground, all per square root of a hertz. The power of each grows by `1 + corner / f` towards low
  frequencies, with the corners `enk`, `ink` and `incmk`. `noise_programmatic=false` turns it off.
- In a `sidiode` the slope changes within `epsilon` above `vfwd` and within `revepsilon` beyond `vrev`. The currents bend
  towards `ilimit` and `revilimit` without a jump in the slope. Without `roff` or `rrev` the resistance is `ron`.
- A `memristor` starts with `rinit`, also for `.dc` and small signals. A positive voltage raises the resistance by `alpha`
  ohms per volt and second up to the threshold `vt` and by `beta` beyond it, a negative one lowers it. The model is that of
  D. Biolek, M. Di Ventra and Y. V. Pershin (Radioengineering 22, 2013).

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

### Lines and microstrip

| Model | Ports | Line |
| --- | --- | --- |
| `tline` | in, out, V1sens, V2sens | The impedance `z` 50 and the length `l` 1 in metres, with waves as fast as light and `a` dB per metre |
| `cpline` | p1 to p4, p1s to p4s | Two coupled lines with `ze`, `zo` for the even and the odd wave, their permittivities `ere`, `ero` and their losses `ae`, `ao` in dB per metre |
| `mlin` | in, out, V1sens, V2sens | A strip of the width `w` and the length `l` on a substrate of the height `h` above a ground plane |
| `cpmlin` | p1 to p4, p1s to p4s | Two such strips with the gap `s` between them |
| `msopen` | p1 `%gd` | The field at the open end of a strip, as a capacitance |

The first half of the ports are of the type `%hd` and carry the current. The second half are of the type `%vd` and
name the same nodes once more, in the same order. The first strip lies between p1 and p2 and the second one between p4 and p3, with p1 and p4 side by side.

```spice deck
A stub of microstrip that stops 5 GHz
V1 p1 0 portnum 1 z0 50
V2 p2 0 portnum 2 z0 50
A1 %hd(p1 0) %hd(end 0) %vd(p1 0) %vd(end 0) stub
A2 %gd(end 0) open
R1 p1 p2 1m
.model stub mlin(w=0.6m l=5.6m h=0.635m er=9.8 t=10u)
.model open msopen(w=0.6m h=0.635m er=9.8 t=10u)
.sp lin 201 3g 7g
.meas sp notch min db(s_2_1)
.end
```

All strips take `er`, `h` and the thickness `t` of the metal. Its resistivity `rho` with the roughness `d`, and the loss tangent `tand` of the
substrate give the losses, by Hammerstad and Jensen; `t=0` means a metal without losses. Lengths are in metres. With `disp=0` the
effective permittivity must exceed 1.021, which excludes some foams: below it the published impedance has no value. These numbers choose the formulas:

| Value | `model` of `mlin` | `disp` of `mlin` |
| --- | --- | --- |
| 0 | Hammerstad and Jensen | Kirschning and Jansen |
| 1 | Error | Kobayashi, for the speed only |
| 2 | Wheeler | Yamashita, for the speed only |
| 3 | Schneider | Hammerstad and Jensen |
| 4 | | Getsinger |
| 5 | | Schneider |
| 6 | | Pramanick and Bhartia |

`cpmlin` has `model` 0, Hammerstad and Jensen, and 1, Kirschning and Jansen, and `disp` 0, Kirschning and Jansen, and 4, Getsinger. Its other values
of `disp` leave the waves the same at every frequency, with a warning. `msopen` has `msopen_model` 0, Kirschning, Jansen and Koster, and
1, Hammerstad, beside `model` and `disp` of `mlin`.

| Analysis | `tline`, `cpline` | `mlin`, `cpmlin` | `msopen` |
| --- | --- | --- | --- |
| `.op`, `.dc` | A wire, or the resistance of the losses | A wire | Open |
| `.ac`, `.sp`, `.noise`, `.hb` | The line, with its thermal noise | The strip at each frequency, with the thermal noise of its losses | The capacitance |
| `.tran` | The line with its losses | A wire. With `tranmodel=1` a line without losses, with the values at the lowest frequencies. A warning says so | Open, with a warning |
| `.pss` | By [harmonic balance](analyses.md#periodic-steady-state) with a warning, as for every line | As in `.tran`; with `tranmodel=1` by harmonic balance | Open, with a warning |
| `.pnoise` | The same | Error; with `tranmodel=1` by harmonic balance | Error |
| `.disto`, `.sens ... ac` | The line at each frequency | The strip at each frequency | The capacitance |
| `.pz` | Error, as for every line | Error | Error |

In a closed loop of lines without losses, such as the ring of a branch-line coupler, a direct current [divides like that in
inductors](netlist.md#transmission-lines). This holds for `tline`, `cpline`, `mlin` and `cpmlin`, too.

## Timing

Analog time steps end where the output of a `dac_bridge`, `real_to_v`, `pwlts`, `filesource`, `square`, `triangle`,
`oneshot` or `seegen` has a corner, where one comes out of a `delay`, and where an `int` or a `memristor` reaches its limit. The time at which an input
passes a threshold is found inside the step, so it does not depend on the step size beyond the accuracy of the
waveform itself. Digital events that reach no bridge cost no analog steps.

The operating point solves both sides in turn until neither changes the other. In a loop that oscillates through
bridges they may never agree, even where a balance between the two levels exists. The analysis then stops with a
message; start it with `uic`, as `examples/mixed_oscillator.cir` does. A loop of digital parts alone that finds no
state of rest becomes unknown instead. It stays unknown in a transient analysis, as a ring of inverters does, until a
gate, `set` or `reset` gives it a known level.
