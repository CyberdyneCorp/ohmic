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
| `maxord` | 2 | Highest order of integration, 1 or 2. A larger number counts as 2, with a warning |
| `xmu` | 0.5 | Weight of the last rate of change in `trap`. A little less, such as 0.495, damps ringing; 0 is backward Euler |
| `interp` | off | The results of `.tran` at the even times of its step, on straight lines between the steps, and digital nodes with their level at that time. The steps themselves stay as they are. It saves memory; `.meas` then reads these rows, too |
| `autostop` | off | `.tran` ends once every `.meas tran` of the netlist has its value. It waits for the end of a window from `from` to `to`, and goes on to the stop time for a measurement that the rest could still change: a window without `to`, the last event, one that never comes, and if there is a `.four`. No value differs from that of the whole analysis. A script that pauses the analysis turns it off |
| `bypass` | on | Leaves out [transistors at rest](#transistors-at-rest) in transient analyses of large circuits; `bypass=0` evaluates every transistor each time |
| `warn`, `maxwarns` | 0, 5 | Reports devices that leave their [ratings](#ratings-of-devices), and how often each in one analysis |
| `ramptime` | 0 s | As in ngspice, only the `ic` of the code models `capacitoric` and `inductoric` rises from zero over this time |
| `moscharge` | `meyer` | [Gate charge](#gate-charge) of MESFETs and of MOS levels 1 to 3, 6 and 9: `meyer` as in ngspice, or `conserving` |
| `wnflag` | 0, or 1 in the hspice dialect | With 1, the [bin](netlist.md#models-in-bins) of a BSIM4 transistor follows from `w/nf` |
| `rcfreq`, `rcerror` | 0, 0.05 | Takes [resistors and capacitors](layout.md#fewer-resistors-and-capacitors) out of the circuit that hardly matter up to the frequency `rcfreq`, none at 0. `rcerror` is the bound of the error |
| `rshunt`, `cshunt` | none | A resistor in ohms and a capacitor in farads from every node of the netlist to ground, but not from those inside a device; 0 stands for none |
| `rseries` | none | A resistor in ohms in series with every inductor |
| `defw`, `defl`, `defad`, `defas` | those of the model | Sizes of MOSFETs that give none, except for the BSIM models |
| `temp`, `tnom` | 27 °C | Circuit temperature, and the temperature at which model parameters hold |
| `savecurrents` | off | The currents of every device are in the results: see [quantities of devices](netlist.md#quantities-of-devices) |
| `dialect` | `ngspice` | The [language](dialects.md) of the netlist: `ngspice`, `ngspice-hs`, `hspice`, `pspice` or `ltspice` |
| `acct`, `seedinfo` | off | `ohmic run` also shows the time of the analyses and the number of equations, or the seed. Elsewhere they give a warning |
| `seed` | 1 | What [random values](netlist.md#random-values) start from: a whole number |

The defaults are those of ngspice, which has no `moscharge` and no `dialect`. Other ngspice options have no effect and give a warning. Some of them are often used:

- `gshunt`: take `rshunt`, its reciprocal.

## Ratings of devices

With `.option warn=1`, the points of `.op`, `.dc` and `.tran` are compared with the ratings that models have, as in chapter 11.5 of the manual of
ngspice. Each excess is a warning with the device, the value, the rating and the time. The results do not change. For a table with the highest use of every rating, a margin and the safe operating area see
[Losses and safe operating area](losses.md#ratings).

| Model | Ratings |
|---|---|
| `r`, `c` | `bv_max`, also on the element, which then counts alone |
| `d` | `bv_max`, `fv_max` forward, `id_max`, `pd_max`, and `te_max` in degrees Celsius with `thermal` |
| `npn`, `pnp` | `vbe_max`, `vbc_max`, `vce_max`, `vcs_max`, `ic_max`, `ib_max`, `pd_max`. VBIC also has `bvbe`, `bvbc`, `bvce` and `bvsub`; HICUM only voltages |
| `nmos`, `pmos` | `vgs_max`, `vgd_max`, `vgb_max`, `vds_max`, `vbs_max`, `vbd_max` |
| `vdmos` | `vgs_max`, `vgd_max`, `vds_max`, `id_max`, `pd_max`, `te_max` with `thermal`, and `vgsr_max`, `vgdr_max` and `idr_max` for the reverse direction. `id_max` counts the body diode |

- Voltages are those between the terminals, and count in both directions.
- Of `m` devices in parallel, each has its share of current and power.
- With `rth0` and `tnom` in the model, `pd_max` holds up to `tnom` and falls by `1/rth0` watts for each kelvin above it.
- `pd_max` of `d` and `vdmos` counts the power in the series resistances, too, and that of bipolar transistors does not, except with VBIC.
- Each rating of each device is reported `maxwarns` times in one analysis. The transient analyses within `.pss` and `.hb` report nothing.
- Without the option, a model with ratings gives one warning for each, as they then do nothing.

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
- `method=trap` alone lets a current swing between two values from step to step where a charge has just vanished, for
  example in a diode that has been switched off. Ohmic sees that and takes one step of `method=gear`, so the swing ends after three steps.
- `gmin` leaks: 1 V across a junction adds 1 pA.
- Such a leakage can be all that holds a node, for example the source of a cut-off transistor. Behind a resistance of
  1 mΩ it vanishes in the rounding errors of ordinary numbers. Ohmic then solves the equations with twice the digits, so
  that the voltage is right however small the resistance is, and however large the currents around it are. This takes
  several times as long, but only in circuits that need it. Analyses check whether they need them.
  `.pz` cannot use them, and gives a warning instead.
- `.pss` solves its time steps in the same way, but charges have ordinary digits, and `.hb` uses more digits for the operating
  point only. Both estimate what the rounding errors of all currents and charges do to the result. Where this is more than
  `reltol` allows, the analysis ends with an error that names the voltage or current. So does `.pnoise`, which rests on `.pss`.
  `.pss` compares the mean error over the period, which a single moment can exceed a few times. The estimate knows nothing of
  errors that cancel, so that `.pss` also refuses some right results where charges differ by more than about 1e12.
  In the examples the estimate is below a millionth of that. `.hb` often fails earlier, because its
  iteration does not converge or finds no unique solution.

## Devices from their doping

A device that is [simulated from its doping](netlist.md#diodes-from-their-doping) is as good as its mesh, not as `reltol`. Halve the steps and compare. In two dimensions:

- A structure that is the same everywhere along one axis gives the results of one dimension within rounding.
- The current of a MOSFET with a channel of 40 um was compared with the integral of Pao and Sah. On the mesh of the test it is off by up to 8 %
  near threshold and 4 % above. With four times as many nodes it is 1.4 % or less, and 2.3 % in saturation. The slope below threshold is right within 0.5 % in both.
- A profile or an electrode that ends exactly on a line of the mesh is a tie: the last bit of a coordinate then decides whether the nodes there count,
  which changed currents by up to 1 % in tests. End them between two lines.
- The currents into all contacts add up to zero. Each small one is found on its own, so the bulk current of a transistor has no rounding of its drain current.
- Pairs of an `avalanche` depend on the largest field, and so on the mesh more than anything else. The bulk current of a MOSFET at 3 V was 1.5 uA
  with steps of 0.12 um along the channel and 12 uA with 0.01 um at the drain.
- Leakage of a reverse junction can be smaller than `abstol`. Set `gmin=1e-20 abstol=1e-15` to see it.

## Transmission lines

Operating points, `.ac` and `.sp` of a [line](netlist.md#transmission-lines) are exact. In `.tran` the waveforms at both ends
are remembered as straight lines or parabolas between the points, and steps are short enough to keep them within `reltol`
and `vntol`. The largest errors at any point, for a pulse of 1 V into a line of 1 ns with 200 ohms and 5 pF at its end,
against the inverse Laplace transform:

| Line | `reltol=1e-3` | `reltol=1e-5` |
| --- | --- | --- |
| Lossless, 50 ohms, edges of 0.2 ns | 6e-4 | 3e-5 |
| The same with 5 ohms in series | 5e-4 | 3e-5 |
| The same with 100 ohms in series and 5 mS across | 1.4e-3 | 3e-5 |

- **After a corner** of a source, nothing tells how a waveform goes on, and the first step does not depend on `reltol`.
  A line of `r` and `c` alone takes a current that grows like the square root of time there. This left an error of
  up to 1.6e-3 for a moment, and only a `max_step` far below the length of the edge reduces it. Away from the edges
  1e-5 remained.
- **Echoes** of fast edges between badly matched ends add up their errors. On 30 echoes with edges of 25 ps, 1e-3 left 23 mV
  and 1e-5 left 0.06 mV at the worst point.
- **Coupled lines** were compared with the inverse Laplace transform of their exact answer. A symmetric pair stayed within 2e-6 at the
  usual `reltol`, and three different wires whose losses mix their modes within 4e-4 of an edge of 0.5 ns in a line of 6 ns, for
  resistances of 0.1 to 700 ohms from end to end beside an impedance of about 50 ohms. ngspice 47, which approximates the line by a few exponentials, was off by
  6e-4 for the pair, and by 3e-3 to 0.6 for the three wires, more with more losses. For lossless pairs both agree to 12 digits
  between the edges.
- **Losses that grow with the frequency** were compared with the inverse Laplace transform of their exact law. For edges of 0.2 ns on a line of 5 ns
  between 30 ohms and 200 ohms with 3 pF, `rs` from 1e-5 to 1e-2, loss tangents of 0.02 and 0.1 and both together, the usual `reltol` left at most
  7e-4 V in 1 V, and 1e-5 left 8e-5 V, but 3e-4 V for a moment after a corner, as without these losses. Three different wires whose losses mix
  the modes stayed within 6e-4 V. On 56 lines with two to five wires, random losses and badly matched ends, the usual `reltol` left at most 2e-3 V,
  but 4e-3 V on two of them, with edges of a tenth and a quarter of the delay; 1e-4 left 5e-4 V. A step on a line with a small skin effect becomes `erfc(a / (2 sqrt(t)))` with
  `a = rs len / (2 Z0 sqrt(pi))`; the simulation differs from that by what the formula neglects.
  A ladder of 400 sections in ngspice 47, with resistors and inductors for the skin effect and resistors and capacitors for the dielectric, comes to
  within 3.5e-3, 5e-4 and 9e-4 V for the skin effect, the dielectric and both, and closer with every doubling of its sections. For two
  coupled wires with both losses, 25, 50 and 100 sections came within 1.2e-2, 6e-3 and 2.2e-3 V.
- **Lines from tables** were compared with the exact law that the tables were taken from. At the points of the tables small signals and noise agree within 1e-8.
  Over time, with ten points for each decade from 100 kHz to 40 GHz, one wire of 0.3 m and three wires with skin effect and losses of the dielectric, between
  badly matched ends, stayed within 4e-4 V of the line with `RLGCMODEL` in 1 V at the usual `reltol`, and within 6e-5 V at 1e-5.
  Lines with 8, 16 and 32 conductors stayed within 6e-4, 3e-4 and 1.2e-3 V. A table that begins at 100 MHz left 6e-4 V, one point for each
  decade 2.3e-3 V, and a table that ends at 2 GHz for an edge of 50 ps 6e-3 V. A round copper wire of 0.1 mm, whose exact answer comes from Bessel functions and
  an inverse Laplace transform, stayed within 1e-3 V of 0.94 V, also with the twelve points of the
  [example](https://github.com/cyberdynecorp/ohmic/blob/main/examples/dialects/hspice_line_table.cir). A table that is not causal, with a constant capacitance beside a loss tangent of 0.02, moved the
  edge by up to 0.14 V, and gets a warning. Finding the line took 0.05 s for one wire and 2.6 s for 32 wires and 16 s for 64 wires with 44 points.
- **Their time** per point does not grow with the length of the analysis. A line with `rs` and `gd` took about 100 us for each point, twice that of a line with
  `r` alone, from 5,000 to 340,000 points. Three wires whose losses mix the modes took 600 us in place of 50 us. A line of 50 ps takes
  as long for a point after 100 s as after 1 us. The first use of a line takes about 20 ms for a table.
- **Sections** cost time: three such wires in 16 sections take about a second for 3000 points, and 64 sections four seconds.
- **Every lossy line** keeps all points that have not arrived at the other end. Many thousand points during one delay take time
  that grows with their square.

## BSIM transistors

The [BSIM3 and BSIM4](netlist.md#bsim3-and-bsim4) models were compared with ngspice 47 at the bias points of its own
test suite, one transistor at a time. The suite uses the default versions, 3.3 and 4.8. The largest relative difference
of a value at any terminal, with everything below 0.1 pA, 0.1 pS, 0.01 aF and 1e-30 A²/Hz counted as if it were that large:

| | BSIM3, 28 tests | BSIM4, 66 tests |
| --- | --- | --- |
| Currents | 5.5e-4, at 1e-14 A | 2.3e-3, at 2e-16 A |
| Conductances | 3e-4 | 1.1e-2, at 7e-12 S; otherwise 1e-3 |
| Capacitances | 0.17, at 0.4 fF; otherwise 0.04 | 1.4e-7 |
| Noise | 2e-5 | 4e-7 |

- **BSIM3 with `acnqsmod=1`** is left out of the table: small-signal values are up to 7 times off, because ngspice
  departs from Berkeley's equations there.
- **The largest differences of conductances and capacitances** arise where those of ngspice are not exactly the
  derivatives of its own currents and charges. [Differences](differences-from-ngspice.md#different-results) lists the cases.
- **The reference values of the suite** differ from both programs by the same amounts: up to 3.2 % for BSIM3
  currents, at 0.1 pA, and 1.1 % for BSIM4 currents, at 0.1 nA.
- **Other versions and options** have no reference. They were compared with ngspice on a set of cards, not in every
  combination. With 4.5 on the cards of the suite, conductances differ by up to 3 % and capacitances by up to 11 %.
- **Whole circuits:** the example inverters agree with ngspice to 6e-4 of the signal range, and the periods of the
  ring oscillators to 6e-6.

`tools/compare_bsim.py` repeats the comparison. [Foundry models](pdk.md#agreement-with-ngspice) has the same for the
transistors of two open PDKs.

Older versions, the transistors on an insulator and other models were compared with ngspice 47 on random cards, each at a random voltage at
every pin, temperature from -50 to 150 °C and size, of both polarities. `tools/compare_random.py` repeats it; the files in
`tools/random` say what the cards vary:

| Model | Cards compared | Currents |
| --- | ---: | --- |
| BSIM1, level 4 | 2,400 | 1e-5, and 2.2e-2 below 0.1 V of drain voltage |
| BSIM2, level 5 | 1,800 | 1e-5, but for one card where ngspice gives 1e200 A |
| BSIM3 3.0 | 1,650 | 4e-4, two cards 1.4e-3 and 1.3e-2 |
| BSIM3 3.1 | 1,750 | 3e-4, one card 6e-3 |
| BSIMSOI 4.4, levels 10 and 58 | 3,000 | 6e-7 |
| BSIM3SOI PD, level 57 | 1,350 | 2e-5 |
| BSIM3SOI DD, level 56 | 1,800 | 1e-7, and 2.5e-4 on cards with a negative `rdsw` |
| BSIM3SOI FD, level 55 | 1,500 | 7e-7 |
| HiSIM2, level 68 | 2,000 | 4e-7 on 1,000 cards with one parameter in twenty changed, 1e-3 on 1,000 with one in three, but for one gate current of 48 pA in place of 39 pA |
| HiSIM2 with a doped channel | 2,000 | 5e-5 and 2e-4, in the same way |
| HiSIM_HV 2.2.0, level 73 | 1,991 | 3e-6 on 1,000 cards with one parameter in twenty changed. On 991 with one in three 1e-3, but for three currents below 5 pA with up to 6e-3, and two cards with more than one operating point |
| HiSIM_HV with a doped channel | 1,962 | 1e-3, but for six currents below 2 nA with up to 1.2e-2 |
| HiSIM_HV that heats itself, with a substrate node | 1,992 | 1e-6 and 1e-3, in the same way, but for one gate current of 31 pA with 2e-3 |
| HICUM Level 2 | 1,200 | 1e-3, but for some ten cards in avalanche breakdown, where the two programs may find different solutions |
| MESFET, levels 2 to 4 | 1,400 | 2e-4 |
| HFET, levels 5 and 6 | 1,100 | 2e-5, but for one card with amperes at the gate |

- **Conductances, capacitances and noise** differ more often, on 1 to 84 % of the cards, and on all of levels 55 and 56 for the
  substrate. Where that was followed up, the currents of ngspice itself, over a small step of a voltage or during a ramp, agreed with Ohmic: see [differences](differences-from-ngspice.md#different-results).
- **HiSIM2** was also compared with ngspice on the 120 cases of its test suite, with version 2.8.0 on their cards. Currents agree within
  4.3e-12 and noise within 3.5e-7. In 109 cases everything agrees. In three ngspice finds no operating point, and in eight its conductances or
  capacitances by the bulk or at the gate differ, by up to 0.6 for the smallest. The reference values of the suite are of version 2.7.0, and ngspice departs
  from them itself. On the random cards 0.4 to 6 % have a conductance, a capacitance, noise or, during a ramp, a current that differs by more than
  1e-3 (1e-2 for the ramp), mostly far below the largest of the card. Another 7 to 35 % differ only where the conductances or capacitances of ngspice are not
  the slopes of its own currents and charges. Ohmic stops in 7 of the 4,000 ramps, at tolerances of 1e-7, and ngspice gives no ramp or no noise for 1,206 of them.
  The inverter and ring oscillator of the examples agree to 2e-4 of the signal range and to 7e-6 of the period.
- **HiSIM_HV** was also compared on the 106 cases of the test suite for version 2 in ngspice, with 2.2.0 on their cards. In 103 cases everything agrees: currents within
  2.6e-5, capacitances within 3.6e-5. In two, `coign=1` is on, whose noise [does not reach the gate](differences-from-ngspice.md#different-results) in ngspice, and in one a
  conductance of 0.08 pS differs. The reference values are of version 2.1.0: both programs differ from them by the same amounts, up to 1 % for most drain currents and 7 % with `coisti=1`,
  and more for conductances and for currents below 1 pA. In 14 cases the table has another number of rows, and was not compared.
  On the random cards 0.5 to 13 % have a conductance, a capacitance, noise or a current during a ramp that differs, by the same limits as for HiSIM2. Another 5 to 46 % differ only where
  the conductances or capacitances of ngspice are not the slopes of its own currents and charges. Those with large differences that were followed up had a cause in the list of
  [differences](differences-from-ngspice.md#different-results), several operating points, or ramps that came together with smaller steps; not all were. With tolerances of 1e-7 Ohmic stops in
  14 ramps that ngspice finishes, and finds no operating point for one card that ngspice solves. With a `reltol` of 1e-3 or 1e-5 it finishes them all. ngspice gives no ramp or no noise for 844 of the cards.
  The 40 V switch of the examples agrees to 6e-7 of the signal range in `.dc`, 1e-9 in `.ac`, 2e-8 in `.noise`, and 4e-4 in `.tran`, with tight tolerances.
- **HICUM** was also compared with the results that its authors publish for version 2.4.0. With their physical constants currents agree to
  8e-8, small-signal values to 1e-9 and noise to 3e-11; with those of Ohmic, which are newer, to 0.3 %.
- **Transistors on an insulator** with a floating body, with six or seven nodes, and with `rbodymod=1` in reverse were compared on some 200 cards each:
  currents above 1 nA agree within 1e-7, and at level 57 without `m` within 2e-6. HFETs with `gatemod=0` agree within 2e-6 on 200 cards.
- **Not compared on random cards:** self-heating of levels 55 to 57, which is [different](differences-from-ngspice.md#different-results), and p-channel
  MESFETs and HFETs, which only have single reference points.

## Very tight tolerances

Numbers have about 16 digits. Over a time step of a femtosecond, the last digit of a charge can be a larger
current than `abstol` allows. Ohmic accepts such a step when the equations hold to within rounding errors, because
no other solution fits them better. Tolerances such as `reltol=1e-7` therefore cost time, but do not stop an analysis.

## Classic transistors

MOS levels 2 and 3 and the MESFET were compared with ngspice 47 on random parameter cards and bias points, forward and
reverse, with the bulk junctions on and off, and above and below threshold:

| | Level 2 | Level 3 | MESFET |
| --- | --- | --- | --- |
| Cards | 320 per temperature, and 710 with `vmax` | 320 to 370 per temperature | 150, five points each |
| Currents above 1 nA, -40 to 125 °C, without `vmax` at level 2 | 1e-4 | 6e-5 | 2e-5 |
| Capacitances at 27 °C | 6e-6 | 3e-6 | 2e-5 |

- **Leakage** differs more, up to 5 % for bulk junctions at 150 °C within some 0.1 V of zero, because the reverse current of a
  junction has a slope here.
- **Bulk in forward bias:** level 2 agrees there, too. As in ngspice, its channel then turns on somewhat below `von`.
- **Level 2 with `vmax`** differs on about 50 of 710 cards: below threshold and with `gamma=0`, where ngspice leaves the
  published equations. [Differences](differences-from-ngspice.md#different-results) lists the cases.
- **Conductances** follow the currents. Those of ngspice do not always, so `.ac` and `.noise` of levels 2 and 3 can differ.
- **Whole circuits:** ring oscillators, inverters, pass gates and followers agree within 9e-4 of the signal range in `.tran`, a
  MESFET switch within 4e-3 on fast edges, and the periods of the ring oscillators within 3e-5.
- **Vendor cards:** a power transistor with `rg`, `rds`, `n` and `tt` agrees within 6e-4 with ngspice on a circuit where
  these parts are drawn.

**MOS levels 6 and 9** were compared on 1500 random cards each, one bias per card with the drain on either side, from -40 to
100 °C. Terminal currents agree within 5e-6 (level 6) and 2e-4 (level 9) at 95 % of the points, and within 1e-3 and 3e-4 at worst.
Level 9 has the small-signal differences of level 3. Level 6 has no `.ac` and `.noise` in ngspice, so that only `gm`, `gds` and
`gmbs` at two points and the edges of a chain of inverters could be compared: the delays agree within 3e-5.

The **JFET of level 2** (Parker and Skellern) was compared on 1500 random cards with the drain above the source and 1000 the other way
round, from -40 to 100 °C and from 100 Hz to 10 GHz. The second group had no relaxation times; with them ngspice
[depends on the names of the ends](differences-from-ngspice.md#different-results). Terminal currents agree within 6e-6 at 95 % of
the points and 4e-4 at worst, and noise within 2e-6 at 95 %. Small-signal currents agree within 5e-5 at 95 %. The few that differ more
belong to transistors that are off, with gate breakdown and heat. A switch agrees within 4e-3 of the signal range in `.tran`.

**Quasi-saturation** of level 1 was compared on 1000 random cards without `area`, `rb` and `quasimod`, from -40 to 100 °C. Collector
and base currents agree within 4e-4 at 95 % of the points (median 9e-6, worst 9 %, for currents out of the collector among others, where
the [equations differ](differences-from-ngspice.md#different-results)). Small-signal currents, 1 kHz to 1 GHz, agree within 4 % at 95 % of the points only, because
the ones of ngspice do not follow its own `.dc`; with a `gamma` too small to matter, 300 cards agree within 3e-4 at 95 %.

**VBIC** (`npn` and `pnp` of level 4 and 9) was compared with ngspice 47 on random cards, each with about half of the
parameters and one bias in any region, up to 0.95 V forward and 5 V reverse:

| | Points | Median | 95 % of the points |
| --- | --- | --- | --- |
| Terminal currents, -40 to 125 °C | 1198 | 4e-5 | 7e-4 |
| Small-signal currents at every terminal, 1 kHz to 10 GHz | 1198 | 2e-5 | 6e-5 |
| Noise at collector or base, 1 kHz to 1 MHz, without `rbp`, `rs` and `re` | 1194 | 1e-5 | 5e-5 |
| Currents and temperature rise with self-heating, `npn` | 1184 | 4e-5 | 3e-4 |
| Small-signal currents, half of the `npn` cards with excess phase, 27 °C | 1197 | 2e-5 | 6e-5 |

The errors are relative, with a floor of 1 nA and of 1e-3 of the largest current of the point. The median comes from the
constants. Up to 4 % of the cards are further off than 1e-3 in one of the results: tiny currents, which ngspice rounds, cards with more than one
solution, points where the results of ngspice contradict each other, or a case of the table of
[differences](differences-from-ngspice.md#different-results). With self-heating 5 of 1200 cards end without convergence, 15 in ngspice.
One of the 5 has a solution in ngspice. An emitter-coupled pair agrees within 3.3e-3 of the signal range in
`.tran`, 3e-6 in `.ac` and 4e-4 in `.dc`.

### Devices of PSpice

No PSpice was available, so the [GaAs transistor](netlist.md#gaas-transistors-of-pspice) and the [IGBT](netlist.md#igbts) were not
compared with it. Two levels of the GaAs transistor have a counterpart in ngspice 47: level 2 its `Z`, and level 4 its JFET of level 2,
with the signs and defaults of that. On 250 random cards each, at 27 °C and without series resistances, drain currents and the
capacitance of the gate agree within 5e-9. The other levels were checked against the printed equations, over temperature, too.

The IGBT with the default parameters of the guide was held against the figures of Hefner and Diebolt (1994), whose device is much like it:

| | Published model | Ohmic |
| --- | --- | --- |
| Current at 10 V, gate at 6, 7, 8 and 9 V | 1.6, 3.6, 6.2, 9.1 A | 1.34, 3.24, 5.59, 8.35 A |
| The same with `vt=4.5` in place of 4.7 V | 1.6, 3.6, 6.2, 9.1 A | 1.68, 3.68, 6.11, 8.94 A |
| Peak voltage when 10 A turn off behind 80 uH, 0.1, 1, 2 and 3 kΩ at the gate | 402, 392, 372, 352 V | 392, 388, 372, 353 V |

The published values are read from print. The currents are 8 to 16 % lower here, as much as a threshold 0.2 V lower would make up for. The
table of parameters in the paper has 5.0 V, which fits its figure even less, so the two cannot be compared more closely. The paper also counts
the scattering between carriers and their charge in the depletion layer, for which the PSpice guide has no parameters. Solving the published
equations with and without these two gives 0.4 to 3 % more current at these points. Steady gain, time constant of the tail and blocking capacitances follow the closed forms within 1 %.

## Buffers from IBIS files

The output cell in [`examples/ibis`](../../examples/ibis) has 16 transistors of level 1, and `tools/make_ibis.py` has made an IBIS file from it: tables in three
corners, and waveforms at 50 Ω to ground and to the supply. Both were compared in the three corners, in per cent of the swing. The largest
difference stands in the middle of an edge, where a few picoseconds are many millivolts.

| Load | Largest | RMS |
| --- | ---: | ---: |
| The loads of the file: its waveforms come back | 0.9 % | 0.1 % |
| 5 pF | 2.3 % | |
| 20 pF | 1.3 % | |
| Open line of 50 Ω | 1.2 % | 0.2 % |
| 30 Ω and a line | 1.1 % | |
| Two coupled lines: the driven one | 1.8 % | 0.4 % |
| Two coupled lines: the quiet one | 2.7 % | 0.4 % |
| 50 Ω to half the supply | 3.9 % | 0.6 % |

The edges pass half of the supply within 15 ps of those of the transistors.

- **`power=off`** allows no share below zero. The waveforms of the file then come back within 2.9 %. With 2 nH in the supply and 2 nH in the ground at 20 pF the pin
  differed by 0.05 to 0.17 V. The bounce itself is a rough picture: the ground of the transistors rose to 0.43, 0.31 and 0.64 V, that of the buffer to
  0.67, 0.32 and 1.20 V. A file without `[Composite Current]` and `[ISSO PD]` does not know the current of the stages before the output.
- **50 Ω to half the supply** is the worst, because there both halves conduct during the edge at a voltage that no waveform of the file has.
- **Pulses that end before the edge has** differ by up to 39 % for 0.4 ns: in the cell, the stages before the output have not switched fully, and the
  file cannot say so.
- **A poorer file gives a poorer buffer.** With one waveform in place of two, loads that it does not describe were up to 90 % off, and with the
  `[Ramp]` alone 10 to 50 %, since this cell has a delay that a ramp does not know.

### Pairs of pins

A pair gives what two single pins with opposite inputs and the delay give, within 2 mV in all five corners. Two outputs of transistors were compared with [the pairs](ibis.md#two-pins-as-a-pair)
that `tools/make_ibis.py` and `tools/make_pair_ibis.py` make of them. One has two of the cells above. The other one steers a current of 4 mA through its load, as LVDS does, with a loop that holds the
middle of both pins at 1.2 V. Each of its pins was measured with 50 Ω from both to 1.2 V. The numbers are RMS over 40 ns at a clock of 50 MHz in the typical corner, with packages, at
the far end of two coupled traces of 15 cm:

| End | Two cells: difference (4.9 V) | Two cells: middle | One current: difference (0.8 V) | One current: middle |
| --- | ---: | ---: | ---: | ---: |
| 100 Ω | 20 mV | 22 mV | 17 mV | 74 mV |
| 200 Ω | 23 mV | 18 mV | 164 mV | 115 mV |
| 50 Ω | 11 mV | 14 mV | 51 mV | 144 mV |
| Open | 18 mV | 4 mV | 910 mV | 360 mV |
| 100 Ω, one of two single lines 0.2 ns longer | 22 mV | 16 mV | 85 mV | 128 mV |

In brackets is the swing of the difference at 100 Ω. The two cells are within 1 % of their swing in all three corners. The largest difference, 0.15 V, stands on an edge.

The output that steers a current is within 2.5 % at the load of its tables in all three corners, and wrong elsewhere. The transistors keep sending the same current when the other pin moves; a table takes the voltage at its own pin for the whole
cause. So with 200 Ω the difference is a tenth or more too small, and it returns echoes that the chip would treat in another way. For the common voltage the two tables are two
strong sources that meet somewhere, while the loop of the chip corrects it within some nanoseconds. No other choice of the load for the measurement helped: with waveforms at two voltages, or both pins moved together, nearly
all numbers got worse.

**Eyes** of 100 random bits at the end of two such traces with 100 Ω and 1 pF at each pin, in the typical corner, transistors first and then the pair:

| Length of a bit | Two cells: height | Jitter | One current: height | Jitter |
| --- | ---: | ---: | ---: | ---: |
| 2 ns | 2.34, 2.33 V | 22, 20 ps | 0.350, 0.349 V | 20, 11 ps |
| 1 ns | 2.18, 2.09 V | 22, 25 ps | 0.331, 0.344 V | 26, 13 ps |
| 0.7 ns | 1.77, 1.73 V | 51, 36 ps | 0.267, 0.313 V | 19, 15 ps |
| 0.5 ns | 1.18, 1.32 V | 72, 43 ps | 0.253, 0.275 V | 33, 25 ps |

With bits as short as the edges a pair promises too much, up to a fifth more height, and nearly always too little jitter: up to half of it is missing.

The files of six LVDS drivers and receivers, of a network chip and of a PECL part were read, as their makers publish them. The network chip has a pair on a pin without a connection, which is an error. Drivers of three gave 0.30 to 0.54 V between their pins at 100 Ω over their corners, with the middle at 1.1 to 1.4 V, and
a driver, a line and a receiver of different files worked together. There was nothing to compare them with. The PECL output is an error, as this logic is not supported.

### What this does not show

These are the errors of the format and the method. Whether the file describes the chip is up to its maker. No chip was measured, and no other program that
reads IBIS files was at hand for a comparison. 17 files of makers and other projects were read without an error, and the models in them simulated if their type is
supported.

## Gate charge

| Analysis | MOS levels 1 to 3, 6 and 9 | MESFET |
| --- | --- | --- |
| `.ac`, `.noise`, `.pz`, `.sp`, `.disto` | Meyer's capacitances at the operating point | The derivatives of the gate charge |
| `.tran` | Meyer's capacitances, added up over time | The gate charge; its shares at drain and source are added up over time |
| `.pss`, `.hb` | The conserving charge, with a warning | The conserving charge, with a warning |
| All of them with `.options moscharge=conserving` | The conserving charge | The conserving charge |

BSIM3, BSIM4 and power MOSFETs always have a charge that follows from the present voltages.

## Charge on floating MOS gates

ngspice adds up Meyer's gate capacitances over time. That charge depends on the path of the
voltages, so a node without a DC path, as in switched-capacitor circuits, charge pumps and memory
cells, slowly drifts. Ohmic does the same by default, to give the same results.
`.options moscharge=conserving` computes the charge from the present voltages instead, which removes
this drift. Switching times then differ from ngspice: by 4 % to 6 % in a ring oscillator that is loaded
mostly by its own gates. PSpice and LTspice conserve the charge, too, by their documentation, with other equations.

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

## Parts without a path to ground

```text
warning: op: nothing connects `x` to ground, so the voltages of the part of the circuit around it are
arbitrary; add a large resistor to ground
```

Voltages count from ground. If nothing leads from a part of the circuit to ground, such as the secondary side of a
transformer, only the differences between its voltages mean something. Ohmic often still finds an
answer, as ngspice does, and then gives this warning. When it finds none, "no unique solution" is an error.
A `.tran` or `.ac` that starts from such a point mostly ends with that error, because its own equations are open too.

- The warning depends on the circuit and not on how hard the solution was to find. A resistor of any size,
  a junction, a capacitor, a transistor or a voltage source between the part and ground is a path. So there is no
  warning for a gate that nothing drives, or a node between capacitors, which gets its voltage from their charge.
- A controlled source is a path at its output if that is a voltage. If it is a current, as in `G`, `F`, a `B` source with
  `i=` or a resistor given by an expression, it is one if it holds the part: its current must change when
  all voltages of the part move together. However weak the source is, that counts, but not while it is switched off.
- An input that only senses the difference of two voltages is no path. So an ideal transformer made of an `E` and an
  `F` source leaves its secondary side without one.
- The check can miss a part whose absolute voltage another device senses, if a source into the part also depends on
  something else. An example is `b1 y 0 i=v(off)*v(y)` at `v(off)=0` together with `e1 o 0 y 0 1`.
- Every analysis checks the operating point it starts from, and `.tran` with `uic` its starting voltages. A `.dc`
  checks the first point, and each one that could not be found from the point before.

## Thermal runaway

```text
warning: op: the result is the state after thermal runaway at `tj`: the heat grows faster with the temperature than the
cooling carries it away; cool better, or reduce the power
```

A `vdmos` with `thermal`, or a VBIC transistor with `rth`, can have a cool and a hot operating point. Ohmic starts with the junctions at the temperature
of the circuit and lets them warm up. The warning means that the state it followed ended on the way, and that the
named junctions jumped to a much hotter one. A real circuit would destroy the transistor.

- A hot junction alone gives no warning, however hot, if it got there without a jump. Look at `v(tj)` as well.
- A state chosen with `.nodeset v(tj)=500` gives none, because it was asked for.
- The check belongs to the operating point: that of `.op`, the start of other analyses, and each point of a `.dc`. A
  runaway during a `.tran` shows itself in the curve of `v(tj)` and gives no warning.

## Transistors at rest

In a large digital circuit most of the logic waits. A transistor of BSIM3, BSIM4, BSIMSOI or a large model in Verilog-A whose voltages have hardly changed since it was last evaluated is
not evaluated again in a time step. Its currents and charges go on along their derivatives instead.

- **When:** no difference between two of its voltages has moved by more than 0.12 mV since then, at `reltol=1e-3` and 27 °C. The limit grows in proportion to the absolute temperature of the circuit and shrinks with the root of `reltol`. What is left out is
  then at most a hundredth of `reltol` of a current that follows its voltage exponentially, and less for others.
- **Where:** in `.tran`, and while `.pss` lets the circuit settle, for a kind of transistor of which the circuit has at least 64. In smaller circuits the option changes nothing, and operating points, sweeps and
  small-signal analyses evaluate everything.
  None rests while the equations need twice the digits, or after ten iterations of a time step.
- **Models in Verilog-A** rest if they calculate as much as a published transistor, 1000 operations or more, and if only voltages and temperatures decide what they do.
  A model with a memory, with events, with random numbers or with the time in its equations never rests. Nor does one that multiplies
  a current that it solves for by something, as BSIM-BULK, MVSG-RF and PSP with charges that lag (`psp103_nqs`) do. The limit is made for currents that grow at most
  exponentially with a voltage, as in a junction. A large model of your own with much sharper bends, such as an ideal comparator, needs `bypass=0`.
- **What it saves:** a quarter of the time or less in logic that is mostly at work, and more than half where most of it waits: see [the measurements](../performance.md#a-counter-in-sky130). No circuit measured there is slower with it.
- **How much it changes:** in rows of NAND gates with 2000 and 4000 transistors of BSIM4 the voltages with and without it differ by up to 4 µV and the supply current by up to
  0.02 % of its range. In logic circuits of BSIM4 at 1.8 V, with 1100 to 5100 transistors and steps of 1 ps, no voltage differed by more than 29 µV. A node that never
  switches and moves by microvolts only can so show another small movement. In 66 random circuits with eight models in Verilog-A, of 86 to 373 transistors, it was at most 1 µV, and up to 0.04 mV at the
  nodes of BSIM-SOI 4.7, whose floating body moved by up to 0.4 mV. In one of them a voltage differed by 0.8 mV of 1.2 V: at one point the trapezoidal rule took its
  [one step of `gear`](#what-to-expect) in one run and not in the other. The time steps of that circuit are off by 43 mV on its edges. Rows of 70 amplifiers with HICUM or MEXTRAM, driven
  far into saturation, took time steps at other places, so that voltages on steep edges differed by up to 0.2 V. Against a run with `reltol=1e-5` both were off by about the same.
  The time steps, whose error `reltol` allows, are off by up to 8 % in the supply current of the NAND gates.
- **To turn it off:** `.options bypass=0`.

## Repeatability

The same netlist gives the same bits on the same machine, whatever the number of threads. Random
runs use a generator of our own (SplitMix64) that depends only on `--seed`, or on `.options seed` for functions such
as `agauss`. Between platforms, the last digits may
differ, because functions such as `exp` do.
