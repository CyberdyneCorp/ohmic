# Losses and safe operating area

Two questions decide whether a power circuit lives: what each device loses as heat, and whether it stays within the limits of its data sheet. `.losses` answers the first one,
`.ratings` the second one. Each adds a table to the results and changes nothing else.

## From start to end

A board with a large capacitor is plugged into 24 V. A MOSFET opens slowly, so that the capacitor takes half an ampere. Meanwhile the transistor has the rest of the voltage. Does it stand that?

```spice deck
A switch charges the capacitor of a board
Vin   in   0   24
Ig    0    g   pulse(0 10u 1m 10u)
Cg    g    0   10n
Rleak g    0   1g
M1    in   g   out fet
Cout  out  0   470u
Rload out  0   10k

.model fet vdmos nchan vto=3 kp=20 rd=10m rs=5m cgs=1n cjo=0.5n
+ vds_max=40 id_max=30
* From the data sheet: voltage,current at the corners of each curve
.soa fet dc   1,30 40,0.1
.soa fet 100m 1,40 40,0.3
.soa fet 10m  1,60 40,0.8
.soa fet 1m   1,80 40,5

.tran 20u 30m
.losses
.ratings derate=0.8
.meas losses  heat   find energy(m1)
.meas ratings stress find use(m1)
.print tran v(out)
.end
```

The losses come first, the largest at the top:

```text output
Losses from 0 s to 30 ms
  device        mean        peak          at      energy
  m1       4.51987 W   10.8474 W  5.20195 ms  135.596 mJ
  rload   17.6161 mW  57.5986 mW       30 ms  528.482 µJ
  vin      9.04937 W  271.481 mJ
  without losses: cg, cout
```

The transistor loses 136 mJ<!-- = heat -->. That is the energy of the full capacitor, 470 µF · (24 V)² / 2 = 135 mJ, and any other speed gives the same. The **balance** tells whether to believe it: what the sources
give is what the devices lose and what capacitors and coils store. The rest, `missing`, is the error of the time steps, here less than a millionth:

```text
  balance: 271.485 mJ given, 136.125 mJ lost, 135.36 mJ stored, 4.80171 fJ missing
```

Then the ratings:

```text output
Ratings, of which 80 % may be used: 0 of 1 checked devices fail
  device   rating     use       value       limit          at
  m1          soa  80.0 %  465.838 mA  582.352 mA   15.842 ms  pass
  m1      vds_max  60.0 %        24 V        40 V         0 s  pass
  m1        pulse  28.5 %  464.538 mA    1.6304 A   15.822 ms  pass
  not checked, without ratings: cg, rleak, cout, rload
```

At 24 V the transistor stands 0.22 A for ever, so that half an ampere is a **pulse**. It uses 28.5 % of what the curves for pulses allow. Nobody gave limits for the other devices: they are **not checked**,
which does not mean that they are safe.

[`examples/hot_swap.cir`](../../examples/hot_swap.cir) is a similar circuit for 48 V, with changes that make it fail.

## Losses

| Statement | Meaning |
| --- | --- |
| `.losses` | The losses of every device in `.op` and `.tran`, over the whole time |
| `.losses from=1m to=2m` | Of this time only. Take whole periods once the circuit has settled. Without `from`, a `.tran` with a start time begins there |

The table has one row. `.meas losses NAME find loss(m1)` takes a value, and [limits](specifications.md) work on it as on any measurement:

| Column | After `.tran` | After `.op` |
| --- | --- | --- |
| `loss(m1)` | Mean power | Power |
| `peak(m1)`, `peaktime(m1)` | Highest power at a point of the analysis, and when | |
| `energy(m1)` | Energy | |
| `loss(x1)`, `peak(x1)`, ... | The sum of all devices in a subcircuit, at every level: `loss(x1.x2)` | The same |
| `given(v1)`, `energy(v1)` | What a source gives. Below zero it takes | `given(v1)` |
| `power_given`, `power_lost` | Sums over all sources and all devices | The same, and `power_missing` |
| `energy_given`, `energy_lost`, `energy_stored`, `energy_missing` | The balance | |
| `from`, `to` | The time that counts | |

A current source as a load is a source, too: its `given` is negative, and what it takes is not in `power_lost`. Write the load as a resistor or as `B1 out 0 i=2` to have it among the devices.

### What counts as a loss

Only what becomes heat: currents through channels, junctions and resistances, those inside of a device included. A current that charges a capacitance of a device is no loss. It is in `energy_stored` until it comes back.
So the heat of a transistor that turns on includes the charge of its own output capacitance, which flows through the channel, and a meter at the terminals would not see it at that moment.

- **Sources.** The independent sources `V` and `I` give energy. Those in a subcircuit are not in the sum of the subcircuit. One with the `Rser` of LTspice gives what leaves its terminals. Controlled sources and expressions `B`, `E`, `F`, `G` and `H` count as devices, whose loss is
  negative if they give energy. So does a model in Verilog-A.
- **Heat as a circuit.** What belongs to nodes for temperatures, as with [`thermal`](netlist.md#power-mosfets), has no power of its own and is not in the table. Let it end at ground or at a source of
  its own. If it ends at a supply of the circuit, a warning says that what is connected there is missing.
- **Lines and digital devices.** Their power is not known. A warning names them, and what they take or give is in `energy_missing`.
- **Time and memory.** The sums grow during the analysis, and no waveform is kept for them. Every device is evaluated once more at each point: a half bridge with two transistors took 1.9 times as long, and a grid of
  15,000 elements 1.25 times, with 25 MB more memory. Without `.losses` nothing changes.

## Ratings

| Statement | Meaning |
| --- | --- |
| `.ratings` | A table with the highest use of every rating in `.op`, `.dc` and `.tran` |
| `.ratings derate=0.8` | Only 80 % of every limit may be used |
| `.soa MODEL dc V,A V,A ...` | How much current a model stands for ever, at each voltage |
| `.soa MODEL LENGTH V,A V,A ...` | The same for one pulse of this length, such as `10m`. Repeat it for more lengths |

The ratings are those of [`.option warn=1`](accuracy.md#ratings-of-devices), such as `vds_max`, `id_max`, `pd_max` and `te_max`, which stand on the model. With both statements there are the warnings and the table. `.soa` needs one of them.

The table has one row, for `.meas ratings NAME find use(m1)` and for limits. All shares are in percent of the full limit, without the derating:

| Column | Meaning |
| --- | --- |
| `use(m1)` | The highest share of all ratings of a device. Without ratings it has no value |
| `use(m1,vds_max)` | That of one rating |
| `value(m1,vds_max)`, `limit(m1,vds_max)` | The value and the limit then |
| `when(m1,vds_max)` | The time, or the value of the first sweep of `.dc` |
| `worst`, `allowed` | The highest share of all devices, and the allowed one |
| `checked`, `failed`, `unchecked` | Numbers of devices |

If a device fails, `ohmic run` ends with the [exit code](command-line.md#exit-codes) 3. A [script](scripts.md) decides for itself: after its `op`, `dc` or `tran` the tables are plots such as `losses1` and
`ratings1`, and `if ratings1.failed > 0`, `quit 3` and `end`, each on a line of its own, give the same exit code.

### The safe operating area

`.soa` is for diodes, bipolar transistors, MOSFETs and power MOSFETs. It compares the current of the channel, the collector or the diode with the curve at the voltage between drain and source, collector and emitter, or
anode and cathode, in both directions but for the diode, whose curve is for the forward direction.
The current of a MOSFET includes that of its body diode, for `id_max` of a power MOSFET, too. If the data sheet limits the diode apart, write `idr_max` for the current from the source to the drain;
`id_max` is then for the other direction only. The curve is still that of the transistor, so for pulses in the diode limit the heat with `pd_max`.

- **Points.** Read the corners of a curve from the data sheet, with rising voltages. Between them the curve is straight on logarithmic scales, as it is printed. Below the first voltage the first current holds. The last voltage is the
  highest that is allowed, for any current.
- **In parallel.** With `m=4` each of the four has a quarter of the current.
- **Temperature.** The curves hold for the temperature of the case that the data sheet names, mostly 25 °C. A hotter case needs lower curves: multiply the currents by (Tmax - Tcase) / (Tmax - 25 °C).

### How a pulse is judged

A pulse begins when the current leaves the allowed share of the curve for `dc`, and ends when it is back. The rules are those of the application report
[SLVA673A](https://www.ti.com/lit/pdf/slva673) of Texas Instruments, *Robust Hot Swap Design*:

- Between two lengths, the allowed current is a power of the length, `a*t^m` (its equation 6).
- Real pulses are not square. The point with the highest power counts as a square pulse with this power and the energy of the real one (equation 7). Every other point counts with the time since the pulse began. The larger share is the result.
- A pulse shorter than the shortest curve has that curve. One longer than the longest curve has the curve for `dc`, which can be much lower: give a curve for the longest pulse that you expect.

`use(m1,pulse)` is the result of all pulses, and `use(m1,soa)` that of all other points, and of the voltage. On its way into and out of a pulse a device comes close to the curve for `dc`, so that `soa` is then just below the allowed
share. Look at `pulse` to see how much is left.

Each pulse is judged alone, as if the device were cold before. For pulses that repeat, look at the temperature.

### The temperature of the junction

`te_max` compares the temperature of a junction that heats itself: a [power MOSFET](netlist.md#power-mosfets) or a [diode](netlist.md) with the word `thermal`. The model has the first thermal resistance and capacitance, `rthjc` and `cthj`.
The rest is a circuit at the node of the case, where volts are degrees and amperes are watts. Here are a case, an insulating pad and a heat sink, as a chain (a Cauer network):

```spice deck
A transistor with its heat sink
Vdd   d    0    12
Vg    g    0    pulse(0 3.9 0.1 1m 1m 0.5 2)
M1    d g 0 tj case fet thermal
* The case, an insulating pad and the heat sink in air of 40 degrees
Ccase case 0    0.02
Rpad  case sink 0.8
Csink sink 0    0.3
Rsink sink air  6
Vair  air  0    40

.model fet vdmos nchan vto=3 kp=5 tcvth=4m
+ rthjc=1.2 cthj=5m rthca=1meg te_max=150 pd_max=60
.tran 1m 2
.ratings
.meas ratings hot find value(m1,te_max)
.print tran v(tj) v(case)
.end
```

```text output
  m1      te_max  52.4 %  78.556 °C  150 °C  601 ms  pass
```

The junction reaches 78.6<!-- = hot --> °C. `rthca=1meg` takes out the resistance from the case to the air that the model has by itself. A Foster network from a data sheet is pairs of a resistor and a capacitor in
parallel, one behind the other. Put them between `case` and a source with the temperature of the case, with the first pair as `rthjc` and `cthj`. This is close to, but not the same as, the network of the data sheet, whose order has no meaning
inside of a device: fit a chain if it matters. The share of `te_max` is that of the degrees Celsius.

## In a specification

`ohmic verify` checks both under every condition. The netlist has `.losses` and `.ratings`, and the [specification](specifications.md) measures their tables:

```text
.condition supply=20,24,28 temper=-20,25,70
.meas losses  heat   find loss(m1)
.meas ratings stress find worst
.limit heat   max=5 unit=W
.limit stress max=80
```

`worst` has no value if no device has ratings, and then the limit is missed.

[`ohmic faults`](what-if.md#what-if-a-part-fails) checks the ratings of all devices while one part after the other fails.

## What the results do not say

- **The models decide.** A loss at switching is as good as the charges of the model. Many models of power devices have a simple law for the capacitance between gate and drain, or none for the charge that a diode stores, and then the energy
  of an edge can be wrong by a factor. Compare one edge with the data sheet first.
- **Avalanche** is no rating here. A model without `bv` goes beyond its breakdown voltage without a current, so check `vds_max`, and not the energy.
- **Time steps.** `peak` and every rating are those at the computed points. A spike between two of them is lost, and a coarse step makes it lower. The energy has an error, too, which is about `energy_missing`. A smaller `max_step`
  tells how much it matters.
- **Charges that do not conserve energy.** The charge models of transistors need not give back what they took. Over whole periods, `energy_stored` shows the rest, and the sum of the losses is wrong by it, while what the
  sources give is right. In amplifiers and with power MOSFETs it is tiny. In a CMOS inverter whose load is as small as its own capacitances and whose edges take 50 ps, it was 0.6 % of the losses at level 3, 4 % with BSIM3,
  5 % with BSIM4 and 9 % with HiSIM2.
- **Models in Verilog-A** with `ddt()` inside of a product or a function: the whole current counts as a loss, charges included.
- **Resistors** have a limit for the voltage only. For their power write a limit for `loss(r1)` or `peak(r1)`.
- **`pd_max`** of bipolar transistors leaves out the power of their series resistances, except with VBIC. That of diodes and power MOSFETs has it.
- **A model from a vendor** is often a subcircuit. Its ratings stand on the transistor inside, or nowhere. Write `.soa` into the subcircuit, or give the name of a model in it its ratings.
- The tables come from `.op`, `.dc` and `.tran`, but not from periodic steady states. A [snapshot](scripts.md) cannot keep them, and [`autostop`](analyses.md#measurements) does not end an analysis that has them.
